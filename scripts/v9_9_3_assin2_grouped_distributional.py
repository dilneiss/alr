"""Train-only distributional context features on the frozen family-disjoint folds."""
import argparse
from collections import Counter
import json
import re
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, normalized, sha
from v9_9_3_assin2_fresh_baselines import labels
from v9_9_3_assin2_grouped_soft_alignment import NEGATION, FOLDS, SEED, verify_report as verify_prior, scores
from v9_9_3_assin2_relation_interactions import FEATURES, PARAMS, matrix, write
from v9_9_3_group_assin2 import VERSION, PARTITIONS, group_rows
from v9_9_3_verify_group_assin2 import verify
from v9_9_3_verify_paired_benchmark import strict_json

DIM=64
WINDOW=4
MIN_COUNT=3
EXTRA=tuple(f'{role}_{f}' for role in ('premise','hypothesis') for f in (
    'known_fraction','unmatched_known_fraction','unmatched_mean_best','unmatched_best_ge_05','unmatched_best_ge_075'))+('centroid_cosine','centroid_distance')
PRIOR='assin2-grouped-soft-alignment-v1.json'


def tokens(text):return re.findall(r'\w+',normalized(text))


def eligible(token):return token not in NEGATION and not any(c.isdigit() for c in token)


def fit_context(rows):
    import numpy as np
    from scipy.sparse import coo_matrix
    from sklearn.decomposition import TruncatedSVD
    texts=sorted({normalized(r[k]) for r in rows for k in ('premise','hypothesis')})
    sentences=[tokens(t) for t in texts]
    counts=Counter(t for s in sentences for t in s if eligible(t))
    vocab={t:i for i,t in enumerate(sorted(t for t,n in counts.items() if n>=MIN_COUNT))}
    if len(vocab)<=DIM:raise ValueError('insufficient vocabulary for fixed rank')
    pairs=Counter()
    for sentence in sentences:
        ids=[vocab.get(t) for t in sentence]
        for i,a in enumerate(ids):
            if a is None:continue
            for b in ids[max(0,i-WINDOW):i]+ids[i+1:i+1+WINDOW]:
                if b is not None:pairs[a,b]+=1
    ordered=sorted(pairs.items());r=np.asarray([a for (a,b),n in ordered]);c=np.asarray([b for (a,b),n in ordered]);v=np.asarray([n for _,n in ordered],dtype=np.float64)
    row=np.bincount(r,weights=v,minlength=len(vocab));col=np.bincount(c,weights=v,minlength=len(vocab))
    ppmi=np.maximum(0.,np.log(v*v.sum()/(row[r]*col[c])))
    sparse=coo_matrix((ppmi,(r,c)),shape=(len(vocab),len(vocab))).tocsr();sparse.eliminate_zeros()
    embedding=TruncatedSVD(n_components=DIM,n_iter=7,random_state=SEED).fit_transform(sparse)
    norm=np.linalg.norm(embedding,axis=1,keepdims=True);embedding=np.divide(embedding,norm,out=np.zeros_like(embedding),where=norm>0)
    if embedding.shape!=(len(vocab),DIM) or not np.isfinite(embedding).all():raise ValueError('invalid embedding')
    return vocab,embedding,dict(vocabulary=len(vocab),unique_fit_texts=len(texts),positive_ppmi_entries=int(sparse.nnz))


def features(row,vocab,embedding):
    import numpy as np
    a,b=(tokens(row[k]) for k in ('premise','hypothesis'))
    def indices(s):return [vocab[t] for t in s if t in vocab]
    def direction(s,other):
        known=indices(s);other_ids=indices(other);unmatched=[t for t in s if t not in set(other)];u=indices(unmatched)
        if u and other_ids:best=np.clip((embedding[u]@embedding[other_ids].T).max(axis=1),0.,1.)
        else:best=np.zeros(len(u))
        n=max(1,len(unmatched))
        return [len(known)/max(1,len(s)),len(u)/n,float(best.sum())/n,float((best>=.5).sum())/n,float((best>=.75).sum())/n]
    def centroid(s):
        ids=indices(s)
        if not ids:return np.zeros(embedding.shape[1])
        v=embedding[ids].mean(axis=0);n=np.linalg.norm(v)
        return v/n if n else v
    x,y=centroid(a),centroid(b)
    return direction(a,b)+direction(b,a)+[float(np.clip(x@y,-1.,1.)),float(np.linalg.norm(x-y))]


def reconcile(rows,previous):
    if len(rows)!=len(previous) or len(rows)!=5370:raise ValueError('row inventory mismatch')
    folds={i:[] for i in range(FOLDS)}
    for r,p in zip(rows,previous):
        if set(r)!={'row','family','fold','label','base','distributional'} or any(type(r[k]) is not int or r[k]!=p[k] for k in ('row','family','fold','label')) or r['base']!=p['base']:raise ValueError('frozen observation mismatch')
        folds[r['fold']].append(r)
    def metrics(items):
        y=[r['label'] for r in items];a=[r['base'] for r in items];b=[r['distributional'] for r in items]
        return dict(base=scores(y,a),distributional=scores(y,b),families=len({r['family'] for r in items}),
                    rescued=sum(int(x>=.5)!=t and int(z>=.5)==t for t,x,z in zip(y,a,b)),regressed=sum(int(x>=.5)==t and int(z>=.5)!=t for t,x,z in zip(y,a,b)))
    return dict(folds={str(k):metrics(v) for k,v in folds.items()},overall=metrics(rows))


def protocol():
    return dict(seed=SEED,folds=FOLDS,dimension=DIM,window=WINDOW,minimum_count=MIN_COUNT,features=list(EXTRA),base_features=list(FEATURES),
                parameters=PARAMS,embedding='positive PMI; symmetric context window; randomized SVD; L2 normalization; distinct fitting sentences',
                comparison='same frozen folds and baseline; no threshold selection; development only')


def verify_report(raw,prior_raw,base_raw):
    prior=strict_json(prior_raw);verify_prior(prior_raw,base_raw);r=strict_json(raw)
    for k,v in dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,train_only=True,prior_development_exposure=True,
                    prior_sha256=sha(prior_raw),train_sha256=prior['train_sha256'],manifest_sha256=prior['manifest_sha256'],fold_assignment_sha256=prior['fold_assignment_sha256'],protocol=protocol()).items():
        if type(r.get(k)) is not type(v) or r[k]!=v:raise ValueError('invalid field: '+k)
    encoded=(json.dumps(protocol(),sort_keys=True,indent=2,allow_nan=False)+'\n').encode('utf8')
    if r['protocol_sha256']!=sha(encoded):raise ValueError('protocol digest mismatch')
    if not isinstance(r.get('script_sha256'),str) or not re.fullmatch(r'[0-9a-f]{64}',r['script_sha256']):raise ValueError('script digest mismatch')
    if set(r['fit_inventory'])!={str(i) for i in range(FOLDS)}:raise ValueError('fit inventory mismatch')
    for f,inv in r['fit_inventory'].items():
        if set(inv)!={'vocabulary','unique_fit_texts','positive_ppmi_entries','fit_rows'} or any(type(v) is not int or v<=0 for v in inv.values()) or inv['vocabulary']<=DIM or inv['fit_rows']!=5370-prior['summary']['folds'][f]['base']['rows']:raise ValueError('invalid fit inventory')
    summary=reconcile(r['observations'],prior['observations'])
    if summary!=r['summary']:raise ValueError('summary drift')
    return summary


def run(work):
    import numpy as np
    import sklearn
    import scipy
    from sklearn.ensemble import HistGradientBoostingClassifier
    from sklearn.feature_extraction.text import TfidfVectorizer
    from threadpoolctl import threadpool_limits
    audit=ROOT/'data/audit/v9/v9.9.3';prior_path=audit/PRIOR;base_path=audit/'assin2-relation-interactions-v1.json';prior_raw=prior_path.read_bytes();base_raw=base_path.read_bytes();prior=strict_json(prior_raw)
    verify_prior(prior_raw,base_raw);verified=verify(ROOT)
    if verified['manifest_sha256']!=prior['manifest_sha256']:raise ValueError('manifest drift')
    dev=ROOT/'data/datasets/dev_export';path=dev/VERSION/'train.jsonl';raw=path.read_bytes();pins={p:sha(p.read_bytes()) for p in (path,prior_path,base_path,Path(__file__))}
    if pins[path]!=prior['train_sha256']:raise ValueError('train drift')
    train=[strict_json(line) for line in raw.splitlines()];y=np.asarray(labels(train));obs=prior['observations'];assignment=np.asarray([r['fold'] for r in obs])
    manifest=strict_json((dev/VERSION/'manifest.json').read_bytes());source={}
    for role in PARTITIONS:
        p=dev/'assin2'/f'{role}.jsonl';r=p.read_bytes();pins[p]=sha(r)
        if pins[p]!=manifest['source_sha256'][p.relative_to(ROOT).as_posix()]:raise ValueError('original source drift')
        source[role]=[strict_json(line) for line in r.splitlines() if line.strip()]
    records,groups,_=group_rows(source);mapping={records[ref][0]['id']:family for family,refs in groups.items() for ref in refs};families={}
    g=np.asarray([families.setdefault(mapping[r['id']],len(families)) for r in train])
    if len(train)!=5370 or len(families)!=819 or any((int(y[i]),int(g[i]))!=(r['label'],r['family']) for i,r in enumerate(obs)):raise ValueError('fold identity mismatch')
    work.mkdir(parents=True,exist_ok=False);protocol_sha=write(work/'protocol.json',protocol());observations=[{k:r[k] for k in ('row','family','fold','label','base')} for r in obs];inventory={}
    with threadpool_limits(limits=1):
        for f in range(FOLDS):
            fit=np.flatnonzero(assignment!=f);test=np.flatnonzero(assignment==f)
            if set(g[fit])&set(g[test]) or set(y[fit])!={0,1} or set(y[test])!={0,1}:raise ValueError('family leakage')
            tr=[train[i] for i in fit];te=[train[i] for i in test];texts=[normalized(r[k]) for r in tr for k in ('premise','hypothesis')]
            word=TfidfVectorizer(ngram_range=(1,2),min_df=2,max_features=20000,sublinear_tf=True).fit(texts);char=TfidfVectorizer(analyzer='char',ngram_range=(3,5),min_df=3,max_features=30000,sublinear_tf=True).fit(texts)
            x,z=matrix(tr,(word,char)),matrix(te,(word,char));vocab,embedding,stats=fit_context(tr)
            # Refit the exact prior baseline to detect implementation or dependency drift.
            reference=HistGradientBoostingClassifier(**PARAMS).fit(x,y[fit]).predict_proba(z)[:,1]
            if any(float(p)!=obs[i]['base'] for i,p in zip(test,reference)):raise ValueError('baseline refit drift')
            a=np.column_stack((x,[features(r,vocab,embedding) for r in tr]));b=np.column_stack((z,[features(r,vocab,embedding) for r in te]))
            if a.shape[1]!=len(FEATURES)+len(EXTRA) or not np.isfinite(a).all() or not np.isfinite(b).all():raise ValueError('feature mismatch')
            p=HistGradientBoostingClassifier(**PARAMS).fit(a,y[fit]).predict_proba(b)[:,1]
            for i,value in zip(test,p):observations[i]['distributional']=float(value)
            inventory[str(f)]=dict(stats,fit_rows=len(fit));print('completed fold',f+1,'vocabulary',len(vocab),flush=True)
    if verify(ROOT)!=verified or any(sha(p.read_bytes())!=d for p,d in pins.items()) or sha((work/'protocol.json').read_bytes())!=protocol_sha:raise ValueError('source drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,train_only=True,prior_development_exposure=True,
                prior_sha256=sha(prior_raw),train_sha256=pins[path],manifest_sha256=verified['manifest_sha256'],fold_assignment_sha256=prior['fold_assignment_sha256'],protocol=protocol(),protocol_sha256=protocol_sha,
                script_sha256=pins[Path(__file__)],dependencies=dict(numpy=np.__version__,scipy=scipy.__version__,sklearn=sklearn.__version__),fit_inventory=inventory,observations=observations,summary=reconcile(observations,obs))


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('--work',type=Path);parser.add_argument('--out',type=Path);parser.add_argument('--verify-report',type=Path)
    args=parser.parse_args();audit=ROOT/'data/audit/v9/v9.9.3';prior=(audit/PRIOR).read_bytes();base=(audit/'assin2-relation-interactions-v1.json').read_bytes()
    if args.verify_report:
        if args.work or args.out:parser.error('verification requires only --verify-report')
        print(json.dumps(verify_report(args.verify_report.read_bytes(),prior,base)));raise SystemExit(0)
    if not args.work or not args.out or args.out.exists():parser.error('new work and output required')
    report=run(args.work);raw=(json.dumps(report,sort_keys=True,indent=2,allow_nan=False)+'\n').encode('utf8');print(json.dumps(verify_report(raw,prior,base)))
    with args.out.open('xb') as f:f.write(raw)

"""Five-fold family-disjoint representation comparison within development train.

No calibration/validation scores, external weights or protected final data are
used for selection. Existing development exposure precludes qualification.
"""
import argparse
from collections import Counter
import json
import math
from pathlib import Path
import re

from v9_9_3_audit_dev_partitions import ROOT, normalized, sha
from v9_9_3_assin2_fresh_baselines import labels
from v9_9_3_assin2_relation_interactions import FEATURES, PARAMS, matrix, write
from v9_9_3_group_assin2 import VERSION, PARTITIONS, group_rows
from v9_9_3_verify_group_assin2 import verify
from v9_9_3_verify_paired_benchmark import strict_json

FOLDS=5
SEED=104
HEADS=('base','soft_alignment')
NEGATION={'n\u00e3o','nunca','nem','sem','nenhum','nenhuma','jamais'}
EXTRA=tuple(f'{role}_{f}' for role in ('premise','hypothesis') for f in (
    'mean_best','min_best','at_least_06','at_least_08','unmatched_mean_best','weighted_best','weighted_exact','unmatched_negation','unmatched_numeric'))


def grams(token):
    padded='^'+token+'$'
    return {padded[i:i+3] for i in range(max(1,len(padded)-2))}


def similarity(a,b,ga,gb):
    if a==b:return 1.
    # Never fuzzy-match numbers or negation markers.
    if a in NEGATION or b in NEGATION or any(c.isdigit() for c in a+b):return 0.
    return 2*len(ga&gb)/(len(ga)+len(gb))


def soft_features(row,idf):
    a,b=(re.findall(r'\w+',normalized(row[k])) for k in ('premise','hypothesis'))
    ga,gb=([grams(t) for t in tokens] for tokens in (a,b))
    scores=[[similarity(x,y,gx,gy) for y,gy in zip(b,gb)] for x,gx in zip(a,ga)]
    def direction(tokens,other,best):
        exact=set(other);unmatched=[s for t,s in zip(tokens,best) if t not in exact]
        weights=[idf.get(t,1.) for t in tokens];den=max(1.,sum(weights));n=max(1,len(tokens))
        return [sum(best)/n,min(best,default=0.),sum(s>=.6 for s in best)/n,sum(s>=.8 for s in best)/n,
                sum(unmatched)/max(1,len(unmatched)),sum(w*s for w,s in zip(weights,best))/den,
                sum(w for w,t in zip(weights,tokens) if t in exact)/den,
                sum(t in NEGATION and t not in exact for t in tokens),
                sum(any(c.isdigit() for c in t) and t not in exact for t in tokens)]
    left=[max(s,default=0.) for s in scores]
    right=[max((s[j] for s in scores),default=0.) for j in range(len(b))]
    return direction(a,b,left)+direction(b,a,right)


def fit_idf(rows):
    texts={normalized(r[k]) for r in rows for k in ('premise','hypothesis')}
    counts=Counter(t for text in texts for t in set(re.findall(r'\w+',text)))
    return {t:1.+math.log((1+len(texts))/(1+n)) for t,n in counts.items()}


def scores(y,p):
    if not y or len(y)!=len(p) or any(type(t) is not int or t not in (0,1) for t in y) or any(type(v) not in (int,float) or not math.isfinite(v) or not 0<=v<=1 for v in p):raise ValueError('invalid observations')
    tp=sum(t==1 and v>=.5 for t,v in zip(y,p));tn=sum(t==0 and v<.5 for t,v in zip(y,p))
    fp=y.count(0)-tn;fn=y.count(1)-tp
    return dict(rows=len(y),correct=tp+tn,accuracy=(tp+tn)/len(y),brier=sum((v-t)**2 for t,v in zip(y,p))/len(y),
                true_positive=tp,true_negative=tn,false_positive=fp,false_negative=fn)


def reconcile(observations):
    if not observations or [r['row'] for r in observations]!=list(range(len(observations))):raise ValueError('row inventory mismatch')
    groups={};folds={f:[] for f in range(FOLDS)}
    for r in observations:
        if set(r)!={'row','family','fold','label',*HEADS} or any(type(r[k]) is not int for k in ('row','family','fold','label')) or r['family']<0 or r['fold'] not in folds:raise ValueError('invalid row')
        if groups.setdefault(r['family'],r['fold'])!=r['fold']:raise ValueError('family split')
        folds[r['fold']].append(r)
    def metrics(rows):
        y=[r['label'] for r in rows];a=[r['base'] for r in rows];b=[r['soft_alignment'] for r in rows]
        if set(y)!={0,1}:raise ValueError('missing class')
        result={h:scores(y,[r[h] for r in rows]) for h in HEADS}
        result['rescued']=sum(int(x>=.5)!=t and int(z>=.5)==t for t,x,z in zip(y,a,b))
        result['regressed']=sum(int(x>=.5)==t and int(z>=.5)!=t for t,x,z in zip(y,a,b))
        result['families']=len({r['family'] for r in rows})
        return result
    return dict(folds={str(f):metrics(rs) for f,rs in folds.items()},overall=metrics(observations))


def run(work):
    import numpy as np
    import sklearn
    import scipy
    from sklearn.ensemble import HistGradientBoostingClassifier
    from sklearn.feature_extraction.text import TfidfVectorizer
    from sklearn.model_selection import StratifiedGroupKFold
    from threadpoolctl import threadpool_limits
    verified=verify(ROOT);audit=ROOT/'data/audit/v9/v9.9.3';prior_path=audit/'assin2-relation-interactions-v1.json';prior_raw=prior_path.read_bytes();prior=strict_json(prior_raw)
    if prior['source_manifest_sha256']!=verified['manifest_sha256']:raise ValueError('prior manifest mismatch')
    dev=ROOT/'data/datasets/dev_export';path=dev/VERSION/'train.jsonl';raw=path.read_bytes()
    if sha(raw)!=prior['partition_sha256']['train']:raise ValueError('train drift')
    train=[strict_json(line) for line in raw.splitlines()];y=np.asarray(labels(train))
    # Reconstruct full original connected families, including excluded edges;
    # only grouped train rows enter feature fitting or scoring.
    manifest=strict_json((dev/VERSION/'manifest.json').read_bytes());pins={path:sha(raw),prior_path:sha(prior_raw),Path(__file__):sha(Path(__file__).read_bytes())}
    source={}
    for role in PARTITIONS:
        p=dev/'assin2'/f'{role}.jsonl';r=p.read_bytes();pins[p]=sha(r)
        if pins[p]!=manifest['source_sha256'][p.relative_to(ROOT).as_posix()]:raise ValueError('source drift')
        source[role]=[strict_json(line) for line in r.splitlines() if line.strip()]
    records,groups,_=group_rows(source)
    mapping={records[ref][0]['id']:family for family,refs in groups.items() for ref in refs}
    families={};g=np.asarray([families.setdefault(mapping[r['id']],len(families)) for r in train])
    if len(train)!=5370 or len(families)!=819:raise ValueError('unexpected train inventory')
    work.mkdir(parents=True,exist_ok=False)
    splits=list(StratifiedGroupKFold(n_splits=FOLDS,shuffle=True,random_state=SEED).split(np.zeros(len(y)),y,g))
    assignment=[None]*len(y)
    for fold,(fit,test) in enumerate(splits):
        if set(g[fit])&set(g[test]) or set(y[fit])!={0,1} or set(y[test])!={0,1}:raise ValueError('fold leakage or missing class')
        for i in test:
            if assignment[int(i)] is not None:raise ValueError('duplicate held-out row')
            assignment[int(i)]=fold
    if any(f is None for f in assignment):raise ValueError('missing held-out row')
    protocol=dict(folds=FOLDS,seed=SEED,heads=HEADS,base_features=FEATURES,added_features=EXTRA,parameters=PARAMS,
                  roles='grouped train only; five family-disjoint out-of-fold predictions; no calibration or validation selection',
                  criterion='raw accuracy and Brier compared on all held-out rows; no threshold fit or promotion')
    protocol_sha=write(work/'protocol.json',protocol);assignment_sha=write(work/'fold-assignment.json',assignment)
    observations=[dict(row=i,family=int(g[i]),fold=assignment[i],label=int(y[i])) for i in range(len(y))]
    with threadpool_limits(limits=1):
        for fold,(fit,test) in enumerate(splits):
            tr=[train[int(i)] for i in fit];te=[train[int(i)] for i in test]
            texts=[normalized(r[k]) for r in tr for k in ('premise','hypothesis')]
            word=TfidfVectorizer(ngram_range=(1,2),min_df=2,max_features=20000,sublinear_tf=True).fit(texts)
            char=TfidfVectorizer(analyzer='char',ngram_range=(3,5),min_df=3,max_features=30000,sublinear_tf=True).fit(texts)
            x,z=matrix(tr,(word,char)),matrix(te,(word,char));idf=fit_idf(tr)
            xa=np.column_stack((x,[soft_features(r,idf) for r in tr]));za=np.column_stack((z,[soft_features(r,idf) for r in te]))
            if xa.shape[1]!=len(FEATURES)+len(EXTRA) or not np.isfinite(xa).all() or not np.isfinite(za).all():raise ValueError('feature mismatch')
            for name,a,b in (('base',x,z),('soft_alignment',xa,za)):
                clf=HistGradientBoostingClassifier(**PARAMS).fit(a,y[fit]);p=clf.predict_proba(b)[:,1]
                for i,value in zip(test,p):observations[int(i)][name]=float(value)
            print('completed fold',fold+1,'held-out rows',len(test),flush=True)
    if verify(ROOT)!=verified or any(sha(p.read_bytes())!=d for p,d in pins.items()) or sha((work/'protocol.json').read_bytes())!=protocol_sha or sha((work/'fold-assignment.json').read_bytes())!=assignment_sha:raise ValueError('input drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,
                train_only=True,prior_development_exposure=True,prior_sha256=sha(prior_raw),train_sha256=sha(raw),manifest_sha256=verified['manifest_sha256'],
                protocol=protocol,protocol_sha256=protocol_sha,fold_assignment_sha256=assignment_sha,script_sha256=pins[Path(__file__)],
                dependencies=dict(numpy=np.__version__,sklearn=sklearn.__version__,scipy=scipy.__version__),observations=observations,summary=reconcile(observations))


def verify_report(raw,prior_raw):
    r,prior=map(strict_json,(raw,prior_raw))
    if any(r.get(k) is not True for k in ('development_only','train_only','prior_development_exposure')) or any(r.get(k) is not False for k in ('formal_qualification','promotion_eligible','runtime_artifact')):raise ValueError('scope mismatch')
    if r['prior_sha256']!=sha(prior_raw) or r['train_sha256']!=prior['partition_sha256']['train'] or r['manifest_sha256']!=prior['source_manifest_sha256']:raise ValueError('source mismatch')
    if r['protocol']['folds']!=FOLDS or r['protocol']['seed']!=SEED or r['protocol']['base_features']!=list(FEATURES) or r['protocol']['added_features']!=list(EXTRA) or r['protocol']['parameters']!=PARAMS:raise ValueError('protocol mismatch')
    encode=lambda v:(json.dumps(v,sort_keys=True,indent=2,allow_nan=False)+'\n').encode('utf8')
    if r['protocol_sha256']!=sha(encode(r['protocol'])) or r['fold_assignment_sha256']!=sha(encode([x['fold'] for x in r['observations']])):raise ValueError('protocol or assignment drift')
    summary=reconcile(r['observations'])
    if summary!=r['summary'] or summary['overall']['families']!=819 or summary['overall']['base']['rows']!=5370:raise ValueError('summary mismatch')
    return summary


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('--work',type=Path);parser.add_argument('--out',type=Path);parser.add_argument('--verify-report',type=Path)
    args=parser.parse_args();prior=(ROOT/'data/audit/v9/v9.9.3/assin2-relation-interactions-v1.json').read_bytes()
    if args.verify_report:
        if args.work or args.out:parser.error('verification requires only --verify-report')
        print(json.dumps(verify_report(args.verify_report.read_bytes(),prior)));raise SystemExit(0)
    if not args.work or not args.out or args.out.exists():parser.error('new work and output required')
    report=run(args.work);raw=(json.dumps(report,sort_keys=True,indent=2,allow_nan=False)+'\n').encode('utf8')
    print(json.dumps(verify_report(raw,prior)))
    with args.out.open('xb') as f:f.write(raw)

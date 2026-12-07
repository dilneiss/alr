"""Train a small nonlinear relational feature head on grouped development data only.

No external teacher, protected final data, or validation-based model selection.
The previously exposed validation partition is diagnostic, not qualification.
"""
import argparse
from collections import Counter
from difflib import SequenceMatcher
import json
import math
from pathlib import Path
import re

from v9_9_3_audit_dev_partitions import ROOT, normalized, sha
from v9_9_3_assin2_fresh_baselines import labels, structural, metrics, check_probabilities
from v9_9_3_assin2_selective_fusion import select, decisions, summarize, MIN_SUPPORT, MIN_PRECISION, MAX_FALSE_AFFIRM_RATE
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify
from v9_9_3_verify_paired_benchmark import strict_json

SEED = 104
PARAMS = dict(max_iter=180, max_leaf_nodes=15, learning_rate=.06, min_samples_leaf=24,
              l2_regularization=2., early_stopping=False, random_state=SEED)
FEATURES = tuple(f'structural_{i}' for i in range(13)) + (
    'premise_tokens','hypothesis_tokens','premise_unique','hypothesis_unique',
    'multiset_premise_coverage','multiset_hypothesis_coverage','multiset_jaccard',
    'ordered_match_ratio','ordered_premise_coverage','ordered_hypothesis_coverage',
    'longest_common_premise','longest_common_hypothesis','prefix_coverage','suffix_coverage',
    'premise_char_length','hypothesis_char_length','exact_numeric_overlap',
) + tuple(f'{kind}_{feature}' for kind in ('word','char') for feature in (
    'cosine','premise_nnz','hypothesis_nnz','shared_nnz','premise_support_coverage',
    'hypothesis_support_coverage','premise_squared_mass_covered','hypothesis_squared_mass_covered',
    'minimum_mass','maximum_mass'))


def ratio(a,b):
    return a/max(1,b)


def relational(row):
    a,b=(re.findall(r'\w+',normalized(row[k])) for k in ('premise','hypothesis'))
    ca,cb=Counter(a),Counter(b); overlap=sum((ca&cb).values())
    matcher=SequenceMatcher(None,a,b,autojunk=False)
    blocks=matcher.get_matching_blocks(); matched=sum(x.size for x in blocks); longest=max(x.size for x in blocks)
    prefix=0
    for x,y in zip(a,b):
        if x!=y:break
        prefix+=1
    suffix=0
    for x,y in zip(reversed(a),reversed(b)):
        if x!=y:break
        suffix+=1
    na={t for t in a if any(c.isdigit() for c in t)};nb={t for t in b if any(c.isdigit() for c in t)}
    return structural(row)+[len(a),len(b),len(ca),len(cb),ratio(overlap,len(a)),ratio(overlap,len(b)),
        ratio(overlap,sum((ca|cb).values())),ratio(2*matched,len(a)+len(b)),ratio(matched,len(a)),ratio(matched,len(b)),
        ratio(longest,len(a)),ratio(longest,len(b)),ratio(prefix,len(b)),ratio(suffix,len(b)),
        len(normalized(row['premise'])),len(normalized(row['hypothesis'])),ratio(len(na&nb),len(na|nb))]


def matrix(rows, vectorizers):
    import numpy as np
    base=np.asarray([relational(row) for row in rows],dtype=np.float64)
    columns=[base]
    for v in vectorizers:
        a,b=(v.transform([normalized(row[k]) for row in rows]).tocsr() for k in ('premise','hypothesis'))
        sa,sb=a.copy(),b.copy();sa.data[:]=1;sb.data[:]=1
        flat=lambda x:np.asarray(x).ravel()
        n_a,n_b=a.getnnz(axis=1),b.getnnz(axis=1);shared=flat(sa.multiply(sb).sum(axis=1))
        columns.append(np.column_stack([flat(a.multiply(b).sum(axis=1)),n_a,n_b,shared,
            shared/np.maximum(1,n_a),shared/np.maximum(1,n_b),flat(a.multiply(a).multiply(sb).sum(axis=1)),
            flat(b.multiply(b).multiply(sa).sum(axis=1)),flat(a.minimum(b).sum(axis=1)),flat(a.maximum(b).sum(axis=1))]))
    x=np.column_stack(columns)
    if x.shape!=(len(rows),len(FEATURES)) or not np.isfinite(x).all():raise ValueError('invalid feature matrix')
    return x


def meets(m):
    return bool(m and m['true_affirm']+m['false_affirm']>=MIN_SUPPORT and m['true_negative']+m['false_negative']>=MIN_SUPPORT
                and m['affirm_precision']>=MIN_PRECISION and m['negative_precision']>=MIN_PRECISION and m['false_affirm_rate']<=MAX_FALSE_AFFIRM_RATE)


def paired(y,old,new):
    if not len(y)==len(old)==len(new):raise ValueError('pair inventory mismatch')
    return dict(rescued=sum(a!=t and b==t for t,a,b in zip(y,old,new)),
                regressed=sum(a==t and b!=t for t,a,b in zip(y,old,new)),
                changed=sum(a!=b for a,b in zip(old,new)))


def write(path,data):
    raw=(json.dumps(data,sort_keys=True,indent=2,allow_nan=False)+'\n').encode('utf8')
    with path.open('xb') as f:f.write(raw)
    return sha(raw)


def run(work):
    import numpy as np
    import sklearn
    import scipy
    import joblib
    from sklearn.ensemble import HistGradientBoostingClassifier
    from sklearn.feature_extraction.text import TfidfVectorizer
    from threadpoolctl import threadpool_limits
    audit=ROOT/'data/audit/v9/v9.9.3';base_path=audit/'assin2-fresh-baselines-v1.json';fusion_path=audit/'assin2-selective-fusion-v1.json'
    pins={p:sha(p.read_bytes()) for p in (base_path,fusion_path,Path(__file__))}
    base,fusion=(strict_json(p.read_bytes()) for p in (base_path,fusion_path))
    verified=verify(ROOT)
    if verified['manifest_sha256']!=base['source_manifest_sha256'] or fusion['baseline_sha256']!=pins[base_path] or base['formal_qualification'] or fusion['formal_qualification']:
        raise ValueError('predecessor mismatch')
    dev=ROOT/'data/datasets/dev_export'/VERSION
    captures={}
    for name in ('structural_pair','lexical_pair'):
        p=ROOT/'target/assin2-fresh-baselines-v1'/f'{name}.json';raw=p.read_bytes();pins[p]=sha(raw)
        if pins[p]!=base['models'][name]['prediction_sha256']:raise ValueError('baseline prediction drift')
        captures[name]=strict_json(raw)
    def read(role):
        p=dev/f'{role}.jsonl';raw=p.read_bytes();pins[p]=sha(raw)
        if pins[p]!=base['partition_sha256'][role]:raise ValueError('partition drift')
        return [strict_json(line) for line in raw.splitlines() if line.strip()]
    def old_scores(role,y):
        scores=[]
        for name,capture in captures.items():
            r=capture[role];p=r['probabilities'];check_probabilities(y,p)
            m=base['models'][name]
            if r['labels']!=y or metrics(y,p,m['positive_calibration']['threshold'],m['negative_calibration']['threshold'])!=m[role]:raise ValueError('baseline metrics drift')
            scores.append(p)
        if summarize(y,decisions(*scores,fusion['selected_policy']))!=fusion[role]:raise ValueError('fusion metrics drift')
        return scores
    work.mkdir(parents=True,exist_ok=False)
    protocol=dict(seed=SEED,model='hist_gradient_boosting',parameters=PARAMS,features=FEATURES,train_only=True,
                  calibration_only_selection=True,validation_reused=True,pretrained_weights=False,
                  candidate_policy='same frozen selective fusion grid; nonlinear head replaces structural head; lexical predictions unchanged',
                  acceptance='diagnostic only: calibration constraints unchanged; validation correct resolution must exceed predecessor with both class precision >= 0.90 and FAR <= 0.02')
    protocol_sha=write(work/'protocol.json',protocol)
    train,cal=read('train'),read('calibration');ytrain,ycal=labels(train),labels(cal)
    with threadpool_limits(limits=1):
        word=TfidfVectorizer(ngram_range=(1,2),min_df=2,max_features=20000,sublinear_tf=True)
        char=TfidfVectorizer(analyzer='char',ngram_range=(3,5),min_df=3,max_features=30000,sublinear_tf=True)
        texts=[normalized(row[k]) for row in train for k in ('premise','hypothesis')]
        for v in (word,char):v.fit(texts)
        model=HistGradientBoostingClassifier(**PARAMS).fit(matrix(train,(word,char)),ytrain)
        pcal=model.predict_proba(matrix(cal,(word,char)))[:,1].tolist()
        sc,lc=old_scores('calibration',ycal)
        policy,cm,feasible=select(ycal,pcal,lc)
        model_path=work/'model.joblib';joblib.dump(dict(model=model,word=word,char=char,features=FEATURES),model_path,compress=3)
        model_sha=sha(model_path.read_bytes())
        lock=dict(protocol_sha256=protocol_sha,model_sha256=model_sha,policy=policy,calibration=cm,feasible=feasible)
        lock_sha=write(work/'calibration-lock.json',lock)
        # No validation-based model or threshold selection below this boundary.
        val=read('validation');yv=labels(val);sv,lv=old_scores('validation',yv)
        pv=model.predict_proba(matrix(val,(word,char)))[:,1].tolist()
    result={}
    for role,y,s,l,p in (('calibration',ycal,sc,lc,pcal),('validation',yv,sv,lv,pv)):
        old=decisions(s,l,fusion['selected_policy']);new=decisions(p,l,policy) if policy else [None]*len(y)
        result[role]=dict(labels=y,structural=s,lexical=l,nonlinear=p,baseline=summarize(y,old),candidate=summarize(y,new),
                          paired=paired(y,old,new),raw_accuracy=sum(int(v>=.5)==t for v,t in zip(p,y))/len(y),
                          brier=sum((v-t)**2 for v,t in zip(p,y))/len(y))
    if verify(ROOT)!=verified or any(sha(p.read_bytes())!=d for p,d in pins.items()) or sha(model_path.read_bytes())!=model_sha or sha((work/'calibration-lock.json').read_bytes())!=lock_sha or sha((work/'protocol.json').read_bytes())!=protocol_sha:
        raise ValueError('input drift')
    val=result['validation'];improved=meets(val['candidate']) and val['candidate']['correct_accepted']>val['baseline']['correct_accepted']
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,
                source_manifest_sha256=verified['manifest_sha256'],partition_sha256=base['partition_sha256'],baseline_sha256=pins[base_path],fusion_sha256=pins[fusion_path],
                script_sha256=pins[Path(__file__)],protocol=protocol,protocol_sha256=protocol_sha,model_sha256=model_sha,model_bytes=model_path.stat().st_size,
                calibration_lock_sha256=lock_sha,baseline_policy=fusion['selected_policy'],candidate_policy=policy,feasible_calibration_policies=feasible,
                dependencies=dict(numpy=np.__version__,scipy=scipy.__version__,sklearn=sklearn.__version__,joblib=joblib.__version__),
                diagnostic_improvement=improved,roles=result)


def verify_report(raw,base_raw,fusion_raw):
    r,base,fusion=map(strict_json,(raw,base_raw,fusion_raw))
    for k in ('development_only','reused_validation'):
        if r.get(k) is not True:raise ValueError('invalid scope')
    for k in ('formal_qualification','promotion_eligible','runtime_artifact'):
        if r.get(k) is not False:raise ValueError('invalid promotion')
    if r['baseline_sha256']!=sha(base_raw) or r['fusion_sha256']!=sha(fusion_raw) or r['partition_sha256']!=base['partition_sha256'] or r['source_manifest_sha256']!=base['source_manifest_sha256'] or r['baseline_policy']!=fusion['selected_policy']:
        raise ValueError('provenance mismatch')
    if r['protocol']['features']!=list(FEATURES) or r['protocol']['parameters']!=PARAMS or r['protocol']['calibration_only_selection'] is not True:raise ValueError('protocol mismatch')
    if r['protocol_sha256']!=sha((json.dumps(r['protocol'],sort_keys=True,indent=2,allow_nan=False)+'\n').encode('utf8')):raise ValueError('protocol digest mismatch')
    if set(r['roles'])!={'calibration','validation'}:raise ValueError('role mismatch')
    for role,n in (('calibration',965),('validation',550)):
        d=r['roles'][role];y,s,l,p=(d[k] for k in ('labels','structural','lexical','nonlinear'))
        if len(y)!=n or any(type(t) is not int for t in y):raise ValueError('row mismatch')
        for a in (s,l,p):check_probabilities(y,a)
        for name,probs in (('structural_pair',s),('lexical_pair',l)):
            m=base['models'][name]
            if metrics(y,probs,m['positive_calibration']['threshold'],m['negative_calibration']['threshold'])!=m[role]:raise ValueError('baseline score drift')
        if role=='calibration':
            policy,cm,feasible=select(y,p,l)
            if policy!=r['candidate_policy'] or feasible!=r['feasible_calibration_policies'] or (policy and cm!=d['candidate']):raise ValueError('calibration selection drift')
        old=decisions(s,l,r['baseline_policy']);new=decisions(p,l,r['candidate_policy']) if r['candidate_policy'] else [None]*n
        if d['baseline']!=fusion[role] or d['baseline']!=summarize(y,old) or d['candidate']!=summarize(y,new) or d['paired']!=paired(y,old,new):raise ValueError('decision evidence mismatch')
        if d['raw_accuracy']!=sum(int(v>=.5)==t for v,t in zip(p,y))/n or d['brier']!=sum((v-t)**2 for v,t in zip(p,y))/n:raise ValueError('nonlinear metric drift')
    v=r['roles']['validation'];expected=meets(v['candidate']) and v['candidate']['correct_accepted']>v['baseline']['correct_accepted']
    if r['diagnostic_improvement'] is not expected:raise ValueError('verdict mismatch')
    return dict(diagnostic_improvement=expected,baseline=v['baseline'],candidate=v['candidate'],paired=v['paired'],formal_qualification=False)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('--work',type=Path);parser.add_argument('--out',type=Path);parser.add_argument('--verify-report',type=Path)
    args=parser.parse_args();audit=ROOT/'data/audit/v9/v9.9.3';base=(audit/'assin2-fresh-baselines-v1.json').read_bytes();fusion=(audit/'assin2-selective-fusion-v1.json').read_bytes()
    if args.verify_report:
        if args.work or args.out:parser.error('verification requires only --verify-report')
        print(json.dumps(verify_report(args.verify_report.read_bytes(),base,fusion)));raise SystemExit(0)
    if not args.work or not args.out or args.out.exists():parser.error('new work directory and output required')
    r=run(args.work);raw=(json.dumps(r,sort_keys=True,indent=2,allow_nan=False)+'\n').encode('utf8')
    print(json.dumps(verify_report(raw,base,fusion)))
    with args.out.open('xb') as f:f.write(raw)

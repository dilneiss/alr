"""Offline frozen-weight replay. Build v9_1_reproduce release example first; run from root."""
import hashlib
import json
import os
import subprocess
from collections import Counter, defaultdict
from pathlib import Path

AUDIT = Path('data/audit/v9')
FROZEN = Path('models/frozen/v9.0')
DEV = Path('data/datasets/dev_export')
EVAL = Path('data/eval/v9')
HEAD = '76e8eaaeeaf4fcc7e89e39c7bad40e53dec0cf75'
inputs = {}

def raw(path):
    b = path.read_bytes()
    inputs[str(path.as_posix())] = hashlib.sha256(b).hexdigest()
    return b

def load(path): return json.loads(raw(path))
def rows(path): return list(map(json.loads, raw(path).splitlines()))
def save(name, data): (AUDIT / ('v9.1-'+name+'.json')).write_text(json.dumps(data, indent=2, sort_keys=True)+'\n', encoding='utf8')
def ratio(n,d): return {'numerator': n,'denominator': d,'rate': n/d if d else None}

splits = load(EVAL/'natural_splits.json')
meta = load(EVAL/'v9_bilingual_suite_meta.json')
suite = rows(EVAL/'v9_bilingual_suite.jsonl')
queries, keys = [], []
def add(section, text, candidates, label, *extra):
    queries.append(dict(text=text,candidates=candidates)); keys.append(([section,*extra],label))

cal = Counter()
for domain in ['banking77','clinc150']:
    s = splits[domain]; desc = load(EVAL/(domain+'_descriptions.json'))
    intents = s['unseen_eval_intents']; c = [(l,desc[l]['primary']) for l in intents]
    cp = [(l,desc[l]['paraphrase']) for l in intents]
    for r in rows(DEV/domain/'calibration.jsonl'):
        if r['id'] not in s['excluded_cal_ids']:
            if r.get('is_oos'): cal[domain+'_missing']+=1
            elif r['label'] in s['calibration_intents']: cal[domain+'_id']+=1
    ids=0
    for r in rows(DEV/domain/'validation.jsonl'):
        if r['id'] in s['excluded_val_ids']: continue
        if r.get('is_oos'):
            add(domain+'_natural_oos',r['text'],c,None); continue
        l = r['label']
        if l not in intents: continue
        for name,cand in [(domain,c),(domain+'_paraphrase',cp)]:
            add(name,r['text'],cand,l)
            if ids%3==0: add(name+'_missing',r['text'],[p for p in cand if p[0]!=l],None)
        ids+=1
for r in suite:
    lang=r['language']; l=r['label']; level=r['level']; en=lang=='en'
    if r['split']=='calibration': cal['controlled_'+lang+('_missing' if l=='__missing__' else '_id')]+=1
    if r['split']!='eval': continue
    if level=='G8': en=not en
    suffix='_en' if en else '_pt'; cand=[]
    for group in ['train_families','unseen_eval_families']:
        field=('alt' if group=='train_families' and level=='G5' else 'desc')+suffix
        cand.extend((k,v[field]) for k,v in sorted(meta[group].items()))
    section='controlled_'+lang
    add(section+('_missing' if l=='__missing__' else ''),r['text'],cand,None if l=='__missing__' else l,section+'_'+level)
legacy=rows(Path('data/eval/v8.6/bilingual_suite.jsonl')); seen=sorted({r['family'] for r in legacy if r['split']=='train'})
for lang in ['en','pt-BR']:
    cand=[(f,next(r['description'] for r in legacy if r['family']==f and r['language']==lang and r['description'])) for f in seen]
    for r in legacy:
        if r['language']==lang and r['split']=='eval':
            l=r['label'] if r['label'] in seen else None
            add('legacy_'+lang+('' if l else '_missing'),r['text'],cand,l)
assin=[r for r in rows(DEV/'assin2/validation.jsonl') if r['id'] not in splits['assin2']['excluded_val_ids']]; neg=[r for r in assin if r['entailment']!='entailment']
for i,r in enumerate(r for r in assin if r['entailment']=='entailment'):
    add('assin2',r['premise'],[('gold',r['hypothesis'])]+[(f'neg_{k}',neg[(i*11+k*7)%len(neg)]['hypothesis']) for k in range(1,6)],'gold')
for i,r in enumerate(neg[:120]):
    add('assin2_missing',r['premise'],[(f'h{k}',neg[idx%len(neg)]['hypothesis']) for k,idx in enumerate([i,i*5+3,i*9+11],1)],None)

exe=Path('target/release/examples/v9_1_reproduce'+('.exe' if os.name=='nt' else ''))
payload=b''.join(json.dumps(q,ensure_ascii=False).encode()+b'\n' for q in queries)
result={}; signatures={}; links={}
for name in ['r0','v9_r4_dim64.alrsr1','v9_r4_dim128.alrsr1','v9_r4_dim64.alrka','v9_r4_dim128.alrka']:
    path=FROZEN/'candidates'/name
    if name!='r0': raw(path)
    output=subprocess.run([str(exe), 'r0' if name=='r0' else str(path)],input=payload,stdout=subprocess.PIPE,check=True).stdout
    signatures[name]=hashlib.sha256(output).hexdigest()
    values=defaultdict(Counter)
    for (sections,label),line in zip(keys,output.splitlines(),strict=True):
        top,choice,confidence=json.loads(line)
        for section in sections:
            v=values[section]; v['n']+=1; v['accepted']+=choice is not None
            if label is not None:
                v['id']+=1; v['hit']+=label==top; v['correct']+=label==choice
    result[name]={}
    for section,v in values.items():
        n,a,h,t=v['n'],v['accepted'],v['correct'],v['hit']
        result[name][section]=({'top1':ratio(t,n),'correct_resolution':ratio(h,n),'coverage':ratio(a,n),'selective_accuracy':ratio(h,a),'joint_70_90':a/n>=.7 and a>0 and h/a>=.9} if v['id'] else {'far':ratio(a,n),'abstention':ratio(n-a,n)})
manifest=load(FROZEN/'submission-manifest.json')
for spec in manifest['candidates']:
    wrapper=load(FROZEN/spec['artifact_path']); calibrator=load(FROZEN/spec['calibrator_path']); links[spec['candidate_id']]={'candidate':spec['artifact_path'],'candidate_hash_matches_manifest':inputs[(FROZEN/spec['artifact_path']).as_posix()]==spec['artifact_sha256'],'calibrator_hash_matches_manifest':inputs[(FROZEN/spec['calibrator_path']).as_posix()]==spec['calibrator_sha256'],'external_calibrator':calibrator['calibrator'],'manifest_training_config':spec['training_config'],'default_candidate_count':len(wrapper.get('default_candidates',[]))}
    if 'representation_path' in wrapper: links[spec['candidate_id']]['representation_hash_matches_spec']=inputs[(FROZEN/wrapper['representation_path']).as_posix()]==wrapper['representation_sha256']
old=load(FROZEN/'evidence/v9.0-representation-comparison.json'); fam=old['learned_families']; seed=fam['R4_calibrated_hybrid']['seed11_detail']; pareto=load(FROZEN/'evidence/v9.0-resource-pareto.json')['frontier']; general=load(FROZEN/'evidence/v9.0-generalization.json')
reconciliation=[]
def compare(name,section,metric,source,reported):
    observed=result[name][section][metric]; reconciliation.append(dict(model=name,section=section,metric=metric,source=source,observed=observed,reported=reported,matches=abs(observed['rate']-reported)<1e-10))
for name,ref in [('r0',old['R0_baseline']),('v9_r4_dim64.alrsr1',seed),('v9_r4_dim128.alrsr1',pareto[3])]:
    for section,ks in [('banking77','banking77_unseen15'),('clinc150','clinc150_unseen2domains')]:
        for metric,rkey in [('top1','top1_accuracy'),('correct_resolution','covered_accuracy'),('coverage','coverage'),('selective_accuracy','selective_accuracy')]: compare(name,section,metric,ks+'.'+rkey,ref[ks][rkey])
        compare(name,section+'_missing','far',ks+'.missing_candidate_far',ref[ks]['missing_candidate_far'])
    if name!='v9_r4_dim128.alrsr1':
        for lang in ['en','pt-BR']:
            compare(name,'legacy_'+lang,'correct_resolution','v86_legacy_zero_shot',ref['v86_legacy_zero_shot'][lang]['covered_accuracy'])
            compare(name,'controlled_'+lang,'correct_resolution','v9_controlled',ref['v9_controlled']['per_language'][lang]['covered_accuracy'])
        compare(name,'assin2','top1','assin2_val_mc',ref['assin2_val_mc']['top1_accuracy'])
        compare(name,'clinc150_natural_oos','far','clinc150_natural_oos',ref['clinc150_natural_oos']['natural_far'])
raw(exe); input_hashes={k:v for k,v in inputs.items() if not k.startswith('target/')}
save('baseline',dict(start_revision=HEAD,start_worktree_porcelain='',split='old development evaluation reused; not untouched evidence',calibration_rows=cal,unique_inference_requests=len(keys),dev_query_stream_sha256=hashlib.sha256(payload).hexdigest(),model_prediction_stream_sha256=signatures,metrics=result,hashes=input_hashes,executable_sha256=inputs[exe.as_posix()],reproduce='cargo build --offline --release -p alr-serving --example v9_1_reproduce && python scripts/v9_1_reproduce.py',scope='Same candidate packs as benchmark, not full 77/150 manifest defaults. Wrapper replay extracts semantic section, not closed-set open-world classifier or HTTP route. External identity calibrator leaves confidence unchanged.'))
save('evidence-reconciliation',dict(manifest_sha256=manifest['manifest_sha256'],manifest_file_sha256=input_hashes[(FROZEN/'submission-manifest.json').as_posix()],candidate_links=links,verify_only='v9.1-verify-only.json',historical_vs_frozen=reconciliation,all_comparisons_match=all(x['matches'] for x in reconciliation),banking77_far={'sampling':'Filter validation.jsonl in file order to unseen 15 non-OOS intents after excluded_val_ids, 300 ID rows. Drop gold from 15 primary descriptions on zero-based indices 0,3,...,297, leaving 14 choices for 100 queries. FAR counts non-abstentions; no sampling RNG. Not CLINC natural OOS, nor CLINC confidence-only near_drop frontier.','family_seed11_8_epochs_oos_weight_0.65':ratio(round(general['R4_natural_unseen']['banking77_unseen15']['missing_candidate_far']*100),100),'pareto_seed11_12_epochs_oos_weight_0.50':ratio(round(pareto[1]['banking77_unseen15']['missing_candidate_far']*100),100),'frozen64_observed':result['v9_r4_dim64.alrsr1']['banking77_missing']['far'],'provenance':'v9_0_benchmark.rs:1525-1572 retains first seed R4, 1641-1656 separate Pareto fit using defaults, 1700-1708 writes first-seed family winner for dim64. Pareto dim64 was not frozen; dim128 was saved in Pareto loop. Both seed 11, dim64, 4096 buckets, vocab cap 24000, learning rate .015, temperature .14, distillation .35, calibration target .05.'},missing_R2={'status':'not frozen; raw inference not reproducible from frozen submission','found':'five-seed reported statistics and seed11 detail only; no R2 wrapper, weights or calibrator in frozen candidate inventory','historical_seed11':fam['R2_contrastive_zero_teacher']['seed11_detail'],'historical_seeds':fam['R2_contrastive_zero_teacher']['seeds']},calibration={'actual_row_counts':cal,'digest_limitation':'V9.0 build_calibration_examples hashes v9cal:<ID count>:<OOS count>, not content. See baseline file hashes; these counts are NOT development denominators.'},source_audit={'benchmark':'EvalScorer::Learned invokes SemanticCompilerModel::decide. Correct resolution is accepted-correct / all ID. Ranking top1 ignores abstention. Seed means are not measurements of frozen bytes.','freezer':'v9_0_freeze_candidate main unconditionally copies cache, creates wrappers and rewrites evidence before verification: do not run for a read-only check. Freezer does not train.','evaluator':'frozen_candidate.rs eval_choice_spec_variant uses per-item candidate packs if provided, else full defaults. decide_with_representation returns semantic decision directly for nonempty packs; no lexical fusion. External calibrator applies to output confidence after selection, not acceptance. CLI final-eval --verify-only does not measure prediction quality.'}))

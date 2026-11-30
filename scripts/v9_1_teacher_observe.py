"""Offline V9.1 teacher observations. Run from the repository root; never invokes HF/HTTP.

    python scripts/v9_1_teacher_observe.py prepare
    python scripts/v9_1_teacher_train.py fit
    python scripts/v9_1_teacher_observe.py evaluate
    python scripts/v9_1_teacher_train.py evaluate

No downloaded assets, previous runners or production files are modified. The last two
commands operate on reused development evaluation after the training lock exists.
"""
from __future__ import annotations
import hashlib
import json
import os
import platform
import re
import sys
import time
from collections import Counter, defaultdict
from dataclasses import asdict, dataclass
from pathlib import Path

import numpy as np
import onnxruntime as ort
import psutil
from scipy.special import softmax
from tokenizers import Tokenizer

ROOT = Path(__file__).resolve().parents[1]
DEV = ROOT / 'data/datasets/dev_export'
V9 = ROOT / 'data/eval/v9'
CACHE = DEV / 'v9_1_teacher_cache'
AUDIT = ROOT / 'data/audit/v9'
WEIGHTS = ROOT / 'models/frozen/v9.1/candidates'
SEEDS = (17, 29, 43, 71, 101)
SLUGS = ('e5-small-int8', 'minilmv2-l6-mnli', 'e5-small')
PART = {'train':'train', 'cal':'calibration', 'eval':'validation'}

def digest(b):
    return hashlib.sha256(b).hexdigest()

def filehash(path):
    with path.open('rb') as f:
        return hashlib.file_digest(f, 'sha256').hexdigest()

def js(path):
    return json.loads(path.read_text(encoding='utf-8'))

def store(path, obj):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(obj, indent=2, ensure_ascii=False, allow_nan=False)+'\n', encoding='utf-8')

def jsonl(path):
    with path.open(encoding='utf-8') as f:
        return [json.loads(x) for x in f if x.strip()]

def hashjson(x):
    return digest(json.dumps(x, sort_keys=True, ensure_ascii=False, separators=(',',':')).encode())

@dataclass
class Group:
    id: str
    task: str
    lang: str
    q: str
    labels: list
    desc: list
    y: int


def shortlist(q, labels, desc, y):
    # Two lexically confusable negatives; additional reproducible random negatives.
    tok = lambda x: set(re.findall(r'\w+', x.lower()))
    w = tok(q)
    candidates = [i for i in range(len(labels)) if i != y]
    rank = lambda i: digest((q+'|'+desc[i]).encode())
    hard = sorted(candidates, key=lambda i:(-len(w & tok(desc[i])), rank(i)))[:2]
    selected = sorted([y, *hard, *sorted(set(candidates)-set(hard),key=rank)[:3]],key=lambda i:labels[i])
    return [labels[i] for i in selected], [desc[i] for i in selected], selected.index(y)


def groups(split):
    ns = js(V9/'natural_splits.json')
    result=[]
    for ds in ('banking77','clinc150'):
        spec=ns[ds]; labels=sorted(spec[{'train':'train_intents','cal':'calibration_intents','eval':'unseen_eval_intents'}[split]])
        descriptions=js(V9/f'{ds}_descriptions.json'); d=[descriptions[l]['primary'] for l in labels]
        rows=jsonl(DEV/ds/(PART[split]+'.jsonl')); exclude=set(spec.get('excluded_'+('val' if split=='eval' else split)+'_ids',[]))
        n=Counter()
        for r in sorted(rows,key=lambda r:digest(r['id'].encode())):
            if r['id'] in exclude: continue
            oos=r['is_oos']; lbl=r['label']
            if oos and (split=='train' or ds!='clinc150'): continue
            if not oos and lbl not in labels: continue
            cap={'train':6,'cal':4,'eval':None}[split]
            if cap and n[lbl]>=cap: continue
            n[lbl]+=1
            y=-1 if oos else labels.index(lbl)
            ls,de,yi=shortlist(r['text'],labels,d,y) if split=='train' else (labels,d,y)
            result.append(Group(r['id'],ds,'en',r['text'],ls,de,yi))
    # Only the current partition's rows become queries. Candidate inventory for eval follows V9.0.
    suite=jsonl(V9/'v9_bilingual_suite.jsonl'); stage={'train':'train','cal':'calibration','eval':'eval'}[split]
    allowed={'train':['train'],'cal':['train','calibration'],'eval':['train','calibration','eval']}[split]
    maps=defaultdict(dict)
    for r in suite:
        if r['split'] in allowed and r['label']!='__missing__' and r['description']:
            maps[r['language']].setdefault(r['label'],r['description'])
    for r in suite:
        if r['split']!=stage: continue
        lang=r['language']; other='en' if lang=='pt-BR' else 'pt-BR'
        for dest in ([lang,other] if split=='train' else [lang]):
            labels=sorted(maps[dest]); desc=[maps[dest][l] for l in labels]; y=labels.index(r['label']) if r['label'] in labels else -1
            if split=='train': labels,desc,y=shortlist(r['text'],labels,desc,y)
            cross=dest!=lang
            result.append(Group(r['id']+(':cross' if cross else ''),'controlled_'+('cross_' if cross else '')+lang,lang,r['text'],labels,desc,y))
    return result


def verified(slug):
    directory=ROOT/'models/semantic'/slug
    manifest=js(directory/'manifest.json'); assert manifest['slug']==slug and manifest['license'].lower()=='mit'
    for item in manifest['files']:
        path=directory/item['path']; assert path.stat().st_size==item['bytes'] and filehash(path)==item['sha256'], f'identity check failed: {slug}/{item["path"]}'
    return {k:manifest[k] for k in ['repo','revision','license','files','architecture']} | {'manifest_sha256':filehash(directory/'manifest.json'), 'language_evidence':'multilingual model identity; actual English and Portuguese behavior measured, not inferred from tokenizer'}


class Backend:
    def __init__(self,slug):
        self.slug=slug; self.directory=ROOT/'models/semantic'/slug; self.identity=verified(slug)
        proc=psutil.Process(); self.rss_before=proc.memory_info().rss
        opt=ort.SessionOptions();opt.intra_op_num_threads=4;opt.inter_op_num_threads=1
        self.s=ort.InferenceSession(str(self.directory/'model.onnx'),sess_options=opt,providers=['CPUExecutionProvider']); self.names=[i.name for i in self.s.get_inputs()]
        config=js(self.directory/'config.json'); self.t=Tokenizer.from_file(str(self.directory/'tokenizer.json')); self.t.enable_truncation(max_length=128); self.t.enable_padding(pad_id=config['pad_token_id'],pad_token='<pad>')
        self.nli=slug.startswith('minilm'); self.batch=32; self.timings=[]; self.tokens=0;self.rss=self.rss_before;self.count=0
        if self.nli: assert config['id2label']=={'0':'entailment','1':'neutral','2':'contradiction'}
    def infer(self,items):
        pieces=[]
        for i in range(0,len(items),self.batch):
            batch=items[i:i+self.batch]; start=time.perf_counter(); enc=self.t.encode_batch(batch)
            ids=np.array([e.ids for e in enc],dtype=np.int64); mask=np.array([e.attention_mask for e in enc],dtype=np.int64)
            ins={'input_ids':ids,'attention_mask':mask};
            if 'token_type_ids' in self.names: ins['token_type_ids']=np.array([e.type_ids for e in enc],dtype=np.int64)
            out=self.s.run(None,ins)[0];
            if self.nli: out=softmax(out,axis=1)
            else:
                out=(out*mask[:,:,None]).sum(1)/mask.sum(1,keepdims=True);out=out/np.maximum(np.linalg.norm(out,axis=1,keepdims=True),1e-10)
            pieces.append(out.astype('float32')); self.timings.append(time.perf_counter()-start);self.count+=len(batch);self.tokens+=int(mask.sum());self.rss=max(self.rss,psutil.Process().memory_info().rss)
        return np.concatenate(pieces)
    def stats(self):
        return {'actual_examples_encoded':self.count,'nonpad_tokens':self.tokens,'batches':len(self.timings),'batch_latency_ms_p50':float(np.median(self.timings)*1000),'batch_latency_ms_p95':float(np.percentile(self.timings,95)*1000),'encoder_batch_seconds':sum(self.timings),'process_rss_before_session_bytes':self.rss_before,'sampled_process_rss_max_bytes':self.rss,'providers':self.s.get_providers(),'threads':4,'batch_limit':self.batch,'token_limit':128}
    def scores(self,rows):
        if self.nli:
            pairs=[(g.q,d) for g in rows for d in g.desc]; out=self.infer(pairs);return out[:,0]
        qs=list(dict.fromkeys(g.q for g in rows));ds=list(dict.fromkeys(d for g in rows for d in g.desc));qv=dict(zip(qs,self.infer(['query: '+q for q in qs])));dv=dict(zip(ds,self.infer(['passage: '+d for d in ds])))
        return np.concatenate([np.stack([dv[d] for d in g.desc])@qv[g.q] for g in rows])


def collect(split):
    CACHE.mkdir(parents=True,exist_ok=True); rows=groups(split); offsets=np.cumsum([0]+[len(r.desc) for r in rows]); data={};stats={}
    slugs=SLUGS if split!='train' else SLUGS[:2]  # FP32 reference is not a third independent teacher
    for slug in slugs:
        be=Backend(slug); start=time.perf_counter(); scores=be.scores(rows); assert len(scores)==offsets[-1] and np.isfinite(scores).all(); data[slug]=scores; stats[slug]={'identity':be.identity,'inference':be.stats(),'wall_seconds':time.perf_counter()-start,'response_digest':digest(scores.astype('<f4').tobytes())}; del be
    path=CACHE/f'{split}.npz';np.savez_compressed(path,offsets=offsets,**data)
    store(CACHE/f'{split}.json',{'partition':split,'request_digest':hashjson([{'id':r.id,'query':r.q,'descriptions':r.desc} for r in rows]),'gold_digest':hashjson([(r.id,r.y) for r in rows]),'queries':len(rows),'pairs':int(offsets[-1]),'groups':dict(Counter(r.task for r in rows)),'validated_score_file_sha256':filehash(path),'backends':stats,'schema':'query -> list of candidate descriptions; E5 query/passage cosine and NLI P(entailment); no provider confidence treated as calibrated correctness','provenance':'fixed local dataset views; labels never supplied to models. Gold included when constructing shortlists on training only.'})
    print(split, len(rows),int(offsets[-1]),flush=True)


def load(split):
    rows=groups(split);meta=js(CACHE/f'{split}.json');path=CACHE/f'{split}.npz'
    assert meta['request_digest']==hashjson([{'id':r.id,'query':r.q,'descriptions':r.desc} for r in rows]) and meta['gold_digest']==hashjson([(r.id,r.y) for r in rows]) and filehash(path)==meta['validated_score_file_sha256']
    with np.load(path,allow_pickle=False) as data:
        return rows,{s:np.split(data[s],data['offsets'][1:-1]) for s in data.files if s!='offsets'},meta


if __name__=='__main__':
    stage=sys.argv[1];assert stage in ['prepare','evaluate']
    if stage=='evaluate': assert (CACHE/'selection.json').is_file(), 'calibration selection must be locked before reused dev evaluation'
    for split in (['train','cal'] if stage=='prepare' else ['eval']): collect(split)

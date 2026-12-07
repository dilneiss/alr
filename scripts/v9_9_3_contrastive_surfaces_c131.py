"""CPU research screen: shared text projection with paired description positives.

Fit only historical decontaminated training documents and train-class
descriptions. Evaluate once on registered calibration; never load validation.
This is not an ALRSR1 encoder, acceptance policy, or qualifying artifact.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path

import numpy as np
import torch
from scipy.sparse import hstack
from sklearn.feature_extraction.text import HashingVectorizer, TfidfTransformer
from torch import nn
from torch.nn import functional as F

from v9_9_3_build_evidence import ROOT, sha, source_snapshot
from v9_9_3_lexical_anchor_c97 import DOMAINS, FROZEN, partition, key, require

SEED = 104
WIDTH = 4096
DIM = 96
STEPS = 240
BATCH = 128
SAMPLE_PER_CLASS = 24
TEMPERATURE = .07
ALIGNMENT_WEIGHT = .2


def read(path):
    return json.loads(path.read_text(encoding='utf8'))


def write(path, value):
    with path.open('x', encoding='utf8') as f:
        json.dump(value, f, ensure_ascii=False, indent=2, allow_nan=False)
        f.write('\n')


def inventory():
    historical_path = ROOT/'data/audit/v9/v9.9.3/token-interaction-c100.json'
    history = read(historical_path)
    require(history['base_sha256'] == FROZEN, 'historical model mismatch')
    train_inventory = ROOT/'target/c100-token-interaction/train-inventory.json'
    cal_inventory = ROOT/'target/c100-token-interaction/cal-inventory.json'
    cal_capture = ROOT/'target/c100-token-interaction/cal-capture.json'
    paths = [historical_path, train_inventory, cal_inventory, cal_capture]
    for path in paths[1:]:
        require(sha(path) == history['files'][path.name], 'historical file mismatch')
    rels = ['data/eval/v9/natural_splits.json'] + [f'data/eval/v9/{d}_descriptions.json' for d in DOMAINS] + [f'data/datasets/dev_export/{d}/{s}.jsonl' for d in DOMAINS for s in ('train','calibration')]
    for rel in rels:
        require(sha(ROOT/rel) == history['inputs'][rel], 'registered data drift')
        paths.append(ROOT/rel)
    registry = read(ROOT/rels[0])
    # C100's pinned training list was already decontaminated against all
    # registered holdouts. Reuse that allowlist rather than opening validation.
    allowed = set(read(train_inventory)['train_documents'])
    training = []; calibration = {}; all_descriptions = {}
    for domain in DOMAINS:
        tl,tr = partition(ROOT,domain,'train',registry[domain])
        cl,cr = partition(ROOT,domain,'calibration',registry[domain])
        require(not set(tl)&set(cl), 'class overlap')
        desc = read(ROOT/f'data/eval/v9/{domain}_descriptions.json')
        for label in sorted(tl):
            rows = [r for r in tr if r['label']==label and r['text'] in allowed]
            rows.sort(key=lambda r: hashlib.sha256(r['id'].encode()).hexdigest())
            require(len(rows)>=SAMPLE_PER_CLASS, 'insufficient train class')
            training.extend((domain,label,r['text']) for r in rows[:SAMPLE_PER_CLASS])
            all_descriptions[(domain,label)] = [desc[label][s] for s in ('primary','paraphrase')]
        calibration[domain] = (sorted(cl),cr,desc)
    require(not {key(t) for _,_,t in training}&{key(r['text']) for _,rows,_ in calibration.values() for r in rows}, 'train/calibration query overlap')
    # Only baseline calibration rankings are consumed after the fixed fit.
    inv = read(cal_inventory); cap = read(cal_capture)
    require(cap['artifact_sha256']==FROZEN and cap['source_snapshot']==history['source_snapshot_sha256'] and cap['inventory_sha256']==sha(cal_inventory) and cap['policy_sha256'] is None,'capture identity mismatch')
    expected = {}
    for d,(labels,rows,desc) in calibration.items():
        for r in rows:
            if r['is_oos']: continue
            for s in ('primary','paraphrase'):
                expected[f'cal:{d}:{r["id"]}:{s}']=(r['text'],[desc[l][s] for l in labels],labels.index(r['label']))
    require(len(expected)==len(inv['groups'])==len(cap['rows'])==1204,'baseline inventory mismatch')
    baseline = {}
    for g,o in zip(inv['groups'],cap['rows']):
        ident=g['id'];require(ident==o['id'] and ident in expected and ident not in baseline,'baseline ID mismatch')
        query,candidates,gold=expected[ident]
        require(g['query']==query and g['candidates']==candidates and sorted(o['runtime_rank'])==list(range(len(candidates))),'baseline content mismatch')
        baseline[ident]=o['runtime_rank'][0]==gold
    return training,all_descriptions,calibration,baseline,{p:sha(p) for p in paths}


class Features:
    def __init__(self):
        self.word=HashingVectorizer(n_features=WIDTH//2,alternate_sign=False,norm=None,ngram_range=(1,2),token_pattern=r'(?u)\b\w+\b',dtype=np.float32)
        self.char=HashingVectorizer(n_features=WIDTH//2,alternate_sign=False,norm=None,analyzer='char_wb',ngram_range=(3,5),dtype=np.float32)
        self.idf=TfidfTransformer(sublinear_tf=True)

    def raw(self,texts):
        return hstack((self.word.transform(texts),self.char.transform(texts)),format='csr')

    def fit(self,texts):
        self.idf.fit(self.raw(texts))
        return self

    def encode(self,texts):
        return torch.from_numpy(self.idf.transform(self.raw(texts)).toarray().astype(np.float32,copy=False))


class Projection(nn.Module):
    def __init__(self):
        super().__init__()
        self.projection=nn.Linear(WIDTH,DIM,bias=False)

    def forward(self,x):
        return F.normalize(self.projection(x),dim=-1)


def contrastive_loss(q,primary,paraphrase,gold,allowed):
    # All other train classes in the same domain are negatives. Both
    # descriptions of a class are independently positive for each query.
    first=(q@primary.T/TEMPERATURE).masked_fill(~allowed,-torch.inf)
    second=(q@paraphrase.T/TEMPERATURE).masked_fill(~allowed,-torch.inf)
    return (F.cross_entropy(first,gold)+F.cross_entropy(second,gold))/2 + ALIGNMENT_WEIGHT*(1-(primary*paraphrase).sum(-1)).mean()


def train_projection(training,descriptions):
    torch.manual_seed(SEED);torch.set_num_threads(4)
    torch.use_deterministic_algorithms(True)
    classes=sorted(descriptions); index={c:i for i,c in enumerate(classes)}
    primary=[descriptions[c][0] for c in classes];para=[descriptions[c][1] for c in classes]
    queries=[q for _,_,q in training]
    features=Features().fit(queries+primary+para)
    x,p,a=features.encode(queries),features.encode(primary),features.encode(para)
    gold=torch.tensor([index[d,l] for d,l,_ in training]); domain=torch.tensor([DOMAINS.index(d) for d,l in classes])
    model=Projection();opt=torch.optim.AdamW(model.parameters(),lr=.003,weight_decay=.01)
    generator=torch.Generator().manual_seed(SEED)
    losses=[]
    for _ in range(STEPS):
        sample=torch.randperm(len(x),generator=generator)[:BATCH]
        g=gold[sample];allowed=domain[g,None]==domain[None,:]
        loss=contrastive_loss(model(x[sample]),model(p),model(a),g,allowed)
        require(bool(torch.isfinite(loss)),'nonfinite training loss')
        opt.zero_grad();loss.backward();opt.step();losses.append(float(loss.detach()))
    return features,model.eval(),losses


@torch.no_grad()
def evaluate(features,model,calibration,baseline):
    result={}
    for d,(labels,rows,desc) in calibration.items():
        rows=[r for r in rows if not r['is_oos']];q=model(features.encode([r['text'] for r in rows]))
        gold=torch.tensor([labels.index(r['label']) for r in rows]);correct=[]
        for s in ('primary','paraphrase'):
            c=model(features.encode([desc[l][s] for l in labels]));pred=(q@c.T).argmax(1);good=pred==gold
            ref=torch.tensor([baseline[f'cal:{d}:{r["id"]}:{s}'] for r in rows],dtype=torch.bool)
            result[d+':'+s]=dict(total=len(rows),baseline_correct=int(ref.sum()),candidate_correct=int(good.sum()),rescued=int((good&~ref).sum()),regressed=int((ref&~good).sum()))
            correct.append(good)
        result[d+':paired']=dict(total=len(rows),both_correct=int((correct[0]&correct[1]).sum()),only_one_correct=int((correct[0]^correct[1]).sum()))
    views=[r for k,r in result.items() if not k.endswith(':paired')]
    delta=[(r['candidate_correct']-r['baseline_correct'])/r['total'] for r in views]
    return result,dict(worst_delta=min(delta),macro_delta=sum(delta)/len(delta),passed=min(delta)>=0 and sum(delta)/len(delta)>=.01)


def main():
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('--work',type=Path,required=True);parser.add_argument('--out',type=Path,required=True);args=parser.parse_args()
    require(not args.work.exists() and not args.out.exists(),'output exists')
    snapshot=source_snapshot();training,descriptions,cal,baseline,pins=inventory()
    args.work.mkdir(parents=True,exist_ok=False)
    protocol=dict(seed=SEED,width=WIDTH,dim=DIM,steps=STEPS,batch=BATCH,sample_per_class=SAMPLE_PER_CLASS,temperature=TEMPERATURE,alignment_weight=ALIGNMENT_WEIGHT,screen='no per-view top1 regression and macro improvement >= 0.01',script_sha256=sha(Path(__file__)))
    write(args.work/'protocol.json',protocol)
    features,model,losses=train_projection(training,descriptions)
    # No pickle; save portable arrays and lock before calibration.
    weights=args.work/'projection.npz';np.savez(weights,weights=model.projection.weight.detach().numpy(),idf=features.idf.idf_)
    lock=dict(protocol_sha256=sha(args.work/'protocol.json'),weights_sha256=sha(weights));write(args.work/'selection-lock.json',lock)
    metrics,screen=evaluate(features,model,cal,baseline)
    require(sha(weights)==lock['weights_sha256'] and sha(args.work/'protocol.json')==lock['protocol_sha256'] and snapshot==source_snapshot() and all(sha(p)==h for p,h in pins.items()),'input drift')
    report=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,source_snapshot=snapshot,training_queries=len(training),training_classes=len(descriptions),training_loss_first=losses[0],training_loss_last=losses[-1],protocol=protocol,lock=lock,inputs={p.relative_to(ROOT).as_posix():h for p,h in pins.items()},metrics=metrics,screen=screen,limitations=['Hashed lexical projection, not a contextual token encoder or Rust runtime artifact.','Historical class-disjoint calibration only, no validation opened.','Ranking screen only; missing/OOS acceptance, calibration and Rust replay not exercised. No gate credit even if screen passes.'])
    write(args.out,report);print(json.dumps(dict(metrics=metrics,screen=screen)))


if __name__=='__main__':main()

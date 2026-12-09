#!/usr/bin/env python3
"""Cross-encoded contextual pointer program induction; development only.

Replace free generation of source indices with a typed candidate inventory.
The frozen pretrained encoder jointly contextualizes each query and numeral;
the recurrent decoder selects operations, source spans, constants and prior
results. Human FinQA train programs supervise the complete derivation.
No answer labels or gold retrieval enter inference. Rust checks arithmetic,
not semantic equivalence; no candidate is authorized by this experiment.
"""
import argparse, collections, decimal, json, math, os, random
from pathlib import Path
import numpy as np
import torch
from torch import nn
from transformers import AutoTokenizer, T5EncoderModel
import v9_9_3_train_joint_numeric_program_round66 as joint
from v9_9_3_train_numeric_compiler_round65 import NumericCompiler, context, raw_eligible, OPS, CONSTANTS, STOP
from v9_9_3_train_multitask_compiler_round69 import BASE, BASE_FILES

ROOT=joint.ROOT
OUT=ROOT/'target/round72/cross-pointer'
SEED=108
BEAM=12
MAX_STEPS=6

@torch.no_grad()
def capture(rows,device):
    for file,digest in BASE_FILES.items():joint.checked(BASE/file,digest)
    tok=AutoTokenizer.from_pretrained(str(BASE),local_files_only=True)
    encoder=T5EncoderModel.from_pretrained(str(BASE),local_files_only=True).eval().to(device)
    marker=tok.convert_tokens_to_ids('<extra_id_0>')
    inventory=[];keys=set()
    for row in rows:
        if not raw_eligible(row):inventory.append(None);continue
        q='question: '+row['question'];pairs=[];keys.add(q)
        for n in row['numbers']:
            t,i=context(row,n)
            text=q+' evidence: '+' '.join(t[:i])+' <extra_id_0> '+t[i]+' '+' '.join(t[i+1:]);pairs.append(text);keys.add(text)
        inventory.append((q,pairs))
    cache={};keys=sorted(keys)
    for pos in range(0,len(keys),48):
        seq=keys[pos:pos+48];enc=tok(seq,padding=True,return_tensors='pt',truncation=False)
        if enc['input_ids'].shape[1]>512:raise ValueError('input exceeds declared bound')
        w=enc['input_ids'].to(device);mask=enc['attention_mask'].to(device)
        h=encoder(input_ids=w,attention_mask=mask).last_hidden_state
        mean=(h*mask[...,None]).sum(1)/mask.sum(1)[:,None]
        for j,t in enumerate(seq):
            idx=(w[j]==marker).nonzero().flatten()
            if len(idx)>1:raise ValueError('ambiguous source marker')
            v=h[j,idx[0]] if len(idx) else mean[j]
            cache[t]=torch.cat((v,mean[j])).cpu()
        if pos%2400==0:print('cross capture',pos,len(keys),flush=True)
    del encoder
    if device=='cuda':torch.cuda.empty_cache()
    result=[]
    for row,item in zip(rows,inventory,strict=True):
        if item is None:result.append(None);continue
        q,pairs=item;nums=[]
        for n,k in zip(row['numbers'],pairs,strict=True):
            v=float(decimal.Decimal(n['value']))
            if not math.isfinite(v):raise ValueError('nonfinite numeral')
            extra=torch.tensor([float(v<0),math.log1p(abs(v))/20.,float(n['surface'].endswith('%')),float(row['records'][n['record']]['id']=='question'),n['record']/128.,n['start']/16384.])
            nums.append(torch.cat((cache[k],extra)))
        result.append(dict(row=row,query=cache[q],numbers=torch.stack(nums)))
    return result

class CrossPointer(NumericCompiler):
    def __init__(self):
        super().__init__()
        self.query=nn.Sequential(nn.Linear(1024,192),nn.GELU(),nn.Linear(192,96),nn.LayerNorm(96))
        self.number=nn.Sequential(nn.Linear(1030+96,192),nn.GELU(),nn.Linear(192,96),nn.LayerNorm(96))
        self.evidence=nn.Linear(96,1)
        self.combine=nn.Sequential(nn.Linear(192,96),nn.GELU(),nn.LayerNorm(96))
    def begin(self,ex):
        q=self.query(ex['query']);numbers=self.number(torch.cat((ex['numbers'],q[None].expand(len(ex['numbers']),-1)),-1))
        pool=(numbers*self.evidence(numbers).softmax(0)).sum(0)
        return self.combine(torch.cat((q,pool))),torch.cat((numbers,self.constants.weight),0)
    @torch.no_grad()
    def proposals(self,ex):
        initial,base=self.begin(ex);n=len(ex['row']['numbers']);active=[(0.,initial,[],[])];finished=[]
        def arg(i):
            if i<n:
                a=ex['row']['numbers'][i];return dict(kind='source',record=a['record'],start=a['start'],end=a['end'])
            if i<n+len(CONSTANTS):return dict(kind='constant',value=CONSTANTS[i-n])
            return dict(kind='step',index=i-n-len(CONSTANTS))
        for depth in range(MAX_STEPS+1):
            nxt=[]
            for score,state,memory,program in active:
                logits=self.operation(state).log_softmax(0)
                if depth:finished.append((score+float(logits[STOP]),program))
                if depth==MAX_STEPS:continue
                c=self.candidates(base,memory)
                for op in logits[:STOP].topk(3).indices.tolist():
                    first=self.step(state,c,op).log_softmax(0)
                    for ia in first.topk(min(4,len(c))).indices.tolist():
                        second=self.step(state,c,op,c[ia]).log_softmax(0)
                        for ib in second.topk(min(4,len(c))).indices.tolist():
                            p=program+[dict(op=OPS[op],args=[arg(ia),arg(ib)])]
                            s=score+float(logits[op]+first[ia]+second[ib]);st,v=self.finish(state,op,c[ia],c[ib])
                            if OPS[op]=='greater':finished.append((s,p))
                            else:nxt.append((s,st,memory+[v],p))
            active=sorted(nxt,key=lambda x:-x[0])[:BEAM]
            if not active:break
        # Same probability criterion across complete derivations; no gold.
        return [dict(score=s,program=p) for s,p in sorted(finished,key=lambda x:-x[0])[:BEAM]]

def main():
    ap=argparse.ArgumentParser();ap.add_argument('--steps',type=int,default=600);ap.add_argument('--capture-device',choices=('cpu','cuda'),default='cuda');a=ap.parse_args()
    os.environ.setdefault('CUBLAS_WORKSPACE_CONFIG',':4096:8');torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(SEED);random.seed(SEED)
    m=json.loads(joint.checked(joint.DIR/'manifest.json',joint.MANIFEST));train=joint.read(joint.DIR/'train-text.jsonl',m['partitions']['train']['sha256']);dev=joint.read(joint.DIR/'dev-text.jsonl',m['partitions']['dev']['sha256']);train=[r for r in train if r['eligible'] and raw_eligible(r)]
    OUT.mkdir(parents=True,exist_ok=False)
    data=capture(train+dev,a.capture_device);tr=data[:len(train)];dv=data[len(train):]
    model=CrossPointer();opt=torch.optim.AdamW(model.parameters(),lr=.0007,weight_decay=.01);rng=np.random.default_rng(SEED)
    for i in range(a.steps):
        model.train();ix=rng.choice(len(tr),12,replace=False);loss=torch.stack([model.loss(tr[j]) for j in ix]).mean();opt.zero_grad();loss.backward();nn.utils.clip_grad_norm_(model.parameters(),2.);opt.step()
        if (i+1)%100==0:print('fit',i+1,float(loss.detach()),flush=True)
    model.eval();w=OUT/'weights.pt';torch.save(model.state_dict(),w);model.load_state_dict(torch.load(w,map_location='cpu',weights_only=True));assert all(torch.isfinite(v).all().item() for v in model.state_dict().values())
    programs=[model.proposals(e) if e else [] for e in dv];joint.OUT=OUT;joint.checked(joint.EXE,'211c837622de78974a8ccd60846ece0b8e511a97cd6095cd5bb81d64fd869ef6');metrics,obs=joint.replay(dev,programs,'cross-pointer')
    prior=json.loads(joint.checked(ROOT/'target/round66/joint-program/results.json','f006fc9fc024a5e0ba8e3851b9feeb005d0213422eac007e8c4390cbfde6df88'))['observations'];assert [o['id'] for o in obs]==[o['id'] for o in prior]
    metrics['recovered_vs66']=sum(o['correct'] and not p['correct'] for o,p in zip(obs,prior));metrics['regressed_vs66']=sum(p['correct'] and not o['correct'] for o,p in zip(obs,prior))
    report=dict(development_only=True,promotion_eligible=False,official_test_read=False,official_validation_read=False,seed=SEED,steps=a.steps,capture_device=a.capture_device,inference_device='cpu',source_sha256=joint.sha(Path(__file__).read_bytes()),base_hashes=BASE_FILES,manifest_sha256=joint.MANIFEST,weights_sha256=joint.sha(w.read_bytes()),metrics=metrics,observations=obs,limitations=['Pretrained overlap not independently ruled out.','No gold at inference; arithmetic validity is not semantic verification.','Compared with development controls only.','Context windows preserve each numeric mention, not every nonnumeric premise.'])
    dest=OUT/'results.json';dest.write_text(json.dumps(report,sort_keys=True,ensure_ascii=False),encoding='utf8');print(metrics,joint.sha(dest.read_bytes()),flush=True)
if __name__=='__main__':main()

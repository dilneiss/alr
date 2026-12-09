#!/usr/bin/env python3
"""Learn a source-pointer arithmetic DSL over raw financial text.

The complete pre/post-text inventory is the input. No gold retrieval, answer,
program or operand pointers enter inference. Human programs supervise
operation selection, argument binding and reuse of intermediate results.
Rust replay is exact arithmetic conditional on the learned program.
"""
from __future__ import annotations
import argparse,collections,decimal,hashlib,json,math,random,subprocess
from pathlib import Path
import numpy as np
import torch
from torch import nn
from torch.nn import functional as F
from v9_9_3_train_proposition_compiler_round59 import ArcParser,ROOT,ROLE_FREEZE,checked,sha,words,grams,MAX_GRAMS
from v9_9_3_train_span_graph_round63 import SpanGraph
from v9_9_3_freeze_numeric_programs_round65 import DIR,CONSTANTS,OPS,MAX_CANDIDATES

MANIFEST="80654cf25f33a1bb2f4688bf2b4a5d8ec46ee80ae3f97c554dab09f463780d28"
SPAN_REPORT="3a93c48885f3340c3827f755154dac36f5f797860d2ad98863b761acd6f484ee"
SEED=101
STOP=len(OPS)
OUT=ROOT/"target/round65/compiler"
EXE=ROOT/"target/round65/numeric-program-v1.exe"
def read(path,digest):return [json.loads(l) for l in checked(path,digest).splitlines()]

def token_list(text):return [x[0] for x in words(text)]
def context(row,num):
    text=row["records"][num["record"]]["text"]
    left=token_list(text[:num["char_start"]])[-10:]
    right=token_list(text[num["char_end"]:])[:10]
    return tuple(left+[num["surface"]]+right),len(left)

def raw_eligible(row):
    return 1<=len(row["numbers"])<=MAX_CANDIDATES and len(row["records"])<=128 and 1<=len(token_list(row["question"]))<=64 and all(len(r["text"].encode())<=16384 for r in row["records"])

@torch.no_grad()
def capture(rows,model,vocab):
    # Frozen whole-span-trained encoder, not the old pooled ALR vectors.
    # Every source numeral gets its own contextual representation; the
    # query-conditioned decoder learns arithmetic composition separately.
    keys=set();examples=[]
    for r in rows:
        if not raw_eligible(r):examples.append(None);continue
        q=tuple(token_list(r["question"]));cs=[context(r,n) for n in r["numbers"]]
        keys.add(q);keys.update(t for t,_ in cs)
        examples.append((q,cs))
    cache={}
    keys=sorted(keys)
    for i in range(0,len(keys),128):
        seq=keys[i:i+128];m=max(len(t) for t in seq)+1
        w=torch.zeros(len(seq),m,dtype=torch.long);c=torch.zeros(len(seq),m,MAX_GRAMS,dtype=torch.long);mask=torch.zeros(len(seq),m,dtype=torch.bool)
        for j,t in enumerate(seq):
            n=len(t)+1;w[j,:n]=torch.tensor([2]+[vocab.get(x.casefold(),1) for x in t])
            c[j,:n]=torch.tensor([[0]*MAX_GRAMS]+[grams(x) for x in t]);mask[j,:n]=True
        h=model.encode(w,c,mask)
        for j,t in enumerate(seq):cache[t]=h[j,:len(t)].clone()
        if (i//128)%50==0:print("capture",i,len(keys),flush=True)
    result=[]
    for row,e in zip(rows,examples,strict=True):
        if e is None:result.append(None);continue
        q,cs=e
        nums=[]
        for n,(t,i) in zip(row["numbers"],cs,strict=True):
            h=cache[t];v=float(decimal.Decimal(n["value"]))
            if not math.isfinite(v):raise ValueError("nonfinite source")
            features=torch.tensor([float(v<0),math.log1p(abs(v))/20.,float(n["surface"].endswith("%")),
                float(row["records"][n["record"]]["id"]=="question"),n["record"]/128.,n["start"]/16384.])
            nums.append(torch.cat((h[i],h.mean(0),features)))
        result.append(dict(row=row,query=cache[q].mean(0),numbers=torch.stack(nums)))
    return result

class NumericCompiler(nn.Module):
    def __init__(self):
        super().__init__()
        self.query=nn.Sequential(nn.Linear(128,96),nn.GELU(),nn.LayerNorm(96))
        self.number=nn.Sequential(nn.Linear(262+96,128),nn.GELU(),nn.Linear(128,96),nn.LayerNorm(96))
        self.constants=nn.Embedding(len(CONSTANTS),96)
        self.op=nn.Embedding(len(OPS),32)
        self.operation=nn.Linear(96,len(OPS)+1)
        self.first=nn.Linear(128,96)
        self.second=nn.Linear(224,96)
        self.compose=nn.Sequential(nn.Linear(224,128),nn.GELU(),nn.Linear(128,96))
        self.state=nn.GRUCell(96,96)
    def begin(self,ex):
        q=self.query(ex["query"])
        numbers=self.number(torch.cat((ex["numbers"],q[None].expand(len(ex["numbers"]),-1)),-1))
        return q,torch.cat((numbers,self.constants.weight),0)
    def candidates(self,base,memory):
        return torch.cat((base,torch.stack(memory)),0) if memory else base
    def step(self,state,candidates,op,a=None):
        query=torch.cat((state,self.op.weight[op]),-1)
        logits=candidates@self.first(query)/96**.5
        if a is None:return logits
        return candidates@self.second(torch.cat((query,a),-1))/96**.5
    def finish(self,state,op,a,b):
        v=self.compose(torch.cat((self.op.weight[op],a,b),-1))
        return self.state(v,state),v
    def loss(self,ex):
        state,base=self.begin(ex);memory=[];loss=[]
        n=len(ex["row"]["numbers"])
        for step in ex["row"]["program"]:
            op=OPS.index(step["op"]);c=self.candidates(base,memory)
            loss.append(F.cross_entropy(self.operation(state)[None],torch.tensor([op])))
            def target(a):
                if a["kind"]=="number":return a["pointers"]
                if a["kind"]=="constant":return [n+CONSTANTS.index(a["value"])]
                return [n+len(CONSTANTS)+a["index"]]
            ia,ib=map(target,step["args"])
            a=c[ia].mean(0);b=c[ib].mean(0)
            loss.append(-torch.logsumexp(self.step(state,c,op).log_softmax(0)[ia],0))
            loss.append(-torch.logsumexp(self.step(state,c,op,a).log_softmax(0)[ib],0))
            state,value=self.finish(state,op,a,b);memory.append(value)
        loss.append(F.cross_entropy(self.operation(state)[None],torch.tensor([STOP])))
        return torch.stack(loss).mean()
    @torch.no_grad()
    def infer(self,ex):
        state,base=self.begin(ex);memory=[];program=[];n=len(ex["row"]["numbers"])
        def arg(i):
            if i<n:
                a=ex["row"]["numbers"][i]
                return dict(kind="source",record=a["record"],start=a["start"],end=a["end"])
            if i<n+len(CONSTANTS):return dict(kind="constant",value=CONSTANTS[i-n])
            return dict(kind="step",index=i-n-len(CONSTANTS))
        for step in range(7):
            z=self.operation(state).clone()
            if not step:z[STOP]=-1e4
            if step==6:
                if int(z.argmax())!=STOP:return None
                break
            op=int(z.argmax())
            if op==STOP:break
            c=self.candidates(base,memory)
            ia=int(self.step(state,c,op).argmax());a=c[ia]
            ib=int(self.step(state,c,op,a).argmax());b=c[ib]
            program.append(dict(op=OPS[op],args=[arg(ia),arg(ib)]))
            state,value=self.finish(state,op,a,b);memory.append(value)
            if OPS[op]=="greater":break
        return program or None

def fit(train,steps):
    model=NumericCompiler();opt=torch.optim.AdamW(model.parameters(),lr=.001,weight_decay=.01)
    rng=np.random.default_rng(SEED)
    buckets=collections.defaultdict(list)
    for i,e in enumerate(train):buckets[e["row"]["program"][0]["op"]].append(i)
    groups=list(buckets.values())
    for step in range(steps):
        model.train();ix=[int(rng.choice(groups[int(rng.integers(len(groups)))])) for _ in range(12)]
        loss=torch.stack([model.loss(train[i]) for i in ix]).mean();opt.zero_grad();loss.backward();nn.utils.clip_grad_norm_(model.parameters(),2.);opt.step()
        if (step+1)%100==0:print("fit",step+1,round(float(loss.detach()),4),flush=True)
    return model.eval()

def oracle(r):
    if not r["eligible"]:return None
    result=[]
    for step in r["program"]:
        args=[]
        for a in step["args"]:
            if a["kind"]=="number":
                n=r["numbers"][a["pointers"][0]]
                args.append(dict(kind="source",record=n["record"],start=n["start"],end=n["end"]))
            else:args.append(a)
        result.append(dict(op=step["op"],args=args))
    return result

def evaluate(rows,programs,name):
    obs=[];payload=[];positions=[]
    for i,(r,p) in enumerate(zip(rows,programs,strict=True)):
        obs.append(dict(id=r["id"],gold=r["gold_answer"],state="missing_program",correct=False,program=p))
        if p is not None:
            payload.append(dict(records=r["records"],program=p));positions.append(i)
    raw="".join(json.dumps(x,ensure_ascii=False)+"\n" for x in payload).encode()
    (OUT/(name+"-inputs.jsonl")).write_bytes(raw)
    proc=subprocess.run([str(EXE)],input=raw,capture_output=True,check=True)
    rs=[json.loads(l) for l in proc.stdout.splitlines()];assert len(rs)==len(positions)
    for i,result in zip(positions,rs,strict=True):
        r=rows[i];o=obs[i];assert result["semantic_verified"] is False and result["action_authorized"] is False
        o["raw"]=result;o["state"]=result["status"]
        if result.get("arithmetic_verified"):
            v=result["result"];gold=r["gold_answer"]
            # FinQA exe_ans is rounded to five decimal places; report
            # tolerance explicitly, never use it to modify program output.
            if v["type"]=="rational" and isinstance(gold,(int,float)):
                correct=abs(v["approximate"]-gold)<=5.000001e-6
            elif v["type"]=="boolean" and isinstance(gold,str):correct=(gold.casefold()=="yes")==v["value"] and gold.casefold() in ("yes","no")
            else:correct=False
            o["correct"]=correct
            ids={r["records"][a["record"]]["id"] for st in programs[i] for a in st["args"] if a["kind"]=="source"}
            o["used_records"]=sorted(ids);o["gold_support_covered"]=set(r["gold_support"]).issubset(ids)
            o["only_gold_or_question"]=ids.issubset(set(r["gold_support"])|{"question"})
    metrics=dict(rows=len(rows),executed=sum(o.get("raw",{}).get("arithmetic_verified",False) for o in obs),correct=sum(o["correct"] for o in obs),correct_with_gold_support=sum(o["correct"] and o.get("gold_support_covered",False) and o.get("only_gold_or_question",False) for o in obs),
        states=dict(collections.Counter(o["state"] for o in obs)))
    return metrics,obs,sha(raw)

def main():
    p=argparse.ArgumentParser();p.add_argument("--steps",type=int,default=500);a=p.parse_args()
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(SEED);random.seed(SEED)
    manifest=json.loads(checked(DIR/"manifest.json",MANIFEST))
    role=ROOT/"target/round51/role-heads";frozen=json.loads(checked(role/"frozen.json",ROLE_FREEZE));mapping=json.loads(checked(role/"mapping.json",frozen["mapping_sha256"]))
    sd=ROOT/"target/round63/whole";sr=json.loads(checked(sd/"results.json",SPAN_REPORT));checked(sd/"weights.pt",sr["weights_sha256"])
    encoder=SpanGraph(ArcParser(len(mapping["vocab"])+3,len(mapping["labels"]),len(mapping["pos"])),"whole")
    encoder.load_state_dict(torch.load(sd/"weights.pt",map_location="cpu",weights_only=True));encoder.eval()
    train=read(DIR/"train-text.jsonl",manifest["partitions"]["train"]["sha256"])
    dev=read(DIR/"dev-text.jsonl",manifest["partitions"]["dev"]["sha256"])
    train=[r for r in train if r["eligible"] and raw_eligible(r)]
    enc=capture(train+dev,encoder,mapping["vocab"]);tr=enc[:len(train)];dv=enc[len(train):]
    model=fit(tr,a.steps)
    OUT.mkdir(parents=True,exist_ok=False)
    w=OUT/"weights.pt";torch.save(model.state_dict(),w);model.load_state_dict(torch.load(w,map_location="cpu",weights_only=True));assert all(torch.isfinite(v).all().item() for v in model.state_dict().values())
    proposals=[model.infer(e) if e else None for e in dv]
    metrics={};observations={};hashes={}
    for name,progs in [("learned",proposals),("annotation_oracle",[oracle(r) for r in dev])]:
        metrics[name],observations[name],hashes[name]=evaluate(dev,progs,name)
        print(name,metrics[name],flush=True)
    report=dict(development_only=True,official_validation_read=False,official_test_read=False,promotion_eligible=False,seed=SEED,steps=a.steps,device="cpu",torch_version=torch.__version__,source_sha256=sha(Path(__file__).read_bytes()),manifest_sha256=MANIFEST,span_report_sha256=SPAN_REPORT,span_weight_sha256=sr["weights_sha256"],mapping_sha256=frozen["mapping_sha256"],weights_sha256=sha(w.read_bytes()),exe_sha256=sha(EXE.read_bytes()),train_rows=len(train),dev_rows=len(dev),input_hashes=hashes,metrics=metrics,observations=observations,limitations=["Text-only subset selected by human support annotations; not official FinQA test.","Scalar arithmetic projection only: no verified unit, modality, temporal or factual equivalence.","Training pointer targets use gold support; inference sees all raw candidate numerals, not gold support.","Exact arithmetic replay is conditional, not a verified semantic answer."])
    dest=OUT/"results.json"
    with dest.open("x",encoding="utf8") as f:json.dump(report,f,ensure_ascii=False,sort_keys=True)
    print("results",sha(dest.read_bytes()),flush=True)
if __name__=="__main__":main()

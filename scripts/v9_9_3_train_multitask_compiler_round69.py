#!/usr/bin/env python3
"""Multi-task pretrained encoder-decoder for executable source-bound programs.

A pre-FinQA/FOLIO T5-small base is adapted jointly using human QA-SRL full
spans, FOLIO formula shapes and source pointers, and FinQA arithmetic
programs. The prior locally trained models remain untouched. T5 is a local
offline research teacher, not a new dependency of the Rust runtime.
"""
import argparse,collections,hashlib,json,os,random,re,sys
from pathlib import Path
import numpy as np
import torch
from torch import nn
from transformers import AutoTokenizer,T5ForConditionalGeneration
from v9_9_3_train_proposition_compiler_round59 import ROOT,DIR as FDIR,MANIFEST as FMANIFEST,checked,sha,load,abstract,words
from v9_9_3_train_numeric_compiler_round65 import DIR as NDIR,MANIFEST as NMANIFEST,raw_eligible
from v9_9_3_freeze_numeric_programs_round65 import CONSTANTS,OPS,spans
OUT=ROOT/"target/round69"
BASE=OUT/"t5-small"
SDIR=ROOT/"target/round63b/qasrl"
SMANIFEST="d19cb83f3f08cc2bfca7e1ebf1efec75faf6e850e5e44c4df15bb769aa8e98fc"
BASE_FILES={"model.safetensors":"bd944e5f1b3ad9b70dd9d00010a517059e19265671076b8b0a4a58d9491842bc","tokenizer.json":"d2acde0d8d71dd30a711834b07781b9c89feaac33fd332f60507699282740066","config.json":"530e25060e3a8d5f7b0fcf53bfea9f3601165161f3b1914676e98d97cf07bcf1","spiece.model":"d60acb128cf7b7f2536e8f38a5b18a05535c9e14c7a355904270e15b0945ea86"}
SEED=107
MAX_INPUT=768
MAX_TARGET=160

def pointer(i):return f"<extra_id_{i}>"
def marked(forms):
    return " ".join(pointer(i)+" "+s for i,s in enumerate(forms))
def numeric_input(r):
    if not raw_eligible(r):return None
    # Preserve every numeric mention and its original record identity, plus
    # the complete question. Adjacent context windows are merged rather than
    # ranking gold evidence or truncating away an operand.
    groups=collections.defaultdict(list)
    for i,n in enumerate(r["numbers"]):groups[n["record"]].append((i,n))
    pieces=["arithmetic program: "+r["question"]]
    for record,ns in groups.items():
        text=r["records"][record]["text"]
        windows=[]
        ts=list(re.finditer(r"\S+",text))
        for i,n in ns:
            a,b=n["char_start"],n["char_end"]
            positions=[j for j,t in enumerate(ts) if t.start()<b and a<t.end()]
            if not positions:return None
            left=ts[max(0,positions[0]-8)].start();right=ts[min(len(ts)-1,positions[-1]+8)].end()
            if windows and left<=windows[-1][1]:windows[-1][1]=max(windows[-1][1],right)
            else:windows.append([left,right])
        for a,b in windows:
            chunk=[];pos=a
            for i,n in ns:
                if a<=n["char_start"]<b:
                    x=n["char_start"];y=n["char_end"]
                    chunk.extend((text[pos:x], " "+pointer(i)+" ",text[x:y]," "));pos=y
            chunk.append(text[pos:b])
            pieces.append("record "+str(record)+": "+"".join(chunk))
    return " ; ".join(pieces)
def numeric_target(r):
    if not r["eligible"]:return None
    out=[]
    for step in r["program"]:
        args=[]
        for a in step["args"]:
            if a["kind"]=="number":args.append(pointer(a["pointers"][0]))
            elif a["kind"]=="constant":args.append("c "+str(a["value"]))
            else:args.append("r "+str(a["index"]))
        out.append(step["op"]+" "+ " ".join(args))
    return " ; ".join(out)

def numeric_decode(s,r):
    toks=re.findall(r"<extra_id_\d+>|[a-z_]+|-?\d+|;",s.casefold())
    if "".join(toks)!="".join(s.casefold().split()):return None
    pos=0;out=[]
    try:
        while pos<len(toks):
            op=toks[pos];pos+=1
            if op not in OPS:raise ValueError()
            args=[]
            for _ in range(2):
                t=toks[pos];pos+=1
                if t.startswith("<extra_id_"):
                    i=int(t[10:-1]);n=r["numbers"][i]
                    args.append(dict(kind="source",record=n["record"],start=n["start"],end=n["end"]))
                elif t=="c":
                    i=int(toks[pos]);pos+=1
                    if i not in CONSTANTS:raise ValueError()
                    args.append(dict(kind="constant",value=i))
                elif t=="r":
                    i=int(toks[pos]);pos+=1
                    if not 0<=i<len(out):raise ValueError()
                    args.append(dict(kind="step",index=i))
                else:raise ValueError()
            out.append(dict(op=op,args=args))
            if pos<len(toks):
                if toks[pos]!=";" or op=="greater":raise ValueError()
                pos+=1
                if pos==len(toks):raise ValueError()
        return out if 1<=len(out)<=6 else None
    except (IndexError,ValueError):return None

def logic_target(r):
    return " ".join(pointer(int(t[1:])) if t.startswith("p") and t[1:].isdigit() else t for t in r["program"]) if r.get("program") else None

def logic_decode(s,forms):
    ts=re.findall(r"<extra_id_\d+>|[a-z]+\d*",s.casefold())
    if "".join(ts)!="".join(s.casefold().split()):return None
    out=[]
    for t in ts:
        m=re.fullmatch(r"<extra_id_(\d+)>",t)
        if m:
            i=int(m[1])
            if not 0<=i<len(forms):return None
            out.append("p"+str(i))
        elif t in ("a1","a2","a3","all","some","not","and","or","xor","imp","iff","v0","v1","v2"):out.append(t)
        else:return None
    return out if 1<=len(out)<=64 else None
def data(split):
    fm=json.loads(checked(FDIR/"manifest.json",FMANIFEST));nm=json.loads(checked(NDIR/"manifest.json",NMANIFEST));sm=json.loads(checked(SDIR/"manifest.json",SMANIFEST))
    rows=collections.defaultdict(list)
    for r in load(split,fm):
        ts=[t[0] for t in words(r["text"])]
        if len(ts)>64 or not ts:continue
        source=marked(ts)
        rows["logic"].append(dict(id=r["id"],input="logic program: "+source,target=logic_target(r),row=r))
        if "ast" in r:
            try:p,_=abstract(r["ast"])
            except ValueError:continue
            rows["shape"].append(dict(id=r["id"],input="logic shape: "+source,target=" ".join(p),row=r))
    for line in checked(SDIR/(split+".jsonl"),sm["partitions"][split]["sha256"]).splitlines():
        r=json.loads(line)
        target=" ; ".join(role+" "+pointer(p)+" "+pointer(a)+" "+pointer(b) for p,a,b,role in r["edges"])
        rows["span"].append(dict(id=r["id"],input="argument graph: "+marked(r["forms"]),target=target,row=r))
    for line in checked(NDIR/(split+"-text.jsonl"),nm["partitions"][split]["sha256"]).splitlines():
        r=json.loads(line);inp=numeric_input(r)
        rows["numeric"].append(dict(id=r["id"],input=inp,target=numeric_target(r),row=r))
    return rows

class LoRA(nn.Module):
    def __init__(self,base,rank=8):
        super().__init__();self.base=base
        self.a=nn.Parameter(torch.empty(rank,base.in_features));nn.init.kaiming_uniform_(self.a,a=5**.5)
        self.b=nn.Parameter(torch.zeros(base.out_features,rank));self.scale=16/rank
    def forward(self,x):return self.base(x)+((x@self.a.T)@self.b.T)*self.scale

def build():
    for file,digest in BASE_FILES.items():checked(BASE/file,digest)
    tok=AutoTokenizer.from_pretrained(str(BASE),local_files_only=True)
    model=T5ForConditionalGeneration.from_pretrained(str(BASE),local_files_only=True)
    for p in model.parameters():p.requires_grad_(False)
    # Adapt encoder self-attention, decoder self-attention and cross-attention.
    targets=[(name,module) for name,module in model.named_modules() if isinstance(module,nn.Linear) and name.rsplit(".",1)[-1] in ("q","v") and "Attention" in name]
    assert len(targets)>=24,len(targets)
    for name,module in targets:
        parent,attr=name.rsplit(".",1);setattr(model.get_submodule(parent),attr,LoRA(module))
    for name,p in model.named_parameters():
        if "layer_norm" in name:p.requires_grad_(True)
    return tok,model

def encode(rows,tok,training):
    result={}
    for task,examples in rows.items():
        out=[]
        for r in examples:
            if r["input"] is None or training and r["target"] is None:
                if not training:out.append(dict(r,x=None,y=None))
                continue
            x=tok(r["input"],add_special_tokens=True,truncation=False).input_ids
            y=tok(r["target"],add_special_tokens=True,truncation=False).input_ids if r["target"] is not None else None
            if len(x)>MAX_INPUT or training and len(y)>MAX_TARGET:
                if not training:out.append(dict(r,x=None,y=y))
                continue
            out.append(dict(r,x=x,y=y))
        result[task]=out
    return result
def batch(items,device,training=True):
    n=len(items);m=max(len(x["x"]) for x in items);w=torch.zeros(n,m,dtype=torch.long);mask=torch.zeros_like(w)
    for i,r in enumerate(items):
        w[i,:len(r["x"])]=torch.tensor(r["x"]);mask[i,:len(r["x"])]=1
    if not training:return w.to(device),mask.to(device)
    y=torch.full((n,max(len(x["y"]) for x in items)),-100,dtype=torch.long)
    for i,r in enumerate(items):y[i,:len(r["y"])]=torch.tensor(r["y"])
    return w.to(device),mask.to(device),y.to(device)

@torch.no_grad()
def evaluate(tok,model,sets,device):
    model.eval();obs={};metrics={}
    for task,rows in sets.items():
        # Exact decoded text, plus executability handled by separate replay.
        result=[]
        for start in range(0,len(rows),8):
            rs=rows[start:start+8];valid=[r for r in rs if r["x"] is not None];pred={}
            if valid:
                w,m=batch(valid,device,False)
                z=model.generate(input_ids=w,attention_mask=m,max_new_tokens=MAX_TARGET if task=="span" else 96,num_beams=1,do_sample=False)
                # Sentinel tokens carry source identity. Do not strip them.
                texts=tok.batch_decode(z,skip_special_tokens=False)
                for r,s in zip(valid,texts,strict=True):pred[r["id"]]=s.replace("<pad>","").replace("</s>","").strip()
            for r in rs:
                s=pred.get(r["id"]);program=None
                if task=="numeric" and s:program=numeric_decode(s,r["row"])
                if task=="logic" and s:program=logic_decode(s,[t[0] for t in words(r["row"]["text"])])
                result.append(dict(id=r["id"],prediction=s,target=r["target"],exact=r["target"] is not None and s==r["target"],program=program))
            if start%128==0:print("eval",task,start,len(rows),flush=True)
        obs[task]=result
        metrics[task]=dict(rows=len(result),targets=sum(x["target"] is not None for x in result),decoded=sum(x["prediction"] is not None for x in result),exact=sum(x["exact"] for x in result),parsed_programs=sum(x["program"] is not None for x in result))
    return metrics,obs

def main():
    p=argparse.ArgumentParser();p.add_argument("--steps",type=int,default=600);p.add_argument("--device",choices=("cpu","cuda"),default="cuda");p.add_argument("--name",default="joint-107");a=p.parse_args()
    os.environ.setdefault("CUBLAS_WORKSPACE_CONFIG",":4096:8")
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(SEED);random.seed(SEED)
    tok,model=build();device=a.device
    train=encode(data("train"),tok,True);dev=encode(data("dev"),tok,False)
    print("train", {k:len(v) for k,v in train.items()},"dev",{k:len(v) for k,v in dev.items()},flush=True)
    model.to(device);model.config.use_cache=False
    params=[p for p in model.parameters() if p.requires_grad]
    print("trainable",sum(x.numel() for x in params),"device",device,flush=True)
    opt=torch.optim.AdamW(params,lr=.0005,weight_decay=.01);rng=np.random.default_rng(SEED)
    tasks=("numeric","logic","shape","span")
    for step in range(a.steps):
        model.train();task=tasks[step%len(tasks)];rows=train[task]
        chosen=[rows[i] for i in rng.choice(len(rows),2,replace=False)]
        opt.zero_grad();w,m,y=batch(chosen,device)
        # Deterministic full-precision adaptation, no CUDA in serving.
        z=model(input_ids=w,attention_mask=m,labels=y,use_cache=False);z.loss.backward();nn.utils.clip_grad_norm_(params,1.);opt.step()
        if (step+1)%50==0:print("step",step+1,task,float(z.loss.detach().cpu()),flush=True)
    out=OUT/a.name;out.mkdir(parents=True,exist_ok=False)
    model.to("cpu");model.eval();model.config.use_cache=True
    adapters={k:p.detach().cpu().clone() for k,p in model.named_parameters() if p.requires_grad}
    assert all(torch.isfinite(v).all().item() for v in adapters.values())
    w=out/"adapters.pt";torch.save(adapters,w)
    reloaded=torch.load(w,map_location="cpu",weights_only=True)
    assert all(torch.equal(adapters[k],v) for k,v in reloaded.items())
    # GPU fit, CPU inference. No service or online call at inference.
    scores,obs=evaluate(tok,model,dev,"cpu")
    result=dict(development_only=True,promotion_eligible=False,official_validation_read=False,official_test_read=False,seed=SEED,steps=a.steps,device=device,inference_device="cpu",torch_version=torch.__version__,base_revision="df1b051c49625cf57a3d0d8d3863ed4d13564fe4",base_hashes=BASE_FILES,source_sha256=sha(Path(__file__).read_bytes()),folio_manifest_sha256=FMANIFEST,finqa_manifest_sha256=NMANIFEST,qasrl_manifest_sha256=SMANIFEST,weights_sha256=sha(w.read_bytes()),train_counts={k:len(v) for k,v in train.items()},metrics=scores,observations=obs,
        limitations=["Pretrained model provenance is not proof of zero pretraining overlap.","FOLIO anchor supervision is weak; QA-SRL labels are coarse human question roles.","Numeric context windows retain all candidate numbers but may omit nonnumeric text.","Development splits already exposed; no independent qualification.","T5 is offline research only, not a Rust serving dependency."])
    dest=out/"results.json"
    with dest.open("x",encoding="utf8") as f:json.dump(result,f,ensure_ascii=False,sort_keys=True)
    print(scores,sha(dest.read_bytes()),flush=True)
if __name__=="__main__":main()

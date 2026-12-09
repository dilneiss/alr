#!/usr/bin/env python3
"""Learn semantic adequacy of complete bound logical programs.

Use only the frozen FOLIO training cache and human logical forms. Structural
negatives require a finite-model non-equivalence witness; binding negatives
use explicitly distinct, surface-aligned annotated symbols. These are
annotation-contrast labels, not independent human judgments of every variant.
The verifier ranks hypotheses, never authorizes a natural-language conclusion.
"""
import argparse,collections,hashlib,itertools,json,random
from pathlib import Path
import numpy as np
import torch
from torch import nn
from v9_9_3_train_span_logic_round76 import ROOT,OUT as LOGIC,MANIFEST,IDS,VOCAB,checked,sha
OUT=ROOT/"target/round82"
SEED=115
LOGIC_SHA="af80a8c5d1e56d2ed7db8fcf08825494fe3df09432f83e429c52fbeb6d4f40f3"
FEATURE_SHA="d9ba835c83867293dfe7eb74b566c1d3b9c889b133647514f369cd313131cb99"
D=64
OPS={"all":1,"some":1,"not":1,"and":2,"or":2,"xor":2,"imp":2,"iff":2,"a1":2,"a2":3,"a3":4}

def tree(program):
    def read(i,depth):
        if i>=len(program) or depth>16:raise ValueError("tree bounds")
        op=program[i];i+=1
        if op not in OPS:
            if op not in IDS or op in ("pad","bos","eos"):raise ValueError("leaf")
            return (op,()),i
        nodes=[]
        for _ in range(OPS[op]):
            x,i=read(i,depth+1);nodes.append(x)
        return (op,tuple(nodes)),i
    root,end=read(0,0)
    if end!=len(program):raise ValueError("trailing program")
    return root

def truth(node,world,env=()):
    op,c=node
    if op in ("a1","a2","a3"):
        args=tuple(env[int(x[0][1:])] if x[0].startswith("v") else world["constants"][x[0]] for x in c[1:])
        key=(c[0][0],args)
        return world["predicates"][key]
    if op=="all":return all(truth(c[0],world,env+(i,)) for i in range(world["size"]))
    if op=="some":return any(truth(c[0],world,env+(i,)) for i in range(world["size"]))
    if op=="not":return not truth(c[0],world,env)
    a,b=truth(c[0],world,env),truth(c[1],world,env)
    return {"and":a and b,"or":a or b,"xor":a!=b,"imp":not a or b,"iff":a==b}[op]

def witness(p,q,slots,seed):
    a,b=tree(p),tree(q)
    rng=random.Random(seed)
    for n in (1,2,3):
        for trial in range(12):
            constants={k:rng.randrange(n) for k in slots if k.startswith("k")}
            predicates={(k,args):bool(rng.getrandbits(1)) for k in slots if k.startswith("s") for arity in (1,2,3) for args in itertools.product(range(n),repeat=arity)}
            world=dict(size=n,constants=constants,predicates=predicates)
            try:x,y=truth(a,world),truth(b,world)
            except (KeyError,IndexError):return None
            if x!=y:return dict(size=n,trial=trial,original=x,alternative=y,seed=seed)
    return None

def variants(p,slots,seed):
    candidates=[]
    for i,t in enumerate(p):
        for z in {"and":("or","xor","imp"),"or":("and","xor","imp"),"xor":("and","or"),"imp":("and","or","iff"),"iff":("imp","xor"),"all":("some",),"some":("all",)}.get(t,()):
            candidates.append(p[:i]+[z]+p[i+1:])
        if t in ("a2","a3") and i+3<len(p) and p[i+2]!=p[i+3]:
            q=p.copy();q[i+2],q[i+3]=q[i+3],q[i+2];candidates.append(q)
    candidates.append(p[1:] if p[0]=="not" else ["not"]+p)
    out=[]
    for q in candidates:
        if q in [x["program"] for x in out] or len(q)>64:continue
        try:w=witness(p,q,slots,seed)
        except (ValueError,IndexError):continue
        if w is not None:out.append(dict(program=q,witness=w))
    return out

class TreeVerifier(nn.Module):
    def __init__(self):
        super().__init__()
        self.text=nn.Linear(142,D);self.span=nn.Linear(392,D)
        self.opcode=nn.Embedding(len(VOCAB),D)
        self.leaf=nn.Linear(2*D,D);self.node=nn.Linear(5*D,D)
        self.program_q=nn.Linear(D,32);self.text_k=nn.Linear(D,32)
        self.text_val=nn.Linear(D,D);self.program_val=nn.Linear(D,D)
        self.align=nn.Linear(4*D,D)
        self.head1=nn.Linear(3*D,D);self.head2=nn.Linear(D,1)
    def encode(self,e):return self.text(e["tok"]).tanh(),self.span(e["span"]).tanh()
    def score(self,encoded,p,binding):
        text,spans=encoded;nodes=[];zero=text.new_zeros(D)
        def compose(node):
            op,children=node;v=self.opcode.weight[IDS[op]]
            if not children:
                if op in binding:v=self.leaf(torch.cat((v,spans[binding[op]]))).tanh()
            else:
                args=[compose(c) for c in children]
                # Binary logical commutativity is explicit, never imposed on
                # ordered semantic roles or implication.
                if op in ("and","or","xor","iff"):
                    a,b=args;args=[a+b,(a-b).abs()]
                v=self.node(torch.cat([v]+args+[zero]*(4-len(args)))).tanh()
            nodes.append(v);return v
        root=compose(tree(p));program=torch.stack(nodes)
        sim=self.program_q(program)@self.text_k(text).T/(32**.5)
        a=sim.softmax(1)@self.text_val(text)
        b=sim.softmax(0).T@self.program_val(program)
        def align(x,y):return self.align(torch.cat((x,y,x-y,x*y),-1)).tanh().mean(0)
        return self.head2(self.head1(torch.cat((root,align(program,a),align(text,b)))).tanh()).squeeze()

def main():
    p=argparse.ArgumentParser();p.add_argument("--steps",type=int,default=480);a=p.parse_args()
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(SEED);random.seed(SEED)
    checked(LOGIC/"logic.json",LOGIC_SHA);checked(LOGIC/"train-features.pt",FEATURE_SHA)
    rows=torch.load(LOGIC/"train-features.pt",weights_only=True,map_location="cpu")
    OUT.mkdir(parents=True,exist_ok=False)
    training=[];records=[];stats=collections.Counter()
    for e in rows:
        if len(e["targets"])!=len(e["slots"]) or not e["slots"]:continue
        p=e["program"];seed=int(sha(e["row"]["id"].encode())[:8],16)
        try:neg=variants(p,e["slots"],seed)
        except ValueError:continue
        if not neg:continue
        # Pair only separate, explicitly surface-aligned identities.
        binding_neg=[]
        for k,j in itertools.permutations(e["slots"],2):
            if k[0]!=j[0] or e["anchor_kind"][k]!="surface" or e["anchor_kind"][j]!="surface":continue
            if set(e["targets"][k]).isdisjoint(e["targets"][j]):
                binding_neg.append((k,j))
        records.append(dict(id=e["row"]["id"],program=p,targets=e["targets"],anchor_kind=e["anchor_kind"],structural_negatives=neg,binding_negatives=binding_neg))
        training.append((e,neg,binding_neg));stats.update(rows=1,structural=len(neg),bindings=len(binding_neg))
    with (OUT/"training-contrast.json").open("x",encoding="utf8") as f:json.dump(records,f,sort_keys=True)
    print("training contrasts",dict(stats),flush=True)
    model=TreeVerifier();opt=torch.optim.AdamW(model.parameters(),lr=.001,weight_decay=.01);rng=np.random.default_rng(SEED)
    for step in range(a.steps):
        losses=[];model.train()
        for ix in rng.choice(len(training),12,replace=False):
            e,neg,binding_neg=training[ix];enc=model.encode(e)
            bind={k:int(rng.choice(v)) for k,v in e["targets"].items()}
            score=model.score(enc,e["program"],bind)
            variants_=[model.score(enc,neg[i]["program"],bind) for i in rng.choice(len(neg),min(4,len(neg)),replace=False)]
            for ix in rng.choice(len(binding_neg),min(2,len(binding_neg)),replace=False) if binding_neg else []:
                k,j=binding_neg[ix];wrong=bind.copy();wrong[k]=bind[j]
                variants_.append(model.score(enc,e["program"],wrong))
            loss=-torch.stack([score]+variants_).log_softmax(0)[0]
            losses.append(loss)
        v=torch.stack(losses).mean()
        if not torch.isfinite(v):raise ValueError("nonfinite verifier training")
        opt.zero_grad();v.backward();nn.utils.clip_grad_norm_(model.parameters(),2.);opt.step()
        if (step+1)%80==0:
            print("logic verifier fit",step+1,float(v.detach()),flush=True)
            torch.save(dict(model=model.state_dict(),optimizer=opt.state_dict(),rng=rng.bit_generator.state,torch_rng=torch.get_rng_state(),step=step+1),OUT/f"checkpoint-{step+1}.pt")
    model.eval();w=OUT/"weights.pt";torch.save(model.state_dict(),w);model.load_state_dict(torch.load(w,map_location="cpu",weights_only=True))
    tensors={n:dict(shape=list(t.shape),values=t.detach().flatten().tolist()) for n,t in model.state_dict().items()}
    assert all(torch.isfinite(t).all() for t in model.state_dict().values())
    artifact=OUT/"verifier.json"
    with artifact.open("x",encoding="utf8") as f:json.dump(dict(schema="ALR-NATIVE-LOGIC-VERIFIER-1",logic_sha256=LOGIC_SHA,tensors=tensors),f,sort_keys=True,separators=(",",":"),allow_nan=False)
    report=dict(development_only=True,promotion_eligible=False,train_only=True,seed=SEED,steps=a.steps,train_counts=dict(stats),folio_manifest_sha256=MANIFEST,train_features_sha256=FEATURE_SHA,logic_sha256=LOGIC_SHA,training_contrast_sha256=sha((OUT/"training-contrast.json").read_bytes()),weights_sha256=sha(w.read_bytes()),export_sha256=sha(artifact.read_bytes()),source_sha256=sha(Path(__file__).read_bytes()),official_validation_read=False,limitations=["Finite countermodels establish annotation non-equivalence, not independent semantic judgments.","Weak surface bindings are not human annotated character spans.","Only the existing FOLIO training split was used."])
    with (OUT/"freeze.json").open("x",encoding="utf8") as f:json.dump(report,f,sort_keys=True)
    print(report,flush=True)
if __name__=="__main__":main()

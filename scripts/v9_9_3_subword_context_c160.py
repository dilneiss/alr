"""C160: small context-aware subword encoder trained on gold pairs only.

No teacher distillation or original frozen weights. The held-out development
classes do not enter fitting; both pools have prior research exposure.
"""
from __future__ import annotations

import argparse
import hashlib
import re
from pathlib import Path
from functools import lru_cache

import numpy as np
import torch
from torch import nn
from torch.nn import functional as F

from v9_9_3_contextual_anchors_c134 import read, write, sha, require, verify_pins, VIEWS
from v9_9_3_contextual_translation_replication_c154 import partition, MANIFEST_SHA
from v9_9_3_contextual_translation_c153 import SNAPSHOT
from v9_9_3_inner_split_c133 import ROOT, PINS, DOMAINS, PER_CLASS, canonical_inventory, canonical_role_digests, verify_role_document
from v9_9_3_translation_c150 import best
from v9_9_3_build_evidence import source_snapshot

C159_SHA="e6f80f73cfea5d1d166b5338d08efb959970c546016c359d888e10deb98a7565"
BUCKETS=4096
DIM=48
MAX_TOKENS=32
MAX_SUBWORDS=16
STEPS=160
BATCH=64
SEED=104
TEMPERATURE=.07


@lru_cache(maxsize=32768)
def subwords(word):
    text="<"+word+">"
    pieces=["w:"+word]+["c:"+text[i:i+n] for n in (3,4) for i in range(max(0,len(text)-n+1))]
    ids={1+int.from_bytes(hashlib.blake2s(p.encode("utf8"),digest_size=4).digest(),"little")%(BUCKETS-1) for p in pieces}
    return sorted(ids)[:MAX_SUBWORDS]


def encode(texts):
    out=np.zeros((len(texts),MAX_TOKENS,MAX_SUBWORDS),dtype=np.int64)
    for i,text in enumerate(texts):
        for j,word in enumerate(re.findall(r"\w+",text.casefold())[:MAX_TOKENS]):
            ids=subwords(word);out[i,j,:len(ids)]=ids
    return torch.from_numpy(out)


class Encoder(nn.Module):
    def __init__(self):
        super().__init__()
        self.embedding=nn.Embedding(BUCKETS,DIM,padding_idx=0)
        self.context=nn.Conv1d(DIM,DIM,3,padding=1)
        self.gate=nn.Linear(DIM,DIM)
        self.projection=nn.Linear(2*DIM,DIM,bias=False)

    def forward(self,ids):
        present=ids.ne(0)
        valid=present.any(-1)
        x=self.embedding(ids).sum(-2)/present.sum(-1,keepdim=True).clamp_min(1)
        x=x*valid.unsqueeze(-1)
        ctx=torch.tanh(self.context(x.transpose(1,2)).transpose(1,2))
        h=(x+torch.sigmoid(self.gate(x))*ctx)*valid.unsqueeze(-1)
        mean=h.sum(1)/valid.sum(1,keepdim=True).clamp_min(1)
        maximum=h.masked_fill(~valid.unsqueeze(-1),-torch.inf).amax(1)
        maximum=torch.where(valid.any(1,keepdim=True),maximum,torch.zeros_like(maximum))
        return F.normalize(self.projection(torch.cat((mean,maximum),dim=-1)),dim=-1)


def pair_loss(q,p,a,gold,allowed):
    require(allowed.shape==(len(q),len(p)) and bool(allowed[torch.arange(len(q)),gold].all()),"invalid target mask")
    x=(q@p.T/TEMPERATURE).masked_fill(~allowed,-torch.inf)
    y=(q@a.T/TEMPERATURE).masked_fill(~allowed,-torch.inf)
    return (F.cross_entropy(x,gold)+F.cross_entropy(y,gold))/2+.1*(1-(p*a).sum(-1)).mean()


def fit(groups):
    torch.manual_seed(SEED)
    torch.set_num_threads(4)
    torch.use_deterministic_algorithms(True)
    query=encode([r["text"] for g in groups for r in g["queries"]])
    primary=encode([g["descriptions"]["primary"] for g in groups])
    para=encode([g["descriptions"]["paraphrase"] for g in groups])
    gold=torch.arange(len(groups)).repeat_interleave(PER_CLASS)
    domain=torch.tensor([DOMAINS.index(g["domain"]) for g in groups])
    require(len(query)==len(gold),"training inventory mismatch")
    model=Encoder()
    opt=torch.optim.AdamW(model.parameters(),lr=.002,weight_decay=.01)
    rng=torch.Generator().manual_seed(SEED)
    losses=[]
    for step in range(STEPS):
        ix=torch.randperm(len(query),generator=rng)[:BATCH]
        g=gold[ix]
        q,p,a=model(query[ix]),model(primary),model(para)
        loss=pair_loss(q,p,a,g,domain[g,None]==domain[None,:])
        require(bool(torch.isfinite(loss)),"nonfinite loss")
        opt.zero_grad();loss.backward();opt.step()
        losses.append(float(loss.detach()))
        if (step+1)%40==0:print("Training step",step+1,"loss",losses[-1],flush=True)
    return model.eval(),losses


@torch.no_grad()
def vectors(model,texts):
    return torch.cat([model(encode(texts[i:i+64])) for i in range(0,len(texts),64)]).numpy()


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--work",type=Path,required=True)
    p.add_argument("--out",type=Path,required=True)
    a=p.parse_args()
    require(not a.work.exists() and not a.out.exists(),"output exists")
    require(source_snapshot()==SNAPSHOT,"source drift")
    split=ROOT/"target/c133-inner-split";mp=split/"manifest.json"
    prior=ROOT/"data/audit/v9/v9.9.3/asymmetric-ridge-c159.json"
    require(sha(mp)==MANIFEST_SHA and sha(prior)==C159_SHA,"historical drift")
    manifest=read(mp)
    pins={mp:MANIFEST_SHA,prior:C159_SHA,**{split/n:h for n,h in manifest["files"].items()},**{ROOT/r:h for r,h in PINS.items()}}
    for name in ("v9_9_3_subword_context_c160.py","v9_9_3_contextual_translation_replication_c154.py","v9_9_3_contextual_translation_c153.py","v9_9_3_contextual_anchors_c134.py","v9_9_3_inner_split_c133.py","v9_9_3_translation_c150.py","v9_9_3_translation_binary_c151.py","v9_9_3_lexical_anchor_c97.py","v9_9_3_build_evidence.py"):
        path=ROOT/"scripts"/name;pins[path]=sha(path)
    verify_pins(pins)
    data,_=canonical_inventory();canonical=canonical_role_digests(data)
    require(manifest["canonical_role_sha256"]==canonical,"noncanonical split")
    previous={r:verify_role_document(read(split/(r+".json")),r,canonical) for r in ("inner-fit","inner-selection")}
    roles=partition(previous)
    require(len(roles["inner-fit"])==83 and len(roles["inner-selection"])==len(previous["inner-selection"])==27,"class inventory drift")
    a.work.mkdir(parents=True,exist_ok=False)
    protocol=dict(schema=1,source_snapshot=SNAPSHOT,teacher=None,seed=SEED,buckets=BUCKETS,dimension=DIM,max_tokens=MAX_TOKENS,max_subwords=MAX_SUBWORDS,
                  steps=STEPS,batch=BATCH,temperature=TEMPERATURE,architecture="hashed word/character subword embedding, gated local convolution, masked mean/max pooling, shared projection",
                  criterion="all eight views nonregressing and >=1pp macro gain over C159 direct lexical",
                  exposed_development_only=True,inputs={str(k):v for k,v in pins.items()})
    pp=a.work/"protocol.json";write(pp,protocol);pins[pp]=sha(pp)
    model,losses=fit(roles["inner-fit"])
    wp=a.work/"weights.npz"
    np.savez(wp,**{k:v.detach().numpy() for k,v in model.state_dict().items()});pins[wp]=sha(wp)
    verify_pins(pins)
    lock=a.work/"selection-lock.json";write(lock,dict(protocol_sha256=pins[pp],weights_sha256=pins[wp]));pins[lock]=sha(lock)
    historical=read(prior)["observations"]
    metrics={};observations={}
    for pool,groups in (("c133",previous["inner-selection"]),("c154",roles["inner-selection"])):
        for domain in DOMAINS:
            classes=sorted((g for g in groups if g["domain"]==domain),key=lambda g:g["label"])
            rows=[r for g in classes for r in g["queries"]]
            q=vectors(model,[r["text"] for r in rows])
            gold=np.repeat(np.arange(len(classes)),PER_CLASS)
            for view in VIEWS:
                name=pool+":"+domain+":"+view
                c=vectors(model,[g["descriptions"][view] for g in classes])
                old=historical[name]
                require(len(old)==len(rows),"historical row count")
                result=[]
                for r,g,s,b in zip(rows,gold,q@c.T,old):
                    require(r["id"]==b["id"] and int(g)==b["gold"],"historical identity mismatch")
                    result.append(dict(id=r["id"],gold=int(g),direct=b["direct"],candidate=best(s)))
                metrics[name]=dict(total=len(result),direct=sum(r["direct"]==r["gold"] for r in result),candidate=sum(r["candidate"]==r["gold"] for r in result),
                                   rescued=sum(r["direct"]!=r["gold"] and r["candidate"]==r["gold"] for r in result),
                                   regressed=sum(r["direct"]==r["gold"] and r["candidate"]!=r["gold"] for r in result))
                observations[name]=result;print(name,metrics[name],flush=True)
    require(len(metrics)==8 and source_snapshot()==SNAPSHOT,"inventory/source drift");verify_pins(pins)
    delta=[(m["candidate"]-m["direct"])/m["total"] for m in metrics.values()]
    decision=dict(macro_delta=sum(delta)/8,worst_delta=min(delta),diagnostic_pass=min(delta)>=0 and sum(delta)/8>=.01,promotion_eligible=False)
    write(a.out,dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,source_snapshot=SNAPSHOT,
                     protocol=protocol,selection_lock_sha256=pins[lock],parameters=sum(p.numel() for p in model.parameters()),
                     weights_bytes=wp.stat().st_size,fit_queries=83*PER_CLASS,loss_first=losses[0],loss_last=losses[-1],
                     metrics=metrics,observations=observations,decision=decision,
                     limitations=["Gold-pair supervision only; no E5 distillation, original frozen weights or protected evaluation.",
                                  "Both selection pools previously exposed; reference is historical C159 direct lexical on identical rows.",
                                  "Float32 Python prototype, no Rust parity, OOS, acceptance, latency or gate credit."]))
    print(decision,flush=True)


if __name__=="__main__":
    main()

#!/usr/bin/env python3
"""Train explicit directed argument-predicate alignment instead of pooled roles.

UD supervision identifies observed edges, not logical truth. A corruption
changes an edge's structural identity, not the sentence's entailment label.
NLI supervision is separate. No main Decisions or external evaluation data.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import numpy as np
import torch
from torch import nn
from torch.nn import functional as F

from v9_9_3_train_role_relation_round54 import (
    ArcParser, Corpus, PairCorpus, ROOT, OUT, NLI, MANIFEST_SHA,
    NLI_MANIFEST, ROLE_FREEZE, checked, sha, metric,
)

PREVIOUS_SHA = "ce7db951c39eec1200b814c809ffd2e4584e43a3653f3605fb838d7bb0e64594"
ROLES = ("nsubj", "nsubj:pass", "obj", "iobj", "obl:agent", "csubj", "csubj:pass")
SEEDS = (101, 104)


class DirectedAlignment(nn.Module):
    def __init__(self, parser, labels):
        super().__init__()
        self.parser = parser
        self.roles = [labels[r] for r in ROLES]
        self.role = nn.Embedding(len(ROLES), 24)
        self.edge = nn.Sequential(nn.Linear(128*2+24, 96), nn.GELU(), nn.Linear(96, 64))
        self.token = nn.Linear(128, 64)
        self.compare = nn.Sequential(nn.Linear(128*4+64*4+6, 128),
                                     nn.GELU(), nn.Linear(128, 3))
        self.unmatched = nn.Parameter(torch.zeros(3))
        self.output = nn.Sequential(nn.Linear(3*4, 32), nn.GELU(), nn.Linear(32, 3))

    def encode(self, w, c, lang, mask):
        p = self.parser
        chars = p.char(c).sum(2)/(c!=0).sum(2, keepdim=True).clamp_min(1)
        words = p.word(w)
        if self.training:
            words = words.masked_fill((torch.rand(w.shape, device=w.device)<.12)[:,:,None], 0)
        x = p.drop(torch.cat((words, chars, p.language(lang)[:,None,:].expand(-1,w.size(1),-1)), -1))
        packed = nn.utils.rnn.pack_padded_sequence(x, mask.sum(1).cpu(), batch_first=True, enforce_sorted=False)
        h,_ = p.context(packed)
        h,_ = nn.utils.rnn.pad_packed_sequence(h, batch_first=True, total_length=w.size(1))
        d,g = p.dep(h),p.gov(h)
        score = (d@p.arc)@g.transpose(1,2)+p.root_bias(g).transpose(1,2)
        score = score.masked_fill(~mask[:,None,:], -1e4)
        score = score.masked_fill(torch.eye(w.size(1),device=w.device,dtype=torch.bool)[None], -1e4)
        heads = score.softmax(-1)
        parent = heads@h
        gov = heads@g
        labels = p.label(torch.cat((d,gov,d-gov,d*gov),-1)).softmax(-1)
        role = labels[:,:,self.roles]
        re = role@self.role.weight
        edges = self.edge(torch.cat((h,parent,re),-1))
        return h, edges, heads, role

    def align(self, a, b, wa, wb, ma, mb):
        ah, ae, ap, ar = a
        bh, be, bp, br = b
        # Direction matters: align argument identity AND its governor.
        lex = F.normalize(self.token(ah),dim=-1)@F.normalize(self.token(bh),dim=-1).transpose(1,2)
        graph = F.normalize(ae,dim=-1)@F.normalize(be,dim=-1).transpose(1,2)
        exact = (wa[:,:,None]==wb[:,None,:]) & (wa[:,:,None]>2)
        role = F.normalize(ar,dim=-1)@F.normalize(br,dim=-1).transpose(1,2)
        # Cross-document alignment of governor distributions. An argument
        # with the same word but different predicate receives distinct input.
        parent = ap@lex@bp.transpose(1,2)
        sim = (2*lex+2*graph+parent+role+exact.float()).masked_fill(~mb[:,None,:],-1e4)
        weights = sim.softmax(-1)
        h = weights@bh
        e = weights@be
        features = torch.stack(((weights*lex).sum(-1),(weights*graph).sum(-1),
            (weights*parent).sum(-1),(weights*role).sum(-1),
            (weights*exact.float()).sum(-1),weights.max(-1).values),-1)
        out = self.compare(torch.cat((ah,h,ah-h,ah*h,ae,e,ae-e,ae*e,features),-1))
        valid = ma[:,:,None]
        mean = (out*valid).sum(1)/valid.sum(1).clamp_min(1)
        # Universal hypothesis coverage is distinct from strong local support.
        weakest = out.masked_fill(~valid,1e4).min(1).values
        return torch.cat((mean,weakest),-1), weights

    def forward(self,w,c,lang,mask,return_alignment=False):
        a = self.encode(w[:,0],c[:,0],lang,mask[:,0])
        b = self.encode(w[:,1],c[:,1],lang,mask[:,1])
        ma,mb=mask[:,0].clone(),mask[:,1].clone()
        ma[:,0]=False; mb[:,0]=False
        ab,aw=self.align(a,b,w[:,0],w[:,1],ma,mb)
        ba,bw=self.align(b,a,w[:,1],w[:,0],mb,ma)
        logits=self.output(torch.cat((ab,ba),-1))
        return (logits,bw) if return_alignment else logits

    def contrast(self,w,c,lang,mask,heads,labels):
        h,_,_,_=self.encode(w,c,lang,mask)
        role_ids=torch.tensor(self.roles,device=w.device)
        roles=labels[:,:,None]==role_ids
        active=roles.any(-1)&(heads>0)&mask
        if not active.any():
            return h.sum()*0
        idx,dep=active.nonzero(as_tuple=True)
        gov=heads[idx,dep]
        role=roles[idx,dep].long().argmax(-1)
        arg=h[idx,dep]; parent=h[idx,gov]
        # Positive pair is invariant under independent representation dropout.
        def embed(a,b,r):
            return F.normalize(self.edge(torch.cat((a,b,self.role(r)),-1)),dim=-1)
        query=embed(F.dropout(arg,.1,self.training),F.dropout(parent,.1,self.training),role)
        pos=embed(F.dropout(arg,.1,self.training),F.dropout(parent,.1,self.training),role)
        # Same words but inverted direction and a different edge type are
        # structural negatives. Do not fabricate contradiction NLI labels.
        rev=embed(parent,arg,role)
        different=embed(arg,parent,(role+1)%len(self.roles))
        other=(query@pos.T)/.12
        # Avoid cross-example negatives where the graph may be equivalent.
        same_sentence=idx[:,None]==idx[None,:]
        different_edge=(dep[:,None]!=dep[None,:]) | (gov[:,None]!=gov[None,:])
        other=other.masked_fill(~(same_sentence & different_edge),-1e4)
        logits=torch.cat(((query*pos).sum(-1)[:,None]/.12,
                          (query*rev).sum(-1)[:,None]/.12,
                          (query*different).sum(-1)[:,None]/.12,other),-1)
        return F.cross_entropy(logits,torch.zeros(len(dep),device=w.device,dtype=torch.long))


def fit(model,train,syntax,device,seed,steps):
    model.to(device)
    opt=torch.optim.AdamW(model.parameters(),lr=.001,weight_decay=.02)
    rng=np.random.default_rng(seed)
    strata=[torch.where(train.eligible&(train.lang==lang)&(train.gold==gold))[0].numpy()
            for lang in range(2) for gold in range(3)]
    for step in range(steps):
        model.train()
        ix=torch.tensor(np.concatenate([rng.choice(b,8,replace=len(b)<8) for b in strata]))
        w,c,lang,mask,y,_=train.batch(ix,device)
        loss=F.cross_entropy(model(w,c,lang,mask),y)
        ui=torch.tensor(rng.choice(len(syntax.rows),32,replace=False))
        uw,uc,ul,um,uh,ur,up=syntax.batch(ui,device)
        arc,rel,pos=model.parser(uw,uc,ul,um,uh)
        syntax_loss=F.cross_entropy(arc.transpose(1,2),uh)+F.cross_entropy(rel.transpose(1,2),ur)+.3*F.cross_entropy(pos.transpose(1,2),up)
        contrast=model.contrast(uw,uc,ul,um,uh,ur)
        opt.zero_grad()
        (loss+.35*syntax_loss+.5*contrast).backward()
        nn.utils.clip_grad_norm_(model.parameters(),2.)
        opt.step()
        if (step+1)%50==0:
            print(seed,step+1,round(float(loss.detach()),4),round(float(contrast.detach()),4),flush=True)
    return model.cpu()


@torch.no_grad()
def infer(model,data,device):
    model.to(device).eval()
    probs=[None]*len(data.rows); proposals=[None]*len(data.rows)
    indices=torch.where(data.eligible)[0]
    for start in range(0,len(indices),32):
        ix=indices[start:start+32]
        w,c,lang,mask,_,_=data.batch(ix,device)
        logits,align=model(w,c,lang,mask,True)
        scores=logits.softmax(-1).cpu().tolist()
        values,locations=align.max(-1)
        for j,i in enumerate(ix.tolist()):
            probs[i]=scores[j]
            n=int(mask[j,1].sum())
            proposals[i]=[dict(claim_token=k-1,source_token=int(locations[j,k])-1,
                              alignment=float(values[j,k])) for k in range(1,n)]
    model.cpu()
    return probs,proposals


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--steps",type=int,default=300)
    args=p.parse_args()
    if not 50<=args.steps<=800:raise ValueError("Invalid budget")
    torch.set_num_threads(4)
    device="cuda" if torch.cuda.is_available() else "cpu"
    ud=json.loads(checked(OUT/"manifest.json",MANIFEST_SHA))
    nli=json.loads(checked(NLI/"manifest.json",NLI_MANIFEST))
    role_dir=ROOT/"target/round51/role-heads"
    frozen=json.loads(checked(role_dir/"frozen.json",ROLE_FREEZE))
    mapping=json.loads(checked(role_dir/"mapping.json",frozen["mapping_sha256"]))
    weight=role_dir/f"seed-{frozen['selected']}.pt"
    checked(weight,frozen["weights"][frozen["selected"]])
    prior=json.loads(checked(ROOT/"target/round54/role-relation/results.json",PREVIOUS_SHA))
    def rows(path,digest):return [json.loads(x) for x in checked(path,digest).splitlines()]
    training=rows(NLI/"nli_train.jsonl",nli["artifacts"]["nli_train"]["sha256"])
    devrows=rows(NLI/"nli_dev.jsonl",nli["artifacts"]["nli_dev"]["sha256"])
    if [(r["id"],r["gold"]) for r in devrows]!=[(r["id"],r["gold"]) for r in prior["observations"]]:
        raise ValueError("Baseline row mismatch")
    base=[r["probabilities"]["native"] for r in prior["observations"]]
    syntaxrows=[]
    for lang in ("en","pt"):
        items=rows(OUT/f"{lang}-train.jsonl",ud["partitions"][lang+"_train"]["sha256"])
        withheld=set(ud["partitions"][lang+"_withheld_lemmas"])
        if any(withheld.intersection(r["verb_lemmas"]) for r in items):raise ValueError("Reserved UD lemma")
        syntaxrows.extend(items)
    syntax=Corpus(syntaxrows,mapping["vocab"],mapping["labels"],mapping["pos"])
    train=PairCorpus(training,mapping["vocab"]); dev=PairCorpus(devrows,mapping["vocab"])
    output=ROOT/"target/round56/directed-alignment"
    output.mkdir(parents=True,exist_ok=False)
    metrics={};weights={};predictions={}
    for seed in SEEDS:
        torch.manual_seed(seed)
        if torch.cuda.is_available():torch.cuda.manual_seed_all(seed)
        parser=ArcParser(len(mapping["vocab"])+3,len(mapping["labels"]),len(mapping["pos"]))
        parser.load_state_dict(torch.load(weight,map_location="cpu",weights_only=True))
        model=fit(DirectedAlignment(parser,mapping["labels"]),train,syntax,device,seed,args.steps)
        probs,proposals=infer(model,dev,device)
        key=str(seed)
        metrics[key]=metric(devrows,probs,base)
        metrics[key]["relative_to_round54_101"]=metric(devrows,probs,[r["probabilities"]["101"] for r in prior["observations"]])
        predictions[key]=[dict(id=r["id"],gold=r["gold"],probabilities=probs[i],alignment=proposals[i]) for i,r in enumerate(devrows)]
        dest=output/f"seed-{seed}.pt";torch.save(model.state_dict(),dest);weights[key]=sha(dest.read_bytes())
        print(key,metrics[key],flush=True)
    eligible=[k for k,m in metrics.items() if m["regressed"]==0 and m["recovered"]>0 and m["relative_to_round54_101"]["regressed"]==0]
    report=dict(development_only=True,external_read=False,promotion_eligible=False,selected=max(eligible,key=lambda k:metrics[k]["correct"]) if eligible else None,
        source_sha256=sha(Path(__file__).read_bytes()),previous_sha256=PREVIOUS_SHA,ud_manifest_sha256=MANIFEST_SHA,
        nli_manifest_sha256=NLI_MANIFEST,init_sha256=frozen["weights"][frozen["selected"]],mapping_sha256=frozen["mapping_sha256"],
        steps=args.steps,seeds=SEEDS,device=device,syntax_rows=len(syntaxrows),nli_train_rows=len(training),metrics=metrics,
        native=metric(devrows,base,base),weights=weights,observations=predictions,
        limitations=["Previously exposed NLI development; no independent qualification.",
        "UD heldout lemmas excluded from UD fitting only; separate NLI corpus may contain them.",
        "Token alignments are unverified proposals, not entailment proofs."])
    dest=output/"results.json"
    with dest.open("x",encoding="utf-8") as f:json.dump(report,f,ensure_ascii=False,sort_keys=True)
    print("result",report["selected"],sha(dest.read_bytes()),flush=True)

if __name__=="__main__":main()

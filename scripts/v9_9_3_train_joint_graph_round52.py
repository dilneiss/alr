#!/usr/bin/env python3
"""Round 52: joint predicate-argument graph learning on frozen UD train/dev.

Every labeled role arc competes with other heads, other roles and an explicit
no-role class. The round-51 official test is deliberately not opened.
"""
from __future__ import annotations
import argparse
import collections
import json
import math
from pathlib import Path

import numpy as np
import torch
from torch import nn
from torch.nn import functional as F

from v9_9_3_train_ud_role_parser_round51 import (
    ArcParser, Corpus, OUT, ROOT, MANIFEST_SHA, SEEDS, checked, batches, metric, sha,
)
from v9_9_3_prepare_ud_roles_round51 import SOURCES, ROLE_LABELS

FROZEN_51="989bb8807b07b5969c79a0a90f43c04c6ae5df5803bd715152061e287c0d463e"
ROLES=sorted(ROLE_LABELS)


class JointGraph(ArcParser):
    def __init__(self,vocab,labels,pos):
        super().__init__(vocab,labels,pos)
        self.role_matrix=nn.Parameter(torch.empty(len(ROLES),64,64))
        nn.init.xavier_uniform_(self.role_matrix)
        self.role_dep=nn.Linear(64,len(ROLES))
        self.role_head=nn.Linear(64,len(ROLES))
        self.none=nn.Linear(128,1)

    def forward(self,w,c,language,mask,heads=None):
        chars=self.char(c).sum(2)/(c!=0).sum(2,keepdim=True).clamp_min(1)
        lang=self.language(language)[:,None,:].expand(-1,w.size(1),-1)
        words=self.word(w)
        if self.training:
            words=words.masked_fill((torch.rand(w.shape,device=w.device)<.12)[:,:,None],0)
        x=self.drop(torch.cat((words,chars,lang),-1))
        packed=nn.utils.rnn.pack_padded_sequence(x,mask.sum(1).cpu(),batch_first=True,enforce_sorted=False)
        h,_=self.context(packed)
        h,_=nn.utils.rnn.pad_packed_sequence(h,batch_first=True,total_length=w.size(1))
        d,g=self.dep(h),self.gov(h)
        invalid=~mask[:,None,:] | torch.eye(w.size(1),device=w.device,dtype=torch.bool)[None]
        arc=((d@self.arc)@g.transpose(1,2)+self.root_bias(g).transpose(1,2)).masked_fill(invalid,-1e4)
        # Relation-specific bilinear edges preserve direction. A separate
        # none logit competes with all valid head-role pairs.
        pairs=torch.einsum("bnd,rde,bme->bnmr",d,self.role_matrix,g)/math.sqrt(64)
        pairs=pairs+self.role_dep(d)[:,:,None,:]+self.role_head(g)[:,None,:,:]
        invalid_roles=invalid.clone()
        invalid_roles[:,:,0]=True
        pairs=pairs.masked_fill(invalid_roles[:,:,:,None],-1e4)
        graph=torch.cat((self.none(h),pairs.flatten(2)),dim=-1)
        chosen=arc.argmax(-1) if heads is None else heads.clamp_min(0)
        parent=g.gather(1,chosen[:,:,None].expand(-1,-1,g.size(-1)))
        label=self.label(torch.cat((d,parent,d-parent,d*parent),-1))
        return arc,label,self.pos(h),graph


def fit(data,model,device,seed,epochs,batch,labelmap):
    model.to(device)
    opt=torch.optim.AdamW(model.parameters(),lr=.002,weight_decay=.01)
    role_lookup=torch.full((len(labelmap),),-1,dtype=torch.long,device=device)
    for i,role in enumerate(ROLES):
        if role in labelmap:role_lookup[labelmap[role]]=i
    for epoch in range(epochs):
        model.train()
        total=[]
        for ix in batches(data,seed+epoch,batch):
            w,c,lang,mask,head,label,pos=data.batch(ix,device)
            arc,rel,tag,graph=model(w,c,lang,mask,head)
            loss=F.cross_entropy(arc.transpose(1,2),head)+F.cross_entropy(rel.transpose(1,2),label)+.3*F.cross_entropy(tag.transpose(1,2),pos)
            rid=role_lookup[label.clamp_min(0)]
            valid=head>=0
            positive=valid & (rid>=0) & (head>0)
            negative=valid & ~positive
            target=1+head*len(ROLES)+rid
            if positive.any():loss=loss+F.cross_entropy(graph[positive],target[positive])
            if negative.any():loss=loss+F.cross_entropy(graph[negative],torch.zeros(int(negative.sum()),dtype=torch.long,device=device))
            opt.zero_grad();loss.backward()
            nn.utils.clip_grad_norm_(model.parameters(),2.)
            opt.step();total.append(float(loss.detach()))
        print("epoch",seed,epoch+1,round(sum(total)/len(total),4),flush=True)
    return model.cpu()


@torch.no_grad()
def evaluate(data,model,labels,device,batch):
    model.to(device).eval()
    names={v:k for k,v in labels.items()}
    nonroles=torch.tensor([i for i,n in names.items() if n not in ROLE_LABELS],device=device)
    out=[]
    for start in range(0,len(data.rows),batch):
        ix=slice(start,start+batch)
        w,c,lang,mask,_,_,_=data.batch(ix,device)
        arc,rel,_,graph=model(w,c,lang,mask)
        best=graph.argmax(-1)
        heads=arc.argmax(-1)
        labels_out=nonroles[rel.index_select(-1,nonroles).argmax(-1)]
        rolepred=best>0
        heads=torch.where(rolepred,(best-1)//len(ROLES),heads)
        heads=heads.cpu().tolist()
        best=best.cpu().tolist()
        labels_out=labels_out.cpu().tolist()
        for i,r in enumerate(data.rows[ix]):
            n=len(r["forms"])
            kinds=[ROLES[(k-1)%len(ROLES)] if k>0 else names.get(j,"UNKNOWN") for k,j in zip(best[i][1:n+1],labels_out[i][1:n+1])]
            out.append(dict(id=r["id"],language=r["language"],forms=r["forms"],lemmas=r["lemmas"],
                gold_heads=r["heads"],gold_labels=r["labels"],heads=heads[i][1:n+1],labels=kinds))
    model.cpu()
    return out


def retention(old,new):
    if [r["id"] for r in old]!=[r["id"] for r in new]:raise ValueError("Inventory mismatch")
    losses=[];gains=[]
    for a,b in zip(old,new,strict=True):
        if a["gold_heads"]!=b["gold_heads"] or a["gold_labels"]!=b["gold_labels"]:raise ValueError("Gold mismatch")
        for i,(h,l) in enumerate(zip(a["gold_heads"],a["gold_labels"],strict=True)):
            if l not in ROLE_LABELS:continue
            before=a["heads"][i]==h and a["labels"][i]==l
            after=b["heads"][i]==h and b["labels"][i]==l
            row=dict(id=a["id"],token=i+1,role=l,head=h,before=[a["heads"][i],a["labels"][i]],after=[b["heads"][i],b["labels"][i]])
            if before and not after:losses.append(row)
            if after and not before:gains.append(row)
    return dict(recovered=len(gains),regressed=len(losses),gains=gains,losses=losses)


def main():
    p=argparse.ArgumentParser()
    p.add_argument("--epochs",type=int,default=4)
    p.add_argument("--batch",type=int,default=48)
    p.add_argument("--device",choices=("auto","cpu","cuda"),default="auto")
    args=p.parse_args()
    if not 1<=args.epochs<=12 or not 8<=args.batch<=96:raise ValueError("Invalid training budget")
    torch.set_num_threads(4)
    device=("cuda" if torch.cuda.is_available() else "cpu") if args.device=="auto" else args.device
    manifest=json.loads(checked(OUT/"manifest.json",MANIFEST_SHA))
    previous=ROOT/"target/round51/role-heads"
    frozen=json.loads(checked(previous/"frozen.json",FROZEN_51))
    mapping=json.loads(checked(previous/"mapping.json",frozen["mapping_sha256"]))
    old_path=previous/"observations.json"
    old_data=json.loads(old_path.read_bytes())[frozen["selected"]]
    data={}
    for lang in SOURCES:
        for part in ("train","dev_seen","dev_unseen"):
            name=lang+"_"+part
            rows=[json.loads(x) for x in checked(OUT/f"{lang}-{part}.jsonl",manifest["partitions"][name]["sha256"]).splitlines()]
            data[name]=rows
    train=Corpus(data["en_train"]+data["pt_train"],mapping["vocab"],mapping["labels"],mapping["pos"])
    dev={k:Corpus(v,mapping["vocab"],mapping["labels"],mapping["pos"]) for k,v in data.items() if "dev" in k}
    out=ROOT/"target/round52/joint-graph"
    out.mkdir(parents=True,exist_ok=False)
    metrics={};observations={};paired={};weights={}
    for seed in SEEDS:
        torch.manual_seed(seed)
        if torch.cuda.is_available():torch.cuda.manual_seed_all(seed)
        model=fit(train,JointGraph(len(mapping["vocab"])+3,len(mapping["labels"]),len(mapping["pos"])),device,seed,args.epochs,args.batch,mapping["labels"])
        key=str(seed);metrics[key]={};observations[key]={};paired[key]={}
        for name,part in dev.items():
            obs=evaluate(part,model,mapping["labels"],device,args.batch)
            metrics[key][name]=metric(obs,set(manifest["partitions"][name[:2]+"_withheld_lemmas"]))
            observations[key][name]=obs
            paired[key][name]=retention(old_data[name],obs)
            print(key,name,"F1",metrics[key][name]["role_f1"],"unseen recall",metrics[key][name]["unseen_head_recall"],"recovered",paired[key][name]["recovered"],"lost",paired[key][name]["regressed"],flush=True)
        wp=out/f"seed-{seed}.pt";torch.save(model.state_dict(),wp);weights[key]=sha(wp.read_bytes())
    eligible=[k for k in metrics if all(paired[k][s]["regressed"]==0 and metrics[k][s]["role_f1"]>=frozen["metrics"][frozen["selected"]][s]["role_f1"] for s in dev)]
    selected=max(eligible,key=lambda k:sum(metrics[k][s]["role_f1"] for s in dev)) if eligible else None
    result=dict(source_sha256=sha(Path(__file__).read_bytes()),inventory_sha256=MANIFEST_SHA,
        previous_frozen_sha256=FROZEN_51,previous_observations_sha256=sha(old_path.read_bytes()),
        weights=weights,metrics=metrics,paired=paired,observations=observations,
        development_only=True,official_test_read=False,promotion_eligible=False,
        selection="No loss of correct role arcs in any dev split and no decrease in role F1; otherwise no external selection",
        selected=selected,epochs=args.epochs,batch=args.batch,device=device,seeds=SEEDS,
        limitations=["Gold tokenization, syntactic roles only; no semantic qualification or runtime activation."])
    rp=out/"results.json"
    with rp.open("x",encoding="utf-8") as f:json.dump(result,f,ensure_ascii=False,sort_keys=True)
    print("results",selected,sha(rp.read_bytes()),flush=True)
if __name__=="__main__":main()

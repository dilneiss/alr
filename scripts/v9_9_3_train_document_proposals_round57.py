#!/usr/bin/env python3
"""Raw-token, multi-window relational proof proposal learning.

Train on human NLI and document annotations, never on Decisions gold.
A gold span is retrieval supervision, not a local assertion of truth.
Document labels supervise the complete source only. Alternative rationale
sets remain separate. Every proposed window has original UTF-8 offsets.
"""
from __future__ import annotations
import argparse
import collections
import hashlib
import json
import re
from pathlib import Path
import numpy as np
import torch
from torch import nn
from torch.nn import functional as F

from v9_9_3_train_role_relation_round54 import (
    ArcParser, ROOT, OUT, NLI, MANIFEST_SHA, NLI_MANIFEST, ROLE_FREEZE,
    checked, sha, grams, MAX_GRAMS,
)
from v9_9_3_train_directed_alignment_round56 import DirectedAlignment
from v9_9_3_train_evidence_set_round46 import rationale_sets, complete_set

CONTRACT = ROOT/"target/round48/contractnli"
CONTRACT_SHA = "2052a49231e9a2c4186aeba992d1148878dec14f35f745f821ce7bde1a00523d"
DOC = ROOT/"target/round45/document"
DOC_SHA = "5cc73f54b668813365e65538f5b86372613252340df21d77d764526f63e6e113"
PREV_CONTRACT = "6dabba54bbda621c723d8b7cc8447468327a02d3fcef762f11c5278b49f5b2a2"
PREV_DOC = "09e608442f4e07169394f9596c6f9cb9c696040730ebed0aa4b076cf855d2b7e"
MAX_TOKENS=64
MAX_WINDOWS=128
STRIDE=48
SEEDS=(101,104)


def tokens(text):
    offsets=[0]
    for ch in text: offsets.append(offsets[-1]+len(ch.encode("utf-8")))
    return [(m.group(),offsets[m.start()],offsets[m.end()]) for m in re.finditer(r"\w+|[^\w\s]",text)]


def windows(ts):
    out=[]
    for i in range(0,len(ts),STRIDE):
        out.append(ts[i:i+MAX_TOKENS])
        if i+MAX_TOKENS>=len(ts):break
        if len(out)==MAX_WINDOWS:return out,False
    return out,bool(out)


class Dataset:
    def __init__(self,rows,vocab,alternatives):
        self.rows=rows; self.vocab=vocab;self.alternatives=alternatives
        self.prepared=[]
        memo={}
        def encode(ts):
            words=[t[0].casefold() for t in ts]
            w=torch.tensor([2]+[vocab.get(s,1) for s in words],dtype=torch.long)
            ch=torch.tensor([[0]*MAX_GRAMS]+[memo.setdefault(s,grams(s)) for s in words],dtype=torch.long)
            return w,ch
        for row in rows:
            doc= row.get("document",row.get("records",[""])[0])
            ts=tokens(doc); qs=tokens(row["claim"])
            ws,complete=windows(ts)
            if not ws or not qs:raise ValueError("Empty document or claim")
            eligible=complete and len(qs)<=MAX_TOKENS
            spans=[(w[0][1],w[-1][2]) for w in ws]
            label=row.get("gold",{"Entailment":0,"NotMentioned":1,"Contradiction":2,"SUPPORT":0,"CONTRADICT":2}.get(row.get("relation"),-1))
            self.prepared.append(dict(q=encode(qs[:MAX_TOKENS]),w=[encode(w) for w in ws],ranges=spans,
                eligible=eligible,language=int(row["language"] in ("pt-BR","pt")),label=label,
                alternatives=alternatives.get(row["id"],[])))
        print("data",len(rows),"eligible",sum(x["eligible"] for x in self.prepared),"windows",sum(len(x["w"]) for x in self.prepared),flush=True)

    def batch(self,i,device):
        x=self.prepared[i]; sequences=[x["q"]]+x["w"]
        n=len(sequences);length=max(len(w) for w,_ in sequences)
        words=torch.zeros(n,length,dtype=torch.long); chars=torch.zeros(n,length,MAX_GRAMS,dtype=torch.long)
        mask=torch.zeros(n,length,dtype=torch.bool)
        for j,(w,ch) in enumerate(sequences):
            words[j,:len(w)]=w;chars[j,:len(w)]=ch;mask[j,:len(w)]=True
        return words.to(device),chars.to(device),torch.full((n,),x["language"],dtype=torch.long,device=device),mask.to(device)


class DocumentRelation(nn.Module):
    def __init__(self,parser,labels):
        super().__init__()
        # Reuse only the syntax-initialized encoder; train a new joint
        # document representation, not a residual on the frozen ALR prior.
        self.graph=DirectedAlignment(parser,labels)
        self.q=nn.Linear(128+64,64)
        self.k=nn.Linear(128+64,64)
        self.value=nn.Linear(128+64,64)
        self.compare=nn.Sequential(nn.Linear(64*4+3,96),nn.GELU(),nn.Linear(96,48))
        self.evidence=nn.Linear(48,1)
        self.coverage=nn.Linear(48,1)
        self.relation=nn.Sequential(nn.Linear(48*3,96),nn.GELU(),nn.Linear(96,3))

    def forward(self,words,chars,lang,mask):
        h,e,_,_=self.graph.encode(words,chars,lang,mask)
        raw=torch.cat((h,e),-1)
        q=self.q(raw[0,1:]);k=self.k(raw[1:,1:]);v=self.value(raw[1:,1:])
        qm=mask[0,1:];wm=mask[1:,1:]
        sim=torch.einsum("qd,wtd->wqt",F.normalize(q,dim=-1),F.normalize(k,dim=-1))
        exact=(words[0,1:][None,:,None]==words[1:,1:][:,None,:])&(words[0,1:][None,:,None]>2)
        weights=(4*sim+2*exact.float()).masked_fill(~wm[:,None,:],-1e4).softmax(-1)
        selected=weights@v
        query=q[None].expand_as(selected)
        f=torch.stack(((weights*sim).sum(-1),(weights*exact.float()).sum(-1),weights.max(-1).values),-1)
        local=self.compare(torch.cat((query,selected,query-selected,query*selected,f),-1))
        # For each claim token a different source window may be needed.
        # No one window is assumed to contain the whole proposition.
        ev=self.evidence(local).squeeze(-1)
        win_score=(ev*qm[None]).sum(1)/qm.sum().clamp_min(1)
        coverage=self.coverage(local).squeeze(-1)
        source_weight=(coverage+win_score[:,None]).softmax(0)
        combined=(source_weight[:,:,None]*local).sum(0)
        # Keep low-coverage obligations and strongest conflicting signals
        # visible, rather than collapsing document semantics into a mean.
        valid=combined[qm]
        strongest=local[:,qm,:].amax(dim=(0,1))
        logits=self.relation(torch.cat((valid.mean(0),valid.amin(0),strongest),-1))
        # Explicit per-claim source token proposals; no hard relation labels
        # are assigned to these windows by this forward pass.
        return logits,win_score,source_weight,weights,qm


def evidence_loss(scores, ranges, alternatives):
    if not alternatives:return scores.sum()*0
    probs=scores.softmax(0)
    losses=[]
    for group in alternatives:
        parts=[]
        for a,b in group:
            overlaps=torch.tensor([max(0,min(b,y)-max(a,x))/(b-a) for x,y in ranges],device=scores.device)
            if overlaps.max()>0:
                parts.append(-torch.log((probs*overlaps).sum().clamp_min(1e-8)))
        if len(parts)==len(group) and parts:losses.append(torch.stack(parts).mean())
    # At least one annotated alternative, not every alternative, suffices.
    return torch.stack(losses).min() if losses else scores.sum()*0


def fit(model,datasets,seed,steps,device):
    rng=np.random.default_rng(seed);model.to(device)
    opt=torch.optim.AdamW(model.parameters(),lr=.0008,weight_decay=.02)
    buckets=[]
    for data in datasets:
        by=collections.defaultdict(list)
        for i,x in enumerate(data.prepared):
            if x["eligible"]:by[(x["language"],x["label"])].append(i)
        buckets.append(list(by.values()))
    for step in range(steps):
        model.train(); opt.zero_grad()
        total=0
        # Three distinct human-supervised corpora in every optimizer step.
        # NLI has one source window and no artificial rationale label.
        for data,groups in zip(datasets,buckets,strict=True):
            group=groups[int(rng.integers(len(groups)))]
            i=int(rng.choice(group));x=data.prepared[i]
            z,ev,*_=model(*data.batch(i,device))
            loss=evidence_loss(ev,x["ranges"],x["alternatives"])
            if x["label"]>=0:
                loss=loss+F.cross_entropy(z[None],torch.tensor([x["label"]],device=device))
            loss.backward()
            total+=float(loss.detach())
        nn.utils.clip_grad_norm_(model.parameters(),1.5); opt.step()
        if (step+1)%50==0:print("step",seed,step+1,"loss",round(total,4),flush=True)
    return model.cpu()


@torch.no_grad()
def evaluate(model,data,device,k):
    model.to(device).eval()
    result=[]
    for i,(row,x) in enumerate(zip(data.rows,data.prepared,strict=True)):
        pred=None;probs=[];rank=[];proposals=[]
        if x["eligible"]:
            z,ev,source,token,qm=model(*data.batch(i,device))
            probs=z.softmax(-1).cpu().tolist();pred=int(z.argmax())
            rank=ev.argsort(descending=True,stable=True)[:k].cpu().tolist()
            qs=tokens(row["claim"])
            ds=tokens(row.get("document",row.get("records",[""])[0]))
            bestwin=source.argmax(0)
            for j in range(int(qm.sum())):
                w=int(bestwin[j]);t=int(token[w,j].argmax());idx=w*STRIDE+t
                if idx>=len(ds):raise ValueError("Alignment outside original source")
                proposals.append(dict(claim=list(qs[j][1:]),source=list(ds[idx][1:]),weight=float(source[w,j])))
        selected=[x["ranges"][w] for w in rank]
        coverage=bool(x["eligible"] and x["alternatives"] and complete_set(selected,x["alternatives"]))
        result.append(dict(id=row["id"],gold=x["label"],predicted=pred,probabilities=probs,
            complete=x["eligible"],correct=pred==x["label"] and x["label"]>=0,
            coverage=coverage,joint_correct=coverage and pred==x["label"] and x["label"]>=0,
            selected_ranges=selected,window_count=len(x["ranges"]),alignment=proposals,
            document_sha256=sha(row.get("document",row.get("records",[""])[0]).encode()),
            claim_sha256=sha(row["claim"].encode())))
    model.cpu()
    return result


def paired(rows,base,document):
    if [r["id"] for r in rows]!=[r["id"] for r in base]:raise ValueError("Inventory mismatch")
    if document=="contract":
        b=[dict(correct=r["correct"],coverage=r["all_spans"],joint_correct=r["joint_correct"]) for r in base]
    else:
        b=[dict(correct=False,coverage=r["coverage"],joint_correct=r["joint_correct"]) for r in base]
    return dict(n=len(rows),complete=sum(r["complete"] for r in rows),correct=sum(r["correct"] for r in rows),
        coverage=sum(r["coverage"] for r in rows),joint_correct=sum(r["joint_correct"] for r in rows),
        recovered=sum(r["correct"] and not p["correct"] for r,p in zip(rows,b)),
        regressed=sum(p["correct"] and not r["correct"] for r,p in zip(rows,b)),
        coverage_regressed=sum(p["coverage"] and not r["coverage"] for r,p in zip(rows,b)),
        joint_regressed=sum(p["joint_correct"] and not r["joint_correct"] for r,p in zip(rows,b)),
        confusion=[[sum(r["gold"]==g and r["predicted"]==p for r in rows) for p in (0,1,2,None)] for g in (0,1,2)])


def main():
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument("--steps",type=int,default=300);a=parser.parse_args()
    if not 50<=a.steps<=1000:raise ValueError("Invalid budget")
    torch.set_num_threads(4);device="cuda" if torch.cuda.is_available() else "cpu"
    ud=json.loads(checked(OUT/"manifest.json",MANIFEST_SHA))
    role_dir=ROOT/"target/round51/role-heads";frozen=json.loads(checked(role_dir/"frozen.json",ROLE_FREEZE))
    mapping=json.loads(checked(role_dir/"mapping.json",frozen["mapping_sha256"]))
    weight=role_dir/f"seed-{frozen['selected']}.pt";checked(weight,frozen["weights"][frozen["selected"]])
    contract=json.loads(checked(CONTRACT/"manifest.json",CONTRACT_SHA))
    docs=json.loads(checked(DOC/"manifest.json",DOC_SHA))
    nli=json.loads(checked(NLI/"manifest.json",NLI_MANIFEST))
    archive=DOC/"scifact.tar.gz";checked(archive,docs["sources"]["scifact"]["sha256"])
    oldc=json.loads(checked(ROOT/"target/round49/direct-relation/results.json",PREV_CONTRACT))
    oldd=json.loads(checked(ROOT/"target/round46/evidence-set/results.json",PREV_DOC))
    data={}
    for name,root,manifest in [("contract",CONTRACT,contract),("document",DOC,docs),("nli",NLI,nli)]:
        for split in ("train","dev") if name!="nli" else ("train",):
            key=f"nli_{split}" if name=="nli" else split
            rows=[json.loads(l) for l in checked(root/(key+".jsonl"),manifest["artifacts"][key]["sha256"]).splitlines()]
            if name=="contract":
                alt={r["id"]:[r["spans"]] if r["spans"] else [] for r in rows}
            elif name=="document":
                alt=rationale_sets(rows,archive)
            else:alt={}
            data[(name,split)]=Dataset(rows,mapping["vocab"],alt)
    # Explicit exact cross-corpus text exclusion. Existing per-source splits
    # are frozen and not changed here; report any overlap before fitting.
    def pair_key(r):
        return (" ".join(r["claim"].casefold().split())," ".join(r.get("document",r.get("records",[""])[0]).casefold().split()))
    train_keys={pair_key(r) for (n,s),d in data.items() if s=="train" for r in d.rows}
    if any(pair_key(r) in train_keys for (n,s),d in data.items() if s=="dev" for r in d.rows):raise ValueError("Cross-corpus exact pair overlap")
    out=ROOT/"target/round57/document-proposals";out.mkdir(parents=True,exist_ok=False)
    metrics={};weights={}
    for seed in SEEDS:
        torch.manual_seed(seed)
        if torch.cuda.is_available():torch.cuda.manual_seed_all(seed)
        arc=ArcParser(len(mapping["vocab"])+3,len(mapping["labels"]),len(mapping["pos"]))
        arc.load_state_dict(torch.load(weight,map_location="cpu",weights_only=True))
        model=fit(DocumentRelation(arc,mapping["labels"]),[data[(n,"train")] for n in ("contract","document","nli")],seed,a.steps,device)
        key=str(seed);metrics[key]={}
        for name,k,old in [("contract",6,oldc),("document",3,oldd)]:
            obs=evaluate(model,data[(name,"dev")],device,k)
            base=old["observations"]["native"]
            metrics[key][name]=paired(obs,base,name)
            path=out/f"{name}-{seed}-observations.json"
            with path.open("x",encoding="utf8") as f:json.dump(obs,f,ensure_ascii=False,sort_keys=True)
            metrics[key][name]["observations_sha256"]=sha(path.read_bytes())
            print(seed,name,metrics[key][name],flush=True)
        p=out/f"seed-{seed}.pt";torch.save(model.state_dict(),p);weights[key]=sha(p.read_bytes())
    eligible=[s for s,v in metrics.items() if v["contract"]["regressed"]==0 and
              all(m["coverage_regressed"]==0 and m["joint_regressed"]==0 for m in v.values())
              and all(v["contract"]["confusion"][i][i]>0 for i in range(3))]
    report=dict(development_only=True,promotion_eligible=False,external_read=False,selected=max(eligible,key=lambda s:metrics[s]["contract"]["correct"]) if eligible else None,
        source_sha256=sha(Path(__file__).read_bytes()),contract_manifest_sha256=CONTRACT_SHA,document_manifest_sha256=DOC_SHA,
        nli_manifest_sha256=NLI_MANIFEST,ud_manifest_sha256=MANIFEST_SHA,previous_contract_sha256=PREV_CONTRACT,
        previous_document_sha256=PREV_DOC,init_sha256=frozen["weights"][frozen["selected"]],mapping_sha256=frozen["mapping_sha256"],
        device=device,steps=a.steps,seeds=SEEDS,metrics=metrics,weights=weights,
        limitations=["Development-only; prior exposed human-annotated datasets.",
          "Different window boundaries from native comparator, equal window count but not exact equal token budget.",
          "Alignment and rationale coverage are proposals, not verified logical entailment.",
          "The UD initialization preserves its own heldout families; NLI/documents may contain those verbs."])
    p=out/"results.json"
    with p.open("x",encoding="utf8") as f:json.dump(report,f,ensure_ascii=False,sort_keys=True)
    print("results",report["selected"],sha(p.read_bytes()),flush=True)

if __name__=="__main__":main()

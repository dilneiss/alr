"""C161: expanded clean corpus and fixed-budget C160 replication.

No teacher, frozen weights, new classes, protected query files, or tuning
on the previously exposed development pools.
"""
from __future__ import annotations

import argparse
import json
from collections import defaultdict
from pathlib import Path

import numpy as np
import torch

from v9_9_3_subword_context_c160 import Encoder, encode, pair_loss, vectors, SEED, STEPS, BATCH
from v9_9_3_contextual_anchors_c134 import read, write, sha, require, verify_pins, VIEWS
from v9_9_3_contextual_translation_replication_c154 import partition, MANIFEST_SHA
from v9_9_3_contextual_translation_c153 import SNAPSHOT
from v9_9_3_inner_split_c133 import ROOT, PINS, DOMAINS, PER_CLASS, canonical_inventory, canonical_role_digests, verify_role_document, normalized, digest, validate
from v9_9_3_translation_c150 import best
from v9_9_3_build_evidence import source_snapshot

C160_SHA="671cddba96d39a46dffc39401635c070749011c7d4f9ba5c4381460d7330a8dc"
SALT="alr-v9.9.3-c161-expanded-fit-v1"


def expand(registry, allowed, domains, fit):
    """Global ambiguity filtering, then retain every distinct allowed fit query."""
    owners=defaultdict(set); rows=defaultdict(list); seen=set()
    for domain,(records,descriptions) in sorted(domains.items()):
        meta=registry[domain]
        train=set(meta["train_intents"])
        require(not train & (set(meta["calibration_intents"])|set(meta["unseen_eval_intents"])),"class overlap")
        excluded=set(meta.get("excluded_train_ids",[]))
        for label in train:
            for v in VIEWS:
                k=normalized(descriptions[label][v])
                require(bool(k),"empty description")
                owners[k].add((domain,label))
        for row in records:
            if row["id"] in excluded or row["label"] not in train or row["is_oos"] or row["text"] not in allowed:
                continue
            ident=domain,row["id"]
            require(ident not in seen,"duplicate ID");seen.add(ident)
            k=normalized(row["text"])
            require(bool(k),"empty query")
            identity=domain,row["label"]
            owners[k].add(identity);rows[identity].append(row)
    out=[]
    for group in fit:
        identity=group["domain"],group["label"]
        require(all(owners[normalized(t)]=={identity} for t in group["descriptions"].values()),"ambiguous description")
        # Preserve canonical earlier rows exactly, even when another duplicate ID exists.
        selected={normalized(r["text"]):dict(r) for r in group["queries"]}
        available={(r["id"],r["text"]) for r in rows[identity]}
        require(all((r["id"],r["text"]) in available and owners[normalized(r["text"])]=={identity} for r in selected.values()),"prior fit query drift")
        for r in sorted(rows[identity],key=lambda r:(digest([SALT,identity[0],r["id"]]),r["id"])):
            k=normalized(r["text"])
            if owners[k]=={identity} and k not in selected:
                selected[k]=dict(id=r["id"],text=r["text"])
        out.append(dict(domain=identity[0],label=identity[1],descriptions=group["descriptions"],queries=list(selected.values())))
    return out


def fit_expanded(groups):
    torch.manual_seed(SEED);torch.set_num_threads(4);torch.use_deterministic_algorithms(True)
    counts=[len(g["queries"]) for g in groups]
    require(all(n>=PER_CLASS for n in counts),"insufficient fit data")
    offsets=np.cumsum([0]+counts)
    query=encode([r["text"] for g in groups for r in g["queries"]])
    primary=encode([g["descriptions"]["primary"] for g in groups])
    para=encode([g["descriptions"]["paraphrase"] for g in groups])
    domain=torch.tensor([DOMAINS.index(g["domain"]) for g in groups])
    model=Encoder();opt=torch.optim.AdamW(model.parameters(),lr=.002,weight_decay=.01)
    rng=np.random.default_rng(SEED)
    losses=[];sampled=set()
    for step in range(STEPS):
        g=rng.integers(0,len(groups),size=BATCH)
        ix=np.array([offsets[j]+rng.integers(counts[j]) for j in g])
        sampled.update(map(int,ix))
        g=torch.from_numpy(g.astype(np.int64))
        q,p,a=model(query[ix]),model(primary),model(para)
        loss=pair_loss(q,p,a,g,domain[g,None]==domain[None,:])
        require(bool(torch.isfinite(loss)),"nonfinite loss")
        opt.zero_grad();loss.backward();opt.step();losses.append(float(loss.detach()))
        if (step+1)%40==0:print("Training step",step+1,"loss",losses[-1],flush=True)
    return model.eval(),losses,len(sampled)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--work",type=Path,required=True);p.add_argument("--out",type=Path,required=True)
    a=p.parse_args()
    require(not a.work.exists() and not a.out.exists(),"output exists")
    require(source_snapshot()==SNAPSHOT,"source drift")
    split=ROOT/"target/c133-inner-split";mp=split/"manifest.json"
    prior=ROOT/"data/audit/v9/v9.9.3/subword-context-c160.json"
    require(sha(mp)==MANIFEST_SHA and sha(prior)==C160_SHA,"historical drift")
    manifest=read(mp)
    pins={mp:MANIFEST_SHA,prior:C160_SHA,**{split/n:h for n,h in manifest["files"].items()},**{ROOT/r:h for r,h in PINS.items()}}
    for name in ("v9_9_3_expanded_corpus_c161.py","v9_9_3_subword_context_c160.py","v9_9_3_contextual_translation_replication_c154.py","v9_9_3_contextual_translation_c153.py","v9_9_3_contextual_anchors_c134.py","v9_9_3_inner_split_c133.py","v9_9_3_translation_c150.py","v9_9_3_translation_binary_c151.py","v9_9_3_lexical_anchor_c97.py","v9_9_3_build_evidence.py"):
        path=ROOT/"scripts"/name;pins[path]=sha(path)
    old=read(prior)
    path=ROOT/"scripts/v9_9_3_subword_context_c160.py"
    require(old["protocol"]["inputs"].get(str(path))==pins[path],"C160 implementation drift")
    verify_pins(pins)
    data,_=canonical_inventory();canonical=canonical_role_digests(data)
    require(manifest["canonical_role_sha256"]==canonical,"noncanonical split")
    previous={r:verify_role_document(read(split/(r+".json")),r,canonical) for r in ("inner-fit","inner-selection")}
    roles=partition(previous)
    registry=read(ROOT/"data/eval/v9/natural_splits.json")
    allowed=set(read(ROOT/"target/c100-token-interaction/train-inventory.json")["train_documents"])
    domains={d:([json.loads(l) for l in (ROOT/f"data/datasets/dev_export/{d}/train.jsonl").read_text(encoding="utf8").splitlines() if l.strip()],read(ROOT/f"data/eval/v9/{d}_descriptions.json")) for d in DOMAINS}
    expanded=expand(registry,allowed,domains,roles["inner-fit"])
    validate({"inner-fit":expanded,"inner-selection":previous["inner-selection"]+roles["inner-selection"]})
    counts={d:sum(len(g["queries"]) for g in expanded if g["domain"]==d) for d in DOMAINS}
    require(len(expanded)==83 and counts=={"banking77":2526,"clinc150":5395},"expanded inventory drift")
    a.work.mkdir(parents=True,exist_ok=False)
    ep=a.work/"expanded-fit.json";write(ep,dict(schema=1,classes=expanded));pins[ep]=sha(ep)
    protocol=dict(schema=1,source_snapshot=SNAPSHOT,teacher=None,seed=SEED,steps=STEPS,batch=BATCH,
                  architecture="unchanged C160 encoder and objective",sampling="uniform classes then uniform queries with replacement",
                  counts=counts,expanded_fit_sha256=pins[ep],criterion="all eight views nonregressing and >=1pp macro gain over C159 lexical",
                  exposed_development_only=True,inputs={str(k):v for k,v in pins.items()})
    pp=a.work/"protocol.json";write(pp,protocol);pins[pp]=sha(pp)
    print("Expanded fit",counts,flush=True)
    model,losses,sampled=fit_expanded(expanded)
    wp=a.work/"weights.npz";np.savez(wp,**{k:v.detach().numpy() for k,v in model.state_dict().items()});pins[wp]=sha(wp)
    verify_pins(pins)
    lock=a.work/"selection-lock.json";write(lock,dict(protocol_sha256=pins[pp],weights_sha256=pins[wp],expanded_fit_sha256=pins[ep]));pins[lock]=sha(lock)
    metrics={};observations={}
    for pool,groups in (("c133",previous["inner-selection"]),("c154",roles["inner-selection"])):
        for d in DOMAINS:
            classes=sorted((g for g in groups if g["domain"]==d),key=lambda g:g["label"])
            rows=[r for g in classes for r in g["queries"]]
            q=vectors(model,[r["text"] for r in rows]);gold=np.repeat(np.arange(len(classes)),PER_CLASS)
            for v in VIEWS:
                name=pool+":"+d+":"+v
                c=vectors(model,[g["descriptions"][v] for g in classes])
                result=[]
                history=old["observations"][name]
                require(len(history)==len(rows),"row inventory mismatch")
                for r,g,s,h in zip(rows,gold,q@c.T,history):
                    require(r["id"]==h["id"] and int(g)==h["gold"],"row identity drift")
                    result.append(dict(id=r["id"],gold=int(g),lexical=h["direct"],c160=h["candidate"],expanded=best(s)))
                metrics[name]=dict(total=len(result),**{k:sum(r[k]==r["gold"] for r in result) for k in ("lexical","c160","expanded")})
                observations[name]=result;print(name,metrics[name],flush=True)
    require(len(metrics)==8 and source_snapshot()==SNAPSHOT,"inventory/source drift");verify_pins(pins)
    decisions={}
    for base in ("lexical","c160"):
        delta=[(m["expanded"]-m[base])/m["total"] for m in metrics.values()]
        decisions[base]=dict(macro_delta=sum(delta)/8,worst_delta=min(delta),diagnostic_pass=min(delta)>=0 and sum(delta)/8>=.01)
    write(a.out,dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,source_snapshot=SNAPSHOT,
                     protocol=protocol,selection_lock_sha256=pins[lock],fit_queries=sum(counts.values()),sampled_distinct_queries=sampled,
                     training_draws=STEPS*BATCH,loss_first=losses[0],loss_last=losses[-1],metrics=metrics,observations=observations,decisions=decisions,
                     limitations=["Previously exposed development pools; no independent or protected evaluation.",
                                  "Architecture and step budget unchanged; sampler changed to account for unequal class sizes, so not a pure one-variable ablation.",
                                  "No teacher, frozen weights, Rust parity, OOS, acceptance or gate credit."]))
    print("Sampled distinct",sampled,"decisions",decisions,flush=True)


if __name__=="__main__":main()

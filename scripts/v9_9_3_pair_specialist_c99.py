#!/usr/bin/env python3
"""C99: class-disjoint, hard-negative pair specialist using exact Rust features."""
from __future__ import annotations

import argparse
import hashlib
import json
import statistics
from pathlib import Path

import numpy as np
import torch
from torch.nn import functional as F

from v9_9_3_build_evidence import ROOT, source_snapshot, sha
from v9_9_3_build_factual_specialist import decode
from v9_9_3_train_choice_acceptance_projection import capture, tensors, gate_replay, verify_replay, take_winner
from v9_9_3_train_choice_applicability import ResidualHead, compose, feature_tensor, modified_pairs
from v9_9_3_lexical_anchor_c97 import partition, check_partition, key

DOMAINS = ("banking77", "clinc150")
FROZEN = "5dd2ca84c7b233aa6578b025c9259869f7e79391ce3236106a07fc9e56e261c8"


def require(ok, msg):
    if not ok:
        raise ValueError(msg)


def read(path):
    return json.loads(path.read_text(encoding="utf8"))


def write(path, value):
    with path.open("x", encoding="utf8") as f:
        json.dump(value,f,ensure_ascii=False,separators=(",",":"),allow_nan=False)
        f.write("\n")


def groups(parts, descriptions, phase):
    result=[]
    for domain, (labels,rows) in parts.items():
        # Training pools mimic unseen sizes without injecting any gold into the
        # retrieved shortlist; the full supplied pool includes the correct class.
        n=15 if domain=="banking77" else 30
        if phase=="train":
            chosen=[]
            for label in labels:
                pool=sorted((r for r in rows if r["label"]==label),
                            key=lambda r:hashlib.sha256(r["id"].encode()).hexdigest())
                require(len(pool)>=4,"insufficient train class")
                chosen+=pool[:4]
        else:
            chosen=[r for r in rows if not r["is_oos"]]
        for i,row in enumerate(chosen):
            rng=np.random.default_rng(int(hashlib.sha256(row["id"].encode()).hexdigest()[:8],16))
            if phase=="train":
                neg=[l for l in labels if l!=row["label"]]
                pool=sorted([row["label"],*rng.choice(neg,n-1,replace=False).tolist()])
            else:
                pool=sorted(labels)
            # Alternate surface for every original train query. Calibration
            # and validation evaluate both surfaces on all registered cases.
            fields=("primary","paraphrase") if phase!="train" else (("primary",) if i%2==0 else ("paraphrase",))
            for field in fields:
                cand=[descriptions[domain][l][field] for l in pool]
                g=pool.index(row["label"])
                require(len({key(s) for s in cand})==len(cand),"duplicate candidate descriptions")
                prefix=f"{phase}:{domain}:{row['id']}:{field}"
                r=dict(id=prefix,query=row["text"],candidates=cand,gold=g,domain=domain,surface=field,kind="present")
                result.append(r)
                if phase=="train" or i%3==0:
                    result.append({**r,"id":prefix+":missing","candidates":[c for j,c in enumerate(cand) if j!=g],"gold":-1,"kind":"missing"})
        if phase!="train" and domain=="clinc150":
            for row in rows:
                if row["is_oos"]:
                    result.append(dict(id=f"{phase}:{domain}:{row['id']}:natural",query=row["text"],
                        candidates=[descriptions[domain][l]["primary"] for l in sorted(labels)],
                        gold=-1,domain=domain,surface="primary",kind="natural"))
    require(len({r["id"] for r in result})==len(result),"duplicate episode")
    return result


def summarize(rows, capture):
    result={}
    for domain in DOMAINS:
        for field in ("primary","paraphrase"):
            obs=[(r,o) for r,o in zip(rows,capture["rows"]) if r["domain"]==domain and r["surface"]==field]
            pos=[(r,o) for r,o in obs if r["gold"]>=0]
            if not pos: continue
            correct=sum(r["gold"]==int(o["winner"]) for r,o in pos)
            accepted=sum(o["accepted"] for r,o in pos)
            resolved=sum(o["accepted"] and r["gold"]==int(o["winner"]) for r,o in pos)
            neg={}
            for kind in ("missing","natural"):
                v=[o for r,o in obs if r["kind"]==kind]
                if v: neg[kind]=dict(total=len(v),far=sum(o["accepted"] for o in v)/len(v))
            result[f"{domain}:{field}"]=dict(total=len(pos),top1=correct/len(pos),correct_resolution=resolved/len(pos),
                selective_accuracy=resolved/accepted if accepted else None,accepted=accepted,negatives=neg)
    return result


def fit_head(rows, data, spec, steps):
    device=torch.device("cpu")
    pairs,valid,duplicate=tensors(rows,data,device)
    x=feature_tensor(rows,data,valid.shape[1],device)
    baseline=gate_replay(pairs[:,:,0],pairs,valid,duplicate,spec)
    parity=verify_replay(baseline,data)
    target=torch.tensor([r["gold"] for r in rows])
    positive=target>=0
    ids={d:{kind:np.flatnonzero(np.array([r["domain"]==d and r["kind"]==kind for r in rows]))
             for kind in ("present","missing")} for d in DOMAINS}
    head=ResidualHead()
    opt=torch.optim.AdamW(head.parameters(),lr=.002,weight_decay=.02)
    rng=np.random.default_rng(104)
    for step in range(steps):
        idx=torch.tensor(np.concatenate([rng.choice(ids[d][k],16,replace=True) for d in DOMAINS for k in ("present","missing")]))
        g=target[idx]; pos=g>=0; absent=~pos; v=valid[idx]; p=pairs[idx]
        res=head(x[idx]); changed=modified_pairs(p,res); app=changed[:,:,5]
        y=g.clamp_min(0)
        negative=v.clone();negative.scatter_(1,y[:,None],False)
        hard=app.masked_fill(~negative,-1e4).max(-1).values
        hard_abs=app.masked_fill(~v,-1e4).max(-1).values
        gold=take_winner(app,y)
        original=take_winner(p[:,:,5],y)
        # Strong labels only: absolute positives, most confusable negatives
        # and the highest-scoring candidate when gold is removed.
        loss=F.softplus(1-gold[pos]).mean()+F.softplus(hard[pos]+1).mean()+F.softplus(hard_abs[absent]+1).mean()
        loss+=.5*F.softplus(.5+hard[pos]-gold[pos]).mean()+.3*(original[pos]-gold[pos]).relu().square().mean()
        replay=gate_replay(changed[:,:,0],changed,v,duplicate[idx],spec)
        selected=pos & take_winner(replay["selected"],y)
        if selected.any():loss+=.5*F.cross_entropy(replay["rank"][selected]/.15,g[selected])
        distribution=(replay["rank"]/.15).softmax(-1)
        thr=float(np.log(spec["v96"]["accept_threshold_v96"]/(1-spec["v96"]["accept_threshold_v96"])))
        loss+=.5*(distribution*replay["floor"]*F.softplus(replay["logits"]-thr))[absent].sum(-1).mean()
        loss+=.02*(res.square()*v).sum()/v.sum()
        opt.zero_grad();loss.backward();torch.nn.utils.clip_grad_norm_(head.parameters(),1.,error_if_nonfinite=True);opt.step()
        if (step+1)%100==0:print("step",step+1,"loss",float(loss.detach()),flush=True)
    return head,parity


def run_capture(rows, name, model, probe, work, snapshot):
    inventory=work/(name+"-inventory.json")
    if not inventory.exists():
        write(inventory,[{k:r[k] for k in ("id","query","candidates")} for r in rows])
    data=capture(probe,model,inventory,snapshot)
    require([r["id"] for r in rows]==[r["id"] for r in data["rows"]],"capture IDs mismatch")
    write(work/(name+"-capture.json"),data)
    return data


def main():
    ap=argparse.ArgumentParser(description=__doc__)
    for name in ("base","probe","work","out"):ap.add_argument("--"+name,type=Path,required=True)
    ap.add_argument("--steps",type=int,default=300)
    a=ap.parse_args()
    require(a.steps>0 and not a.work.exists() and not a.out.exists(),"invalid output")
    torch.manual_seed(104);torch.set_num_threads(4)
    base=a.base.resolve();probe=a.probe.resolve();work=a.work.resolve()
    require(sha(base)==FROZEN,"base mismatch")
    snapshot=source_snapshot();binary_sha=sha(probe)
    spec=decode(base.read_bytes())[0]["v95"]
    paths=[Path("data/eval/v9/natural_splits.json")]
    paths += [Path(f"data/eval/v9/{d}_descriptions.json") for d in DOMAINS]
    paths += [Path(f"data/datasets/dev_export/{d}/{s}.jsonl") for d in DOMAINS for s in ("train","calibration","validation")]
    pins={p.as_posix():sha(ROOT/p) for p in paths}
    registry=read(ROOT/paths[0]);desc={d:read(ROOT/f"data/eval/v9/{d}_descriptions.json") for d in DOMAINS}
    train,cal,val=[{d:partition(ROOT,d,s,registry[d]) for d in DOMAINS} for s in ("train","calibration","validation")]
    removed=check_partition(train,cal,val)
    tr=groups(train,desc,"train"); ca=groups(cal,desc,"cal")
    work.mkdir(parents=True)
    print("train episodes",len(tr),"calibration episodes",len(ca),flush=True)
    base_train=run_capture(tr,"train-base",base,probe,work,snapshot)
    head,parity=fit_head(tr,base_train,spec,a.steps)
    raw=compose(base.read_bytes(),head.export());candidate=work/"candidate.alrsr1"
    with candidate.open("xb") as f:f.write(raw)
    print("candidate serialized",sha(candidate),flush=True)
    base_cal=run_capture(ca,"cal-base",base,probe,work,snapshot)
    candidate_cal=run_capture(ca,"cal-candidate",candidate,probe,work,snapshot)
    # Verify exact deployed Rust acceptance and the serialized head on calibration.
    pairs,valid,duplicate=tensors(ca,base_cal,torch.device("cpu"))
    cp,_,_=tensors(ca,candidate_cal,torch.device("cpu"))
    features=feature_tensor(ca,base_cal,valid.shape[1],torch.device("cpu"))
    require(torch.equal(features,feature_tensor(ca,candidate_cal,valid.shape[1],torch.device("cpu"))),"representation changed")
    with torch.no_grad():err=float((modified_pairs(pairs,head(features))[:,:,5]-cp[:,:,5]).abs()[valid].max())
    require(err<1e-4,"serialized head mismatch")
    base_parity=verify_replay(gate_replay(pairs[:,:,0],pairs,valid,duplicate,spec),base_cal)
    cand_parity=verify_replay(gate_replay(cp[:,:,0],cp,valid,duplicate,spec),candidate_cal)
    before,after=summarize(ca,base_cal),summarize(ca,candidate_cal)
    # No parameter search on calibration; strict no-regression screen.
    passes=all(after[k]["correct_resolution"]>=before[k]["correct_resolution"]
        and after[k]["top1"]>=before[k]["top1"]
        and after[k]["selective_accuracy"] is not None and after[k]["selective_accuracy"]>=.90
        and all(v["far"]<=.08 for v in after[k]["negatives"].values()) for k in before)
    lock=dict(candidate_sha256=sha(candidate),calibration_before=before,calibration_after=after,
              calibration_passed=passes)
    write(work/"selection-lock.json",lock)
    print("calibration",json.dumps(lock),flush=True)
    evaluated=None
    if passes:
        ev=groups(val,desc,"eval")
        ev_base=run_capture(ev,"eval-base",base,probe,work,snapshot)
        ev_cand=run_capture(ev,"eval-candidate",candidate,probe,work,snapshot)
        evaluated=dict(before=summarize(ev,ev_base),after=summarize(ev,ev_cand))
    require(source_snapshot()==snapshot and sha(base)==FROZEN and sha(probe)==binary_sha
            and sha(candidate)==lock["candidate_sha256"] and all(sha(ROOT/p)==h for p,h in pins.items()),"input drift")
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,base_sha256=FROZEN,
        source_snapshot_sha256=snapshot,probe_sha256=binary_sha,script_sha256=sha(Path(__file__)),
        inputs=pins,train_overlap_removed=removed,train_episodes=len(tr),calibration_episodes=len(ca),
        steps=a.steps,train_baseline_parity=parity,calibration_baseline_parity=base_parity,
        calibration_candidate_parity=cand_parity,serialized_head_max_abs_error=err,
        candidate_bytes=candidate.stat().st_size,base_bytes=base.stat().st_size,selection=lock,
        evaluation=evaluated,files={p.name:sha(p) for p in sorted(work.iterdir()) if p.is_file()},
        limitations=["Single frozen seed, CPU-only research specialist; no runtime source change.",
            "Train class-disjoint from calibration/validation; sampled training candidate pools.",
            "Calibration rejection prevents any evaluation run; no tuning against validation.",
            "No production activation or formal qualification credit."])
    write(a.out,report)
    print("C99 complete",passes,flush=True)


if __name__=="__main__":
    main()

#!/usr/bin/env python3
"""Conservative record-only ablation; criterion logits stay exactly frozen.

This is a follow-up diagnostic on the already inspected C22/C30 development
holdouts, not a fresh independent assessment or a promotion candidate.
"""
import argparse
import hashlib
import json
import struct
from pathlib import Path

import numpy as np
import torch
from torch.nn import functional as F

import v9_9_3_train_record_criterion_research as joint


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("base", "extractor", "c22", "c30", "output"):
        p.add_argument("--" + name, type=Path, required=True)
    a = p.parse_args()
    if a.output.exists():
        raise ValueError("Refusing overwrite")
    torch.set_num_threads(2)
    paths = {k:getattr(a,k) for k in ("base","extractor","c22","c30")}
    hashes = {k:joint.sha(v) for k,v in paths.items()}
    raw = a.base.read_bytes()
    if raw[:8] != b"ALRSR1\0\0" or hashlib.sha256(raw[:-32]).digest() != raw[-32:]:
        raise ValueError("Invalid model")
    size = struct.unpack_from("<I",raw,14)[0] & 0x7fffffff
    h = json.loads(raw[18:18+size])["v95"]["score_head"]
    weights, temp = torch.tensor(h["pair_weights"],dtype=torch.float32), max(h["pair_temp"],.1)
    parts, held_keys = joint.load_corpora(a.c22,a.c30)
    groups = joint.groups_for(parts)
    train = [i for i,g in enumerate(groups) if g["part"].endswith("_train") and g["mode"]=="multi"]
    splits = {part+"_"+mode:[i for i,g in enumerate(groups) if g["part"]==part and g["mode"]==mode]
              for part in parts for mode in ("single","multi")}
    splits = {k:v for k,v in splits.items() if v}
    features, _, req = joint.capture(groups,a.base,a.extractor)
    x,z,rm,cm,mean,scale = joint.prepare(features,groups,weights,temp,train)
    y = torch.tensor([g["gold"] for g in groups])
    target = torch.tensor([g["target"] for g in groups])
    def measure(net):
        with torch.no_grad():
            lp,r,c,*_ = net(x,z,rm,cm)
            expected = z.masked_fill(~cm[:,None,:], -1e9)
            if not torch.equal(c,expected):
                raise ValueError("Frozen criterion logits changed")
            return {s:joint.measure(lp,r,groups,ids) for s,ids in splits.items()}, lp
    results = {}
    baseline = None
    for seed in (101,104,107):
        torch.manual_seed(seed)
        rng = np.random.default_rng(seed)
        net = joint.JointHead()
        net.criterion.requires_grad_(False)
        before, lp_before = measure(net)
        baseline = before
        opt = torch.optim.AdamW(net.record.parameters(),lr=.001,weight_decay=.02)
        for _ in range(250):
            ix = torch.tensor(rng.choice(train,min(32,len(train)),replace=False))
            lp,r,_,_,rd = net(x[ix],z[ix],rm[ix],cm[ix])
            # The scope classifier receives synthetic target-record labels.
            # Ordinal labels constrain its marginalized answer; no criterion
            # parameter or legacy weight may change.
            loss = F.cross_entropy(r,target[ix]) + F.nll_loss(lp,y[ix]) + .2*(rd.square()*rm[ix]).sum()/rm[ix].sum()
            opt.zero_grad(); loss.backward()
            torch.nn.utils.clip_grad_norm_(net.record.parameters(),1.,error_if_nonfinite=True)
            opt.step()
        after, lp_after = measure(net)
        single_ids = [i for i,g in enumerate(groups) if g["mode"]=="single"]
        if not torch.equal(lp_before[single_ids],lp_after[single_ids]):
            raise ValueError("Single-record distributions changed")
        results[str(seed)] = dict(metrics=after, record_weights={k:v.tolist() for k,v in net.record.state_dict().items()})
        print("seed",seed,{k:(v["modal_correct"],v["count"],v["record_correct"]) for k,v in after.items()},flush=True)
    if any(joint.sha(paths[k])!=v for k,v in hashes.items()):
        raise ValueError("Inputs changed during experiment")
    report = dict(development_only=True,formal_qualification=False,promotion_eligible=False,
                  repeated_holdout_diagnostic=True,criterion_logits_preserved=True,single_distributions_preserved=True,
                  input_sha256=hashes,trainer_sha256=joint.sha(Path(__file__)),parent_trainer_sha256=joint.sha(Path(joint.__file__)),
                  request_inventory_sha256=req,group_inventory_sha256=joint.fingerprint(groups),c22_held_rubric_sha256=held_keys,
                  normalization=dict(mean=mean.tolist(),scale=scale.tolist(),fit_split="train_multi"),
                  seeds=[101,104,107],steps=250,baseline=baseline,results=results,
                  limitations=["Repeated C22/C30 development holdout after the joint training result was inspected; no fresh qualification.",
                               "Synthetic distractor supervision is restricted to cross-rubric same-language records.",
                               "Only Python research model and historical feature extractor; no production artifact or decision gates."])
    with a.output.open("x",encoding="utf8") as f:
        json.dump(report,f,indent=2,allow_nan=False);f.write("\n")
    print("baseline",{k:(v["modal_correct"],v["count"],v["record_correct"]) for k,v in baseline.items()},flush=True)


if __name__=="__main__":
    main()

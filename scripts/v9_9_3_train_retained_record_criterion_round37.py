#!/usr/bin/env python3
"""Round 37: independent scope and retained ordinal residual research.

Fit only development training rows. The criterion head sees no competing
record features or record identity. The scope head receives synthetic scope
labels, never ordinal gold. Both retain correct training decisions from
the frozen teacher. C22/C30 heldouts have already been used in prior rounds;
this is a repeated diagnostic, not qualification.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import struct
from pathlib import Path

import numpy as np
import torch
from torch import nn
from torch.nn import functional as F

import v9_9_3_train_record_criterion_research as parent

SEEDS = (101, 104, 107)
STEPS = 250
BATCH = 32
CRITERION_BOUND = 1.5
SCOPE_BOUND = 2.0


def correct_retention(logits, teacher, mask, gold):
    """Training-only KL and margin loss on correct, unambiguous teacher rows."""
    indices = torch.arange(len(gold))
    rival_mask = mask & ~F.one_hot(gold, mask.shape[1]).bool()
    base_margin = teacher[indices, gold] - teacher.masked_fill(~rival_mask, -1e9).max(1).values
    new_margin = logits[indices, gold] - logits.masked_fill(~rival_mask, -1e9).max(1).values
    correct = base_margin > 1e-7
    if not bool(correct.any()):
        return logits.sum() * 0.
    teacher_prob = teacher[correct].softmax(1)
    kl = F.kl_div(logits[correct].log_softmax(1), teacher_prob, reduction="batchmean")
    # Preserve the exact original margin on training examples, not only argmax.
    margin = (base_margin[correct] - new_margin[correct]).clamp_min(0.).square().mean()
    return kl, margin


def retained_terms(logits, teacher, mask, gold):
    value = correct_retention(logits, teacher, mask, gold)
    return value if isinstance(value, tuple) else (value, value)


def rps(logits, gold, mask):
    positions = torch.arange(mask.shape[-1])[None, :]
    thresholds = mask & (positions < mask.sum(1, keepdim=True) - 1)
    return (((logits.softmax(1).cumsum(1) - (positions >= gold[:, None]).float()).square()
             * thresholds).sum(1) / thresholds.sum(1)).mean()


class RetainedHead(nn.Module):
    def __init__(self):
        super().__init__()
        self.criterion = nn.Sequential(nn.Linear(14, 16), nn.Tanh(), nn.Linear(16, 1))
        self.scope = nn.Sequential(nn.Linear(42, 16), nn.Tanh(), nn.Linear(16, 1))
        for module in (self.criterion, self.scope):
            nn.init.zeros_(module[-1].weight)
            nn.init.zeros_(module[-1].bias)

    def criterion_logits(self, x, z, cm):
        delta = CRITERION_BOUND * torch.tanh(self.criterion(x[..., :14]).squeeze(-1))
        return (z + delta).masked_fill(~cm, -1e9), delta

    def scope_logits(self, x, z, rm, cm):
        mask = rm[..., None] & cm[:, None, :]
        maxima = x.masked_fill(~mask[..., None], -1e9).max(2).values.masked_fill(~rm[..., None], 0.)
        averages = (x * mask[..., None]).sum(2) / cm.sum(1)[:, None, None]
        delta = SCOPE_BOUND * torch.tanh(self.scope(torch.cat((averages, maxima), -1)).squeeze(-1))
        teacher = z.masked_fill(~mask, -1e9).max(-1).values
        return (teacher + delta).masked_fill(~rm, -1e9), delta

    def forward(self, x, z, rm, cm):
        criteria, _ = self.criterion_logits(x, z, cm[:, None, :])
        scope, _ = self.scope_logits(x, z, rm, cm)
        return torch.logsumexp(scope.log_softmax(1)[..., None] + criteria.log_softmax(2), 1), scope, criteria


def fit(net, x, z, rm, cm, groups, seed):
    single = [i for i,g in enumerate(groups) if g["part"].endswith("_train") and g["mode"] == "single"]
    multi = [i for i,g in enumerate(groups) if g["part"].endswith("_train") and g["mode"] == "multi"]
    if not single or not multi:
        raise ValueError("Missing training supervision")
    # Only these labels are materialized for fit. No heldout labels are
    # available to either optimizer, scheduler or early stopping logic.
    yc = torch.tensor([groups[i]["gold"] for i in single])
    ys = torch.tensor([groups[i]["target"] for i in multi])
    cx, cz, ccm = x[single, 0], z[single, 0], cm[single]
    sx, sz, srm, scm = x[multi], z[multi], rm[multi], cm[multi]
    ct = cz.masked_fill(~ccm, -1e9)
    st = sz.masked_fill(~(srm[..., None] & scm[:, None, :]), -1e9).max(2).values
    rng_c, rng_s = np.random.default_rng(seed), np.random.default_rng(seed + 10000)
    opt_c = torch.optim.AdamW(net.criterion.parameters(), lr=.001, weight_decay=.02)
    opt_s = torch.optim.AdamW(net.scope.parameters(), lr=.001, weight_decay=.02)
    for _ in range(STEPS):
        ic = torch.tensor(rng_c.choice(len(single), min(BATCH, len(single)), replace=False))
        scores, delta = net.criterion_logits(cx[ic], cz[ic], ccm[ic])
        kl, margin = retained_terms(scores, ct[ic], ccm[ic], yc[ic])
        loss_c = (F.cross_entropy(scores, yc[ic]) + 2*rps(scores, yc[ic], ccm[ic])
                  + 4*kl + 4*margin + .2*(delta.square()*ccm[ic]).sum()/ccm[ic].sum())
        opt_c.zero_grad()
        loss_c.backward()
        torch.nn.utils.clip_grad_norm_(net.criterion.parameters(), 1., error_if_nonfinite=True)
        opt_c.step()

        is_ = torch.tensor(rng_s.choice(len(multi), min(BATCH, len(multi)), replace=False))
        scope, delta = net.scope_logits(sx[is_], sz[is_], srm[is_], scm[is_])
        kl, margin = retained_terms(scope, st[is_], srm[is_], ys[is_])
        loss_s = (F.cross_entropy(scope, ys[is_]) + 2*kl + 2*margin
                  + .2*(delta.square()*srm[is_]).sum()/srm[is_].sum())
        opt_s.zero_grad()
        loss_s.backward()
        torch.nn.utils.clip_grad_norm_(net.scope.parameters(), 1., error_if_nonfinite=True)
        opt_s.step()
    return len(single), len(multi)


def paired(before, after):
    if [r["index"] for r in before] != [r["index"] for r in after]:
        raise ValueError("Paired inventory mismatch")
    return {
        "recovered": [a["index"] for a,b in zip(before,after) if a["modal"] != a["gold"] and b["modal"] == b["gold"]],
        "regressed": [a["index"] for a,b in zip(before,after) if a["modal"] == a["gold"] and b["modal"] != b["gold"]],
        "record_recovered": [a["index"] for a,b in zip(before,after) if a["selected_record"] != a["target_record"] and b["selected_record"] == b["target_record"]],
        "record_regressed": [a["index"] for a,b in zip(before,after) if a["selected_record"] == a["target_record"] and b["selected_record"] != b["target_record"]],
    }


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("base", "extractor", "c22", "c30", "output"):
        p.add_argument("--" + name, type=Path, required=True)
    a = p.parse_args()
    if a.output.exists() or not a.output.resolve().is_relative_to(Path("target").resolve()):
        raise ValueError("Output must be new and inside target")
    torch.set_num_threads(2)
    paths = {k:getattr(a,k) for k in ("base","extractor","c22","c30")}
    hashes = {k:parent.sha(v) for k,v in paths.items()}
    raw = a.base.read_bytes()
    if raw[:8] != b"ALRSR1\0\0" or hashlib.sha256(raw[:-32]).digest() != raw[-32:]:
        raise ValueError("Invalid model")
    length = struct.unpack_from("<I", raw, 14)[0] & 0x7fffffff
    h = json.loads(raw[18:18+length])["v95"]["score_head"]
    weights, temp = torch.tensor(h["pair_weights"],dtype=torch.float32), max(h["pair_temp"],.1)
    parts, held_keys = parent.load_corpora(a.c22,a.c30)
    groups = parent.groups_for(parts)
    train = [i for i,g in enumerate(groups) if g["part"].endswith("_train")]
    splits = {part+"_"+mode:[i for i,g in enumerate(groups) if g["part"] == part and g["mode"] == mode]
              for part in parts for mode in ("single","multi")}
    splits = {k:v for k,v in splits.items() if v}
    print("inventory",{k:len(v) for k,v in splits.items()},flush=True)
    captured, joined, request_sha = parent.capture(groups,a.base,a.extractor)
    x,z,rm,cm,mean,scale = parent.prepare(captured,groups,weights,temp,train)
    # Explicit check: the same target record has the same criterion input
    # regardless of its position or accompanying records.
    singles = {(g["part"],g["target_sha256"],tuple(g["levels"])):i for i,g in enumerate(groups) if g["mode"]=="single"}
    for i,g in enumerate(groups):
        if g["mode"] == "multi":
            j = singles[(g["part"],g["target_sha256"],tuple(g["levels"]))]
            if not torch.equal(x[i,g["target"],:,:14],x[j,0,:,:14]):
                raise ValueError("Criterion inputs depend on record context")
    # All optimizers complete before any heldout metrics are calculated.
    fitted = {}
    for seed in SEEDS:
        torch.manual_seed(seed)
        net = RetainedHead()
        counts = fit(net,x,z,rm,cm,groups,seed)
        net.eval()
        fitted[str(seed)] = net
        print("frozen seed",seed,"supervision counts",counts,flush=True)
    def report(lp,scope):
        return {k:parent.measure(lp,scope,groups,ids) for k,ids in splits.items()}
    baseline_net = RetainedHead().eval()
    jp = torch.full((len(groups),cm.shape[-1]),-1e9)
    for i,f in enumerate(joined):
        jp[i,:len(f)] = parent.legacy(f,weights,temp).log_softmax(0)
    with torch.no_grad():
        lp0,s0,c0 = baseline_net(x,z,rm,cm)
        baseline_record, baseline_joined = report(lp0,s0), report(jp,None)
        results = {}
        for seed,net in fitted.items():
            lp,s,c = net(x,z,rm,cm)
            scope_only = torch.logsumexp(s.log_softmax(1)[...,None]+c0.log_softmax(2),1)
            criterion_only = torch.logsumexp(s0.log_softmax(1)[...,None]+c.log_softmax(2),1)
            # Record permutation must preserve score distribution and scope
            # logits up to numerical roundoff. No position is learned.
            lp_rev,s_rev,_ = net(x.flip(1),z.flip(1),rm.flip(1),cm)
            if not torch.allclose(lp,lp_rev,atol=2e-6,rtol=1e-6) or not torch.allclose(s,s_rev.flip(1),atol=2e-6,rtol=1e-6):
                raise ValueError("Record permutation invariant failed")
            after = report(lp,s)
            results[seed] = dict(metrics=after,
                paired={k:paired(baseline_record[k]["observations"],after[k]["observations"]) for k in splits},
                scope_only=report(scope_only,s),criterion_only=report(criterion_only,s0),
                weights={k:v.tolist() for k,v in net.state_dict().items()})
            print("seed",seed,{k:(v["modal_correct"],v["count"],v["record_correct"]) for k,v in after.items()},flush=True)
    if any(parent.sha(paths[k])!=v for k,v in hashes.items()):
        raise ValueError("Inputs changed")
    report_data = dict(development_only=True,formal_qualification=False,promotion_eligible=False,
        repeated_holdout_diagnostic=True,scope_ordinal_gradients_independent=True,
        input_sha256=hashes,trainer_sha256=parent.sha(Path(__file__)),parent_trainer_sha256=parent.sha(Path(parent.__file__)),
        request_inventory_sha256=request_sha,group_inventory_sha256=parent.fingerprint(groups),c22_held_rubric_sha256=held_keys,
        optimizer_seeds=SEEDS,steps_per_head=STEPS,batch_size=BATCH,training_counts=dict(criterion=counts[0],scope=counts[1]),
        criterion_residual_bound=CRITERION_BOUND,scope_residual_bound=SCOPE_BOUND,
        normalization=dict(mean=mean.tolist(),scale=scale.tolist(),fit_split="train"),
        loss_weights=dict(criterion_ce=1,criterion_rps=2,criterion_kl=4,criterion_margin=4,scope_ce=1,scope_kl=2,scope_margin=2,residual_penalty=.2),
        criterion_context_invariant=True,record_permutation_invariant=True,
        baseline_joined=baseline_joined,baseline_record=baseline_record,results=results,
        limitations=["C22/C30 holdouts were inspected in earlier rounds and are repeated development diagnostics, not fresh qualification.",
        "C22 holdout is not necessarily independent of the frozen backbone. C30 authored synthetic observations lack independent human review.",
        "Scope targets are synthetic cross-rubric same-language distractor supervision, independent of ordinal gold but not human-labeled scope. Same-entity conflicting records are absent.",
        "Historical feature extractor is hash-bound but not source-requalified. Python research head only; no runtime calibration, abstention, citation or registered gate evaluation.",
        "Training retention constrains correctly predicted training margins and distributions; it does not guarantee retention on heldout or production data."])
    with a.output.open("x",encoding="utf8") as f:
        json.dump(report_data,f,indent=2,allow_nan=False);f.write("\n")
    print("pooled baseline",{k:(v["modal_correct"],v["count"],v["record_correct"]) for k,v in baseline_record.items()},flush=True)


if __name__ == "__main__":
    main()


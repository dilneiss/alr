#!/usr/bin/env python3
"""Research-only joint record/criterion Score model over frozen ALR features.

The authored C30 domain split and reconstructed C22 development split remain
separate. Distractors are drawn exclusively within each split and are synthetic
scope negatives, not human-annotated contradictions. No serving or promotion.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import struct
import subprocess
import tempfile
from pathlib import Path

import numpy as np
import torch
from torch import nn
from torch.nn import functional as F

from v9_9_3_reconstruct_kit_choice import fingerprint
from v9_9_3_score_training_data import clean_score_rows, normalized_text, rubric_partition_key, split_score_groups
from v9_9_3_build_ordinal_curriculum import validate

DEVICE = torch.device("cuda" if torch.cuda.is_available() else "cpu")
FEATURE_DIM = 45


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def load_corpora(c22, c30):
    old = json.loads(c22.read_bytes())
    extra = json.loads(c30.read_bytes())
    for corpus in (old, extra):
        if corpus.get("development_only") is not True or corpus.get("formal_qualification") is not False:
            raise ValueError("Only registered development corpora are permitted")
    if fingerprint(old["score_train"]) != old["score_inventory_sha256"]:
        raise ValueError("C22 inventory mismatch")
    for part in ("train", "holdout"):
        if fingerprint(extra[part]) != extra[part + "_sha256"]:
            raise ValueError("C30 inventory mismatch")
    validate(extra["train"], extra["holdout"])
    rows, conflicts, redundant = clean_score_rows(old["score_train"])
    if conflicts or redundant:
        raise ValueError("Unexpected unclean C22 inventory")
    train, holdout, held_keys = split_score_groups(rows, np.random.default_rng(104))
    parts = {
        "c22_train": train, "c22_holdout": holdout,
        "c30_train": [r for r in extra["train"] if r["presentation"] == "plain"],
        "c30_holdout": [r for r in extra["holdout"] if r["presentation"] == "plain"],
    }
    def texts(items):
        return {normalized_text(s) for r in items for s in (r["text"], *r["levels"])}
    def rubrics(items):
        return {rubric_partition_key(r["levels"]) for r in items}
    # Shared short criterion phrases can occur within C22 even across different
    # rubrics. Exclude exact heldout observation overlap, including criteria.
    train_all = parts["c22_train"] + parts["c30_train"]
    train_text = texts(train_all)
    for k in ("c22_holdout", "c30_holdout"):
        parts[k] = [r for r in parts[k] if normalized_text(r["text"]) not in train_text]
    held_all = parts["c22_holdout"] + parts["c30_holdout"]
    if not all(parts.values()) or rubrics(train_all) & rubrics(held_all):
        raise ValueError("Empty or overlapping rubric split")
    return parts, held_keys


def groups_for(parts):
    groups = []
    for part, rows in parts.items():
        rng = np.random.default_rng(7301)
        for r in rows:
            lang = r.get("language", "").split("-")[0]
            pool = [q for q in rows if q.get("language", "").split("-")[0] == lang
                    and rubric_partition_key(q["levels"]) != rubric_partition_key(r["levels"])
                    and normalized_text(q["text"]) != normalized_text(r["text"])]
            # Avoid duplicate record texts in one bundle.
            pool = list({normalized_text(q["text"]): q for q in pool}.values())
            if len(pool) < 2:
                # A genuine single-record case remains eligible; no cross-split
                # or cross-language distractors are introduced to fill the gap.
                options = []
            else:
                options = [pool[i]["text"] for i in rng.choice(len(pool), 2, replace=False)]
            common = dict(part=part, levels=r["levels"], gold=r["gold_level"],
                          source=r.get("source"), family=r.get("family"),
                          target_sha256=fingerprint(r["text"]))
            groups.append(dict(common, mode="single", records=[r["text"]], target=0))
            if options:
                records = [r["text"], *options]
                order = rng.permutation(3).tolist()
                groups.append(dict(common, mode="multi",
                                   records=[records[i] for i in order], target=order.index(0)))
    return groups


def capture(groups, base, extractor):
    requests = []
    lookup = {}
    def add(text, levels):
        key = (text, tuple(levels))
        if key not in lookup:
            lookup[key] = len(requests)
            requests.append(dict(text=text, levels=levels))
        return lookup[key]
    record_ids, joined_ids = [], []
    for g in groups:
        record_ids.append([add(r, g["levels"]) for r in g["records"]])
        joined_ids.append(add("\n\n".join(g["records"]), g["levels"]))
    candidate_sha256 = sha(base)
    with tempfile.TemporaryDirectory(prefix="alr-record-criterion-") as temp:
        path = Path(temp) / "groups.json"
        path.write_text(json.dumps(requests, ensure_ascii=False), encoding="utf8")
        request_sha256 = sha(path)
        result = subprocess.check_output([str(extractor.resolve()), str(base.resolve()), str(path)], timeout=180)
    raw = json.loads(result)
    if not isinstance(raw, dict) or set(("candidate_sha256", "request_sha256", "features")) - set(raw):
        raise ValueError("Feature extractor returned an unbound response envelope")
    if raw["candidate_sha256"] != candidate_sha256:
        raise ValueError("Feature response belongs to a different model artifact")
    if raw["request_sha256"] != request_sha256:
        raise ValueError("Feature response belongs to a different request inventory")
    rows_by_request = raw["features"]
    if not isinstance(rows_by_request, list) or len(rows_by_request) != len(requests):
        raise ValueError("Feature count mismatch")
    tensors = []
    for rows, req in zip(rows_by_request, requests):
        x = torch.tensor(rows, dtype=torch.float32)
        if x.shape != (len(req["levels"]), FEATURE_DIM) or not x.isfinite().all():
            raise ValueError("Invalid feature shape or value")
        tensors.append(x)
    return ([[tensors[j] for j in ids] for ids in record_ids],
            [tensors[i] for i in joined_ids],
            fingerprint(requests), candidate_sha256, request_sha256)


def legacy(x, weights, temp):
    base = x[..., :7]
    z = (base @ weights) / temp
    if ((base[..., 5] >= .99) & (base[..., 6] == 0)).any() and (base[..., 6] > 0).any():
        z = z + 2.2 * base[..., 5] - 2.8 * base[..., 6]
    return z


def prepare(features, groups, weights, temp, train):
    count = len(groups)
    nr = max(len(g["records"]) for g in groups)
    nc = max(len(g["levels"]) for g in groups)
    feature_dim = features[0][0].shape[-1]
    if feature_dim != FEATURE_DIM:
        raise ValueError(f"expected {FEATURE_DIM} pair features, got {feature_dim}")
    x = torch.zeros(count, nr, nc, feature_dim)
    z = torch.zeros(count, nr, nc)
    rm = torch.zeros(count, nr, dtype=torch.bool)
    cm = torch.zeros(count, nc, dtype=torch.bool)
    for i, records in enumerate(features):
        r, c = len(records), len(records[0])
        rm[i, :r], cm[i, :c] = True, True
        for j, row in enumerate(records):
            x[i, j, :c], z[i, j, :c] = row, legacy(row, weights, temp)
    mask = rm[..., None] & cm[:, None, :]
    training = x[train][mask[train]]
    mean, scale = training.mean(0), training.std(0, unbiased=False).clamp_min(.025)
    absolute = ((x - mean) / scale).clamp(-8., 8.)
    # Normalize along criteria within each record and along records for
    # each criterion independently, with padding excluded.
    def contrast(dim):
        m = mask[..., None]
        n = m.sum(dim, keepdim=True).clamp_min(1)
        centered = (x - (x * m).sum(dim, keepdim=True) / n) * m
        spread = (centered.square().sum(dim, keepdim=True) / n).sqrt().clamp_min(.05)
        return centered / spread
    features = torch.cat([absolute, contrast(2), contrast(1)], dim=-1) * mask[..., None]
    return features, z, rm, cm, mean, scale


class JointHead(nn.Module):
    def __init__(self, feature_dim: int):
        super().__init__()
        self.criterion = nn.Sequential(nn.Linear(3 * feature_dim, 24), nn.Tanh(), nn.Linear(24, 1))
        self.record = nn.Sequential(nn.Linear(6 * feature_dim, 16), nn.Tanh(), nn.Linear(16, 1))
        for layer in (self.criterion[-1], self.record[-1]):
            nn.init.zeros_(layer.weight)
            nn.init.zeros_(layer.bias)

    def forward(self, x, z, rm, cm):
        cdelta = self.criterion(x).squeeze(-1)
        mask = rm[..., None] & cm[:, None, :]
        maximum = x.masked_fill(~mask[..., None], -1e9).max(2).values
        maximum = maximum.masked_fill(~rm[..., None], 0.)
        mean = (x * mask[..., None]).sum(2) / cm.sum(1)[:, None, None]
        rdelta = self.record(torch.cat((mean, maximum), -1)).squeeze(-1)
        rec = z.masked_fill(~mask, -1e9).max(-1).values + rdelta
        crit = (z + cdelta).masked_fill(~cm[:, None, :], -1e9)
        rec = rec.masked_fill(~rm, -1e9)
        joint = rec.log_softmax(1)[..., None] + crit.log_softmax(2)
        return torch.logsumexp(joint, 1), rec, crit, cdelta, rdelta


def measure(logp, rec, groups, ids):
    observations = []
    for i in ids:
        g = groups[i]
        p = logp[i, :len(g["levels"])].exp()
        p = p / p.sum()
        gold = g["gold"]
        best = p.max()
        winners = torch.where((p - best).abs() < 1e-7)[0]
        modal = int(winners[0]) if len(winners) == 1 else None
        record = None if rec is None else int(rec[i].argmax())
        observations.append(dict(index=i, target_sha256=g["target_sha256"], gold=gold,
                                 modal=modal, target_record=g["target"], selected_record=record,
                                 ordinal_mae=float(abs(p @ torch.arange(len(p), dtype=p.dtype) - gold)),
                                 nll=float(-p[gold].clamp_min(1e-12).log()),
                                 rps=float((p.cumsum(0)[:-1] - (torch.arange(len(p)-1) >= gold).float()).square().mean())))
    n = len(observations)
    return dict(count=n, modal_correct=sum(r["modal"] == r["gold"] for r in observations),
                record_correct=None if rec is None else sum(r["selected_record"] == r["target_record"] for r in observations),
                ordinal_mae=sum(r["ordinal_mae"] for r in observations)/n,
                nll=sum(r["nll"] for r in observations)/n,
                rps=sum(r["rps"] for r in observations)/n,
                observations=observations)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("base", "extractor", "c22", "c30", "output"):
        p.add_argument("--" + name, type=Path, required=True)
    p.add_argument("--steps", type=int, default=250)
    a = p.parse_args()
    if a.output.exists() or not 1 <= a.steps <= 500:
        raise ValueError("Existing output or invalid bounded step budget")
    torch.set_num_threads(2)
    paths = {k:getattr(a,k) for k in ("base","extractor","c22","c30")}
    hashes = {k:sha(v) for k,v in paths.items()}
    raw = a.base.read_bytes()
    if raw[:8] != b"ALRSR1\0\0" or hashlib.sha256(raw[:-32]).digest() != raw[-32:]:
        raise ValueError("Invalid model artifact")
    size = struct.unpack_from("<I", raw, 14)[0] & 0x7fffffff
    spec = json.loads(raw[18:18+size])
    h = spec["v95"]["score_head"]
    weights, temp = torch.tensor(h["pair_weights"], dtype=torch.float32), max(h["pair_temp"], .1)
    parts, held_keys = load_corpora(a.c22, a.c30)
    groups = groups_for(parts)
    train = [i for i,g in enumerate(groups) if g["part"].endswith("_train")]
    splits = {part+"_"+mode:[i for i,g in enumerate(groups) if g["part"] == part and g["mode"] == mode]
              for part in parts for mode in ("single", "multi")}
    splits = {k:v for k,v in splits.items() if v}
    print("groups", {k:len(v) for k,v in splits.items()}, flush=True)
    captured, joined, request_sha, feature_model_sha, feature_request_sha = capture(groups, a.base, a.extractor)
    x,z,rm,cm,mean,scale = prepare(captured,groups,weights,temp,train)
    x,z,rm,cm = (value.to(DEVICE) for value in (x,z,rm,cm))
    y = torch.tensor([g["gold"] for g in groups], device=DEVICE)
    target = torch.tensor([g["target"] for g in groups], device=DEVICE)
    jp = torch.full((len(groups),cm.shape[-1]), -1e9)
    for i,f in enumerate(joined):
        jp[i,:len(f)] = legacy(f,weights,temp).log_softmax(0)
    def report(logp,rec):
        return {s:measure(logp.detach().cpu(),None if rec is None else rec.detach().cpu(),groups,ids)
                for s,ids in splits.items()}
    baseline_joined = report(jp,None)
    results = {}
    for seed in (101, 104, 107):
        torch.manual_seed(seed)
        if torch.cuda.is_available():
            torch.cuda.manual_seed_all(seed)
        rng = np.random.default_rng(seed)
        net = JointHead(x.shape[-1] // 3).to(DEVICE)
        with torch.no_grad():
            lp,r,*_ = net(x,z,rm,cm)
            baseline_record = report(lp,r)
        opt = torch.optim.AdamW(net.parameters(),lr=.002,weight_decay=.02)
        for _ in range(a.steps):
            ix = torch.tensor(rng.choice(train,min(32,len(train)),replace=False),device=DEVICE)
            lp,r,c,cd,rd = net(x[ix],z[ix],rm[ix],cm[ix])
            row = torch.arange(len(ix),device=DEVICE)
            gold, rec_gold = y[ix], target[ix]
            criterion_index = torch.arange(cm.shape[1],device=DEVICE)
            valid = cm[ix] & (criterion_index[None,:] < cm[ix].sum(1)[:,None]-1)
            rps = (((lp.exp().cumsum(1) - (criterion_index[None,:] >= gold[:,None]).float()).square()*valid).sum(1)/valid.sum(1)).mean()
            loss = F.nll_loss(lp,gold) + F.cross_entropy(r,rec_gold) + F.cross_entropy(c[row,rec_gold],gold) + rps
            mask = rm[ix][...,None] & cm[ix][:,None,:]
            loss = loss + .05*((cd.square()*mask).sum()/mask.sum() + (rd.square()*rm[ix]).sum()/rm[ix].sum())
            opt.zero_grad(); loss.backward()
            torch.nn.utils.clip_grad_norm_(net.parameters(),1.,error_if_nonfinite=True)
            opt.step()
        with torch.no_grad():
            lp,r,*_ = net(x,z,rm,cm)
            after = report(lp,r)
        results[str(seed)] = dict(metrics=after, weights={k:v.tolist() for k,v in net.state_dict().items()})
        print("seed",seed,{k:(v["modal_correct"],v["count"],v["record_correct"]) for k,v in after.items()},flush=True)
    if any(sha(paths[k]) != v for k,v in hashes.items()):
        raise ValueError("Inputs changed during experiment")
    report_data = dict(development_only=True,formal_qualification=False,promotion_eligible=False,
        input_sha256=hashes,trainer_sha256=sha(Path(__file__)),request_inventory_sha256=request_sha,
        feature_model_sha256=feature_model_sha,feature_request_sha256=feature_request_sha,
        group_inventory_sha256=fingerprint(groups),c22_held_rubric_sha256=held_keys,
        optimizer_seeds=[101,104,107],steps=a.steps,device=str(DEVICE),cuda_available=torch.cuda.is_available(),
        feature_dim=FEATURE_DIM,feature_normalization=dict(mean=mean.tolist(),scale=scale.tolist(),fit_split="train"),
        baseline_joined=baseline_joined,baseline_record=baseline_record,results=results,
        limitations=["C22 holdout is disjoint for this refinement, not necessarily the frozen backbone; C30 is authored synthetic and not independent human review.",
        "Synthetic distractors are drawn from different rubrics within the same split and language, so scope labels are only controlled proxies; same-domain competing records are not covered.",
        "Historical Rust extractor feature values and artifact hash are bound, but source-to-executable identity is not requalified.",
        "This learns a Python research head, not a production implementation. No calibration, abstention, citation relation or Decisions gate is measured."])
    with a.output.open("x",encoding="utf8") as f:
        json.dump(report_data,f,indent=2,allow_nan=False); f.write("\n")
    print("joined", {k:(v["modal_correct"],v["count"]) for k,v in baseline_joined.items()},flush=True)
    print("record", {k:(v["modal_correct"],v["count"],v["record_correct"]) for k,v in baseline_record.items()},flush=True)


if __name__ == "__main__":
    main()

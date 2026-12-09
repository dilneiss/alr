#!/usr/bin/env python3
"""Development-only direct three-state evidence-set inference.

Round 48's bounded residual inherits a severely biased native relation prior.
Here the document logits are learned from competing relation-specific evidence
sets, without that prior. The held-out round-48 external partition is never read.
Window relation supervision is used only for fully contained single-span gold.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path

import numpy as np
import torch
from torch import nn
from torch.nn import functional as F

from v9_9_3_relation_round43 import BASE, ROOT, SEEDS, checked, json_bytes, read_jsonl, sha
from v9_9_3_train_document_relation_round48 import Corpus, DATA, EXPECTED, EXTRACTOR_SHA, evaluate, summary

CAPTURES = ROOT / "target/round48/document-heads"
CAPTURE_HASHES = {
    "train": "62af42d1af3e5bea562be275b614ca0259c9e71ee563267183639efc333b931b",
    "dev": "e4879810b4b2deaf97f78e359ef46fb48e1e6e0d1d5c35694cb31f4dd17a8591",
}


class EvidenceSet(nn.Module):
    def __init__(self, dim):
        super().__init__()
        width = 64
        self.query = nn.Linear(dim, width)
        self.window = nn.Linear(dim, width)
        # The native relation distribution is deliberately excluded. The
        # directional retrieval channels and positions remain observable.
        self.interaction = nn.Sequential(nn.Linear(width * 4 + 5, width),
                                         nn.GELU(), nn.LayerNorm(width))
        self.relation = nn.Linear(width, 3)
        self.evidence = nn.Linear(width, 1)
        self.context = nn.MultiheadAttention(width, 4, batch_first=True)
        self.facets = nn.Linear(width, 3 * width)
        self.compare = nn.Sequential(nn.Linear(width * 7 + 6, 96),
                                     nn.GELU(), nn.Dropout(.05), nn.Linear(96, 3))

    def details(self, q, w, pair, mask):
        q = self.query(q)
        w = self.window(w)
        a = q[:, None, :].expand_as(w)
        features = torch.cat((pair[:, :, :3], pair[:, :, 6:]), dim=-1)
        x = self.interaction(torch.cat((a, w, a - w, a * w, features), -1))
        local = self.relation(x)
        evidence = self.evidence(x).squeeze(-1).masked_fill(~mask, -1e4)
        # Independent normalized sets for support, absence and contradiction.
        # A competing relation can retrieve different evidence.
        weights = (local + evidence[:, :, None]).masked_fill(~mask[:, :, None], -1e4).softmax(1)
        pooled = torch.einsum("bnr,bnd->brd", weights, x)
        facets = self.facets(q).reshape(q.shape[0], 3, -1)
        contextual, _ = self.context(facets, x, x, key_padding_mask=~mask,
                                     need_weights=False)
        maximum = local.masked_fill(~mask[:, :, None], -1e4).max(1).values
        average = (local * mask[:, :, None]).sum(1) / mask.sum(1, keepdim=True)
        logits = self.compare(torch.cat((q, pooled.flatten(1), contextual.flatten(1),
                                         maximum, average), -1))
        return logits, evidence, local

    def forward(self, q, w, pair, mask, native):
        z, ev, _ = self.details(q, w, pair, mask)
        return z, ev


def fit(train, device, seed, steps):
    torch.manual_seed(seed)
    rng = np.random.default_rng(seed)
    model = EvidenceSet(train.query.shape[-1]).to(device)
    opt = torch.optim.AdamW(model.parameters(), lr=.001, weight_decay=.02)
    buckets = [torch.where(train.eligible & (train.label == i))[0].numpy() for i in range(3)]
    single = torch.tensor([len(r["spans"]) == 1 for r in train.rows])
    if any(len(x) == 0 for x in buckets):
        raise ValueError("Missing complete training relation")
    for _ in range(steps):
        ix = torch.tensor(np.concatenate([rng.choice(b, 8, replace=len(b) < 8) for b in buckets]))
        q, w, p, m, g, _, y, _ = train.batch(ix, device)
        model.train()
        z, ev, local = model.details(q, w, p, m)
        loss = F.cross_entropy(z, y)
        # Listwise contrastive span retrieval avoids the overwhelming count of
        # unannotated windows in the old per-window binary loss.
        eligible = (y != 1) & (g.max(1).values > 0)
        if eligible.any():
            positives = g[eligible].masked_fill(~m[eligible], 0)
            target = positives / positives.sum(1, keepdim=True)
            loss += -(target * ev[eligible].log_softmax(1)).sum(1).mean()
        # A fully contained single annotated rationale can teach a local
        # relation. Partial / multi-span annotations cannot assert local truth.
        local_mask = (g >= 1) & m & single[ix].to(device)[:, None] & (y != 1)[:, None]
        if local_mask.any():
            labels = y[:, None].expand_as(g)[local_mask]
            loss += .4 * F.cross_entropy(local[local_mask], labels)
        opt.zero_grad()
        loss.backward()
        torch.nn.utils.clip_grad_norm_(model.parameters(), 1.)
        opt.step()
    return model.cpu()


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--steps", type=int, default=250)
    p.add_argument("--device", choices=("auto", "cpu", "cuda"), default="auto")
    args = p.parse_args()
    if not 50 <= args.steps <= 1000:
        raise ValueError("Invalid step count")
    device = ("cuda" if torch.cuda.is_available() else "cpu") if args.device == "auto" else args.device
    manifest = json.loads(checked(DATA / "manifest.json", EXPECTED).read_bytes())
    out = ROOT / "target/round49/direct-relation"
    out.mkdir(parents=True, exist_ok=False)
    datasets = {}
    for name in ("train", "dev"):
        rows = read_jsonl(checked(DATA / (name + ".jsonl"), manifest["artifacts"][name]["sha256"]))
        obs = read_jsonl(checked(CAPTURES / (name + "-capture.jsonl"), CAPTURE_HASHES[name]))
        datasets[name] = Corpus(rows, obs)
    train, dev = datasets["train"], datasets["dev"]
    native = evaluate(dev)
    metrics = {"native": summary(native, native)}
    observations = {"native": native}
    heads = {}
    print("native", metrics["native"], flush=True)
    for seed in SEEDS:
        model = fit(train, device, seed, args.steps)
        name = f"direct-{seed}"
        rows = evaluate(dev, model)
        metrics[name] = summary(rows, native)
        observations[name] = rows
        weight = out / (name + ".json")
        weight.write_bytes(json_bytes(dict(architecture="relation-specific-evidence-set",
            seed=seed, weights={k: v.tolist() for k, v in model.state_dict().items()})) + b"\n")
        heads[name] = sha(weight)
        print(name, metrics[name], flush=True)
    # Retention is a precondition, never relaxed to choose a model.
    passing = [k for k in heads if metrics[k]["regressed"] == 0
               and metrics[k]["joint_regressed"] == 0
               and metrics[k]["correct"] > metrics["native"]["correct"]
               and all(metrics[k]["confusion"][i][i] > 0 for i in range(3))]
    selected = max(passing, key=lambda k: (metrics[k]["correct"],
                                           metrics[k]["joint_correct"])) if passing else None
    report = dict(development_only=True, promotion_eligible=False, external_read=False,
                  source_sha256=sha(Path(__file__)), model_sha256=sha(BASE),
                  extractor_sha256=EXTRACTOR_SHA, inventory_sha256=EXPECTED,
                  capture_hashes=CAPTURE_HASHES, steps=args.steps, device=device,
                  heads=heads, metrics=metrics, observations=observations,
                  retention_candidate=selected,
                  selection="No answer or joint regression; positive gain and all classes recognized.",
                  limitations=["Reused exposed development split; not independent evaluation.",
                               "No calibration or conflict-state supervision.",
                               "Unqualified models never activated."])
    path = out / "results.json"
    path.write_bytes(json_bytes(report) + b"\n")
    print("results", selected, sha(path), flush=True)


if __name__ == "__main__":
    main()

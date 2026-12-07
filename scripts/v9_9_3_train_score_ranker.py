#!/usr/bin/env python3
"""Research-only supervised Score head refinement, with rubric-disjoint holdout.

Uses registered Score training rows and their alternative levels as hard
negatives. Extracts the existing Rust runtime's pair features, then learns a
residual over the frozen cross-attention representation on local CUDA/CPU.
No calibration/Decisions/evaluation rows enter fitting. No gates are changed.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import re
import struct
import subprocess
import tempfile
import time
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

import v9_6_train_pytorch as v96
import v9_8_calibrate_and_train as v98
from v9_9_3_score_training_data import clean_score_rows, contextual_variants
from v9_9_3_reconstruct_kit_choice import fingerprint

ROOT = Path(__file__).resolve().parents[1]
CACHE = ROOT / "data/cache"


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def group_key(levels):
    return hashlib.sha256(json.dumps(levels, ensure_ascii=False).encode()).hexdigest()


def variants(levels):
    """Add an alternative presentation without changing any criterion text."""
    result = [list(levels)]
    if not all(re.match(r"^\s*\d+\s*:\s+", s) for s in levels):
        result.append([f"{i}: {s}" for i, s in enumerate(levels)])
    return result


def split_groups(rows, seed):
    keys = sorted({group_key(r["levels"]) for r in rows})
    if len(keys) < 4:
        raise ValueError("Insufficient independent rubric groups")
    rng = np.random.default_rng(seed)
    rng.shuffle(keys)
    held = set(keys[:max(1, len(keys) // 4)])
    train = [r for r in rows if group_key(r["levels"]) not in held]
    # A text appearing under two rubrics is not an independent held-out input.
    train_texts = {r["text"] for r in train}
    test = [r for r in rows if group_key(r["levels"]) in held and r["text"] not in train_texts]
    if not train or not test:
        raise ValueError("Empty disjoint split")
    return train, test, sorted(held)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--base", required=True, type=Path)
    p.add_argument("--out", required=True, type=Path)
    p.add_argument("--audit", required=True, type=Path)
    p.add_argument("--extractor", type=Path, default=ROOT / "target/research/examples/score_training_features.exe")
    p.add_argument("--seed", type=int, default=104)
    p.add_argument("--steps", type=int, default=300)
    p.add_argument("--device", choices=["cpu", "cuda"], default="cuda")
    p.add_argument("--context-augmentation", action="store_true", help="Add scoped distractor evidence drawn strictly from fitting rows")
    p.add_argument("--reconstructed-corpus", type=Path, help="Versioned question-local Score supervision manifest")
    a = p.parse_args()
    if a.out.exists() or a.audit.exists() or a.steps < 1:
        raise ValueError("Refusing overwrite or invalid steps")
    device = torch.device(a.device)
    if device.type == "cuda" and not torch.cuda.is_available():
        raise RuntimeError("CUDA unavailable")
    torch.manual_seed(a.seed)
    torch.set_num_threads(4)
    rng = np.random.default_rng(a.seed)
    started = time.perf_counter()
    bundle_path = CACHE / "v9_6_train_bundle_v2.json"
    bundle = json.loads(bundle_path.read_bytes())
    corpus_sha = None
    if a.reconstructed_corpus:
        corpus_sha = digest(a.reconstructed_corpus)
        corpus = json.loads(a.reconstructed_corpus.read_bytes())
        if corpus.get("legacy_bundle_sha256") != digest(bundle_path) or corpus.get("development_only") is not True or corpus.get("formal_qualification") is not False or fingerprint(corpus["score_train"]) != corpus.get("score_inventory_sha256"):
            raise ValueError("Reconstructed corpus lineage mismatch")
        source_rows = corpus["score_train"]
    else:
        source_rows = bundle["score_train"]
    rows, conflicts, duplicates = clean_score_rows(source_rows)
    print(f"quarantined_conflicting_groups={len(conflicts)} conflicting_rows={sum(r['rows'] for r in conflicts)} redundant_rows={duplicates}", flush=True)
    train, holdout, held_keys = split_groups(rows, a.seed)
    # Holdout is derived solely from the existing training inventory; it is not
    # a pristine evaluation of the pretrained backbone.
    groups = []
    tokenizer = v96.UnigramViterbiFast(CACHE / "v9_5_sp_vocab_24576.json")
    context_count = 0
    for split, items in [("train", train), ("holdout", holdout)]:
        for r in items:
            for levels in variants(r["levels"]) if split == "train" else [r["levels"]]:
                groups.append(dict(text=r["text"], levels=levels, gold=int(r["gold_level"]), split=split))
            if split == "train" and a.context_augmentation:
                for i, context in enumerate(contextual_variants(r, train, rng, lambda text: tokenizer.encode_wrapped(text)[1], v96.MAX_SEQ_LEN)):
                    levels = variants(r["levels"])[i % len(variants(r["levels"]))]
                    groups.append(dict(text=context, levels=levels, gold=int(r["gold_level"]), split=split))
                    context_count += 1
    print(f"registered={len(rows)} train={len(train)} holdout={len(holdout)} pairs={sum(len(g['levels']) for g in groups)}", flush=True)
    raw = a.base.read_bytes()
    if hashlib.sha256(raw[:-32]).digest() != raw[-32:]:
        raise ValueError("Base artifact checksum mismatch")
    n = struct.unpack("<I", raw[14:18])[0]
    spec = json.loads(raw[18:18+n])
    v = spec["v95"]
    base_weights = np.asarray(v["w_cross_score"], dtype=np.float32)
    pair_weights = torch.tensor(v["score_head"]["pair_weights"], dtype=torch.float32, device=device)
    temp = max(float(v["score_head"]["pair_temp"]), 0.1)
    with tempfile.TemporaryDirectory(prefix="alr-score-train-") as directory:
        manifest = Path(directory) / "groups.json"
        manifest.write_text(json.dumps(groups, ensure_ascii=False), encoding="utf-8")
        result = subprocess.run([str(a.extractor.resolve()), str(a.base.resolve()), str(manifest)], check=True, capture_output=True)
        exact = json.loads(result.stdout)
    if len(exact) != len(groups) or any(len(f) != len(g["levels"]) for f,g in zip(exact, groups)):
        raise ValueError("Feature inventory mismatch")
    print("Exact Rust features extracted", flush=True)
    # Cache only the unique Score/STS texts; no full-corpus GPU allocation.
    held_texts = {r["text"] for r in holdout}
    replay = [r for r in bundle["assin_sts_train"] if r["premise"] not in held_texts and r["hypothesis"] not in held_texts]
    replay = [replay[i] for i in rng.choice(len(replay), size=min(512,len(replay)), replace=False)]
    all_texts = list(dict.fromkeys([s for g in groups for s in [g["text"], *g["levels"]]] + [s for r in replay for s in [r["premise"],r["hypothesis"]]]))
    lookup = {s:i for i,s in enumerate(all_texts)}
    tokenized = [tokenizer.encode_wrapped(s) for s in all_texts]
    ids = torch.tensor([x[0] for x in tokenized], dtype=torch.long, device=device)
    lens = torch.tensor([x[1] for x in tokenized], dtype=torch.long)
    init_path = CACHE / "v9_5_e5_subword_init.npz"
    net, _, _ = v98.load_alrsr1_into_net(a.base, np.load(init_path)["emb_24576"].astype(np.float32), device)
    net.eval()
    with torch.no_grad():
        xa, masks = [], []
        for st in range(0, len(all_texts), 96):
            _, _, _, mask, nx = net.encode_batch(ids[st:st+96], lens[st:st+96].to(device), lens[st:st+96], include_noul_xa=True)
            xa.append(nx); masks.append(mask)
        xa, mask = torch.cat(xa), torch.cat(masks)
        def hidden(pairs):
            chunks = []
            for st in range(0, len(pairs), 64):
                left, right = torch.tensor(pairs[st:st+64], device=device).T
                chunks.append(net._esim_hidden(xa[left],mask[left],xa[right],mask[right],net.noul_esim_lin,net.noul_cross_hidden_lin))
            return torch.cat(chunks).float()
        pairs = [(lookup[g["text"]],lookup[l]) for g in groups for l in g["levels"]]
        h = hidden(pairs)
        replay_h = hidden([(lookup[r["premise"]],lookup[r["hypothesis"]]) for r in replay])
    base_w = torch.tensor(base_weights, device=device)
    exact = [torch.tensor(f,device=device,dtype=torch.float32) for f in exact]
    raw_score = torch.cat([f[:,3] for f in exact])
    parity = (h @ base_w + float(v["b_cross_score"]) - raw_score).abs()
    parity_max, parity_mean = parity.max().item(), parity.mean().item()
    print(f"Rust/PyTorch score-logit parity MAE={parity_mean:.6f} max={parity_max:.6f}", flush=True)
    if parity_mean > 0.05 or parity_max > 0.5:
        raise RuntimeError("Frozen representation parity failed")
    # Include the exact existing quantitative winner adjustment, unchanged.
    logits0 = []
    for f in exact:
        logits = (f @ pair_weights) / temp
        if ((f[:,5] >= .99) & (f[:,6] == 0)).any() and (f[:,6] > 0).any():
            logits = logits + 2.2*f[:,5] - 2.8*f[:,6]
        logits0.append(logits)
    spans = np.cumsum([0]+[len(g["levels"]) for g in groups])
    hs = [h[spans[i]:spans[i+1]] for i in range(len(groups))]
    train_ids = [i for i,g in enumerate(groups) if g["split"] == "train"]
    test_ids = [i for i,g in enumerate(groups) if g["split"] == "holdout"]
    delta = torch.nn.Parameter(torch.zeros_like(base_w))
    opt = torch.optim.AdamW([delta], lr=0.002, weight_decay=0.0)
    coef = pair_weights[3]/temp
    def pred(i):
        return logits0[i] + coef*(hs[i] @ delta)
    def metrics(indices):
        with torch.no_grad():
            out = []
            for i in indices:
                logits=pred(i); prob=logits.softmax(0); gold=groups[i]["gold"]
                exp=float((prob*torch.arange(len(prob),device=device)).sum())
                out.append((int(logits.argmax())==gold, abs(exp-gold), float(-prob[gold].clamp_min(1e-12).log())))
            return dict(n=len(out), modal_accuracy=float(np.mean([x[0] for x in out])), ordinal_mae=float(np.mean([x[1] for x in out])), nll=float(np.mean([x[2] for x in out])))
    before = {"train":metrics(train_ids),"holdout":metrics(test_ids)}
    print("before",before,flush=True)
    for step in range(a.steps):
        sample=rng.choice(train_ids,size=min(24,len(train_ids)),replace=False)
        losses=[]
        for i in sample:
            logits=pred(i); gold=groups[i]["gold"]; prob=logits.softmax(0)
            position=torch.arange(len(prob),device=device,dtype=torch.float32)/(len(prob)-1)
            ce=-F.log_softmax(logits,dim=0)[gold]
            losses.append(ce+0.5*F.smooth_l1_loss((prob*position).sum(),position[gold]))
        # Preserve the frozen STS score signal and constrain the residual.
        replay_loss=(replay_h @ delta).square().mean()
        loss=torch.stack(losses).mean()+0.3*replay_loss+0.1*delta.square().sum()
        opt.zero_grad(set_to_none=True); loss.backward()
        torch.nn.utils.clip_grad_norm_([delta],1.0,error_if_nonfinite=True); opt.step()
        if (step+1)%100==0 or step+1==a.steps:
            print(f"step={step+1} loss={float(loss.detach()):.5f}",flush=True)
    after={"train":metrics(train_ids),"holdout":metrics(test_ids)}
    print("after",after,flush=True)
    v["w_cross_score"]=(base_w+delta.detach()).cpu().tolist()
    v["model_tag"]=f"v99_3_score_ranker_seed{a.seed}"
    spec["provenance"]["trained_on"]="v9_9_3_reconstructed_score_residual" if corpus_sha else "v9_9_3_score_train_rubric_disjoint_residual"
    # Only the cross-score weight vector and provenance change; no operating
    # points, Noul/Choice tensors, embedding bytes, or gates are rewritten.
    size=v96.write_alrsr1_file(spec,np.frombuffer(raw[18+n:-32],dtype=np.int8),a.out)
    audit={"schema":1,"development_only":True,"formal_qualification":False,"base_sha256":digest(a.base),"artifact_sha256":digest(a.out),"artifact":a.out.as_posix(),"artifact_bytes":size,"training_bundle_sha256":digest(bundle_path),"extractor_sha256":digest(a.extractor),"trainer_sha256":digest(Path(__file__)),"seed":a.seed,"steps":a.steps,"device":a.device,"registered_rows":len(rows),"training_rows":len(train),"holdout_rows":len(holdout),"holdout_rubric_sha256":held_keys,"augmented_train_groups":len(train_ids),"hard_negative_pairs":sum(len(groups[i]['levels'])-1 for i in train_ids),"sts_replay_pairs":len(replay),"parity_mae":parity_mean,"parity_max":parity_max,"before":before,"after":after,"weight_delta_l2":float(delta.detach().norm()),"unchanged_operating_points":True,"training_seconds":time.perf_counter()-started,"limitations":["Holdout is rubric-disjoint only for this refinement; pretrained base may have seen these rows.","Training metrics are uncalibrated rank/expectation diagnostics, not acceptance metrics.","No independent production qualification; full candidate evaluation required."]}
    audit.update({"conflicting_training_groups": conflicts, "quarantined_rows":sum(r["rows"] for r in conflicts), "redundant_training_rows":duplicates, "original_score_training_rows":len(source_rows), "reconstructed_corpus_sha256":corpus_sha, "reconstructed_train_rows":sum(r.get("source")=="kit_jev_reconstructed_question_observation" for r in train), "reconstructed_holdout_rows":sum(r.get("source")=="kit_jev_reconstructed_question_observation" for r in holdout)})
    if corpus_sha and digest(a.reconstructed_corpus) != corpus_sha:
        raise ValueError("Reconstructed corpus changed during training")
    audit.update({"context_augmentation":a.context_augmentation, "context_augmented_groups":context_count, "training_helper_sha256":digest(Path(__file__).with_name("v9_9_3_score_training_data.py")), "group_inventory_sha256":hashlib.sha256(json.dumps(groups,ensure_ascii=False,separators=(",",":")).encode()).hexdigest()})
    a.audit.parent.mkdir(parents=True,exist_ok=True)
    with a.audit.open("x",encoding="utf-8") as file: json.dump(audit,file,indent=2); file.write("\n")
    print(json.dumps(audit),flush=True)


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Research-only supervised refinement of the shared NOUL/Score relation trunk.

Controlled synthetic contrasts provide the new labels. Existing training-only
pairs provide distillation replay, not new factual labels. The frozen backbone,
Choice branch, and serialized operating points are preserved. No Decisions
inventory is loaded here. A family-disjoint synthetic holdout is diagnostic.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import struct
import time
from collections import Counter
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

import v9_6_train_pytorch as v96
import v9_8_calibrate_and_train as v98
from v9_9_3_relation_training_data import build, fingerprint
from v9_9_3_score_training_data import clean_score_rows
from v9_9_3_retention_data import retention_indices, paired_retention, correct_teacher_positions, retention_groups, sample_grouped_retention, hard_example_weights

ROOT = Path(__file__).resolve().parents[1]
CACHE = ROOT / "data/cache"


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--base", required=True, type=Path)
    p.add_argument("--out", required=True, type=Path)
    p.add_argument("--audit", required=True, type=Path)
    p.add_argument("--seed", type=int, default=104)
    p.add_argument("--steps", type=int, default=400)
    p.add_argument("--device", choices=["cuda", "cpu"], default="cuda")
    p.add_argument("--mixed-supervision", type=Path, help="Versioned source-separated relation corpus for isolated specialist")
    p.add_argument("--retention-corpus", type=Path, help="Prior training inventory for frozen-specialist distillation; holdouts excluded")
    p.add_argument("--retain-correct-only", action="store_true", help="Distil only teacher predictions agreeing with clean training labels")
    p.add_argument("--retention-weight", type=float, default=2.0, help="Fixed training-only distillation weight (default: 2)")
    p.add_argument("--retention-sampling", choices=["uniform", "group-balanced"], default="uniform", help="Balance training-only replay by kind, language and relation")
    p.add_argument("--hard-example-weight", type=float, default=1.0, help="Upweight initial training errors in the supervised loss (default: 1)")
    a = p.parse_args()
    if a.steps < 1 or a.out.exists() or a.audit.exists():
        raise ValueError("Invalid steps or existing experiment")
    if a.retain_correct_only and not a.retention_corpus:
        raise ValueError('Selective retention requires a prior training inventory')
    if not math.isfinite(a.retention_weight) or not 0 < a.retention_weight <= 100:
        raise ValueError('Retention weight must be finite and in (0, 100]')
    if a.retention_weight != 2.0 and not a.retention_corpus:
        raise ValueError('Nondefault retention weight requires a prior training inventory')
    if a.retention_sampling != 'uniform' and not a.retention_corpus:
        raise ValueError('Grouped retention sampling requires a prior training inventory')
    if not math.isfinite(a.hard_example_weight) or not 1 <= a.hard_example_weight <= 16:
        raise ValueError('Hard-example weight must be finite and in [1, 16]')
    if a.hard_example_weight != 1 and not a.mixed_supervision:
        raise ValueError('Hard-example weighting requires explicit mixed supervision')
    torch.manual_seed(a.seed)
    torch.set_num_threads(4)
    rng = np.random.default_rng(a.seed)
    device = torch.device(a.device)
    if device.type == "cuda" and not torch.cuda.is_available():
        raise RuntimeError("CUDA unavailable")
    started = time.perf_counter()
    train, held = build("train"), build("holdout")
    mixed_sha = None
    if a.mixed_supervision:
        mixed_sha=sha(a.mixed_supervision)
        corpus=json.loads(a.mixed_supervision.read_bytes())
        if corpus.get('development_only') is not True or corpus.get('formal_qualification') is not False or any(fingerprint(corpus[s])!=corpus[s+'_sha256'] for s in ('train','holdout')):
            raise ValueError('Mixed supervision lineage mismatch')
        train,held=corpus['train'],corpus['holdout']
    retained = None
    retention_sha = None
    if a.retention_corpus:
        if not mixed_sha:
            raise ValueError('Retention requires a mixed supervision manifest')
        retention_sha = sha(a.retention_corpus)
        retained = retention_indices(json.loads(a.retention_corpus.read_bytes()), corpus)
    assert not {r["family"] for r in train} & {r["family"] for r in held}
    bundle_path = CACHE / "v9_6_train_bundle_v2.json"
    bundle = json.loads(bundle_path.read_bytes())
    base_raw = a.base.read_bytes()
    if hashlib.sha256(base_raw[:-32]).digest() != base_raw[-32:]:
        raise ValueError("Invalid base artifact checksum")
    meta_len = struct.unpack("<I", base_raw[14:18])[0]
    spec = json.loads(base_raw[18:18+meta_len])
    v = spec["v95"]
    temperature = max(0.1, float(v["noul_cal"]["temp"]))
    # Distil the current model on a diverse, deterministic subset of the old
    # training inventory. No contested pseudo-label is used as a new target.
    relation_pairs = sorted({(r["state"], r["proposition"]) for r in bundle["noul_train"]})
    replay_rel = [relation_pairs[int(i)] for i in rng.choice(len(relation_pairs), min(1800, len(relation_pairs)), replace=False)]
    clean_score, conflicts, _ = clean_score_rows(bundle["score_train"])
    replay_score = sorted({(r["text"], level) for r in clean_score for level in r["levels"]})
    sts = sorted({(r["premise"], r["hypothesis"]) for r in bundle["assin_sts_train"]})
    replay_score.extend(sts[int(i)] for i in rng.choice(len(sts), min(600, len(sts)), replace=False))
    replay_score = sorted(set(replay_score))
    held_texts = {r[k] for r in held for k in ("state", "proposition")}
    replay_rel = [p for p in replay_rel if not held_texts.intersection(p)]
    replay_score = [p for p in replay_score if not held_texts.intersection(p)]
    all_pairs = [(r["state"], r["proposition"]) for r in train+held]+replay_rel+replay_score
    texts = list(dict.fromkeys(s for pair in all_pairs for s in pair))
    lookup = {s:i for i,s in enumerate(texts)}
    tokenizer = v96.UnigramViterbiFast(CACHE / "v9_5_sp_vocab_24576.json")
    encoded = [tokenizer.encode_wrapped(s) for s in texts]
    ids = torch.tensor([x[0] for x in encoded], device=device, dtype=torch.long)
    lengths = torch.tensor([x[1] for x in encoded], dtype=torch.long)
    net, _, _ = v98.load_alrsr1_into_net(a.base, np.load(CACHE / "v9_5_e5_subword_init.npz")["emb_24576"].astype(np.float32), device)
    for param in net.parameters():
        param.requires_grad_(False)
    modules = [net.noul_xa_proj, net.noul_esim_lin, net.noul_cross_hidden_lin, net.head_nli]
    if any(m is None for m in modules):
        raise ValueError("Missing dedicated relation branch")
    params = [p for m in modules for p in m.parameters()]
    for param in params:
        param.requires_grad_(True)
    originals = [p.detach().clone() for p in params]
    net.eval()
    print(f"synthetic train={len(train)} holdout={len(held)} texts={len(texts)} replay_rel={len(replay_rel)} replay_score={len(replay_score)}", flush=True)
    x, sent, tv, mask = v98.precompute_stage1_cache(net, ids, lengths, batch_size=128)
    del sent, tv
    def pair_tensor(pairs):
        return torch.tensor([(lookup[a], lookup[b]) for a,b in pairs], device=device, dtype=torch.long)
    tr = pair_tensor([(r["state"],r["proposition"]) for r in train])
    ht = pair_tensor([(r["state"],r["proposition"]) for r in held])
    rr, rs = pair_tensor(replay_rel), pair_tensor(replay_score)
    labels = torch.tensor([r["label"] for r in train], device=device)
    held_labels = torch.tensor([r["label"] for r in held], device=device)
    class_indices = [torch.where(labels==i)[0].cpu().numpy() for i in range(3)]
    def infer(pairs):
        a,b = pairs.T
        ax = net.noul_xa_proj(x[a].float())*mask[a].float().unsqueeze(-1)
        bx = net.noul_xa_proj(x[b].float())*mask[b].float().unsqueeze(-1)
        _,_,nli,score = net.cross_attend_batch(ax,mask[a],bx,mask[b],use_noul_branch=True)
        return nli.float(),score.float()
    @torch.no_grad()
    def all_infer(pairs):
        out = [infer(pairs[i:i+96]) for i in range(0,len(pairs),96)]
        return torch.cat([n for n,_ in out]),torch.cat([s for _,s in out])
    @torch.no_grad()
    def metrics(pairs, target, rows):
        logits,_ = all_infer(pairs)
        pred = logits.argmax(-1)
        correct = (pred==target).cpu().tolist()
        by_kind = {}
        for kind in sorted({r["kind"] for r in rows}):
            flags = [ok for r,ok in zip(rows,correct) if r["kind"]==kind]
            by_kind[kind] = {"correct":sum(flags),"count":len(flags)}
        return {"correct":sum(correct),"count":len(correct),"accuracy":sum(correct)/len(correct),"nll":float(F.cross_entropy(logits/temperature,target)),"by_kind":by_kind}
    before = {"train":metrics(tr,labels,train),"holdout":metrics(ht,held_labels,held)}
    supervised_weights = None
    if a.hard_example_weight != 1:
        with torch.no_grad():
            initial_logits, _ = all_infer(tr)
            weights = hard_example_weights(initial_logits.argmax(-1).cpu().tolist(), labels.cpu().tolist(), a.hard_example_weight)
        supervised_weights = torch.tensor(weights, device=device, dtype=torch.float32)
        hard_counts = Counter(row['kind'] for row, weight in zip(train, weights) if weight > 1)
    retention_temperature = 2.0
    retention_weight = a.retention_weight
    if retained is not None:
        with torch.no_grad():
            teacher_logits,_ = all_infer(tr[retained])
            retention_inventory_count = len(retained)
            if a.retain_correct_only:
                selected = correct_teacher_positions(retained, teacher_logits.argmax(-1).cpu().tolist(), labels.cpu().tolist())
                retained = [retained[i] for i in selected]
                teacher_logits = teacher_logits[selected]
            teacher_targets = (teacher_logits/retention_temperature).softmax(-1)
            held_before,_ = all_infer(ht)
            held_before = held_before.argmax(-1).cpu().tolist()
        retention_rng = np.random.default_rng(a.seed+1000)
        groups = retention_groups(train, retained)
        retention_draw_counts = Counter()
    with torch.no_grad():
        rn, rscore = all_infer(rr); sn, ss = all_infer(rs)
        rn, sn = (rn/temperature).softmax(-1),(sn/temperature).softmax(-1)
    print("before", json.dumps({k:{kk:vv for kk,vv in z.items() if kk!='by_kind'} for k,z in before.items()}), flush=True)
    opt = torch.optim.AdamW(params,lr=1e-4,weight_decay=0.0)
    schedule = torch.optim.lr_scheduler.CosineAnnealingLR(opt,T_max=a.steps,eta_min=1e-5)
    history = []
    # No threshold tuning or stopping on holdout. Fixed training budget.
    for step in range(a.steps):
        ci = np.concatenate([rng.choice(g,24,replace=False) for g in class_indices])
        ri = rng.integers(0,len(rr),size=64); si = rng.integers(0,len(rs),size=64)
        n,_ = infer(tr[ci]); nr,sr = infer(rr[ri]); ns,sc = infer(rs[si])
        if supervised_weights is None:
            supervised = F.cross_entropy(n,labels[ci],label_smoothing=0.02)
        else:
            batch_weights = supervised_weights[ci]
            per_row = F.cross_entropy(n, labels[ci], label_smoothing=0.02, reduction='none')
            supervised = (per_row * batch_weights).sum() / batch_weights.sum()
        distill = F.kl_div(F.log_softmax(nr/temperature,dim=-1),rn[ri],reduction="batchmean")
        score_distill = F.kl_div(F.log_softmax(ns/temperature,dim=-1),sn[si],reduction="batchmean")
        score_anchor = F.mse_loss(sc,ss[si])+0.25*F.mse_loss(sr,rscore[ri])
        anchor = sum((p-p0).square().sum() for p,p0 in zip(params,originals))
        # The mixed donor will be installed only as the factual specialist.
        # Do not distil contested legacy NLI targets into the repaired corpus.
        loss = supervised+0.02*anchor if mixed_sha else supervised+1.5*distill+1.0*score_distill+1.5*score_anchor+0.02*anchor
        if retained is not None:
            batch_size = min(72, len(retained))
            ri_old = (sample_grouped_retention(groups, batch_size, retention_rng)
                      if a.retention_sampling == 'group-balanced' else
                      retention_rng.choice(len(retained), size=batch_size, replace=False))
            retention_draw_counts.update(train[retained[int(i)]]['kind'] for i in ri_old)
            old_logits,_ = infer(tr[[retained[int(i)] for i in ri_old]])
            retention_loss = F.kl_div(F.log_softmax(old_logits/retention_temperature,dim=-1),teacher_targets[ri_old],reduction='batchmean')*retention_temperature**2
            loss = loss + retention_weight*retention_loss
        opt.zero_grad(set_to_none=True); loss.backward()
        torch.nn.utils.clip_grad_norm_(params,1.0,error_if_nonfinite=True); opt.step(); schedule.step()
        if (step+1)%100==0 or step+1==a.steps:
            rec={"step":step+1,"loss":float(loss.detach()),"relation_ce":float(supervised.detach()),"score_anchor":float(score_anchor.detach())}
            if retained is not None: rec['retention_kl']=float(retention_loss.detach())
            history.append(rec); print(rec,flush=True)
    # Measure the actual row-quantized weights, not an optimistic float model.
    nc = v["v96"]["noul_cross"]
    with torch.no_grad():
        for mod, wn,bn in [(net.noul_xa_proj,"xa_proj","xa_bias"),(net.noul_esim_lin,"esim_w","esim_b"),(net.noul_cross_hidden_lin,"cross_hidden_w","cross_hidden_b")]:
            nc[wn] = v96.qmat_dict(mod.weight.detach().cpu().float().numpy())
            nc[bn] = mod.bias.detach().cpu().float().tolist()
            mod.weight.copy_(torch.from_numpy(v98._dequant_qmat(nc[wn])).to(device))
        v["w_nli"] = net.head_nli.weight.detach().cpu().float().tolist()
        v["b_nli"] = net.head_nli.bias.detach().cpu().float().tolist()
        after = {"train":metrics(tr,labels,train),"holdout":metrics(ht,held_labels,held)}
        if retained is not None:
            held_after,_ = all_infer(ht)
            retention_report = paired_retention(held,held_before,held_after.argmax(-1).cpu().tolist())
        after_nr, after_sr = all_infer(rr); after_ns, after_ss = all_infer(rs)
        replay_metrics = {"relation_kl":float(F.kl_div(F.log_softmax(after_nr/temperature,dim=-1),rn,reduction="batchmean")),"score_nli_kl":float(F.kl_div(F.log_softmax(after_ns/temperature,dim=-1),sn,reduction="batchmean")),"score_logit_mae":float((after_ss-ss).abs().mean()),"relation_score_logit_mae":float((after_sr-rscore).abs().mean())}
    print("after",json.dumps({k:{kk:vv for kk,vv in z.items() if kk!='by_kind'} for k,z in after.items()}),flush=True)
    v["model_tag"] = f"v99_3_scoped_relations_seed{a.seed}"
    spec["provenance"]["trained_on"] = "v9_9_3_mixed_factual_specialist_donor" if mixed_sha else "v9_9_3_scoped_synthetic_relations_with_distillation"
    size=v96.write_alrsr1_file(spec,np.frombuffer(base_raw[18+meta_len:-32],dtype=np.int8),a.out)
    audit={"schema":1,"development_only":True,"formal_qualification":False,"base_sha256":sha(a.base),"artifact":a.out.as_posix(),"artifact_sha256":sha(a.out),"artifact_bytes":size,"training_bundle_sha256":sha(bundle_path),"trainer_sha256":sha(Path(__file__)),"generator_sha256":sha(Path(__file__).with_name("v9_9_3_relation_training_data.py")),"train_inventory_sha256":fingerprint(train),"holdout_inventory_sha256":fingerprint(held),"train_rows":len(train),"holdout_rows":len(held),"train_families":len({r['family'] for r in train}),"holdout_families":len({r['family'] for r in held}),"train_labels":dict(Counter(r['label'] for r in train)),"replay_relation_pairs":len(rr),"replay_score_pairs":len(rs),"quarantined_score_groups":len(conflicts),"trainable_parameters":sum(p.numel() for p in params),"steps":a.steps,"seed":a.seed,"device":a.device,"before":before,"after_quantized":after,"replay_diagnostics":replay_metrics,"loss_history":history,"training_seconds":time.perf_counter()-started,"unchanged_operating_points":True,"limitations":["Synthetic supervision and synthetic holdout are not human-reviewed qualification.","New examples have distinct predicate families but shared generation templates; generalization is not established.","Replay distills the base model, not corrected independent labels.","Shared NOUL/Score relation trunk changed; full acceptance evaluation is required."]}
    a.audit.parent.mkdir(parents=True,exist_ok=True)
    if supervised_weights is not None:
        audit.update(hard_example_weight=a.hard_example_weight, hard_example_count=sum(hard_counts.values()), hard_example_counts_by_kind=dict(hard_counts), supervised_weights_sha256=fingerprint(weights))
    if mixed_sha:
        if sha(a.mixed_supervision)!=mixed_sha:raise ValueError('Supervision changed during training')
        audit.update(mixed_supervision_sha256=mixed_sha,legacy_distillation_used=False,limitations=['Source-separated ASSIN2 annotations and synthetic negation contrasts; not independent qualification.','Donor is research-only and must be composed with the unchanged legacy Score and Choice branches.','Replay metrics are diagnostics only; contested legacy targets were not used in the loss.'])
    if retained is not None:
        if sha(a.retention_corpus)!=retention_sha: raise ValueError('Retention corpus changed during training')
        audit.update(retention_corpus_sha256=retention_sha,retention_training_rows=len(retained),retention_temperature=retention_temperature,retention_weight=retention_weight,retention_paired_holdout=retention_report,retention_teacher_sha256=sha(a.base))
        audit.update(retention_inventory_count=retention_inventory_count,retention_correct_only=a.retain_correct_only,retention_indices_sha256=fingerprint(retained))
        audit.update(retention_sampling=a.retention_sampling, retention_group_count=len(groups), retention_draw_counts=dict(retention_draw_counts), retention_sampler_sha256=sha(Path(__file__).with_name('v9_9_3_retention_data.py')))
        audit['limitations'].append('Retention targets are predictions of the frozen prior specialist on prior training rows only; neither holdout nor Decisions labels enter the loss.')
        if a.retain_correct_only:
            audit['limitations'].append('Only teacher predictions agreeing with the clean training labels are distilled. This constrains known-correct training behavior, not independent generalization.')
    with a.audit.open("x",encoding="utf-8") as f: json.dump(audit,f,indent=2); f.write("\n")
    print("artifact",audit["artifact_sha256"],"replay",replay_metrics,flush=True)


if __name__ == "__main__":
    main()

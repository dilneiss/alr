#!/usr/bin/env python3
"""Train a multilingual ordinal relation / criterion-evidence selector head.

Training sources are InferBR/train (MIT; reviewer-agreed PT-BR NLI) and a
document-disjoint HotpotQA train sample (CC BY-SA 4.0; English multi-hop
support selection). InferBR/val is calibration/dev only. HANS, InferBR/test and
HotpotQA/validation are deliberately not opened by this trainer.

The frozen V9.9.3 semantic encoder is not updated. The trained component is a
small residual record/criterion head over the 45 existing semantic pair
features. Outputs remain local research artifacts pending validation/licensing.
"""
from __future__ import annotations

import argparse
import csv
import hashlib
import json
import random
import re
import sys
from collections import Counter
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from v9_9_3_train_record_criterion_research import (  # noqa: E402
    DEVICE,
    FEATURE_DIM,
    JointHead,
    capture,
    groups_for,
    legacy,
    load_corpora,
    prepare,
    sha,
)

torch.set_num_threads(2)
LABELS = {"Contradiction": 0, "Neutral": 1, "Entailment": 2}
PT_LEVELS = (
    "A premissa contradiz a hipótese: {hypothesis}",
    "A premissa é neutra em relação à hipótese: {hypothesis}",
    "A premissa implica a hipótese: {hypothesis}",
)
STOP = set("a an and are as at be by for from has have he her hers him his i in is it its of on or our ours she that the their theirs them they this to was were will with you your".split())


def digest(value: str) -> str:
    return hashlib.sha256(value.encode("utf-8")).hexdigest()


def norm(text: str) -> str:
    return " ".join(re.findall(r"[\w]+", text.casefold(), flags=re.UNICODE))


def tokens(text: str) -> set[str]:
    return {token for token in norm(text).split() if len(token) > 2 and token not in STOP}


def overlap(query: str, sentence: str) -> float:
    q, s = tokens(query), tokens(sentence)
    if not q or not s:
        return 0.0
    return len(q & s) / len(q)


def read_jsonl(path: Path) -> list[dict]:
    with path.open("r", encoding="utf-8") as stream:
        return [json.loads(line) for line in stream if line.strip()]


def read_csv(path: Path) -> list[dict]:
    with path.open("r", encoding="utf-8-sig", newline="") as stream:
        return list(csv.DictReader(stream))


def inferbr_groups(path: Path, part: str, *, limit_per_label: int | None, seed: int,
                   excluded_hypotheses: set[str] | None = None) -> list[dict]:
    rows = read_csv(path)
    excluded_hypotheses = excluded_hypotheses or set()
    by_label: dict[int, list[tuple[int, dict]]] = {0: [], 1: [], 2: []}
    for index, row in enumerate(rows):
        if row.get("low_quality") != "N" or row.get("reviwers_output") not in LABELS:
            continue
        hypothesis = row["hypothesis"].strip()
        premise = row["premise"].strip()
        if not hypothesis or not premise or norm(hypothesis) in excluded_hypotheses:
            continue
        label = LABELS[row["reviwers_output"]]
        by_label[label].append((index, row))
    rng = random.Random(seed)
    selected = []
    for label, items in by_label.items():
        items.sort(key=lambda pair: digest(f"{seed}:{pair[0]}:{pair[1]['hypothesis']}"))
        if limit_per_label is not None:
            items = items[:limit_per_label]
        selected.extend((index, row, label) for index, row in items)
    selected.sort(key=lambda item: digest(f"{seed}:{item[0]}:{item[1]['premise']}"))
    groups = []
    for index, row, label in selected:
        hypothesis = row["hypothesis"].strip()
        premise = row["premise"].strip()
        levels = [level.format(hypothesis=hypothesis) for level in PT_LEVELS]
        target_sha = digest(f"inferbr:{part}:{index}:{premise}:{hypothesis}:{label}")
        groups.append({
            "id": f"inferbr:{part}:{index}",
            "part": part,
            "mode": "single",
            "family": "inferbr",
            "language": "pt-BR",
            "levels": levels,
            "records": [premise],
            "record_gold_levels": [label],
            "target": 0,
            "gold": label,
            "target_sha256": target_sha,
            "rubric_id": "inferbr-ordinal-nli-v1",
            "metadata": {
                "source_row_index": index,
                "reviewer_label": row["reviwers_output"],
                "generated_label": row.get("label"),
                "low_quality": row.get("low_quality"),
            },
        })
    return groups


def hotpot_row_groups(row: dict, part: str) -> list[dict]:
    question = row["question"].strip()
    context = row["context"]
    titles = context["title"]
    sentences = context["sentences"]
    support = list(zip(row["supporting_facts"]["title"], row["supporting_facts"]["sent_id"]))
    support_set = {(title, int(index)) for title, index in support}
    groups = []
    seen = set()
    for support_index, (title, sent_index) in enumerate(support):
        key = (title, int(sent_index))
        if key in seen or title not in titles:
            continue
        seen.add(key)
        title_index = titles.index(title)
        if not 0 <= int(sent_index) < len(sentences[title_index]):
            continue
        positive = sentences[title_index][int(sent_index)].strip()
        if not positive:
            continue
        negatives = []
        for doc_title, doc_sentences in zip(titles, sentences):
            for local_index, sentence in enumerate(doc_sentences):
                if (doc_title, local_index) in support_set:
                    continue
                sentence = sentence.strip()
                if not sentence:
                    continue
                # Same-document candidates receive a small hard-negative bonus.
                score = overlap(question, sentence) + (0.15 if doc_title == title else 0.0)
                negatives.append((score, doc_title, sentence, local_index))
        negatives.sort(key=lambda item: (-item[0], digest(f"{row['id']}:{item[1]}:{item[3]}")))
        chosen = negatives[:2]
        if len(chosen) < 2:
            continue
        records = [f"Document: {title}\nSentence: {positive}"] + [
            f"Document: {doc_title}\nSentence: {sentence}"
            for _, doc_title, sentence, _ in chosen
        ]
        record_labels = [1, 0, 0]
        order = list(range(3))
        random.Random(int(digest(f"{row['id']}:{support_index}")[:8], 16)).shuffle(order)
        records = [records[i] for i in order]
        record_labels = [record_labels[i] for i in order]
        target = record_labels.index(1)
        levels = [
            f"This sentence does not provide a supporting fact for answering the question from document {title}: {question}",
            f"This sentence provides a supporting fact for answering the question from document {title}: {question}",
        ]
        target_sha = digest(f"hotpotqa:{row['id']}:{title}:{sent_index}:{positive}")
        groups.append({
            "id": f"hotpotqa:{part}:{row['id']}:{support_index}",
            "question_id": row["id"],
            "support_title": title,
            "support_sentence_id": int(sent_index),
            "part": part,
            "mode": "multi",
            "family": "hotpotqa",
            "language": "en",
            "levels": levels,
            "records": records,
            "record_gold_levels": record_labels,
            "target": target,
            "gold": 1,
            "target_sha256": target_sha,
            "rubric_id": digest(f"hotpotqa:{title}:{question}")[:20],
        })
    return groups


def hotpot_groups(rows: list[dict], part: str, *, allowed_ids: set[str] | None = None) -> list[dict]:
    groups = []
    for row in rows:
        if allowed_ids is not None and row["id"] not in allowed_ids:
            continue
        groups.extend(hotpot_row_groups(row, part))
    return groups


def record_labels_tensor(groups: list[dict], max_records: int) -> torch.Tensor:
    labels = torch.full((len(groups), max_records), -1, dtype=torch.long, device=DEVICE)
    for i, group in enumerate(groups):
        values = group.get("record_gold_levels")
        if values is None:
            values = [-1] * len(group["records"])
            values[group["target"]] = group["gold"]
        labels[i, :len(values)] = torch.tensor(values, dtype=torch.long, device=DEVICE)
    return labels


def capture_all(groups: list[dict], base: Path, extractor: Path, batch_size: int = 256):
    all_features, all_joined, request_hashes = [], [], []
    model_sha = None
    for start in range(0, len(groups), batch_size):
        chunk = groups[start:start + batch_size]
        features, joined, _, chunk_model_sha, request_sha = capture(chunk, base, extractor)
        if model_sha is None:
            model_sha = chunk_model_sha
        elif model_sha != chunk_model_sha:
            raise ValueError("feature model changed between batches")
        all_features.extend(features)
        all_joined.extend(joined)
        request_hashes.append(request_sha)
    return all_features, all_joined, model_sha, digest("\n".join(request_hashes)), request_hashes


def metrics(logp: torch.Tensor, groups: list[dict], indices: list[int], temperature: float = 1.0) -> dict:
    predictions, golds, confidences = [], [], []
    nll, brier, rps = [], [], []
    for i in indices:
        levels = len(groups[i]["levels"])
        probs = torch.softmax(logp[i, :levels] / temperature, dim=0)
        prediction = int(probs.argmax())
        gold = int(groups[i]["gold"])
        predictions.append(prediction)
        golds.append(gold)
        confidences.append(float(probs.max()))
        nll.append(float(-probs[gold].clamp_min(1e-12).log()))
        target = F.one_hot(torch.tensor(gold), num_classes=levels).float()
        brier.append(float((probs - target).square().sum()))
        if levels > 1:
            rps.append(float((probs.cumsum(0)[:-1] - (torch.arange(levels - 1) >= gold).float()).square().mean()))
    classes = sorted(set(golds))
    f1s = []
    for label in classes:
        tp = sum(p == label and y == label for p, y in zip(predictions, golds))
        fp = sum(p == label and y != label for p, y in zip(predictions, golds))
        fn = sum(p != label and y == label for p, y in zip(predictions, golds))
        precision = tp / max(1, tp + fp)
        recall = tp / max(1, tp + fn)
        f1s.append(2 * precision * recall / max(1e-12, precision + recall))
    correct = [int(p == y) for p, y in zip(predictions, golds)]
    ece = 0.0
    for bucket in range(10):
        members = [i for i, confidence in enumerate(confidences)
                   if bucket / 10 <= confidence < (bucket + 1) / 10 or (bucket == 9 and confidence == 1.0)]
        if members:
            accuracy = sum(correct[i] for i in members) / len(members)
            confidence = sum(confidences[i] for i in members) / len(members)
            ece += len(members) / len(correct) * abs(accuracy - confidence)
    return {
        "count": len(indices),
        "accuracy": sum(correct) / max(1, len(correct)),
        "macro_f1": sum(f1s) / max(1, len(f1s)),
        "nll": sum(nll) / max(1, len(nll)),
        "brier": sum(brier) / max(1, len(brier)),
        "rps": sum(rps) / max(1, len(rps)),
        "ece_10": ece,
        "confusion": {str(label): {str(pred): sum(y == label and p == pred for y, p in zip(golds, predictions))
                                  for pred in classes} for label in classes},
    }


def fit_temperature(logp: torch.Tensor, groups: list[dict], indices: list[int]) -> tuple[float, float]:
    best = (float("inf"), 1.0)
    for temperature in np.arange(0.50, 2.51, 0.025):
        score = metrics(logp, groups, indices, float(temperature))["nll"]
        if score < best[0]:
            best = (score, float(temperature))
    return best[1], best[0]


def permutation_error(net: JointHead, x: torch.Tensor, z: torch.Tensor,
                      rm: torch.Tensor, cm: torch.Tensor, groups: list[dict],
                      indices: list[int]) -> dict:
    max_logp = max_record = max_criterion = 0.0
    with torch.no_grad():
        for start in range(0, len(indices), 32):
            ix = indices[start:start + 32]
            xb, zb, rb = x[ix], z[ix], rm[ix]
            original_lp, original_r, original_c, *_ = net(xb, zb, rb, cm[ix])
            xp, zp = xb.clone(), zb.clone()
            permutations = []
            for local, group_index in enumerate(ix):
                count = len(groups[group_index]["records"])
                perm = torch.randperm(count, device=DEVICE)
                permutations.append(perm)
                xp[local, :count] = xb[local, perm]
                zp[local, :count] = zb[local, perm]
            perm_lp, perm_r, perm_c, *_ = net(xp, zp, rb, cm[ix])
            max_logp = max(max_logp, float((original_lp - perm_lp).abs().max()))
            for local, perm in enumerate(permutations):
                count = len(perm)
                r_back = torch.empty_like(perm_r[local, :count])
                c_back = torch.empty_like(perm_c[local, :count])
                r_back[perm] = perm_r[local, :count]
                c_back[perm] = perm_c[local, :count]
                max_record = max(max_record, float((original_r[local, :count] - r_back).abs().max()))
                max_criterion = max(max_criterion, float((original_c[local, :count] - c_back).abs().max()))
    return {"logp_invariance_max_abs": max_logp,
            "record_equivariance_max_abs": max_record,
            "criterion_equivariance_max_abs": max_criterion}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", type=Path, required=True)
    parser.add_argument("--extractor", type=Path, required=True)
    parser.add_argument("--data", type=Path, default=ROOT / "target/round42/data")
    parser.add_argument("--c22", type=Path, default=ROOT / "data/audit/v9/v9.9.3/score-supervision-reconstructed-c22.json")
    parser.add_argument("--c30", type=Path, default=ROOT / "data/audit/v9/v9.9.3/score-curriculum-c30-round2.json")
    parser.add_argument("--output", type=Path, default=ROOT / "target/round42/record-criterion-training.json")
    parser.add_argument("--inferbr-per-class", type=int, default=1800)
    parser.add_argument("--hotpot-train-groups", type=int, default=2000)
    parser.add_argument("--hotpot-dev-groups", type=int, default=400)
    parser.add_argument("--steps", type=int, default=400)
    args = parser.parse_args()
    if args.output.exists() or not 50 <= args.steps <= 1000:
        raise ValueError("existing output or invalid step budget")

    manifest_path = args.data / "manifest.json"
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    manifest_sha = sha(manifest_path)
    inferbr_train_path = args.data / "inferbr/train.csv"
    inferbr_val_path = args.data / "inferbr/val.csv"
    hotpot_train_path = args.data / "hotpotqa/distractor_train_sample.jsonl"

    inferbr_val_rows = read_csv(inferbr_val_path)
    excluded_hypotheses = {
        norm(row["hypothesis"])
        for row in inferbr_val_rows
        if row.get("hypothesis", "").strip()
    }
    inferbr_train = inferbr_groups(
        inferbr_train_path, "inferbr_train", limit_per_label=args.inferbr_per_class,
        seed=42, excluded_hypotheses=excluded_hypotheses,
    )
    inferbr_val = inferbr_groups(inferbr_val_path, "inferbr_val", limit_per_label=None, seed=43)

    hotpot_train_rows = read_jsonl(hotpot_train_path)
    train_rows = hotpot_train_rows
    dev_ids = {
        row["id"] for row in train_rows
        if int(digest(f"hotpot-internal-dev:{row['id']}")[:8], 16) % 5 == 0
    }
    train_ids = {row["id"] for row in train_rows} - dev_ids
    hotpot_train = hotpot_groups(train_rows, "hotpot_train", allowed_ids=train_ids)
    hotpot_dev = hotpot_groups(train_rows, "hotpot_dev", allowed_ids=dev_ids)
    hotpot_train.sort(key=lambda group: digest(group["target_sha256"]))
    hotpot_dev.sort(key=lambda group: digest(group["target_sha256"]))
    hotpot_train = hotpot_train[:args.hotpot_train_groups]
    hotpot_dev = hotpot_dev[:args.hotpot_dev_groups]

    replay_parts, replay_held_keys = load_corpora(args.c22, args.c30)
    replay_groups = groups_for(replay_parts)
    for index, group in enumerate(replay_groups):
        group.setdefault("id", f"replay:{group['part']}:{group['target_sha256']}:{group['mode']}:{index}")
        if "record_gold_levels" not in group:
            labels = [-1] * len(group["records"])
            labels[group["target"]] = group["gold"]
            group["record_gold_levels"] = labels
    groups = replay_groups + inferbr_train + hotpot_train + inferbr_val + hotpot_dev
    train_indices = [i for i, group in enumerate(groups) if group["part"].endswith("_train")]
    inferbr_val_indices = [i for i, group in enumerate(groups) if group["part"] == "inferbr_val"]
    hotpot_dev_indices = [i for i, group in enumerate(groups) if group["part"] == "hotpot_dev"]
    replay_holdout_indices = [i for i, group in enumerate(groups) if group["part"].endswith("_holdout")]
    if not train_indices or not inferbr_val_indices or not hotpot_dev_indices:
        raise ValueError("missing training or development partition")

    base_raw = args.base.read_bytes()
    if base_raw[:8] != b"ALRSR1\0\0" or hashlib.sha256(base_raw[:-32]).digest() != base_raw[-32:]:
        raise ValueError("invalid base model artifact")
    size = int.from_bytes(base_raw[14:18], "little") & 0x7fffffff
    spec = json.loads(base_raw[18:18 + size])
    score_head = spec["v95"]["score_head"]
    pair_weights = torch.tensor(score_head["pair_weights"], dtype=torch.float32)
    pair_temp = max(float(score_head["pair_temp"]), 0.1)

    captured, joined, feature_model_sha, feature_request_sha, chunk_hashes = capture_all(
        groups, args.base, args.extractor
    )
    if feature_model_sha != sha(args.base):
        raise ValueError("feature extractor used a different base artifact")
    x, z, rm, cm, mean, scale = prepare(captured, groups, pair_weights, pair_temp, train_indices)
    x, z, rm, cm = (value.to(DEVICE) for value in (x, z, rm, cm))
    gold = torch.tensor([group["gold"] for group in groups], dtype=torch.long, device=DEVICE)
    target = torch.tensor([group["target"] for group in groups], dtype=torch.long, device=DEVICE)
    record_gold = record_labels_tensor(groups, x.shape[1])
    train_set = set(train_indices)
    dev_indices = inferbr_val_indices + hotpot_dev_indices + replay_holdout_indices

    joined_logp = torch.full((len(groups), cm.shape[-1]), -1e9)
    for i, feature_rows in enumerate(joined):
        joined_logp[i, :len(feature_rows)] = legacy(feature_rows, pair_weights, pair_temp).log_softmax(0)

    baseline_model = JointHead(x.shape[-1] // 3).to(DEVICE)
    with torch.no_grad():
        baseline_lp, baseline_rec, *_ = baseline_model(x, z, rm, cm)
    baseline = {
        "inferbr_validation": metrics(joined_logp, groups, inferbr_val_indices),
        "inferbr_validation_zero_residual": metrics(baseline_lp.detach().cpu(), groups, inferbr_val_indices),
        "hotpot_internal_dev_zero_residual": metrics(baseline_lp.detach().cpu(), groups, hotpot_dev_indices),
        "score_replay_holdout_zero_residual": metrics(baseline_lp.detach().cpu(), groups, replay_holdout_indices),
        "hotpot_internal_dev_record_selection_accuracy": sum(
            int(baseline_rec[i].argmax()) == groups[i]["target"] for i in hotpot_dev_indices
        ) / max(1, len(hotpot_dev_indices)),
    }

    seed_results = {}
    candidate_paths = []
    for seed in (101, 104, 107):
        torch.manual_seed(seed)
        if torch.cuda.is_available():
            torch.cuda.manual_seed_all(seed)
        rng = np.random.default_rng(seed)
        model = JointHead(x.shape[-1] // 3).to(DEVICE)
        optimizer = torch.optim.AdamW(model.parameters(), lr=0.0015, weight_decay=0.02)
        for step in range(args.steps):
            batch = rng.choice(train_indices, min(64, len(train_indices)), replace=False)
            index = torch.tensor(batch, dtype=torch.long, device=DEVICE)
            lp, rec, criterion_logits, criterion_delta, record_delta = model(x[index], z[index], rm[index], cm[index])
            labels = record_gold[index]
            valid_records = (labels >= 0) & rm[index]
            criterion_loss = F.cross_entropy(criterion_logits[valid_records], labels[valid_records])
            record_loss = F.cross_entropy(rec, target[index])
            joint_loss = F.nll_loss(lp, gold[index])
            positions = torch.arange(cm.shape[-1], device=DEVICE)
            valid_levels = positions[None, :] < (cm[index].sum(1)[:, None] - 1)
            rps = (((lp.exp().cumsum(1) - (positions[None, :] >= gold[index, None]).float()).square()
                    * valid_levels).sum(1) / valid_levels.sum(1).clamp_min(1)).mean()
            teacher_correct = valid_records & (z[index].argmax(-1) == labels)
            if teacher_correct.any():
                retention = F.kl_div(
                    F.log_softmax(criterion_logits[teacher_correct], dim=-1),
                    F.softmax(z[index][teacher_correct], dim=-1),
                    reduction="batchmean",
                )
            else:
                retention = torch.zeros((), device=DEVICE)
            mask = rm[index][..., None] & cm[index][:, None, :]
            regularization = ((criterion_delta.square() * mask).sum() / mask.sum().clamp_min(1)
                              + (record_delta.square() * rm[index]).sum() / rm[index].sum().clamp_min(1))
            loss = joint_loss + 0.55 * criterion_loss + 0.25 * record_loss + 0.15 * rps + 0.08 * retention + 0.01 * regularization
            optimizer.zero_grad(set_to_none=True)
            loss.backward()
            torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0, error_if_nonfinite=True)
            optimizer.step()

        with torch.no_grad():
            logp, rec, *_ = model(x, z, rm, cm)
            calibration_temperature, calibration_nll = fit_temperature(logp.detach().cpu(), groups, inferbr_val_indices)
            inferbr_metrics = metrics(logp.detach().cpu(), groups, inferbr_val_indices, calibration_temperature)
            hotpot_metrics = metrics(logp.detach().cpu(), groups, hotpot_dev_indices, 1.0)
            record_acc = sum(int(rec[i].argmax()) == groups[i]["target"] for i in hotpot_dev_indices) / max(1, len(hotpot_dev_indices))
            permutation = permutation_error(model, x, z, rm, cm, groups, hotpot_dev_indices[:128])
        weights = {name: tensor.detach().cpu().tolist() for name, tensor in model.state_dict().items()}
        head = {
            "schema": "alr.record-criterion-head.v1",
            "feature_dim": FEATURE_DIM,
            "normalization": {"mean": mean.tolist(), "scale": scale.tolist()},
            "weights": weights,
            "temperature": calibration_temperature,
            "max_records": 8,
            "training_manifest_sha256": manifest_sha,
            "base_model_sha256": sha(args.base),
            "feature_extractor_model_sha256": feature_model_sha,
            "feature_request_sha256": feature_request_sha,
        }
        head_path = args.output.resolve().parent / f"record-criterion-seed{seed}.json"
        head_path.parent.mkdir(parents=True, exist_ok=True)
        head_path.write_text(json.dumps(head, ensure_ascii=False, sort_keys=True, separators=(",", ":")), encoding="utf-8")
        candidate_paths.append({"path": str(head_path.resolve().relative_to(ROOT)), "sha256": sha(head_path)})
        seed_results[str(seed)] = {
            "inferbr_validation": inferbr_metrics,
            "inferbr_validation_calibration_nll": calibration_nll,
            "hotpot_internal_dev": hotpot_metrics,
            "hotpot_record_selection_accuracy": record_acc,
            "score_replay_holdout": metrics(logp.detach().cpu(), groups, replay_holdout_indices),
            "permutation_consistency": permutation,
            "head": candidate_paths[-1],
        }
        print("seed", seed, "pt-val", inferbr_metrics["accuracy"], inferbr_metrics["macro_f1"],
              "hotpot-dev-record", record_acc, "permutation", permutation, flush=True)

    selected_seed = max(
        seed_results,
        key=lambda seed: 0.5 * seed_results[seed]["inferbr_validation"]["macro_f1"]
        + 0.5 * seed_results[seed]["hotpot_record_selection_accuracy"],
    )

    if sha(args.base) != feature_model_sha or sha(manifest_path) != manifest_sha:
        raise ValueError("training inputs changed during experiment")
    train_inventory_sha = digest(json.dumps(
        [{k: group[k] for k in ("id", "part", "levels", "records", "record_gold_levels", "target", "gold", "target_sha256")}
         for group in groups if group["part"].endswith("_train")],
        ensure_ascii=False, sort_keys=True, separators=(",", ":"),
    ))
    dev_inventory_sha = digest(json.dumps(
        [{k: group[k] for k in ("id", "part", "levels", "records", "record_gold_levels", "target", "gold", "target_sha256")}
        for group in groups if group["part"].endswith("_val") or group["part"] == "hotpot_dev" or group["part"].endswith("_holdout")],
        ensure_ascii=False, sort_keys=True, separators=(",", ":"),
    ))
    report = {
        "development_only": True,
        "formal_qualification": False,
        "promotion_eligible": False,
        "blind_test_opened": False,
        "sealed_final_data_accessed": False,
        "main_benchmark_accessed": False,
        "data_manifest_sha256": manifest_sha,
        "base_model_sha256": sha(args.base),
        "feature_extractor_sha256": sha(args.extractor),
        "feature_extractor_model_sha256": feature_model_sha,
        "feature_request_sha256_by_batch": chunk_hashes,
        "feature_request_combined_sha256": feature_request_sha,
        "trainer_sha256": sha(Path(__file__)),
        "train_inventory_sha256": train_inventory_sha,
        "dev_inventory_sha256": dev_inventory_sha,
        "feature_dim": FEATURE_DIM,
        "device": str(DEVICE),
        "cuda_available": torch.cuda.is_available(),
        "optimizer_seeds": [101, 104, 107],
        "steps_per_seed": args.steps,
        "inferbr_train_groups": len(inferbr_train),
        "inferbr_val_groups": len(inferbr_val),
        "score_replay_train_groups": sum(group["part"].endswith("_train") for group in replay_groups),
        "score_replay_holdout_groups": len(replay_holdout_indices),
        "score_replay_held_rubric_keys_sha256": replay_held_keys,
        "hotpot_train_rows": len(train_rows),
        "hotpot_train_groups": len(hotpot_train),
        "hotpot_internal_dev_groups": len(hotpot_dev),
        "hotpot_train_support_titles": len(set().union(*(set(row["supporting_facts"]["title"]) for row in train_rows))),
        "hotpot_validation_opened": False,
        "normalization_fit": "training groups only",
        "seed_selection_rule": "highest mean of InferBR validation macro-F1 and HotpotQA internal-dev record-selection accuracy; no blind split used",
        "selected_seed_from_internal_dev": int(selected_seed),
        "baseline": baseline,
        "losses": ["joint ordinal NLL", "per-record criterion CE", "record selection CE", "ranked probability score", "correct-baseline KL retention", "L2 residual regularization"],
        "results": seed_results,
        "candidate_heads": candidate_paths,
        "limitations": [
            "The encoder is frozen; only a small residual record/criterion head is trained.",
            "HotpotQA is English; InferBR supplies reviewer-agreed Brazilian Portuguese NLI.",
            "HotpotQA is CC BY-SA 4.0; weights remain local pending derivative-work licensing review.",
            "The blind HANS, InferBR test and HotpotQA validation inventories are not opened by this trainer.",
            "No production V95 artifact is modified or activated by this script.",
        ],
    }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(report, ensure_ascii=False, sort_keys=True, indent=2), encoding="utf-8")
    print(json.dumps({"output": str(args.output.resolve().relative_to(ROOT)), "sha256": sha(args.output),
                      "train_inventory_sha256": train_inventory_sha, "dev_inventory_sha256": dev_inventory_sha,
                      "results": {seed: {"pt_macro_f1": row["inferbr_validation"]["macro_f1"],
                                         "pt_accuracy": row["inferbr_validation"]["accuracy"],
                                         "hotpot_record_acc": row["hotpot_record_selection_accuracy"]}
                                  for seed, row in seed_results.items()}}, indent=2))


if __name__ == "__main__":
    main()

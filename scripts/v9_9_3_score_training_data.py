"""Score training-only corpus hygiene and context augmentation.

Conflicting labels are quarantined as a group, never voted or inferred from
the model. Augmentations preserve the target case and mark unrelated records
explicitly. Only training rows may supply distractors.
"""
from __future__ import annotations

import hashlib
import json
from collections import defaultdict


def clean_score_rows(raw_rows):
    groups = defaultdict(list)
    for row in raw_rows:
        if row.get("abstain"):
            continue
        text, levels, label = row["text"], row["levels"], row["gold_level"]
        if not isinstance(text, str) or not text.strip() or not isinstance(levels, list) or len(levels) < 2 or any(not isinstance(s, str) or not s.strip() for s in levels) or type(label) is not int or not 0 <= label < len(levels):
            raise ValueError("Invalid registered Score row")
        groups[(text, tuple(levels))].append(row)
    rows, conflicts, redundant = [], [], 0
    for key, entries in groups.items():
        labels = sorted({row["gold_level"] for row in entries})
        if len(labels) != 1:
            conflicts.append({"input_sha256": hashlib.sha256(json.dumps(key, ensure_ascii=False).encode()).hexdigest(), "labels": labels, "rows": len(entries)})
            continue
        rows.append(entries[0])
        redundant += len(entries)-1
    return rows, conflicts, redundant


def contextual_variants(row, training_rows, rng, token_length, max_length):
    """Return at most two variants, keeping the entire target in the context.

    No held-out rows or unlabelled model predictions may supply distractors.
    This is synthetic invariance supervision, not a new human-labelled task.
    """
    pool = [other for other in training_rows if other["levels"] != row["levels"] and other["text"] != row["text"]]
    if not pool:
        return []
    # Use the original evidence text verbatim and an explicit record boundary.
    # Avoid ambiguous scope: the unrelated case is explicitly not the target.
    portuguese = row.get("language") == "pt"
    target = "Caso alvo" if portuguese else "Target case"
    irrelevant = "Caso anterior não relacionado" if portuguese else "Unrelated archived case"
    for i in rng.permutation(len(pool)):
        other = pool[int(i)]["text"]
        a = f"{target}: {row['text']}\n{irrelevant}: {other}"
        b = f"{irrelevant}: {other}\n{target}: {row['text']}"
        if token_length(a) < max_length and token_length(b) < max_length:
            return [a, b]
    return []

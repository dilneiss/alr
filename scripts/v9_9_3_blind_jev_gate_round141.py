#!/usr/bin/env python3
"""Fail-closed, SHA-pinned, offline blind ALR/JEV evaluation.

Preflight locks *unlabeled* requests and both independent prediction captures
against a separately supplied gold-file SHA. Evaluation imports gold only
after the preflight hash is pinned. No model, threshold, or gold labels are
trained or changed here. Self-attested external provenance is not proof of
independence: outputs never authorize automatic production promotion.
"""

from __future__ import annotations

import argparse
import copy
import hashlib
import json
import math
import random
import re
import statistics
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
FROZEN_PREREG_PATH = (ROOT / "docs/protocols/"
                      "v9.9.3-round138-blind-jev-preregistration.json")
# Independently frozen before this comparator was implemented. The CLI must
# reject a replacement protocol even if its caller provides a new file hash.
FROZEN_PREREG_SHA256 = "112937a4670832b876ad0fa0878219af9edd1a06417bf08e1cafa39068cd12a0"
SCHEMA = "alr.v9.9.3.blind-jev-capture.v1"
PREREG_SCHEMA = "alr.v9.9.3.blind-jev-preregistration.v1"
PREFLIGHT_SCHEMA = "alr.v9.9.3.blind-jev-preflight.v1"
REPORT_SCHEMA = "alr.v9.9.3.blind-jev-comparison.v4"
STATES = frozenset({"RESOLVED", "UNKNOWN", "CONFLICTING_EVIDENCE"})
STATUSES = frozenset({"ok", "failed", "unsupported", "not_captured"})
PRIMITIVES = frozenset({"noul", "choice", "score"})
LANGUAGES = frozenset({"pt-BR", "en"})
SHA_RE = re.compile(r"^[a-f0-9]{64}$")
UNSAFE_PATH_PARTS = frozenset({"sealed_final", "sealed-final", "validation_v2", "v2_validation"})
LEAK_KEYS = frozenset({"gold", "gold_answer", "ground_truth", "expected",
                       "expected_answer", "correct_answer", "label", "target_label"})


def require(condition: bool, message: str) -> None:
    if not condition:
        raise ValueError(message)


def canonical(value: object) -> bytes:
    return json.dumps(value, sort_keys=True, separators=(",", ":"),
                      ensure_ascii=False, allow_nan=False).encode("utf-8")


def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def digest(value: object) -> str:
    return sha(canonical(value))


def valid_sha(value: object) -> bool:
    return isinstance(value, str) and SHA_RE.fullmatch(value) is not None


def finite_number(value: object) -> bool:
    return type(value) in (int, float) and math.isfinite(value)


def object_with_unique_keys(pairs: list[tuple[str, object]]) -> dict:
    output = {}
    for key, value in pairs:
        require(key not in output, "duplicate JSON key")
        output[key] = value
    return output


def read_pinned(path: Path, expected: str) -> object:
    require(valid_sha(expected), "SHA-256 pin is mandatory")
    path = path.resolve()
    require(not (set(part.lower() for part in path.parts) & UNSAFE_PATH_PARTS),
            "sealed-final and Validation V2 paths are prohibited")
    raw = path.read_bytes()
    require(sha(raw) == expected, "SHA-256 pin mismatch")
    return json.loads(raw, object_pairs_hook=object_with_unique_keys,
                      parse_constant=lambda value: (_ for _ in ()).throw(
                          ValueError(f"non-finite JSON constant: {value}")))


def indexed(rows: object, context: str) -> dict[str, dict]:
    require(isinstance(rows, list) and len(rows) > 0, f"{context}: nonempty row list required")
    records = {}
    for row in rows:
        require(isinstance(row, dict) and isinstance(row.get("id"), str)
                and bool(row["id"].strip()) and row["id"] not in records,
                f"{context}: duplicate, empty or missing row ID")
        records[row["id"]] = row
    return records


def reject_gold_leaks(value: object) -> None:
    if isinstance(value, dict):
        for key, child in value.items():
            require(key.casefold() not in LEAK_KEYS,
                    "gold/expected label detected in unlabeled request or capture")
            reject_gold_leaks(child)
    elif isinstance(value, list):
        for child in value:
            reject_gold_leaks(child)


def verify_preregistration(protocol: object) -> dict:
    require(isinstance(protocol, dict)
            and protocol.get("schema") == PREREG_SCHEMA
            and protocol.get("round") == 138
            and protocol.get("partition") == "independent_blind",
            "unexpected preregistration schema, round or partition")
    require(set(protocol.get("source_languages", [])) == LANGUAGES
            and set(protocol.get("primitives", [])) == PRIMITIVES,
            "preregistration must cover both languages and all primitives")
    require(valid_sha(protocol.get("candidate_source_sha256"))
            and valid_sha(protocol.get("frozen_development_candidate_sha256")),
            "pinned candidate identities are required")
    require(protocol.get("policy", {}).get("never_auto_promote") is True
            and protocol.get("policy", {}).get("do_not_read_validation_v2_or_sealed_final") is True
            and protocol.get("release", {}).get("qualifies_for_production_automatically") is False,
            "preregistration cannot authorize automatic promotion or held-out leakage")
    for field in ("minimum_per_primitive", "minimum_per_primitive_language",
                  "minimum_ood_cases", "minimum_unresolved_gold_cases",
                  "confidence_bins", "paired_bootstrap_repetitions"):
        require(type(protocol.get(field)) is int and protocol[field] > 0,
                f"invalid preregistered count {field}")
    require(type(protocol.get("paired_bootstrap_seed")) is int
            and 0 < protocol.get("paired_lower_quantile", -1) < 0.5,
            "bootstrap parameters must be fixed")
    require(protocol.get("score_tolerance") == 1,
            "SCORE tolerance must be exactly one ordinal level")
    return protocol


def validate_cases(document: object) -> dict[str, dict]:
    require(isinstance(document, dict) and document.get("schema") == SCHEMA
            and document.get("partition") == "independent_blind",
            "only independent-blind case inventory is allowed")
    require(document.get("source_type") in ("independently_annotated", "synthetic_test"),
            "source_type must be explicitly labeled")
    cases = indexed(document.get("cases"), "case inventory")
    for case in cases.values():
        require(set(case) == {"id", "language", "primitive", "ood", "request",
                              "request_sha256", "choice_ids", "score_levels"},
                "case schema must not include answers, gold or extraneous keys")
        require(case["language"] in LANGUAGES
                and case["primitive"] in PRIMITIVES and type(case["ood"]) is bool,
                "invalid case language, primitive or OOD marker")
        require(isinstance(case["request"], dict)
                and isinstance(case["request"].get("question"), str)
                and case["request"]["question"].strip(),
                "nonempty question must be pinned in the unlabeled request")
        reject_gold_leaks(case["request"])
        require(case["request_sha256"] == digest(case["request"]),
                "request SHA-256 does not match canonical request")
        if case["primitive"] == "choice":
            ids = case["choice_ids"]
            require(isinstance(ids, list) and len(ids) >= 2
                    and all(isinstance(v, str) and v.strip() for v in ids)
                    and len(set(ids)) == len(ids) and case["score_levels"] is None,
                    "CHOICE requires unique option IDs")
        elif case["primitive"] == "score":
            require(type(case["score_levels"]) is int
                    and 2 <= case["score_levels"] <= 256 and case["choice_ids"] == [],
                    "SCORE must declare ordered ordinal levels")
        else:
            require(case["choice_ids"] == [] and case["score_levels"] is None,
                    "NOUL cannot declare SCORE/CHOICE options")
    return cases


def validate_answer(answer: object, case: dict, gold: bool = False) -> None:
    require(isinstance(answer, dict) and set(answer) == {"state", "value"},
            "answer must have only state and value")
    state, value = answer["state"], answer["value"]
    require(state in STATES, "invalid answer state")
    if state != "RESOLVED":
        require(value is None, "UNKNOWN/CONFLICTING answers require a null value")
    elif case["primitive"] == "noul":
        require(type(value) is bool, "NOUL must have a Boolean answer")
    elif case["primitive"] == "choice":
        require(type(value) is str and value in case["choice_ids"],
                "CHOICE answer must be an existing option ID")
    else:
        require(finite_number(value)
                and 0 <= value <= case["score_levels"] - 1,
                "SCORE answer must be a bounded finite ordinal")
        if gold:
            require(float(value).is_integer(),
                    "independent SCORE gold must name an exact ordinal level")


def validate_capture(document: object, system: str, cases: dict,
                     cases_sha: str, protocol: dict) -> dict[str, dict]:
    require(isinstance(document, dict) and document.get("schema") == SCHEMA
            and document.get("partition") == "independent_blind"
            and document.get("system") == system
            and document.get("cases_sha256") == cases_sha,
            f"{system}: source or inventory mismatch")
    require(isinstance(document.get("capture_id"), str)
            and bool(document["capture_id"].strip()), "capture ID is required")
    provenance = document.get("provenance")
    require(isinstance(provenance, dict)
            and isinstance(provenance.get("model"), str)
            and provenance["model"].strip()
            and isinstance(provenance.get("provider"), str)
            and provenance["provider"].strip()
            and type(provenance.get("labels_visible_at_capture")) is bool
            and provenance["labels_visible_at_capture"] is False,
            "capture provenance and blinded collection attestation are required")
    require(type(provenance.get("raw_transcripts_verified")) is bool
            and type(provenance.get("independent_external")) is bool,
            "explicit provenance verification flags are required")
    if system == "alr":
        require(provenance["provider"].lower() == "alr"
                and provenance.get("source_sha256") == protocol["candidate_source_sha256"]
                and valid_sha(provenance.get("binary_sha256")),
                "ALR capture must pin the tested source and binary")
    else:
        require(provenance["provider"].lower() not in {"alr", "synthetic_alr"}
                and valid_sha(provenance.get("external_model_sha256")),
                "JEV capture must pin an independently identified external model")
    records = indexed(document.get("rows"), system)
    require(records.keys() == cases.keys(),
            "all case IDs, including failures, must be recorded by each system")
    for key, row in records.items():
        case = cases[key]
        require(set(row) == {"id", "request_sha256", "status", "answer",
                             "confidence_exact", "confidence_tolerant",
                             "raw_response_sha256"},
                "capture row has an unexpected or missing field")
        require(row["request_sha256"] == case["request_sha256"],
                "capture request digest mismatch")
        require(row["status"] in STATUSES, "invalid capture status")
        if row["status"] != "ok":
            require(row["answer"] is None and row["confidence_exact"] is None
                    and row["confidence_tolerant"] is None
                    and row["raw_response_sha256"] is None,
                    "unavailable capture cannot supply an answer or confidence")
            continue
        validate_answer(row["answer"], case)
        require(valid_sha(row["raw_response_sha256"]),
                "successful capture requires attested raw response bytes")
        for field in ("confidence_exact", "confidence_tolerant"):
            number = row[field]
            require(number is None or (finite_number(number) and 0 <= number <= 1),
                    f"invalid {field}")
        if case["primitive"] != "score":
            require(row["confidence_tolerant"] is None,
                    "tolerance confidence is defined for SCORE only")
    return records


def validate_gold(document: object, cases: dict, cases_sha: str) -> dict[str, dict]:
    require(isinstance(document, dict) and document.get("schema") == SCHEMA
            and document.get("partition") == "independent_blind"
            and document.get("cases_sha256") == cases_sha,
            "gold source or inventory mismatch")
    review = document.get("annotation")
    require(isinstance(review, dict)
            and type(review.get("blinded_to_predictions")) is bool
            and type(review.get("independently_reviewed")) is bool,
            "annotation must declare independence and blinding")
    records = indexed(document.get("labels"), "adjudication")
    require(records.keys() == cases.keys(), "gold must annotate every fixed case")
    for key, row in records.items():
        require(set(row) == {"id", "request_sha256", "answer"},
                "gold annotation has an unexpected field")
        require(row["request_sha256"] == cases[key]["request_sha256"],
                "gold annotation request digest mismatch")
        validate_answer(row["answer"], cases[key], gold=True)
    return records


def make_preflight(protocol: dict, protocol_sha: str,
                   cases_doc: dict, cases_sha: str,
                   alr_doc: dict, alr_sha: str,
                   jev_doc: dict, jev_sha: str,
                   gold_sha: str) -> dict:
    verify_preregistration(protocol)
    require(valid_sha(protocol_sha) and valid_sha(cases_sha)
            and valid_sha(alr_sha) and valid_sha(jev_sha)
            and valid_sha(gold_sha), "preflight requires all SHA-256 pins")
    require(len(set((cases_sha, alr_sha, jev_sha, gold_sha))) == 4,
            "blinded inputs must be four distinct files")
    cases = validate_cases(cases_doc)
    validate_capture(alr_doc, "alr", cases, cases_sha, protocol)
    validate_capture(jev_doc, "jev", cases, cases_sha, protocol)
    require(alr_doc["capture_id"] != jev_doc["capture_id"],
            "ALR and JEV cannot share a capture session ID")
    return {
        "schema": PREFLIGHT_SCHEMA,
        "protocol_sha256": protocol_sha,
        "cases_sha256": cases_sha,
        "alr_sha256": alr_sha,
        "jev_sha256": jev_sha,
        "gold_sha256": gold_sha,
        "cases_count": len(cases),
        "gold_labels_imported": False,
        "answers_modified": False,
        "production_ready": False,
    }


def ratio(num: int, total: int) -> float | None:
    return num / total if total else None


def calibration(predictions: list[tuple[float, bool]], bins: int) -> dict:
    if not predictions:
        return {"n": 0, "ece": None, "brier": None}
    ece = 0.0
    for idx in range(bins):
        bucket = [(conf, correct) for conf, correct in predictions
                  if min(int(conf * bins), bins - 1) == idx]
        if bucket:
            mean_conf = statistics.mean(conf for conf, _ in bucket)
            mean_correct = statistics.mean(correct for _, correct in bucket)
            ece += len(bucket) / len(predictions) * abs(mean_conf - mean_correct)
    brier = statistics.mean((conf - int(correct)) ** 2
                            for conf, correct in predictions)
    return {"n": len(predictions), "ece": ece, "brier": brier}


def wilson_upper(wrong: int, total: int) -> float | None:
    if not total:
        return None
    z = 1.959963984540054
    p = wrong / total
    denominator = 1 + z * z / total
    return (p + z * z / (2 * total)
            + z * math.sqrt((p * (1 - p) + z * z / (4 * total)) / total)
            ) / denominator


def paired_lower(left: list[bool], right: list[bool],
                 protocol: dict, salt: int) -> float | None:
    require(len(left) == len(right), "paired accuracy requires same case count")
    if not left:
        return None
    diffs = [int(a) - int(b) for a, b in zip(left, right)]
    rng = random.Random(protocol["paired_bootstrap_seed"] + salt)
    size = len(diffs)
    samples = sorted(sum(diffs[rng.randrange(size)] for _ in range(size)) / size
                     for _ in range(protocol["paired_bootstrap_repetitions"]))
    idx = max(0, math.ceil(protocol["paired_lower_quantile"] * len(samples)) - 1)
    return samples[idx]


def summarize(rows: list[dict], system: str, protocol: dict) -> dict:
    accepted = [r for r in rows if r["predictions"][system]["resolved"]]
    confidence_threshold = protocol["confidence_threshold"]
    high_exact = [
        r for r in accepted
        if r["predictions"][system]["confidence_exact"] is not None
        and r["predictions"][system]["confidence_exact"] >= confidence_threshold
    ]
    high_tolerant = [
        r for r in accepted if r["primitive"] == "score"
        and r["predictions"][system]["confidence_tolerant"] is not None
        and r["predictions"][system]["confidence_tolerant"] >= confidence_threshold
    ]

    def selective_at_threshold(selected: list[dict], outcome: str) -> dict:
        wrong_count = sum(not r["predictions"][system][outcome] for r in selected)
        return {
            "threshold": confidence_threshold,
            "selected_count": len(selected),
            "selected_fraction_all_cases": ratio(len(selected), len(rows)),
            "correct": len(selected) - wrong_count,
            "wrong": wrong_count,
            "precision": ratio(len(selected) - wrong_count, len(selected)),
            "far": ratio(wrong_count, len(selected)),
            "far_wilson_upper_95": wilson_upper(wrong_count, len(selected)),
        }

    exact_conf = [(r["predictions"][system]["confidence_exact"],
                   r["predictions"][system]["exact"])
                  for r in accepted
                  if r["predictions"][system]["confidence_exact"] is not None]
    tolerant_conf = [(r["predictions"][system]["confidence_tolerant"],
                      r["predictions"][system]["tolerant"])
                     for r in accepted if r["primitive"] == "score"
                     and r["predictions"][system]["confidence_tolerant"] is not None]
    known = [r for r in rows if r["gold_state"] == "RESOLVED"]
    ood_unresolved = [r for r in rows if r["ood"] and r["gold_state"] != "RESOLVED"]
    wrong = sum(not r["predictions"][system]["exact"] for r in accepted)
    per = [r for r in accepted if r["primitive"] == "noul"
           and r["gold_state"] == "RESOLVED"]
    false_positive = sum(r["predictions"][system]["value"] is True
                         and r["gold_value"] is False for r in per)
    false_negative = sum(r["predictions"][system]["value"] is False
                         and r["gold_value"] is True for r in per)
    high_conf_errors = sum(
        not r["predictions"][system]["exact"]
        and r["predictions"][system]["confidence_exact"] is not None
        and r["predictions"][system]["confidence_exact"] >= protocol["confidence_threshold"]
        for r in accepted
    )
    exact_c = calibration(exact_conf, protocol["confidence_bins"])
    tol_c = calibration(tolerant_conf, protocol["confidence_bins"])
    return {
        "cases": len(rows),
        "exact_correct": sum(r["predictions"][system]["exact"] for r in rows),
        "exact_accuracy": ratio(sum(r["predictions"][system]["exact"] for r in rows), len(rows)),
        "score_within_one_accuracy": ratio(sum(r["predictions"][system]["tolerant"] for r in rows),
                                           len(rows)) if rows and all(r["primitive"] == "score" for r in rows) else None,
        "resolved_coverage": ratio(sum(r["predictions"][system]["resolved"] for r in known),
                                   len(known)),
        "accepted_resolved": len(accepted),
        "abstained_or_missing": len(rows) - len(accepted),
        "selective_precision": ratio(len(accepted) - wrong, len(accepted)),
        "selective_far": ratio(wrong, len(accepted)),
        "selective_far_wilson_upper_95": wilson_upper(wrong, len(accepted)),
        # The original selective_* fields remain the abstention-only
        # (all resolved answers) risk. A confidence threshold is an
        # independent selection rule; never dilute its FAR denominator with
        # answers that fall below the frozen cutoff.
        "high_confidence_exact": selective_at_threshold(high_exact, "exact"),
        "high_confidence_score_tolerant": (
            selective_at_threshold(high_tolerant, "tolerant")
            if rows and all(r["primitive"] == "score" for r in rows) else None
        ),
        "high_confidence_wrong": high_conf_errors,
        "exact_calibration": exact_c,
        "exact_confidence_missing": len(accepted) - len(exact_conf),
        "score_tolerant_calibration": tol_c,
        "score_tolerant_confidence_missing": (
            sum(r["primitive"] == "score" for r in accepted) - len(tolerant_conf)),
        "ood_unresolved": len(ood_unresolved),
        "ood_false_resolution_rate": ratio(sum(r["predictions"][system]["resolved"]
                                              for r in ood_unresolved), len(ood_unresolved)),
        "noul_false_positive": false_positive,
        "noul_false_negative": false_negative,
    }


def evaluate(protocol: dict, protocol_sha: str,
             preflight: dict, cases_doc: dict, cases_sha: str,
             alr_doc: dict, alr_sha: str, jev_doc: dict, jev_sha: str,
             gold_doc: dict, gold_sha: str) -> dict:
    verify_preregistration(protocol)
    require(isinstance(preflight, dict) and preflight.get("schema") == PREFLIGHT_SCHEMA
            and preflight.get("protocol_sha256") == protocol_sha
            and preflight.get("gold_labels_imported") is False
            and preflight.get("production_ready") is False,
            "preflight must be frozen before gold is imported")
    require(all(preflight.get(key) == value for key, value in (
        ("cases_sha256", cases_sha), ("alr_sha256", alr_sha),
        ("jev_sha256", jev_sha), ("gold_sha256", gold_sha))),
        "preflight pin mismatch after unblinding")
    cases = validate_cases(cases_doc)
    require(preflight.get("cases_count") == len(cases),
            "frozen preflight case count changed")
    alr = validate_capture(alr_doc, "alr", cases, cases_sha, protocol)
    jev = validate_capture(jev_doc, "jev", cases, cases_sha, protocol)
    gold = validate_gold(gold_doc, cases, cases_sha)
    observations = []
    for key, case in cases.items():
        actual = gold[key]["answer"]
        result = {
            "id": key, "primitive": case["primitive"],
            "language": case["language"], "ood": case["ood"],
            "request_sha256": case["request_sha256"],
            "gold_state": actual["state"], "gold_value": actual["value"],
            "predictions": {},
        }
        for system, rows in (("alr", alr), ("jev", jev)):
            row = rows[key]
            answer = row["answer"] if row["status"] == "ok" else None
            resolved = answer is not None and answer["state"] == "RESOLVED"
            exact = answer == actual if answer is not None else False
            # The ordinal tolerance applies only to two resolved numbers.
            # Unknown/conflict outcomes have no numeric distance: only an
            # exactly matching unresolved state can be counted as correct.
            tolerant = bool(case["primitive"] == "score" and answer is not None
                            and ((not resolved and answer == actual)
                                 or (resolved and actual["state"] == "RESOLVED"
                                     and abs(float(answer["value"]) - float(actual["value"]))
                                     <= protocol["score_tolerance"])))
            result["predictions"][system] = {
                "status": row["status"], "resolved": resolved,
                "value": answer["value"] if answer else None,
                "exact": exact, "tolerant": tolerant,
                "confidence_exact": row["confidence_exact"] if resolved else None,
                "confidence_tolerant": row["confidence_tolerant"] if resolved else None,
            }
        observations.append(result)

    by_primitive = {}
    by_language = {}
    paired = {}
    paired_by_language = {}
    gates = []
    min_case = protocol["minimum_per_primitive"]
    per_language_min = protocol["minimum_per_primitive_language"]
    thresholds = protocol["gates"]

    def check(name: str, ok: bool) -> None:
        gates.append({"gate": name, "passed": bool(ok)})

    for primitive in sorted(PRIMITIVES):
        subset = [r for r in observations if r["primitive"] == primitive]
        check(f"{primitive}.minimum_case_count", len(subset) >= min_case)
        for language in sorted(LANGUAGES):
            lang_rows = [r for r in subset if r["language"] == language]
            stratum = f"{primitive}.{language}"
            language_summaries = {
                "count": len(lang_rows),
                "alr": summarize(lang_rows, "alr", protocol),
                "jev": summarize(lang_rows, "jev", protocol),
            }
            by_language[stratum] = language_summaries
            check(f"{stratum}.minimum_cases",
                  len(lang_rows) >= per_language_min)
            # R140's confidence-selected precision/FAR/Wilson gates constrain
            # each primitive globally. A large well-sampled English cohort
            # could still hide a PT-BR cohort with too few high-confidence
            # decisions to bound risk. Use the same frozen cutoff/limits for
            # each language; zero selected remains unknown, never safe.
            for system in ("alr", "jev"):
                metrics = language_summaries[system]
                for outcome, details in (
                    ("exact", metrics["high_confidence_exact"]),
                    ("score_tolerant", metrics["high_confidence_score_tolerant"]),
                ):
                    if details is None:
                        continue
                    prefix = f"{stratum}.{system}.high_confidence_{outcome}"
                    check(f"{prefix}.precision",
                          details["precision"] is not None
                          and details["precision"] >= thresholds["minimum_selective_precision"])
                    check(f"{prefix}.far",
                          details["far"] is not None
                          and details["far"] <= thresholds["maximum_selective_far"])
                    check(f"{prefix}.wilson_upper",
                          details["far_wilson_upper_95"] is not None
                          and details["far_wilson_upper_95"]
                          <= thresholds["maximum_selective_far_wilson_upper_95"])
            # Preserve the exact preregistered thresholds, but enforce them in
            # each language as well as in the aggregate. Otherwise an English
            # gain could hide catastrophic PT-BR regressions (or vice versa).
            exact_lower = paired_lower(
                [r["predictions"]["alr"]["exact"] for r in lang_rows],
                [r["predictions"]["jev"]["exact"] for r in lang_rows],
                protocol, 100 + sum(ord(char) for char in stratum))
            alr_lang = language_summaries["alr"]
            jev_lang = language_summaries["jev"]
            paired_by_language[stratum] = {
                "exact_point_difference": (
                    alr_lang["exact_accuracy"] - jev_lang["exact_accuracy"]
                ) if lang_rows else None,
                "exact_one_sided_lower_95": exact_lower,
            }
            check(f"{stratum}.alr_minimum_exact_accuracy",
                  alr_lang["exact_accuracy"] is not None
                  and alr_lang["exact_accuracy"] >= thresholds["minimum_exact_accuracy"][primitive])
            check(f"{stratum}.alr_paired_exact_lower_95",
                  exact_lower is not None
                  and exact_lower >= thresholds["minimum_paired_exact_difference_one_sided_lower_95"])
            if primitive == "score":
                tolerant_lower = paired_lower(
                    [r["predictions"]["alr"]["tolerant"] for r in lang_rows],
                    [r["predictions"]["jev"]["tolerant"] for r in lang_rows],
                    protocol, 200 + sum(ord(char) for char in stratum))
                paired_by_language[stratum]["tolerant_point_difference"] = (
                    alr_lang["score_within_one_accuracy"]
                    - jev_lang["score_within_one_accuracy"]
                ) if lang_rows else None
                paired_by_language[stratum]["tolerant_one_sided_lower_95"] = tolerant_lower
                check(f"{stratum}.alr_minimum_tolerant_accuracy",
                      alr_lang["score_within_one_accuracy"] is not None
                      and alr_lang["score_within_one_accuracy"]
                      >= thresholds["minimum_score_within_one_accuracy"])
                check(f"{stratum}.alr_paired_tolerant_lower_95",
                      tolerant_lower is not None
                      and tolerant_lower
                      >= thresholds["minimum_paired_score_tolerant_difference_one_sided_lower_95"])
        summaries = {system: summarize(subset, system, protocol)
                     for system in ("alr", "jev")}
        by_primitive[primitive] = summaries
        lower = paired_lower(
            [r["predictions"]["alr"]["exact"] for r in subset],
            [r["predictions"]["jev"]["exact"] for r in subset],
            protocol, len(primitive))
        paired[primitive] = {
            "exact_point_difference": (summaries["alr"]["exact_accuracy"]
                                       - summaries["jev"]["exact_accuracy"])
            if subset else None,
            "exact_one_sided_lower_95": lower,
        }
        check(f"{primitive}.alr_minimum_exact_accuracy",
              summaries["alr"]["exact_accuracy"] is not None
              and summaries["alr"]["exact_accuracy"] >= thresholds["minimum_exact_accuracy"][primitive])
        check(f"{primitive}.alr_paired_exact_lower_95",
              lower is not None
              and lower >= thresholds["minimum_paired_exact_difference_one_sided_lower_95"])
        for system in ("alr", "jev"):
            metrics = summaries[system]
            for outcome, details in (
                ("exact", metrics["high_confidence_exact"]),
                ("score_tolerant", metrics["high_confidence_score_tolerant"]),
            ):
                if details is None:
                    continue
                # No high-confidence predictions means *unknown* precision
                # and FAR, not 100% precision / 0% FAR. All three gates must
                # fail closed, rather than permitting a zero-denominator pass.
                check(f"{primitive}.{system}.high_confidence_{outcome}.precision",
                      details["precision"] is not None
                      and details["precision"] >= thresholds["minimum_selective_precision"])
                check(f"{primitive}.{system}.high_confidence_{outcome}.far",
                      details["far"] is not None
                      and details["far"] <= thresholds["maximum_selective_far"])
                check(f"{primitive}.{system}.high_confidence_{outcome}.wilson_upper",
                      details["far_wilson_upper_95"] is not None
                      and details["far_wilson_upper_95"]
                      <= thresholds["maximum_selective_far_wilson_upper_95"])
            for field, ceiling in (
                ("selective_far", thresholds["maximum_selective_far"]),
                ("selective_far_wilson_upper_95", thresholds["maximum_selective_far_wilson_upper_95"]),
                ("ood_false_resolution_rate", thresholds["maximum_ood_false_resolution_rate"]),
            ):
                check(f"{primitive}.{system}.{field}",
                      metrics[field] is not None and metrics[field] <= ceiling)
            check(f"{primitive}.{system}.coverage",
                  metrics["resolved_coverage"] is not None
                  and metrics["resolved_coverage"] >= thresholds["minimum_resolved_coverage"])
            check(f"{primitive}.{system}.selective_precision",
                  metrics["selective_precision"] is not None
                  and metrics["selective_precision"] >= thresholds["minimum_selective_precision"])
            check(f"{primitive}.{system}.high_confidence_wrong",
                  metrics["high_confidence_wrong"] <= thresholds["maximum_high_confidence_errors"])
            exact_c = metrics["exact_calibration"]
            check(f"{primitive}.{system}.exact_calibration",
                  metrics["exact_confidence_missing"] == 0
                  and exact_c["ece"] is not None and exact_c["brier"] is not None
                  and exact_c["ece"] <= thresholds["maximum_exact_ece"]
                  and exact_c["brier"] <= thresholds["maximum_exact_brier"])
            if primitive == "score":
                tolerant_c = metrics["score_tolerant_calibration"]
                check(f"{primitive}.{system}.tolerant_calibration",
                      metrics["score_tolerant_confidence_missing"] == 0
                      and tolerant_c["ece"] is not None and tolerant_c["brier"] is not None
                      and tolerant_c["ece"] <= thresholds["maximum_score_tolerant_ece"]
                      and tolerant_c["brier"] <= thresholds["maximum_score_tolerant_brier"])

    score_rows = [r for r in observations if r["primitive"] == "score"]
    score_tol_lower = paired_lower(
        [r["predictions"]["alr"]["tolerant"] for r in score_rows],
        [r["predictions"]["jev"]["tolerant"] for r in score_rows],
        protocol, 17)
    paired["score"]["tolerant_one_sided_lower_95"] = score_tol_lower
    paired["score"]["tolerant_point_difference"] = (
        by_primitive["score"]["alr"]["score_within_one_accuracy"]
        - by_primitive["score"]["jev"]["score_within_one_accuracy"]) if score_rows else None
    check("score.minimum_tolerant_accuracy",
          by_primitive["score"]["alr"]["score_within_one_accuracy"] is not None
          and by_primitive["score"]["alr"]["score_within_one_accuracy"]
          >= thresholds["minimum_score_within_one_accuracy"])
    check("score.paired_tolerant_lower_95",
          score_tol_lower is not None
          and score_tol_lower >= thresholds["minimum_paired_score_tolerant_difference_one_sided_lower_95"])
    check("unresolved_gold.minimum_count",
          sum(r["gold_state"] != "RESOLVED" for r in observations)
          >= protocol["minimum_unresolved_gold_cases"])
    check("ood_unresolved.minimum_count",
          sum(r["ood"] and r["gold_state"] != "RESOLVED" for r in observations)
          >= protocol["minimum_ood_cases"])
    provenance_ok = (
        cases_doc["source_type"] == "independently_annotated"
        and alr_doc["provenance"]["labels_visible_at_capture"] is False
        and jev_doc["provenance"]["labels_visible_at_capture"] is False
        and jev_doc["provenance"]["independent_external"] is True
        and gold_doc["annotation"]["blinded_to_predictions"] is True
        and gold_doc["annotation"]["independently_reviewed"] is True
        and alr_doc["provenance"]["raw_transcripts_verified"] is True
        and jev_doc["provenance"]["raw_transcripts_verified"] is True
    )
    check("provenance.independent_external_and_gold_review_attested", provenance_ok)
    return {
        "schema": REPORT_SCHEMA, "round": 141,
        "partition": "independent_blind",
        "protocol_sha256": protocol_sha,
        "inputs_sha256": {"cases": cases_sha, "alr": alr_sha,
                          "jev": jev_sha, "gold": gold_sha},
        "compared_cases": len(observations),
        "by_primitive": by_primitive,
        "by_primitive_language": by_language,
        "paired": paired,
        "paired_by_primitive_language": paired_by_language,
        "gates": gates,
        "gates_passed": sum(gate["passed"] for gate in gates),
        "gates_failed": sum(not gate["passed"] for gate in gates),
        "all_numeric_and_attested_gates_passed": all(gate["passed"] for gate in gates),
        "independent_verification": "self_attested_only_not_cryptographically_verified",
        "eligible_for_manual_external_review": all(gate["passed"] for gate in gates),
        "production_ready": False,
        "formal_qualification": False,
        "model_promoted": False,
        "warning": (
            "External provenance claims, benchmark independence, calibration and "
            "gold-label blinding require independently verified raw receipts and "
            "the complete scientific release matrix. Never promote this report."),
    }


class IndependentSyntheticProtocolTests(unittest.TestCase):
    """Adversarial protocol tests; these are never independent JEV evidence."""

    def setUp(self) -> None:
        self.protocol_path = FROZEN_PREREG_PATH
        self.protocol_bytes = self.protocol_path.read_bytes()
        self.protocol_sha = sha(self.protocol_bytes)
        self.assertEqual(self.protocol_sha, FROZEN_PREREG_SHA256)
        self.protocol = verify_preregistration(json.loads(self.protocol_bytes))
        fixtures = [
            # id, language, primitive, OOD, gold state/value, ALR state/value,
            # JEV state/value, ALR status
            ("pt-verification", "pt-BR", "noul", False, "RESOLVED", True,
             "RESOLVED", True, "RESOLVED", True, "ok"),
            ("en-verification", "en", "noul", False, "RESOLVED", False,
             "RESOLVED", True, "RESOLVED", False, "ok"),
            ("pt-option", "pt-BR", "choice", False, "RESOLVED", "b",
             "RESOLVED", "b", "RESOLVED", "a", "ok"),
            ("en-option", "en", "choice", False, "RESOLVED", "a",
             "UNKNOWN", None, "RESOLVED", "a", "failed"),
            ("pt-degree", "pt-BR", "score", False, "RESOLVED", 2,
             "RESOLVED", 3, "RESOLVED", 2, "ok"),
            ("en-degree", "en", "score", False, "RESOLVED", 1,
             "RESOLVED", 1, "RESOLVED", 2, "ok"),
            ("pt-unknown", "pt-BR", "noul", True, "UNKNOWN", None,
             "RESOLVED", True, "UNKNOWN", None, "ok"),
            ("en-conflict", "en", "score", True, "CONFLICTING_EVIDENCE", None,
             "CONFLICTING_EVIDENCE", None, "RESOLVED", 1, "ok"),
        ]
        inventory = []
        gold = []
        left = []
        right = []
        for (key, language, primitive, ood, state_gold, value_gold,
             state_alr, value_alr, state_jev, value_jev, alr_status) in fixtures:
            request = {"question": f"Independently constructed {language} {primitive} case {key}",
                       "context": {"source": "synthetic fixture", "ood": ood}}
            req_sha = digest(request)
            case = {"id": key, "language": language, "primitive": primitive,
                    "ood": ood, "request": request, "request_sha256": req_sha,
                    "choice_ids": ["a", "b"] if primitive == "choice" else [],
                    "score_levels": 4 if primitive == "score" else None}
            inventory.append(case)
            gold.append({"id": key, "request_sha256": req_sha,
                         "answer": {"state": state_gold, "value": value_gold}})
            for dest, system, state, value, status in (
                (left, "alr", state_alr, value_alr, alr_status),
                (right, "jev", state_jev, value_jev, "ok")):
                dest.append({
                    "id": key,
                    "request_sha256": req_sha,
                    "status": status,
                    "answer": {"state": state, "value": value} if status == "ok" else None,
                    "confidence_exact": 0.8 if state == "RESOLVED" and status == "ok" else None,
                    "confidence_tolerant": 0.95 if primitive == "score"
                                           and state == "RESOLVED" and status == "ok" else None,
                    "raw_response_sha256": digest({"id": key, "system": system})
                    if status == "ok" else None,
                })
        self.cases_doc = {"schema": SCHEMA, "partition": "independent_blind",
                          "source_type": "synthetic_test", "cases": inventory}
        self.cases_sha = digest(self.cases_doc)
        self.alr_doc = {
            "schema": SCHEMA, "partition": "independent_blind",
            "cases_sha256": self.cases_sha, "system": "alr",
            "capture_id": "synthetic-alr",
            "provenance": {"provider": "alr", "model": "frozen-r137",
                           "source_sha256": self.protocol["candidate_source_sha256"],
                           "binary_sha256": "1" * 64,
                           "labels_visible_at_capture": False,
                           "raw_transcripts_verified": False,
                           "independent_external": False},
            "rows": left,
        }
        self.jev_doc = {
            "schema": SCHEMA, "partition": "independent_blind",
            "cases_sha256": self.cases_sha, "system": "jev",
            "capture_id": "synthetic-jev",
            "provenance": {"provider": "test-synthetic-jev-not-real",
                           "model": "fake-test-fixture",
                           "external_model_sha256": "2" * 64,
                           "labels_visible_at_capture": False,
                           "raw_transcripts_verified": False,
                           "independent_external": False},
            "rows": right,
        }
        self.gold_doc = {
            "schema": SCHEMA, "partition": "independent_blind",
            "cases_sha256": self.cases_sha,
            "annotation": {"blinded_to_predictions": False,
                           "independently_reviewed": False},
            "labels": gold,
        }

    def add_independent_language_case(
        self, key: str, language: str, primitive: str,
        gold_value: bool | int | str, alr_value: bool | int | str,
        jev_value: bool | int | str,
    ) -> None:
        """Build a new unlabeled request and separate synthetic response records."""
        request = {"question": f"Unseen {language} {primitive} observation {key}",
                   "context": {"source": "independent synthetic contrast"}}
        request_sha = digest(request)
        self.cases_doc["cases"].append({
            "id": key, "language": language, "primitive": primitive,
            "ood": False, "request": request, "request_sha256": request_sha,
            "choice_ids": ["a", "b"] if primitive == "choice" else [],
            "score_levels": 4 if primitive == "score" else None,
        })
        self.gold_doc["labels"].append({
            "id": key, "request_sha256": request_sha,
            "answer": {"state": "RESOLVED", "value": gold_value},
        })
        for system, value, rows in (
            ("alr", alr_value, self.alr_doc["rows"]),
            ("jev", jev_value, self.jev_doc["rows"]),
        ):
            rows.append({
                "id": key, "request_sha256": request_sha, "status": "ok",
                "answer": {"state": "RESOLVED", "value": value},
                "confidence_exact": 0.6,
                "confidence_tolerant": 0.7 if primitive == "score" else None,
                "raw_response_sha256": digest({"system": system, "request": key}),
            })
        self.cases_sha = digest(self.cases_doc)
        for document in (self.alr_doc, self.jev_doc, self.gold_doc):
            document["cases_sha256"] = self.cases_sha

    @staticmethod
    def failed_gates(report: dict) -> set[str]:
        return {gate["gate"] for gate in report["gates"] if not gate["passed"]}

    def set_synthetic_confidence(
        self, system: str, language: str, prefix: str,
        exact: float, tolerant: float | None = None,
    ) -> None:
        rows = self.alr_doc["rows"] if system == "alr" else self.jev_doc["rows"]
        for row in rows:
            if row["id"].startswith(prefix):
                row["confidence_exact"] = exact
                if row["confidence_tolerant"] is not None:
                    row["confidence_tolerant"] = tolerant if tolerant is not None else exact
        self.assertTrue(any(row["id"].startswith(prefix) for row in rows),
                        f"Missing {language} synthetic evidence for {prefix}")

    def lower_unrelated_fixture_confidence(self) -> None:
        """Do not let the pre-existing deliberately wrong fixture contaminate a focused probe."""
        for doc in (self.alr_doc, self.jev_doc):
            for row in doc["rows"]:
                if row["status"] == "ok" and row["answer"]["state"] == "RESOLVED":
                    row["confidence_exact"] = 0.6
                    if row["confidence_tolerant"] is not None:
                        row["confidence_tolerant"] = 0.6

    def test_pt_br_small_high_confidence_cohort_fails_wilson_despite_global_pass(self) -> None:
        self.lower_unrelated_fixture_confidence()
        for i in range(60):
            self.add_independent_language_case(
                f"pt-safe-noul-{i}", "pt-BR", "noul", True, True, True)
        for i in range(120):
            self.add_independent_language_case(
                f"en-safe-noul-{i}", "en", "noul", False, False, False)
        for system in ("alr", "jev"):
            self.set_synthetic_confidence(system, "pt-BR", "pt-safe-noul-", 0.6)
            self.set_synthetic_confidence(system, "en", "en-safe-noul-", 0.97)
            for row in (self.alr_doc if system == "alr" else self.jev_doc)["rows"]:
                if row["id"] in {f"pt-safe-noul-{i}" for i in range(10)}:
                    row["confidence_exact"] = 0.97
        report = self.comparison()
        global_risk = report["by_primitive"]["noul"]["alr"]["high_confidence_exact"]
        pt_risk = report["by_primitive_language"]["noul.pt-BR"]["alr"]["high_confidence_exact"]
        en_risk = report["by_primitive_language"]["noul.en"]["alr"]["high_confidence_exact"]
        self.assertEqual(global_risk["wrong"], 0)
        self.assertEqual(pt_risk["selected_count"], 10)
        self.assertEqual(en_risk["selected_count"], 120)
        self.assertLessEqual(global_risk["far_wilson_upper_95"], 0.1)
        self.assertLessEqual(en_risk["far_wilson_upper_95"], 0.1)
        self.assertGreater(pt_risk["far_wilson_upper_95"], 0.1)
        failures = self.failed_gates(report)
        self.assertNotIn("noul.alr.high_confidence_exact.wilson_upper", failures)
        self.assertIn("noul.pt-BR.alr.high_confidence_exact.wilson_upper", failures)
        self.assertNotIn("noul.en.alr.high_confidence_exact.wilson_upper", failures)
        self.assertFalse(report["eligible_for_manual_external_review"])
        self.assertFalse(report["production_ready"])

    def test_choice_pt_br_zero_high_confidence_is_not_accepted_by_english_volume(self) -> None:
        self.lower_unrelated_fixture_confidence()
        for i in range(45):
            self.add_independent_language_case(
                f"pt-choice-{i}", "pt-BR", "choice", "a", "a", "a")
        for i in range(100):
            self.add_independent_language_case(
                f"en-choice-{i}", "en", "choice", "b", "b", "b")
        for system in ("alr", "jev"):
            self.set_synthetic_confidence(system, "pt-BR", "pt-choice-", 0.79)
            self.set_synthetic_confidence(system, "en", "en-choice-", 0.97)
        report = self.comparison()
        global_risk = report["by_primitive"]["choice"]["alr"]["high_confidence_exact"]
        pt_risk = report["by_primitive_language"]["choice.pt-BR"]["alr"]["high_confidence_exact"]
        self.assertEqual(global_risk["selected_count"], 100)
        self.assertEqual(global_risk["wrong"], 0)
        self.assertLessEqual(global_risk["far_wilson_upper_95"], 0.1)
        self.assertEqual(pt_risk["selected_count"], 0)
        self.assertIsNone(pt_risk["far"])
        self.assertIsNone(pt_risk["precision"])
        for gate in ("precision", "far", "wilson_upper"):
            self.assertIn(f"choice.pt-BR.alr.high_confidence_exact.{gate}",
                          self.failed_gates(report))

    def test_score_tolerant_pt_br_low_confidence_cannot_borrow_english_calibration(self) -> None:
        self.lower_unrelated_fixture_confidence()
        for i in range(50):
            self.add_independent_language_case(
                f"pt-score-{i}", "pt-BR", "score", 2, 2, 2)
        for i in range(110):
            self.add_independent_language_case(
                f"en-score-{i}", "en", "score", 1, 1, 1)
        for system in ("alr", "jev"):
            self.set_synthetic_confidence(system, "pt-BR", "pt-score-", 0.97, 0.79)
            self.set_synthetic_confidence(system, "en", "en-score-", 0.97, 0.97)
        report = self.comparison()
        global_tolerant = report["by_primitive"]["score"]["alr"]["high_confidence_score_tolerant"]
        pt = report["by_primitive_language"]["score.pt-BR"]["alr"]
        en = report["by_primitive_language"]["score.en"]["alr"]
        self.assertEqual(global_tolerant["selected_count"], 110)
        self.assertLessEqual(global_tolerant["far_wilson_upper_95"], 0.1)
        self.assertEqual(pt["high_confidence_exact"]["selected_count"], 50)
        self.assertEqual(pt["high_confidence_score_tolerant"]["selected_count"], 0)
        self.assertEqual(en["high_confidence_score_tolerant"]["selected_count"], 110)
        failures = self.failed_gates(report)
        self.assertNotIn("score.alr.high_confidence_score_tolerant.wilson_upper", failures)
        for gate in ("precision", "far", "wilson_upper"):
            self.assertIn(f"score.pt-BR.alr.high_confidence_score_tolerant.{gate}", failures)
        self.assertNotIn("score.pt-BR.alr.high_confidence_exact.wilson_upper", failures)
        self.assertFalse(report["production_ready"])

    def test_no_high_confidence_does_not_qualify_as_zero_far_pt_en(self) -> None:
        for document in (self.alr_doc, self.jev_doc):
            for row in document["rows"]:
                if row["status"] == "ok" and row["answer"]["state"] == "RESOLVED":
                    row["confidence_exact"] = 0.79
                    if row["confidence_tolerant"] is not None:
                        row["confidence_tolerant"] = 0.79
        report = self.comparison()
        for primitive in ("noul", "choice", "score"):
            for system in ("alr", "jev"):
                result = report["by_primitive"][primitive][system]
                self.assertGreater(result["accepted_resolved"], 0)
                exact = result["high_confidence_exact"]
                self.assertEqual(exact["threshold"], self.protocol["confidence_threshold"])
                self.assertEqual(exact["selected_count"], 0)
                self.assertIsNone(exact["precision"])
                self.assertIsNone(exact["far"])
                self.assertIsNone(exact["far_wilson_upper_95"])
                for name in ("precision", "far", "wilson_upper"):
                    self.assertIn(
                        f"{primitive}.{system}.high_confidence_exact.{name}",
                        self.failed_gates(report),
                    )
                if primitive == "score":
                    tolerant = result["high_confidence_score_tolerant"]
                    self.assertEqual(tolerant["selected_count"], 0)
                    self.assertIsNone(tolerant["precision"])
                    for name in ("precision", "far", "wilson_upper"):
                        self.assertIn(
                            f"{primitive}.{system}.high_confidence_score_tolerant.{name}",
                            self.failed_gates(report),
                        )
        self.assertFalse(report["eligible_for_manual_external_review"])
        self.assertFalse(report["production_ready"])

    def test_high_confidence_false_accept_is_not_diluted_by_low_confidence_correct(self) -> None:
        # A single confidently wrong prediction must have FAR=1 in its own
        # confidence-selected population, even with many low-confidence wins.
        for index in range(120):
            self.add_independent_language_case(
                f"pt-low-conf-correct-{index}", "pt-BR", "noul", True, True, True)
        self.add_independent_language_case(
            "en-high-conf-false-accept", "en", "noul", False, True, False)
        for row in self.alr_doc["rows"]:
            if row["status"] == "ok" and row["answer"]["state"] == "RESOLVED":
                row["confidence_exact"] = 0.6
        self.alr_doc["rows"][-1]["confidence_exact"] = 0.99
        report = self.comparison()
        result = report["by_primitive"]["noul"]["alr"]
        self.assertGreaterEqual(result["selective_precision"], 0.95)
        self.assertLessEqual(result["selective_far"], 0.05)
        self.assertLessEqual(result["selective_far_wilson_upper_95"], 0.1)
        high = result["high_confidence_exact"]
        self.assertEqual(high["selected_count"], 1)
        self.assertEqual(high["correct"], 0)
        self.assertEqual(high["wrong"], 1)
        self.assertEqual(high["precision"], 0)
        self.assertEqual(high["far"], 1)
        self.assertEqual(high["far_wilson_upper_95"], 1)
        self.assertEqual(result["high_confidence_wrong"], 1)
        for name in ("precision", "far", "wilson_upper"):
            self.assertIn(
                f"noul.alr.high_confidence_exact.{name}",
                self.failed_gates(report),
            )

    def test_score_exact_and_tolerance_high_confidence_are_separate(self) -> None:
        # Grade 3 against gold 2 is strictly incorrect but within one level.
        # Confidence for exact and tolerant correctness is not interchangeable.
        for row in self.alr_doc["rows"]:
            if row["status"] == "ok" and row["answer"]["state"] == "RESOLVED":
                row["confidence_exact"] = 0.5
                if row["confidence_tolerant"] is not None:
                    row["confidence_tolerant"] = 0.5
        self.alr_doc["rows"][4]["confidence_exact"] = 0.80
        self.alr_doc["rows"][4]["confidence_tolerant"] = 0.95
        report = self.comparison()
        score = report["by_primitive"]["score"]["alr"]
        high_exact = score["high_confidence_exact"]
        high_tolerant = score["high_confidence_score_tolerant"]
        self.assertEqual(high_exact["selected_count"], 1)
        self.assertEqual(high_tolerant["selected_count"], 1)
        self.assertEqual(high_exact["precision"], 0)
        self.assertEqual(high_tolerant["precision"], 1)
        self.assertEqual(high_exact["far"], 1)
        self.assertEqual(high_tolerant["far"], 0)
        self.assertGreater(high_tolerant["far_wilson_upper_95"], 0.1)
        failures = self.failed_gates(report)
        self.assertIn("score.alr.high_confidence_exact.precision", failures)
        self.assertNotIn("score.alr.high_confidence_score_tolerant.precision", failures)
        self.assertIn("score.alr.high_confidence_score_tolerant.wilson_upper", failures)

    def test_pt_br_exact_regression_cannot_hide_behind_english_noul_improvement(self) -> None:
        # The aggregate ALR NOUL accuracy and bootstrap parity are both good;
        # PT-BR alone is unacceptable and loses to JEV. A macro-only gate would
        # fail to report this failure in its acceptance decision.
        for index in range(40):
            self.add_independent_language_case(
                f"pt-noul-{index}", "pt-BR", "noul", True, index >= 15, True)
        for index in range(160):
            self.add_independent_language_case(
                f"en-noul-{index}", "en", "noul", True, True, index >= 60)
        report = self.comparison()
        self.assertGreaterEqual(report["by_primitive"]["noul"]["alr"]["exact_accuracy"], 0.9)
        self.assertGreaterEqual(report["paired"]["noul"]["exact_one_sided_lower_95"], 0)
        self.assertGreaterEqual(report["by_primitive_language"]["noul.en"]["count"], 30)
        self.assertGreaterEqual(report["by_primitive_language"]["noul.pt-BR"]["count"], 30)
        self.assertLess(report["by_primitive_language"]["noul.pt-BR"]["alr"]["exact_accuracy"], 0.9)
        self.assertLess(
            report["paired_by_primitive_language"]["noul.pt-BR"]["exact_one_sided_lower_95"], 0)
        self.assertGreaterEqual(
            report["paired_by_primitive_language"]["noul.en"]["exact_one_sided_lower_95"], 0)
        failures = self.failed_gates(report)
        self.assertNotIn("noul.alr_minimum_exact_accuracy", failures)
        self.assertNotIn("noul.alr_paired_exact_lower_95", failures)
        self.assertIn("noul.pt-BR.alr_minimum_exact_accuracy", failures)
        self.assertIn("noul.pt-BR.alr_paired_exact_lower_95", failures)
        self.assertFalse(report["eligible_for_manual_external_review"])
        self.assertFalse(report["production_ready"])

    def test_pt_br_score_tolerance_regression_cannot_hide_behind_english(self) -> None:
        # PT-BR has unsupported exact scores and two >1-level errors; a large
        # English improvement makes aggregate SCORE exact/tolerant look safe.
        for index in range(35):
            predicted = 0 if index < 2 else 3 if index < 12 else 2
            self.add_independent_language_case(
                f"pt-score-{index}", "pt-BR", "score", 2, predicted, 2)
        for index in range(120):
            self.add_independent_language_case(
                f"en-score-{index}", "en", "score", 2, 2, 0 if index < 30 else 2)
        report = self.comparison()
        self.assertGreaterEqual(report["by_primitive"]["score"]["alr"]["exact_accuracy"], 0.9)
        self.assertGreaterEqual(
            report["by_primitive"]["score"]["alr"]["score_within_one_accuracy"], 0.98)
        self.assertGreaterEqual(report["paired"]["score"]["exact_one_sided_lower_95"], 0)
        self.assertGreaterEqual(report["paired"]["score"]["tolerant_one_sided_lower_95"], 0)
        pt = report["by_primitive_language"]["score.pt-BR"]["alr"]
        en = report["by_primitive_language"]["score.en"]["alr"]
        self.assertLess(pt["exact_accuracy"], 0.9)
        self.assertLess(pt["score_within_one_accuracy"], 0.98)
        self.assertGreaterEqual(en["score_within_one_accuracy"], 0.98)
        self.assertLess(
            report["paired_by_primitive_language"]["score.pt-BR"]["tolerant_one_sided_lower_95"], 0)
        failures = self.failed_gates(report)
        self.assertNotIn("score.minimum_tolerant_accuracy", failures)
        self.assertNotIn("score.paired_tolerant_lower_95", failures)
        self.assertIn("score.pt-BR.alr_minimum_exact_accuracy", failures)
        self.assertIn("score.pt-BR.alr_minimum_tolerant_accuracy", failures)
        self.assertIn("score.pt-BR.alr_paired_exact_lower_95", failures)
        self.assertIn("score.pt-BR.alr_paired_tolerant_lower_95", failures)
        self.assertFalse(report["eligible_for_manual_external_review"])

    def preflight(self, gold_sha: str | None = None) -> dict:
        return make_preflight(
            self.protocol, self.protocol_sha,
            self.cases_doc, digest(self.cases_doc),
            self.alr_doc, digest(self.alr_doc),
            self.jev_doc, digest(self.jev_doc),
            gold_sha or digest(self.gold_doc),
        )

    def comparison(self, freeze: dict | None = None) -> dict:
        return evaluate(
            self.protocol, self.protocol_sha,
            freeze or self.preflight(),
            self.cases_doc, digest(self.cases_doc),
            self.alr_doc, digest(self.alr_doc),
            self.jev_doc, digest(self.jev_doc),
            self.gold_doc, digest(self.gold_doc),
        )

    def test_pt_en_all_primitives_are_paired_and_never_promoted(self) -> None:
        result = self.comparison()
        self.assertEqual(result["compared_cases"], 8)
        self.assertEqual(set(result["by_primitive"]), PRIMITIVES)
        self.assertEqual(len(result["by_primitive_language"]), 6)
        self.assertEqual(len(result["paired_by_primitive_language"]), 6)
        self.assertEqual(result["by_primitive"]["noul"]["alr"]["exact_correct"], 1)
        self.assertEqual(result["by_primitive"]["noul"]["jev"]["exact_correct"], 3)
        self.assertEqual(result["by_primitive"]["choice"]["alr"]["exact_correct"], 1)
        self.assertEqual(result["by_primitive"]["score"]["alr"]["exact_correct"], 2)
        self.assertEqual(result["by_primitive"]["score"]["alr"]["score_within_one_accuracy"], 1)
        self.assertEqual(result["by_primitive"]["noul"]["alr"]["noul_false_positive"], 1)
        self.assertEqual(result["by_primitive"]["noul"]["alr"]["noul_false_negative"], 0)
        self.assertEqual(result["by_primitive"]["noul"]["alr"]["ood_false_resolution_rate"], 1)
        self.assertGreater(result["gates_failed"], 0)
        self.assertFalse(result["eligible_for_manual_external_review"])
        self.assertFalse(result["production_ready"])
        self.assertFalse(result["formal_qualification"])
        self.assertFalse(result["model_promoted"])

    def test_preflight_does_not_import_gold_and_pins_all_four_inputs(self) -> None:
        frozen = self.preflight()
        self.assertFalse(frozen["gold_labels_imported"])
        self.assertTrue(frozen["gold_sha256"] == digest(self.gold_doc))
        self.assertEqual(frozen["cases_count"], 8)
        self.assertNotIn("gold", frozen)
        self.assertNotIn("labels", frozen)
        self.assertFalse(frozen["production_ready"])

    def test_gold_leakage_in_unlabeled_request_is_rejected(self) -> None:
        self.cases_doc["cases"][0]["request"]["expected_answer"] = True
        self.cases_doc["cases"][0]["request_sha256"] = digest(
            self.cases_doc["cases"][0]["request"])
        with self.assertRaisesRegex(ValueError, "gold/expected"):
            self.preflight()

    def test_duplicate_capture_and_missing_rows_fail_closed(self) -> None:
        self.alr_doc["rows"].append(copy.deepcopy(self.alr_doc["rows"][0]))
        with self.assertRaisesRegex(ValueError, "duplicate"):
            self.preflight()
        self.alr_doc["rows"].pop()
        self.jev_doc["rows"].pop()
        with self.assertRaisesRegex(ValueError, "every|all case IDs"):
            self.preflight()

    def test_request_swap_fails_before_gold_is_opened(self) -> None:
        self.jev_doc["rows"][0]["request_sha256"] = "0" * 64
        with self.assertRaisesRegex(ValueError, "request digest mismatch"):
            self.preflight()

    def test_capture_identity_and_source_pin_must_match(self) -> None:
        self.alr_doc["provenance"]["source_sha256"] = "f" * 64
        with self.assertRaisesRegex(ValueError, "tested source"):
            self.preflight()
        self.alr_doc["provenance"]["source_sha256"] = self.protocol["candidate_source_sha256"]
        self.jev_doc["provenance"]["provider"] = "alr"
        with self.assertRaisesRegex(ValueError, "external model"):
            self.preflight()

    def test_unavailable_external_answer_cannot_claim_accuracy(self) -> None:
        row = self.jev_doc["rows"][0]
        row["status"] = "not_captured"
        with self.assertRaisesRegex(ValueError, "unavailable capture"):
            self.preflight()
        row.update({"answer": None, "confidence_exact": None,
                    "confidence_tolerant": None, "raw_response_sha256": None})
        summary = self.comparison()
        self.assertEqual(summary["by_primitive"]["noul"]["jev"]["exact_correct"], 2)
        self.assertFalse(summary["production_ready"])

    def test_missing_and_invalid_confidence_cannot_pass_calibration(self) -> None:
        row = self.alr_doc["rows"][0]
        row["confidence_exact"] = None
        result = self.comparison()
        self.assertEqual(result["by_primitive"]["noul"]["alr"]["exact_confidence_missing"], 1)
        self.assertIn("noul.alr.exact_calibration",
                      {g["gate"] for g in result["gates"] if not g["passed"]})
        row["confidence_exact"] = float("nan")
        with self.assertRaisesRegex(ValueError, "invalid confidence_exact"):
            validate_capture(self.alr_doc, "alr", validate_cases(self.cases_doc),
                             self.cases_sha, self.protocol)
        with self.assertRaisesRegex(ValueError, "Out of range float"):
            self.preflight()

    def test_tolerant_score_calibration_is_not_exact_calibration(self) -> None:
        row = self.alr_doc["rows"][4]
        self.assertEqual(row["answer"]["value"], 3)
        self.assertEqual(self.gold_doc["labels"][4]["answer"]["value"], 2)
        result = self.comparison()
        score = result["by_primitive"]["score"]["alr"]
        self.assertEqual(score["exact_correct"], 2)
        self.assertEqual(score["score_within_one_accuracy"], 1)
        self.assertNotEqual(score["exact_calibration"]["brier"],
                            score["score_tolerant_calibration"]["brier"])
        row["confidence_tolerant"] = None
        result = self.comparison()
        self.assertGreater(result["by_primitive"]["score"]["alr"]
                           ["score_tolerant_confidence_missing"], 0)
        self.assertIn("score.alr.tolerant_calibration",
                      {g["gate"] for g in result["gates"] if not g["passed"]})

    def test_no_score_gold_fraction_or_boolean_allowed(self) -> None:
        self.gold_doc["labels"][4]["answer"]["value"] = 2.5
        with self.assertRaisesRegex(ValueError, "exact ordinal"):
            self.comparison()
        self.gold_doc["labels"][4]["answer"]["value"] = True
        with self.assertRaisesRegex(ValueError, "bounded finite ordinal"):
            self.comparison()

    def test_invalid_or_duplicate_json_keys_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "duplicate.json"
            raw = b'{"schema":"one","schema":"two"}'
            path.write_bytes(raw)
            with self.assertRaisesRegex(ValueError, "duplicate JSON key"):
                read_pinned(path, sha(raw))
            with self.assertRaisesRegex(ValueError, "SHA-256 pin mismatch"):
                read_pinned(path, "0" * 64)

    def test_gold_swap_or_preflight_tampering_rejected(self) -> None:
        frozen = self.preflight()
        self.gold_doc["labels"][0]["answer"]["value"] = False
        with self.assertRaisesRegex(ValueError, "preflight pin mismatch"):
            self.comparison(frozen)
        self.gold_doc["labels"][0]["answer"]["value"] = True
        frozen["cases_count"] = 3
        with self.assertRaisesRegex(ValueError, "case count changed"):
            self.comparison(frozen)

    def test_paired_uncertainty_is_deterministic(self) -> None:
        result = self.comparison()
        again = self.comparison()
        self.assertEqual(result["paired"], again["paired"])
        self.assertLess(result["paired"]["noul"]["exact_one_sided_lower_95"], 0)
        self.assertIsNotNone(result["paired"]["score"]["tolerant_one_sided_lower_95"])

    def test_calibration_and_wilson_are_explicit(self) -> None:
        values = calibration([(0.9, True), (0.2, False)], 10)
        self.assertEqual(values["n"], 2)
        self.assertAlmostEqual(values["brier"], 0.025, places=10)
        self.assertAlmostEqual(values["ece"], 0.15, places=10)
        self.assertIsNone(wilson_upper(0, 0))
        self.assertGreater(wilson_upper(0, 10), 0.1)

    def test_cli_explicit_authorization_and_immutable_output(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            raw = {
                "cases": canonical(self.cases_doc),
                "alr": canonical(self.alr_doc),
                "jev": canonical(self.jev_doc),
                "gold": canonical(self.gold_doc),
            }
            cmd = [sys.executable, "-B", str(Path(__file__).resolve()),
                   "--mode", "preflight",
                   "--protocol", str(self.protocol_path),
                   "--protocol-sha256", FROZEN_PREREG_SHA256]
            for name in ("cases", "alr", "jev"):
                location = root / (name + ".json")
                location.write_bytes(raw[name])
                cmd.extend([f"--{name}", str(location), f"--{name}-sha256", sha(raw[name])])
            gold_path = root / "gold.json"
            gold_path.write_bytes(raw["gold"])
            cmd.extend(["--gold-sha256", sha(raw["gold"])])
            preflight = root / "preflight.json"
            cmd.extend(["--output", str(preflight)])
            denied = subprocess.run(cmd, capture_output=True, check=False)
            self.assertNotEqual(denied.returncode, 0)
            self.assertFalse(preflight.exists())
            cmd.append("--authorized-import")
            subprocess.run(cmd, capture_output=True, check=True)
            self.assertTrue(preflight.exists())
            self.assertFalse(json.loads(preflight.read_bytes())["gold_labels_imported"])
            overwrite = subprocess.run(cmd, capture_output=True, check=False)
            self.assertNotEqual(overwrite.returncode, 0)
            evaluation = root / "evaluation.json"
            command = list(cmd)
            command[command.index("preflight")] = "evaluate"
            command[command.index("--output") + 1] = str(evaluation)
            command.extend(["--gold", str(gold_path), "--preflight", str(preflight),
                            "--preflight-sha256", sha(preflight.read_bytes())])
            subprocess.run(command, capture_output=True, check=True)
            observed = json.loads(evaluation.read_bytes())
            self.assertEqual(observed["compared_cases"], 8)
            self.assertFalse(observed["production_ready"])
            self.assertFalse(observed["formal_qualification"])

    def test_cli_rejects_changed_preregistration_even_with_new_hash(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            altered = copy.deepcopy(self.protocol)
            altered["gates"]["minimum_exact_accuracy"]["noul"] = 0.0
            substitute = Path(directory) / "weak-gates.json"
            substitute.write_bytes(canonical(altered))
            cmd = [sys.executable, "-B", str(Path(__file__).resolve()),
                   "--mode", "preflight", "--authorized-import",
                   "--protocol", str(substitute),
                   "--protocol-sha256", sha(substitute.read_bytes()),
                   "--output", str(Path(directory) / "result.json")]
            denied = subprocess.run(cmd, capture_output=True, check=False)
            self.assertNotEqual(denied.returncode, 0)
            self.assertIn(b"frozen preregistration", denied.stderr)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--mode", choices=("preflight", "evaluate"))
    parser.add_argument("--authorized-import", action="store_true")
    for name in ("protocol", "cases", "alr", "jev", "gold", "preflight"):
        parser.add_argument(f"--{name}", type=Path)
        parser.add_argument(f"--{name}-sha256")
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    if args.self_test:
        unittest.main(argv=["r138-blind-gate"], exit=True)
        return
    require(args.mode in ("preflight", "evaluate")
            and args.authorized_import and args.output is not None,
            "explicit mode, authorization, and output path required")
    require(args.protocol is not None
            and args.protocol.resolve() == FROZEN_PREREG_PATH.resolve()
            and args.protocol_sha256 == FROZEN_PREREG_SHA256,
            "protocol must match the independently frozen preregistration path and SHA-256")
    required = ("protocol", "cases", "alr", "jev")
    require(all(getattr(args, name) is not None and getattr(args, name + "_sha256")
                for name in required),
            "protocol, cases, ALR and JEV inputs each require a SHA-256 pin")
    protocol = verify_preregistration(read_pinned(args.protocol, args.protocol_sha256))
    source = ROOT / "crates/alr-models/src/jev_playground.rs"
    dev = ROOT / "target/round137/kit-dev-final.json"
    require(sha(source.read_bytes()) == protocol["candidate_source_sha256"]
            and sha(dev.read_bytes()) == protocol["frozen_development_candidate_sha256"],
            "candidate source or prior development baseline changed")
    cases, alr, jev = (
        read_pinned(getattr(args, name), getattr(args, name + "_sha256"))
        for name in ("cases", "alr", "jev")
    )
    if args.mode == "preflight":
        require(args.gold is None and valid_sha(args.gold_sha256)
                and args.preflight is None and args.preflight_sha256 is None,
                "preflight accepts only a gold digest, NEVER gold label content")
        report = make_preflight(protocol, args.protocol_sha256, cases, args.cases_sha256,
                                alr, args.alr_sha256, jev, args.jev_sha256,
                                args.gold_sha256)
    else:
        require(args.gold is not None and args.preflight is not None
                and valid_sha(args.gold_sha256)
                and valid_sha(args.preflight_sha256),
                "evaluate requires frozen, pinned preflight and independent gold")
        preflight = read_pinned(args.preflight, args.preflight_sha256)
        gold = read_pinned(args.gold, args.gold_sha256)
        report = evaluate(protocol, args.protocol_sha256, preflight,
                          cases, args.cases_sha256, alr, args.alr_sha256,
                          jev, args.jev_sha256, gold, args.gold_sha256)
    payload = json.dumps(report, ensure_ascii=False, indent=2, allow_nan=False) + "\n"
    with args.output.open("x", encoding="utf-8", newline="\n") as output:
        output.write(payload)
    print(f"wrote {args.output} (production_ready=false)")


if __name__ == "__main__":
    main()

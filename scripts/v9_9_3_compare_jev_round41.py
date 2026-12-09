#!/usr/bin/env python3
"""Offline, paired ALR/JEV comparison of explicitly authorized development captures."""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import statistics
import unittest
from pathlib import Path

SCHEMA = "round41-jev-comparison-v1"
DATA_SCOPE = "public_or_synthetic_development"
ANSWER = "typed_answer_v1"
GROUNDING = "request_evidence_ids_v1"
POLARITY = "relation_to_returned_answer_v1"
RELATIONS = {"supporting", "contradicting", "contextual"}
STATES = {"RESOLVED", "UNKNOWN", "CONFLICTING_EVIDENCE"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def canonical(value):
    return json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":"),
                      allow_nan=False).encode("utf-8")


def sha(value):
    return hashlib.sha256(value).hexdigest()


def digest(value):
    return sha(canonical(value))


def is_sha(value):
    return isinstance(value, str) and len(value) == 64 and all(c in "0123456789abcdef" for c in value)


def nonempty(value):
    return isinstance(value, str) and bool(value.strip())


def finite(value):
    return type(value) in (int, float) and math.isfinite(value)


def unique_pairs(pairs):
    obj = {}
    for key, value in pairs:
        require(key not in obj, "duplicate JSON key")
        obj[key] = value
    return obj


def read_pinned(path, expected):
    raw = path.read_bytes()
    require(is_sha(expected) and sha(raw) == expected, "file SHA-256 mismatch")
    return json.loads(raw, object_pairs_hook=unique_pairs,
                      parse_constant=lambda _: (_ for _ in ()).throw(ValueError("non-finite JSON")))


def indexed(rows, label):
    require(isinstance(rows, list), f"{label}: expected row list")
    out = {}
    for row in rows:
        key = row.get("id")
        require(nonempty(key) and key not in out, f"{label}: duplicate or missing ID")
        out[key] = row
    return out


def validate_answer(value, case):
    require(isinstance(value, dict) and set(value) == {"state", "value"},
            "invalid answer structure")
    state, answer = value["state"], value["value"]
    require(state in STATES, "invalid answer state")
    if state != "RESOLVED":
        require(answer is None, "unresolved answer must have null value")
    elif case["primitive"] == "noul":
        require(type(answer) is bool, "Noul requires Boolean answer")
    elif case["primitive"] == "choice":
        require(isinstance(answer, str) and answer in case["choice_ids"],
                "Choice requires exact option ID")
    else:
        require(finite(answer), "Score requires finite numeric answer")


def exact(a, b):
    return a["state"] == b["state"] and a["value"] == b["value"]


def validate_inventory(inv):
    require(inv.get("schema") == SCHEMA and inv.get("scope") == DATA_SCOPE,
            "only round41 public/synthetic development inventory is permitted")
    cases = indexed(inv["questions"], "inventory")
    require(bool(cases), "empty inventory")
    for case in cases.values():
        require(case["primitive"] in {"noul", "choice", "score"}, "unsupported primitive")
        require(isinstance(case["request"], dict) and case["request_sha256"] == digest(case["request"]),
                "request digest mismatch")
        evidence = indexed(case["request"]["evidence"], "request evidence")
        # One question per canonical request; its full semantic context is pinned.
        require(isinstance(case["request"]["question"], dict), "one question object required")
        if case["primitive"] == "choice":
            choices = case["choice_ids"]
            require(isinstance(choices, list) and len(choices) >= 2
                    and all(nonempty(c) for c in choices) and len(set(choices)) == len(choices),
                    "invalid choice IDs")
        validate_answer(case["gold_answer"], case)
        decisive = case["decisive_ids"]
        require(isinstance(decisive, list) and all(nonempty(c) for c in decisive)
                and len(set(decisive)) == len(decisive) and set(decisive) <= evidence.keys(),
                "invalid decisive evidence")
        gold = case["gold_polarity"]
        require(isinstance(gold, dict) and gold.keys() <= evidence.keys()
                and all(v in RELATIONS for v in gold.values()), "invalid gold polarity")
    return cases


def validate_capture(cap, system, cases, inventory_sha):
    require(cap.get("schema") == SCHEMA and cap.get("system") == system
            and cap.get("scope") == DATA_SCOPE and cap.get("inventory_sha256") == inventory_sha,
            "capture identity or inventory mismatch")
    require(cap.get("authorized_external_capture") is True, "capture authorization attestation missing")
    for key in ("version", "normalizer_version", "capture_protocol_version", "capture_id"):
        require(nonempty(cap.get(key)), f"missing {key}")
    for key in ("configuration_sha256", "normalizer_sha256", "capture_protocol_sha256"):
        require(is_sha(cap.get(key)), f"missing {key}")
    if system == "alr":
        for key in ("binary_sha256", "model_sha256", "source_sha256"):
            require(is_sha(cap.get(key)), f"missing ALR {key}")
    contracts = cap["contracts"]
    require(set(contracts) == {"answer", "grounding", "polarity", "latency"},
            "explicit metric contracts required")
    for name, expected in (("answer", ANSWER), ("grounding", GROUNDING), ("polarity", POLARITY)):
        require(contracts[name] in (None, expected), f"unknown {name} contract")
    timing = contracts["latency"]
    if timing is not None:
        require(isinstance(timing, dict) and set(timing) == {
            "boundary", "clock", "batch_size", "concurrency", "warmup", "repetitions",
            "input_transport", "aggregation", "environment_class",
        }, "incomplete latency contract")
        require(all(nonempty(timing[k]) for k in ("boundary", "clock", "warmup",
                "input_transport", "environment_class")) and timing["aggregation"] == "single_observation"
                and all(type(timing[k]) is int and timing[k] == 1 for k in
                        ("batch_size", "concurrency", "repetitions")), "unsupported timing protocol")
    rows = indexed(cap["rows"], "capture")
    require(rows.keys() == cases.keys(), "capture must include every question, including failures")
    for key, row in rows.items():
        case = cases[key]
        require(row["request_sha256"] == case["request_sha256"], "capture input mismatch")
        require(row["status"] in {"ok", "failed", "unsupported", "not_captured"}, "invalid capture status")
        if row["status"] == "ok":
            require(is_sha(row.get("external_request_sha256")) and is_sha(row.get("external_response_sha256")),
                    "external capture byte digest attestations required")
        else:
            require(all(row.get(k) is None or is_sha(row[k]) for k in
                        ("external_request_sha256", "external_response_sha256")), "invalid external digest")
        response = row["response"]
        require(row["response_sha256"] == digest(response), "normalized response digest mismatch")
        if row["status"] != "ok":
            require(response is None, "unavailable response must be null")
            continue
        require(isinstance(response, dict) and set(response) ==
                {"answer", "citations", "polarity", "latency_ms"}, "invalid normalized response fields")
        for metric, field in (("answer", "answer"), ("grounding", "citations"),
                              ("polarity", "polarity"), ("latency", "latency_ms")):
            require(contracts[metric] is not None or response[field] is None,
                    f"unsupported {metric} must be null")
        if response["answer"] is not None:
            validate_answer(response["answer"], case)
        citations = response["citations"]
        if citations is not None:
            require(isinstance(citations, list) and all(nonempty(c) for c in citations)
                    and len(citations) == len(set(citations)), "invalid/duplicate citations")
        polarity = response["polarity"]
        if polarity is not None:
            require(isinstance(polarity, dict) and citations is not None
                    and set(polarity) <= set(citations)
                    and all(v in RELATIONS for v in polarity.values()), "invalid polarity")
        latency = response["latency_ms"]
        require(latency is None or (finite(latency) and latency >= 0), "invalid latency")
    return rows


def pair(left, right, field):
    if left is None or right is None or left[field] is None or right[field] is None:
        return None
    return left[field], right[field]


def evaluate(inv, alr, jev, inventory_sha):
    cases = validate_inventory(inv)
    a = validate_capture(alr, "alr", cases, inventory_sha)
    j = validate_capture(jev, "jev", cases, inventory_sha)
    comparable = {k: alr["contracts"][k] is not None
                  and alr["contracts"][k] == jev["contracts"][k] for k in alr["contracts"]}
    observations = []
    for key, case in cases.items():
        left, right = a[key]["response"], j[key]["response"]
        row = {"id": key, "primitive": case["primitive"],
               "request_sha256": case["request_sha256"],
               "capture_status": [a[key]["status"], j[key]["status"]],
               "response_sha256": [a[key]["response_sha256"], j[key]["response_sha256"]],
               "external_request_sha256": [a[key].get("external_request_sha256"), j[key].get("external_request_sha256")],
               "external_response_sha256": [a[key].get("external_response_sha256"), j[key].get("external_response_sha256")],
               "exact": None, "unknown": None, "grounding": None, "polarity": None, "latency_ms": None}
        answers = pair(left, right, "answer") if comparable["answer"] else None
        if answers is not None:
            row["exact"] = [exact(answer, case["gold_answer"]) for answer in answers]
            row["unknown"] = {"gold": case["gold_answer"]["state"] == "UNKNOWN",
                              "predicted": [answer["state"] == "UNKNOWN" for answer in answers]}
        citations = pair(left, right, "citations") if comparable["grounding"] else None
        if citations is not None:
            decisive = set(case["decisive_ids"])
            ids = {record["id"] for record in case["request"]["evidence"]}
            row["grounding"] = [{"decisive_found": len(decisive & set(c)),
                                 "decisive_total": len(decisive), "cited": len(c),
                                 "invalid_ids": len(set(c) - ids)} for c in citations]
        # Gold polarity is relative to the gold answer. A wrong returned answer
        # may change the relation; compare only exact-answer pairs.
        polarity = pair(left, right, "polarity") if comparable["polarity"] else None
        if polarity is not None and row["exact"] == [True, True] and citations is not None:
            gold = case["gold_polarity"]
            # Same gold slots for both systems; omission is separately reported.
            row["polarity"] = [{"correct": sum(p.get(k) == v for k, v in gold.items()),
                                "observed": len(set(p) & gold.keys()), "gold_slots": len(gold),
                                "unreviewed_assignments": len(set(p) - gold.keys())} for p in polarity]
        latencies = pair(left, right, "latency_ms") if comparable["latency"] else None
        if latencies is not None:
            row["latency_ms"] = list(latencies)
        observations.append(row)

    def fraction(num, den):
        return num / den if den else None

    def summarize(items):
        exact_rows = [r["exact"] for r in items if r["exact"] is not None]
        unknown = [r["unknown"] for r in items if r["unknown"] is not None]
        grounding = [r["grounding"] for r in items if r["grounding"] is not None]
        polarity = [r["polarity"] for r in items if r["polarity"] is not None]
        latency = [r["latency_ms"] for r in items if r["latency_ms"] is not None]
        result = {"questions": len(items), "paired_questions": {
            "exact": len(exact_rows), "unknown": len(unknown), "grounding": len(grounding),
            "polarity": len(polarity), "latency": len(latency)}}
        for i, name in enumerate(("alr", "jev")):
            g = [r[i] for r in grounding]
            p = [r[i] for r in polarity]
            unknown_gold = sum(r["gold"] for r in unknown)
            known_gold = len(unknown) - unknown_gold
            tp = sum(r["gold"] and r["predicted"][i] for r in unknown)
            fp = sum(not r["gold"] and r["predicted"][i] for r in unknown)
            timings = [r[i] for r in latency]
            result[name] = {
                "exact_accuracy": fraction(sum(r[i] for r in exact_rows), len(exact_rows)),
                "unknown_recall": fraction(tp, unknown_gold),
                "unknown_precision": fraction(tp, tp + fp),
                "unexpected_unknown_rate": fraction(fp, known_gold),
                "decisive_recall": fraction(sum(r["decisive_found"] for r in g),
                                             sum(r["decisive_total"] for r in g)),
                "invalid_citation_rate": fraction(sum(r["invalid_ids"] for r in g), sum(r["cited"] for r in g)),
                "polarity_gold_slot_accuracy": fraction(sum(r["correct"] for r in p), sum(r["gold_slots"] for r in p)),
                "polarity_observed_accuracy": fraction(sum(r["correct"] for r in p), sum(r["observed"] for r in p)),
                "polarity_coverage": fraction(sum(r["observed"] for r in p), sum(r["gold_slots"] for r in p)),
                "latency_median_ms": statistics.median(timings) if timings else None,
            }
        return result

    return {"schema": SCHEMA, "development_only": True, "formal_qualification": False,
            "promoted": False, "inventory_sha256": inventory_sha,
            "external_byte_digest_status": "attested_not_independently_verified",
            "capture_identities": {c["system"]: {k: c[k] for k in (
                "version", "normalizer_version", "capture_protocol_version", "capture_id",
                "configuration_sha256", "normalizer_sha256", "capture_protocol_sha256", "contracts",
                "binary_sha256", "model_sha256", "source_sha256") if k in c} for c in (alr, jev)},
            "metric_contracts_equivalent": comparable,
            "summary": summarize(observations),
            "by_primitive": {p: summarize([r for r in observations if r["primitive"] == p])
                             for p in sorted({r["primitive"] for r in observations})},
            "observations": observations}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--authorized-import", action="store_true")
    for name in ("inventory", "alr", "jev"):
        parser.add_argument(f"--{name}", type=Path)
        parser.add_argument(f"--{name}-sha256")
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    if args.self_test:
        unittest.main(argv=["round41"], exit=True)
    require(args.authorized_import, "explicit authorization is required for external capture import")
    require(all(getattr(args, n) and getattr(args, n + "_sha256") for n in ("inventory", "alr", "jev")),
            "three pinned input files required")
    inv, alr, jev = (read_pinned(getattr(args, n), getattr(args, n + "_sha256"))
                     for n in ("inventory", "alr", "jev"))
    report = evaluate(inv, alr, jev, args.inventory_sha256)
    report.update({"alr_capture_sha256": args.alr_sha256, "jev_capture_sha256": args.jev_sha256,
                   "harness_sha256": sha(Path(__file__).read_bytes())})
    payload = json.dumps(report, ensure_ascii=False, indent=2, allow_nan=False) + "\n"
    if args.output:
        with args.output.open("x", encoding="utf-8", newline="\n") as output:
            output.write(payload)
    else:
        print(payload, end="")


class SyntheticTests(unittest.TestCase):
    def setUp(self):
        import copy
        self.copy = copy.deepcopy
        self.inv = {"schema": SCHEMA, "scope": DATA_SCOPE, "questions": []}
        for key, primitive, value, state in (("a", "noul", True, "RESOLVED"),
                    ("b", "choice", None, "UNKNOWN"), ("c", "score", 2, "RESOLVED"),
                    ("d", "noul", None, "CONFLICTING_EVIDENCE")):
            request = {"question": {"id": key, "text": "Synthetic question"},
                       "evidence": [{"id": "e1", "excerpt": "Synthetic record"}]}
            self.inv["questions"].append({"id": key, "primitive": primitive,
                "choice_ids": ["x", "y"], "request": request, "request_sha256": digest(request),
                "gold_answer": {"state": state, "value": value}, "decisive_ids": ["e1"],
                "gold_polarity": {"e1": "supporting" if state == "RESOLVED" else "contextual"}})
        self.inv_sha = digest(self.inv)
        self.alr = self.capture("alr")
        self.jev = self.capture("jev")

    def capture(self, system):
        rows = []
        for case in self.inv["questions"]:
            response = {"answer": self.copy(case["gold_answer"]), "citations": ["e1"],
                        "polarity": self.copy(case["gold_polarity"]), "latency_ms": 2}
            rows.append({"id": case["id"], "request_sha256": case["request_sha256"],
                         "external_request_sha256": digest(case["request"]),
                         "external_response_sha256": digest(response),
                         "status": "ok", "response": response, "response_sha256": digest(response)})
        return {"schema": SCHEMA, "scope": DATA_SCOPE, "system": system,
                "authorized_external_capture": True, "inventory_sha256": self.inv_sha,
                "version": "synthetic", "normalizer_version": "synthetic", "capture_id": "synthetic",
                "capture_protocol_version": "synthetic", "configuration_sha256": "a"*64,
                "normalizer_sha256": "b"*64, "capture_protocol_sha256": "c"*64,
                "binary_sha256": "d"*64, "model_sha256": "e"*64, "source_sha256": "f"*64,
                "contracts": {"answer": ANSWER, "grounding": GROUNDING, "polarity": POLARITY,
                              "latency": {"boundary": "request-response", "clock": "monotonic",
                                 "batch_size": 1, "concurrency": 1, "warmup": "warm", "repetitions": 1,
                                 "input_transport": "local", "aggregation": "single_observation",
                                 "environment_class": "synthetic"}}, "rows": rows}

    def report(self):
        return evaluate(self.inv, self.alr, self.jev, self.inv_sha)

    def rehash(self, i):
        row = self.jev["rows"][i]
        row["response_sha256"] = digest(row["response"])

    def test_perfect_paired(self):
        r = self.report()
        self.assertEqual(r["summary"]["alr"]["exact_accuracy"], 1)
        self.assertEqual(r["summary"]["jev"]["unknown_recall"], 1)
        self.assertEqual(r["summary"]["jev"]["polarity_gold_slot_accuracy"], 1)
        self.assertEqual(r["summary"]["jev"]["latency_median_ms"], 2)
        self.assertFalse(r["formal_qualification"])

    def test_unknown_conflict_and_wrong_answer(self):
        self.jev["rows"][0]["response"]["answer"] = {"state": "UNKNOWN", "value": None}
        self.jev["rows"][1]["response"]["answer"] = {"state": "CONFLICTING_EVIDENCE", "value": None}
        self.rehash(0)
        self.rehash(1)
        s = self.report()["summary"]
        self.assertEqual(s["jev"]["exact_accuracy"], .5)
        self.assertEqual(s["jev"]["unknown_recall"], 0)
        self.assertEqual(s["jev"]["unexpected_unknown_rate"], 1/3)
        self.assertEqual(s["paired_questions"]["polarity"], 2)

    def test_missing_and_unequal_latency(self):
        self.jev["rows"][0].update(status="failed", response=None)
        self.rehash(0)
        self.jev["contracts"]["latency"]["boundary"] = "server-only"
        r = self.report()
        self.assertIsNone(r["observations"][0]["exact"])
        self.assertEqual(r["summary"]["paired_questions"]["exact"], 3)
        self.assertIsNone(r["summary"]["alr"]["latency_median_ms"])

    def test_unsupported_polarity(self):
        self.jev["contracts"]["polarity"] = None
        for i, row in enumerate(self.jev["rows"]):
            row["response"]["polarity"] = None
            self.rehash(i)
        self.assertIsNone(self.report()["summary"]["alr"]["polarity_gold_slot_accuracy"])

    def test_citation_omission_and_invalid_ids(self):
        self.jev["rows"][0]["response"].update(citations=["invented"], polarity={})
        self.rehash(0)
        s = self.report()["summary"]["jev"]
        self.assertEqual(s["decisive_recall"], .75)
        self.assertEqual(s["invalid_citation_rate"], .25)
        self.assertEqual(s["polarity_coverage"], .75)
        self.assertEqual(s["polarity_observed_accuracy"], 1)

    def test_tampering(self):
        self.jev["rows"][0]["response"]["latency_ms"] = 100
        with self.assertRaisesRegex(ValueError, "response digest"):
            self.report()
        self.rehash(0)
        self.jev["rows"][0]["request_sha256"] = "0"*64
        with self.assertRaisesRegex(ValueError, "input mismatch"):
            self.report()

    def test_inventory_and_authorization(self):
        self.jev["rows"].pop()
        with self.assertRaisesRegex(ValueError, "every question"):
            self.report()
        self.jev = self.capture("jev")
        self.jev["authorized_external_capture"] = False
        with self.assertRaisesRegex(ValueError, "authorization"):
            self.report()

    def test_numeric_boolean_not_score(self):
        self.jev["rows"][2]["response"]["answer"]["value"] = True
        self.rehash(2)
        with self.assertRaisesRegex(ValueError, "finite numeric"):
            self.report()

    def test_external_digest_required(self):
        del self.jev["rows"][0]["external_response_sha256"]
        with self.assertRaisesRegex(ValueError, "external capture byte digest"):
            self.report()

    def test_pinned_file(self):
        import tempfile
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "fixture.json"
            path.write_bytes(canonical(self.inv))
            self.assertEqual(read_pinned(path, self.inv_sha), self.inv)
            with self.assertRaisesRegex(ValueError, "file SHA"):
                read_pinned(path, "0"*64)

    def test_cli_requires_authorization_and_refuses_overwrite(self):
        import subprocess
        import sys
        import tempfile
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cmd = [sys.executable, "-B", str(Path(__file__).resolve())]
            for name, value in (("inventory", self.inv), ("alr", self.alr), ("jev", self.jev)):
                path = root / (name + ".json")
                path.write_bytes(canonical(value))
                cmd.extend(["--" + name, str(path), "--" + name + "-sha256", sha(path.read_bytes())])
            out = root / "report.json"
            cmd.extend(["--output", str(out)])
            denied = subprocess.run(cmd, capture_output=True, check=False)
            self.assertNotEqual(denied.returncode, 0)
            self.assertFalse(out.exists())
            cmd.append("--authorized-import")
            subprocess.run(cmd, capture_output=True, check=True)
            report = json.loads(out.read_bytes())
            self.assertEqual(report["summary"]["jev"]["exact_accuracy"], 1)
            self.assertEqual(report["harness_sha256"], sha(Path(__file__).read_bytes()))
            original = out.read_bytes()
            denied = subprocess.run(cmd, capture_output=True, check=False)
            self.assertNotEqual(denied.returncode, 0)
            self.assertEqual(out.read_bytes(), original)


if __name__ == "__main__":
    main()

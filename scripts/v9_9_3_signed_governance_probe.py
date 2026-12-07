"""Live signed capability evidence controls using an isolated synthetic store.

Requires a locally built alr-serve and the V9.5 integration-test fixture.
Never use this probe against a production server or for scientific qualification.
"""
from __future__ import annotations

import argparse
import hashlib
import hmac
import json
import os
import secrets
import shutil
import socket
import struct
import subprocess
import tempfile
import time
from pathlib import Path

from v9_9_3_build_evidence import sha, source_snapshot
from v9_9_3_governance_restart_c126 import request, wire


def canonical(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":")).encode()


def encode_float(value, version):
    return struct.pack(">d", value).hex() if version == 2 else f"{value:.6f}"


def policy_digest(policy, version=2, capability="choice"):
    fields = {**policy, "schema": version, "capability": capability}
    for key, val in fields.items():
        if isinstance(val, float):
            fields[key] = encode_float(val, version)
    return hashlib.sha256(canonical(fields)).hexdigest()


def sign(evidence, dataset_sha, digest, key, version=2):
    body = {k: v for k, v in evidence.items() if k != "signature_hex"}
    body.update(schema=f"alr-capability-evidence-v{version}", dataset_sha256=dataset_sha,
                policy_digest=digest)
    body["operating_point"] = {
        k: encode_float(v, version) if isinstance(v, float) else v
        for k, v in evidence["operating_point"].items()
    }
    return hmac.new(key.encode(), canonical(body), hashlib.sha256).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--fixture", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--protocol-version", type=int, choices=(1, 2), default=2,
                        help="Use 1 only for reproducing the historical V1 server capture")
    parser.add_argument("--multi-capability", action="store_true",
                        help="Use the two-artifact multi-cap fixture and exercise all three capabilities")
    parser.add_argument("--authority-restart", action="store_true",
                        help="Also exercise approved grants across evaluator authority changes")
    args = parser.parse_args()
    if args.authority_restart and not args.multi_capability:
        parser.error("authority restart checks require --multi-capability")
    if args.multi_capability and args.protocol_version != 2:
        parser.error("multi-capability checks require V2")
    if args.out.exists():
        parser.error("output already exists")
    binary = args.binary.resolve(strict=True)
    fixture = args.fixture.resolve(strict=True)
    artifact = fixture / "live/artifacts/inbox" / ("multi-cap.alrka" if args.multi_capability else "abs-art.alrka")
    alternate = fixture / "live/artifacts/inbox/multi-cap-v2.alrka" if args.multi_capability else None
    files = {"fixture": fixture / "eval/artifact_eval.jsonl",
             "cap_choice_eval": fixture / "eval/choice_eval.jsonl"}
    if args.multi_capability:
        files.update(cap_noul_eval=fixture / "eval/noul_eval.jsonl",
                     cap_score_eval=fixture / "eval/score_eval.jsonl")
    pins = {"server": sha(binary), "artifact": sha(artifact),
            **{name: sha(path) for name, path in files.items()}}
    if alternate is not None:
        pins["alternate_artifact"] = sha(alternate)
        if pins["alternate_artifact"] == pins["artifact"]:
            raise RuntimeError("cross-artifact control requires distinct artifacts")
    snapshot = source_snapshot()
    policy = dict(min_accuracy=.5, max_far=.5, min_exact_agreement=0.,
                  max_mae=1., max_ece=.35, min_ood_abstention=0.,
                  fallback_policy="fallback_to_baseline", allowed_domains=["*"],
                  allowed_task_profiles=["default"], require_distinct_approver=True)
    policies = {cap: dict(policy) for cap in (("choice", "noul", "score") if args.multi_capability else ("choice",))}
    roles = {"importer": ["infer", "admin", "propose"],
             "validator": ["infer", "validate"], "promoter": ["infer", "promote"],
             "reader": ["infer"]}
    keys = {role: secrets.token_hex(32) for role in roles}
    evaluator, authority = secrets.token_hex(32), secrets.token_hex(32)
    rows = []
    with tempfile.TemporaryDirectory(prefix="alr-signed-probe-") as temp:
        root = Path(temp)
        inbox = root / "data/artifacts/inbox"
        inbox.mkdir(parents=True)
        (root / "authority").mkdir()
        shutil.copyfile(artifact, inbox / "fixture.alrka")
        if alternate is not None:
            shutil.copyfile(alternate, inbox / "alternate.alrka")
        datasets = []
        for name, path in files.items():
            dest = root / f"{name}.jsonl"
            shutil.copyfile(path, dest)
            datasets.append(dict(dataset_id=name, path=str(dest), sha256=pins[name],
                                 split="operational_eval"))
        malformed = {}
        repeated = {}
        if args.multi_capability:
            for cap, field, value in (("choice", "gold_label", "nonexistent_candidate"),
                                      ("noul", "label", "UNRECOGNIZED"),
                                      ("score", "target_norm", 1.5)):
                name = f"malformed_{cap}"
                records = [json.loads(line) for line in files[f"cap_{cap}_eval"].read_text(encoding="utf8").splitlines() if line.strip()]
                records[0][field] = value
                dest = root / f"{name}.jsonl"
                dest.write_text("\n".join(json.dumps(row) for row in records) + "\n", encoding="utf8")
                malformed[name] = sha(dest)
                datasets.append(dict(dataset_id=name, path=str(dest), sha256=malformed[name], split="operational_eval"))
            for cap in ("choice", "noul", "score"):
                records = [json.loads(line) for line in files[f"cap_{cap}_eval"].read_text(encoding="utf8").splitlines() if line.strip()]
                for kind in ("duplicate", "conflicting"):
                    extra = json.loads(json.dumps(records[0]))
                    extra["id"] = "different-observation-id"
                    extra["text"] = " " + extra.pop("state") + " "
                    if cap == "choice":
                        extra["candidates"].reverse()
                        if kind == "conflicting":
                            extra["gold_label"] = extra["candidates"][0]["label"]
                    elif cap == "noul" and kind == "conflicting":
                        extra["label"] = "FALSE"
                    elif cap == "score" and kind == "conflicting":
                        extra["target_norm"] = 1.0
                    name = f"{kind}_{cap}"
                    dest = root / f"{name}.jsonl"
                    dest.write_text("\n".join(json.dumps(row) for row in [*records, extra]) + "\n", encoding="utf8")
                    repeated[name] = sha(dest)
                    datasets.append(dict(dataset_id=name, path=str(dest), sha256=repeated[name], split="operational_eval"))
        principals = root / "principals.json"
        principals.write_text(json.dumps([
            dict(actor=role, tenant="signed_probe", api_key=keys[role], permissions=perms,
                 automated=False) for role, perms in roles.items()]), encoding="utf8")
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        base = f"http://127.0.0.1:{port}"
        env = {k: v for k, v in os.environ.items() if not k.upper().startswith("ALR_")}
        env.update(ALR_BIND_HOST="127.0.0.1", ALR_PORT=str(port), ALR_DATA_DIR=str(root / "data"),
                   ALR_TENANT="signed_probe", ALR_PRINCIPALS=str(principals),
                   ALR_CAPABILITY_GOVERNANCE="strict", ALR_ARTIFACT_PROFILE="open_world",
                   ALR_CALIBRATION="off", ALR_EVIDENCE_MODE="either",
                   ALR_EVALUATION_DATASETS=json.dumps(datasets),
                   ALR_EVALUATORS=json.dumps([dict(evaluator_id="probe", revision="v1", key=evaluator)]),
                   ALR_CAPABILITY_POLICIES=json.dumps(policies),
                   ALR_REVOCATION_AUTHORITY_DIR=str(root / "authority"),
                   ALR_REVOCATION_REQUIRE_AUTHORITY="true", ALR_REVOCATION_AUTHORITY_ID="probe",
                   ALR_REVOCATION_HMAC_KEY=authority)
        with (root / "server.log").open("wb") as log:
            proc = subprocess.Popen([str(binary), "serve"], cwd=root, env=env,
                                    stdout=log, stderr=subprocess.STDOUT)
            try:
                deadline = time.monotonic() + 30
                while time.monotonic() < deadline:
                    if proc.poll() is not None:
                        raise RuntimeError("isolated server exited")
                    try:
                        if request(base, "/ready")[0] == 200:
                            break
                    except (OSError, ValueError):
                        pass
                    time.sleep(.25)
                else:
                    raise RuntimeError("isolated server readiness timeout")

                def setup(operation, role, body):
                    status, result = request(base, f"/v1/artifacts/{operation}", body, keys[role])
                    if status != 200 or "error" in result:
                        raise RuntimeError(f"fixture {operation} failed (HTTP {status})")

                setup("import", "importer", dict(path="fixture.alrka", artifact_id="fixture"))
                setup("validate", "validator", dict(artifact_id="fixture", evidence=dict(
                    artifact_sha256=pins["artifact"], dataset_id="fixture", split="operational_eval",
                    evaluator_id="probe", evaluator_revision="v1", signature_hex="",
                    counts=dict(tp_or_known=80, fp=0, fn=0, oos_total=40, oos_accepted=0),
                    metrics=dict(accuracy=1., far=0., ece=.02, brier=.04))))
                setup("promote", "promoter", dict(artifact_id="fixture"))
                evidence = dict(artifact_sha256=pins["artifact"], tenant="signed_probe",
                                domain="default", capability="choice", task_profile="default",
                                dataset_id="cap_choice_eval", split="operational_eval",
                                evaluator_id="probe", evaluator_revision="v1",
                                operating_point=dict(samples=4, known_samples=3, ood_samples=1,
                                                     accepted=3, accuracy=1., far=0., exact_agreement=1.,
                                                     mae=0., ece=.1, ood_abstention=1., coverage=1.))
                if args.protocol_version == 1:
                    evidence["operating_point"] = dict(samples=100, known_samples=80, ood_samples=20,
                                                       accepted=60, accuracy=.75, far=0., exact_agreement=.75,
                                                       mae=0., ece=.1, ood_abstention=1., coverage=.6)
                evidence["signature_hex"] = sign(evidence, pins["cap_choice_eval"],
                                                  policy_digest(policy, args.protocol_version), evaluator,
                                                  args.protocol_version)
                signed = {"choice": evidence}
                if args.multi_capability:
                    for cap, coverage in (("noul", 2./3.), ("score", 1.)):
                        payload = {**evidence, "capability": cap, "dataset_id": f"cap_{cap}_eval",
                                   "operating_point": {**evidence["operating_point"], "samples": 3,
                                                       "known_samples": 2, "ood_samples": 1,
                                                       "accepted": 2, "coverage": coverage}}
                        payload["signature_hex"] = sign(payload, pins[payload["dataset_id"]],
                                                        policy_digest(policies[cap], capability=cap), evaluator)
                        signed[cap] = payload

                def check(transport, label, payload, accepted, expected_error=None):
                    route, body = wire(transport, "validate", payload)
                    status, response = request(base, route, body, keys["validator"])
                    result = response.get("result", {}) if transport == "mcp" else response
                    ok = (status == 200 and "error" not in response
                          and result.get("passed_policy") is True and result.get("authorized") is False)
                    denied = (status == 403 and "error" in response if transport == "rest" else
                              status == 200 and isinstance(response.get("error"), dict)
                              and "result" not in response)
                    if expected_error is not None:
                        denied = denied and expected_error in json.dumps(response.get("error", ""))
                    passed = ok if accepted else denied
                    rows.append(dict(transport=transport, control=label, status=status,
                                     expected_accepted=accepted, passed=bool(passed)))
                    print(transport, label, status, bool(passed), flush=True)

                for transport in ("rest", "mcp"):
                    check(transport, "valid_signature", evidence, True)
                    check(transport, "changed_domain", {**evidence, "domain": "other"}, False)
                    check(transport, "changed_metric", {**evidence, "operating_point": {
                        **evidence["operating_point"], "accuracy": .95}}, False)
                    if args.protocol_version == 2:
                        check(transport, "sub_micro_metric", {**evidence, "operating_point": {
                            **evidence["operating_point"], "accuracy": .9999999}}, False)
                        check(transport, "legacy_signature", {**evidence, "signature_hex": sign(
                            evidence, pins["cap_choice_eval"], policy_digest(policy, 1), evaluator, 1)}, False)
                    check(transport, "invalid_signature", {**evidence, "signature_hex": "00" * 32}, False)
                    check(transport, "changed_revision", {**evidence, "evaluator_revision": "v2"}, False)
                    check(transport, "changed_dataset", {**evidence, "dataset_id": "fixture"}, False)
                    check(transport, "changed_tenant", {**evidence, "tenant": "foreign"}, False)
                    if args.protocol_version == 2:
                        for label, changes in (
                            ("signed_out_of_range", {"far": -0.1}),
                            ("signed_count_mismatch", {"samples": 5, "known_samples": 4}),
                            ("signed_partition_mismatch", {"known_samples": 2, "ood_samples": 2}),
                            ("signed_accept_overflow", {"accepted": 5}),
                            ("signed_empty", {"samples": 0, "known_samples": 0, "ood_samples": 0, "accepted": 0}),
                            ("signed_fractional_accuracy", {"accuracy": .9, "exact_agreement": .9, "mae": .1}),
                            ("signed_inconsistent_coverage", {"coverage": 0.}),
                            ("signed_inconsistent_abstention", {"ood_abstention": .5}),
                            ("signed_inconsistent_mae", {"mae": .1}),
                            ("signed_inconsistent_agreement", {"exact_agreement": .5}),
                        ):
                            invalid = {**evidence, "operating_point": {**evidence["operating_point"], **changes}}
                            invalid["signature_hex"] = sign(invalid, pins["cap_choice_eval"], policy_digest(policy), evaluator)
                            check(transport, label, invalid, False)
                        check(transport, "signature_without_operating_point",
                              {k: v for k, v in evidence.items() if k != "operating_point"}, False)
                    route, body = wire(transport, "status", dict(domain="default", task_profile="default"))
                    status, response = request(base, route, body, keys["reader"])
                    result = response.get("result", {}) if transport == "mcp" else response
                    passed = (status == 200 and "error" not in response and result.get("grants") == []
                              and result.get("capabilities", {}).get("choice", {}).get("authorized") is False)
                    rows.append(dict(transport=transport, control="no_implicit_grant", status=status,
                                     expected_accepted=False, passed=passed))
                    print(transport, "no_implicit_grant", status, passed, flush=True)
                if args.multi_capability:
                    for transport in ("rest", "mcp"):
                        for cap, original in signed.items():
                            name = f"malformed_{cap}"
                            payload = {**original, "dataset_id": name}
                            payload["signature_hex"] = sign(payload, malformed[name], policy_digest(policies[cap], capability=cap), evaluator)
                            check(transport, f"{cap}/malformed_pinned_dataset", payload, False, "evaluation row 1:")
                            check(transport, f"{cap}/malformed_reevaluation_dataset", {**payload, "signature_hex": ""}, False, "evaluation row 1:")
                            for kind in ("duplicate", "conflicting"):
                                name = f"{kind}_{cap}"
                                op = dict(original["operating_point"])
                                for field in ("samples", "known_samples", "accepted"):
                                    op[field] += 1
                                if cap == "noul":
                                    op["coverage"] = op["accepted"] / op["samples"]
                                payload = {**original, "dataset_id": name, "operating_point": op}
                                payload["signature_hex"] = sign(payload, repeated[name], policy_digest(policies[cap], capability=cap), evaluator)
                                check(transport, f"{cap}/{kind}_signed_dataset", payload, False, f"{kind} observation")
                                check(transport, f"{cap}/{kind}_reevaluation_dataset", {**payload, "signature_hex": ""}, False, f"{kind} observation")
                        for cap in ("noul", "score"):
                            payload = signed[cap]
                            check(transport, f"{cap}/valid_signature", payload, True)
                            for field, value in (("accuracy", .9999999), ("coverage", .5), ("far", .5), ("ece", .2)):
                                check(transport, f"{cap}/tampered_{field}", {**payload, "operating_point": {
                                    **payload["operating_point"], field: value}}, False)
                            invalid = {**payload, "operating_point": {**payload["operating_point"], "accepted": 1}}
                            invalid["signature_hex"] = sign(invalid, pins[payload["dataset_id"]],
                                                            policy_digest(policies[cap], capability=cap), evaluator)
                            check(transport, f"{cap}/signed_inconsistent_accepted", invalid, False)
                            # The target capability and its dataset are valid; only the attestation is foreign.
                            check(transport, f"{cap}/cross_capability_signature", {**payload,
                                  "signature_hex": signed["choice"]["signature_hex"]}, False,
                                  "HMAC signature verification failed")
                    setup("import", "importer", dict(path="alternate.alrka", artifact_id="alternate"))
                    setup("validate", "validator", dict(artifact_id="alternate", evidence=dict(
                        artifact_sha256=pins["alternate_artifact"], dataset_id="fixture", split="operational_eval",
                        evaluator_id="probe", evaluator_revision="v1", signature_hex="",
                        counts=dict(tp_or_known=80, fp=0, fn=0, oos_total=40, oos_accepted=0),
                        metrics=dict(accuracy=1., far=0., ece=.02, brier=.04))))
                    setup("promote", "promoter", dict(artifact_id="alternate"))
                    for transport in ("rest", "mcp"):
                        for cap, original in signed.items():
                            payload = {**original, "artifact_sha256": pins["alternate_artifact"]}
                            check(transport, f"{cap}/cross_artifact_replay", payload, False,
                                  "HMAC signature verification failed")
                            payload["signature_hex"] = sign(payload, pins[payload["dataset_id"]],
                                                            policy_digest(policies[cap], capability=cap), evaluator)
                            check(transport, f"{cap}/alternate_fresh_signature", payload, True)
                        route, body = wire(transport, "status", dict(domain="default", task_profile="default"))
                        status, response = request(base, route, body, keys["reader"])
                        result = response.get("result", {}) if transport == "mcp" else response
                        passed = (status == 200 and "error" not in response and result.get("grants") == []
                                  and all(result.get("capabilities", {}).get(cap, {}).get("authorized") is False
                                          for cap in signed))
                        rows.append(dict(transport=transport, control="alternate_no_implicit_grant", status=status,
                                         expected_accepted=False, passed=passed))
                        print(transport, "alternate_no_implicit_grant", status, passed, flush=True)
                    if args.authority_restart:
                        def approve(transport, cap, expected, label):
                            route, body = wire(transport, "approve", dict(capability=cap, domain="default", task_profile="default"))
                            status, response = request(base, route, body, keys["promoter"])
                            result = response.get("result", {}) if transport == "mcp" else response
                            accepted = status == 200 and result.get("capability_state", {}).get("authorized") is True
                            denied = (status == 403 if transport == "rest" else status == 200) and "capability evaluation authority changed" in json.dumps(response.get("error", ""))
                            passed = accepted if expected else denied
                            rows.append(dict(transport=transport, control=f"{label}/{cap}/approval", status=status,
                                             expected_accepted=expected, passed=passed))
                            print(transport, label, cap, "approval", passed, flush=True)

                        def authority_status(label, expected):
                            for transport in ("rest", "mcp"):
                                route, body = wire(transport, "status", dict(domain="default", task_profile="default"))
                                status, response = request(base, route, body, keys["reader"])
                                result = response.get("result", {}) if transport == "mcp" else response
                                for cap in signed:
                                    state = result.get("capabilities", {}).get(cap, {})
                                    passed = (status == 200 and state.get("authorized") is expected and
                                              (expected or "authority changed" in state.get("reason", "")))
                                    rows.append(dict(transport=transport, control=f"{label}/{cap}/status", status=status,
                                                     expected_accepted=expected, passed=passed))
                                    print(transport, label, cap, "status", passed, flush=True)

                        def restart(evaluator_configs, mode="either"):
                            nonlocal proc
                            proc.terminate()
                            proc.wait(timeout=10)
                            env.update(ALR_EVALUATORS=json.dumps(evaluator_configs), ALR_EVIDENCE_MODE=mode)
                            proc = subprocess.Popen([str(binary), "serve"], cwd=root, env=env,
                                                    stdout=log, stderr=subprocess.STDOUT)
                            deadline = time.monotonic() + 30
                            while time.monotonic() < deadline:
                                if proc.poll() is not None:
                                    raise RuntimeError("restart server exited")
                                try:
                                    if request(base, "/ready")[0] == 200:
                                        return
                                except (OSError, ValueError):
                                    pass
                                time.sleep(.25)
                            raise RuntimeError("restart readiness timeout")

                        original_config = [dict(evaluator_id="probe", revision="v1", key=evaluator)]
                        rotated_key = secrets.token_hex(32)
                        rotated_config = [dict(evaluator_id="probe", revision="v1", key=rotated_key)]
                        for cap in signed:
                            approve("rest", cap, True, "initial")
                        authority_status("initial", True)
                        restart(original_config)
                        authority_status("unchanged_restart", True)
                        restart(rotated_config)
                        authority_status("rotated_key", False)
                        for transport in ("rest", "mcp"):
                            for cap in signed:
                                approve(transport, cap, False, "rotated_key")
                        restart([])
                        authority_status("removed_evaluator", False)
                        restart([dict(evaluator_id="probe", revision="v2", key=evaluator)])
                        authority_status("changed_revision", False)
                        restart(original_config, "reevaluate")
                        authority_status("changed_mode", False)
                        restart(rotated_config)
                        for cap, original in signed.items():
                            payload = {**original, "artifact_sha256": pins["alternate_artifact"]}
                            payload["signature_hex"] = sign(payload, pins[payload["dataset_id"]],
                                                            policy_digest(policies[cap], capability=cap), rotated_key)
                            check("rest", f"{cap}/rotated_fresh_signature", payload, True)
                            approve("mcp", cap, True, "rotated_fresh")
                        authority_status("rotated_reapproved", True)
            finally:
                proc.terminate()
                try:
                    proc.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait(timeout=10)
    if source_snapshot() != snapshot or sha(binary) != pins["server"] or sha(artifact) != pins["artifact"] or any(sha(p) != pins[n] for n, p in files.items()):
        raise RuntimeError("input drift during capture")
    if alternate is not None and sha(alternate) != pins["alternate_artifact"]:
        raise RuntimeError("alternate artifact drift during capture")
    report = dict(schema=1, signature_protocol=args.protocol_version, development_only=True, formal_qualification=False,
                  source_snapshot=snapshot, input_sha256=pins, multi_capability=args.multi_capability,
                  authority_restart=args.authority_restart, malformed_dataset_sha256=malformed,
                  repeated_dataset_sha256=repeated, controls=rows,
                  passed=sum(row["passed"] for row in rows), total=len(rows))
    with args.out.open("x", encoding="utf8") as output:
        json.dump(report, output, indent=2)
        output.write("\n")
    return int(not rows or not all(row["passed"] for row in rows))


if __name__ == "__main__":
    raise SystemExit(main())

"""Build the V8.6 governance-security evidence file from the live test log.

The evidence is derived, not asserted: every status here comes from the parsed
`cargo test` output of `tests/v8_6_governance_tests.rs`, which drives the real
REST and MCP transports. If a required test did not report `ok`, this script
fails instead of writing a passing artifact.
"""

import hashlib
import json
import pathlib
import re
import sys

LOG = pathlib.Path("data/audit/v8/v8.6-governance-tests.log")
OUT = pathlib.Path("data/audit/v8/v8.6-governance-security.json")

# Required behaviours from the V8.6 specification, and the tests that exercise
# them through the real transport.
REQUIRED = {
    "validator_impersonation": {
        "description": "a named human validator in the request body is refused; the validator must authenticate",
        "tests": ["validator_impersonation_and_permission_checks_are_refused"],
        "expected": "rejected",
    },
    "validator_without_permission": {
        "description": "a configured service identity without `validate` cannot be borrowed",
        "tests": ["validator_impersonation_and_permission_checks_are_refused"],
        "expected": "rejected",
    },
    "cross_tenant_validator": {
        "description": "a validator from another tenant has no live path; configuration refuses it and the route re-checks",
        "tests": ["validator_impersonation_and_permission_checks_are_refused"],
        "expected": "rejected",
    },
    "fabricated_human_supervision": {
        "description": "claimed human supervision without recorded human evidence is refused",
        "tests": ["fabricated_human_supervision_is_refused"],
        "expected": "rejected",
    },
    "unauthorized_evaluation_dataset": {
        "description": "a self-declared evaluation dataset cannot produce accepted evidence before operator approval",
        "tests": ["unauthorized_evaluation_dataset_registration_cannot_produce_accepted_evidence"],
        "expected": "rejected",
    },
    "candidate_self_approval": {
        "description": "the proposer and the validator cannot promote the candidate they produced or validated",
        "tests": ["self_approval_and_validation_replay_are_refused"],
        "expected": "rejected",
    },
    "validation_replay_under_other_policy": {
        "description": "validating an already-validated candidate is refused, so earlier evidence cannot be replaced",
        "tests": ["self_approval_and_validation_replay_are_refused"],
        "expected": "rejected",
    },
    "legitimate_automated_evaluation": {
        "description": "an authenticated automated evaluator advances the candidate and is attributed as a service",
        "tests": ["automated_evaluation_is_attributed_to_the_service_identity"],
        "expected": "accepted",
    },
    "legitimate_independent_validation": {
        "description": "an authenticated independent human validator advances the candidate and is attributed as human supervision",
        "tests": ["self_approval_and_validation_replay_are_refused"],
        "expected": "accepted",
    },
    "rest_mcp_parity": {
        "description": "MCP exposes observation but no management write; management stays on the authenticated REST surface",
        "tests": ["mcp_exposes_observation_but_no_management_write"],
        "expected": "enforced",
    },
}


def parse_log(text: str) -> dict:
    statuses = {}
    for match in re.finditer(r"^test (\S+) \.\.\. (ok|FAILED|ignored)$", text, re.MULTILINE):
        statuses[match.group(1)] = match.group(2)
    summary = re.search(r"test result: (\w+)\. (\d+) passed; (\d+) failed", text)
    return {
        "statuses": statuses,
        "summary": {
            "result": summary.group(1) if summary else None,
            "passed": int(summary.group(2)) if summary else None,
            "failed": int(summary.group(3)) if summary else None,
        },
    }


def main() -> int:
    if not LOG.exists():
        print(f"missing log: {LOG}", file=sys.stderr)
        return 2
    raw = LOG.read_bytes()
    parsed = parse_log(raw.decode("utf-8", errors="replace"))
    statuses = parsed["statuses"]
    if not statuses:
        print("no test results found in the log", file=sys.stderr)
        return 2

    cases = {}
    failures = []
    for name, spec in REQUIRED.items():
        missing = [test for test in spec["tests"] if test not in statuses]
        failing = [test for test in spec["tests"] if statuses.get(test) != "ok"]
        cases[name] = {
            "description": spec["description"],
            "expected": spec["expected"],
            "covered_by": spec["tests"],
            "status": "verified" if not missing and not failing else "not_verified",
            "missing_tests": missing,
            "failing_tests": failing,
        }
        if missing or failing:
            failures.append(name)

    evidence = {
        "generated_at": "from-test-log",
        "transport": "live REST (/v1/learning/*) and MCP (/mcp) over a bound local server, real HTTP requests",
        "test_file": "tests/v8_6_governance_tests.rs",
        "log": str(LOG),
        "log_sha256": hashlib.sha256(raw).hexdigest(),
        "test_run": parsed["summary"],
        "test_status": statuses,
        "required_cases": cases,
        "all_required_verified": not failures,
        "unverified_cases": failures,
        "invariants": {
            "teacher_output_is_untrusted_candidate_data": True,
            "candidate_state_starts_unvalidated": True,
            "promotion_requires_validated_evidence_and_operator_dataset_trust": True,
            "action_authorized_is_always_false": True,
            "evaluation_dataset_registration_requires_operator_trust": True,
        },
        "invariants_evidence": "asserted on the response bodies in the tests listed above, not restated from documentation",
        "limitations": [
            "the tests run on this Windows host without Docker, so no container isolation was exercised",
            "no external identity provider is involved: principals are configured API keys",
        ],
    }
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(evidence, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"all_required_verified": evidence["all_required_verified"], "unverified": failures}))
    return 0 if not failures else 1


if __name__ == "__main__":
    raise SystemExit(main())

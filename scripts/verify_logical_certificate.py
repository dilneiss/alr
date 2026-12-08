"""Check an ALR portable Boolean certificate (optional Ed25519 authentication).

By default this proves a consequence of the supplied formalization. The
optional strict language check independently parses a restricted grammar.
An independently retained request can additionally bind all submitted source
bytes and declared temporal eligibility. An optional detached signature binds
the exact request to an independently trusted public key, not individual source authorship.
"""

import argparse
import hashlib
import json
import re
import sys

from verify_binary_language import verify_translation
from verify_certificate_sources import load_json_bytes, load_source_request, verify_source_request
from certificate_request_signature import verify_request_signature
from certificate_evidence_signature import verify_evidence_attestations


def require(condition, message):
    if not condition:
        raise ValueError(message)


def check_tokens(tokens, count):
    require(isinstance(tokens, list) and tokens, "empty formula")
    depth = 0
    for token in tokens:
        if type(token) is int:
            require(1 <= abs(token) <= count, "invalid atom index")
            depth += 1
        elif token == "not":
            require(depth >= 1, "invalid unary operator")
        elif token in ("and", "or"):
            require(depth >= 2, "invalid binary operator")
            depth -= 1
        else:
            raise ValueError("unknown formula token")
    require(depth == 1, "invalid formula stack")


def evaluate(tokens, assignment):
    stack = []
    for token in tokens:
        if type(token) is int:
            value = bool(assignment & (1 << (abs(token) - 1)))
            stack.append(value if token > 0 else not value)
        elif token == "not":
            stack[-1] = not stack[-1]
        else:
            right = stack.pop()
            left = stack.pop()
            stack.append(left and right if token == "and" else left or right)
    return stack[0]


def verify(answer, expected_proposition, *, strict_language=False, source_request=None, expected_question=None):
    """Return model counts, or raise ValueError on missing/invalid certificates."""
    require(isinstance(answer, dict), "expected answer object")
    require(answer.get("action_authorized") is False, "unexpected authorization")
    proof, conflict = answer.get("joint_proof"), answer.get("joint_conflict")
    require((proof is None) != (conflict is None), "expected exactly one joint result")
    result = proof if proof is not None else conflict
    require(isinstance(result, dict), "invalid joint result")
    require(result.get("proposition") == expected_proposition.strip(), "query mismatch")
    certificate = result.get("logical_certificate")
    require(isinstance(certificate, dict), "portable certificate unavailable")
    require(certificate.get("format") == "alr_postfix_truth_table_v1", "unknown format")
    require(certificate.get("proposition") == result["proposition"], "certificate query mismatch")
    if proof is not None:
        require(result.get("method") == "bounded_binary_sat_v1", "unknown proof method")
        conclusion = result.get("conclusion")
        require(type(conclusion) is bool and answer.get("answer") is conclusion, "answer mismatch")
        require(answer.get("state") == ("TRUE" if conclusion else "FALSE"), "state mismatch")
        selected, context = result.get("premises"), result.get("consistency_context", [])
    else:
        require(result.get("method") == "bounded_binary_conflict_v1", "unknown conflict method")
        conclusion = None
        require("answer" in answer and answer["answer"] is None and answer.get("state") == "UNKNOWN", "conflict is not an abstention")
        selected, context = result.get("conflicting_records"), result.get("checked_context", [])
    require("conclusion" in certificate and certificate["conclusion"] is conclusion, "certificate conclusion mismatch")
    require(isinstance(selected, list) and isinstance(context, list), "invalid record lists")
    citations = selected + context
    require((2 if proof is not None else 1) <= len(selected) and 2 <= len(citations) <= 10, "record limit")
    require(type(certificate.get("selected_count")) is int and certificate["selected_count"] == len(selected), "selected count mismatch")
    bindings = certificate.get("bindings")
    require(isinstance(bindings, list) and len(bindings) == len(citations), "binding count mismatch")
    ids = set()
    for citation, binding in zip(citations, bindings):
        require(isinstance(citation, dict) and isinstance(binding, dict), "invalid binding")
        identifier, digest, excerpt = citation.get("evidence_id"), citation.get("sha256"), citation.get("matched_excerpt")
        require(isinstance(identifier, str) and identifier and identifier not in ids, "duplicate or invalid evidence ID")
        ids.add(identifier)
        require(isinstance(digest, str) and re.fullmatch(r"[0-9a-f]{64}", digest), "invalid digest")
        require(isinstance(excerpt, str) and citation.get("polarity") == "contextual", "invalid citation")
        require(binding == {"evidence_id": identifier, "source_sha256": digest, "excerpt_sha256": hashlib.sha256(excerpt.encode("utf-8")).hexdigest()}, "binding mismatch")
    formulas = certificate.get("formulas")
    require(isinstance(formulas, dict), "invalid formalization")
    atoms, query, records = formulas.get("atoms"), formulas.get("query"), formulas.get("records")
    require(isinstance(atoms, list) and 1 <= len(atoms) <= 12, "atom limit")
    identities = set()
    for atom in atoms:
        require(isinstance(atom, dict) and set(atom) == {"subject", "positive", "negative"}, "invalid atom")
        subject, positive, negative = atom["subject"], atom["positive"], atom["negative"]
        require(isinstance(subject, list) and len(subject) >= 2 and all(isinstance(s, str) and s for s in subject) and subject[-1].isascii() and subject[-1].isdigit(), "invalid subject")
        require(isinstance(positive, str) and isinstance(negative, str) and positive and negative and positive != negative, "invalid property")
        identity = (tuple(subject), positive, negative)
        require(identity not in identities, "duplicate atom")
        identities.add(identity)
    require(isinstance(records, list) and len(records) == len(citations), "formula count mismatch")
    require(all(isinstance(f, list) for f in [query, *records]), "invalid formula list")
    require(sum(map(len, [query, *records])) <= 512, "token limit")
    for formula in [query, *records]:
        check_tokens(formula, len(atoms))
    selected_models = complete_models = 0
    for assignment in range(1 << len(atoms)):
        if not all(evaluate(formula, assignment) for formula in records[:len(selected)]):
            continue
        selected_models += 1
        require(conclusion is not None, "satisfying assignment refutes inconsistency")
        require(evaluate(query, assignment) is conclusion, "countermodel refutes conclusion")
        if all(evaluate(formula, assignment) for formula in records[len(selected):]):
            complete_models += 1
    if conclusion is not None:
        require(selected_models > 0 and complete_models > 0, "inconsistent premises cannot prove a conclusion")
    if source_request is not None:
        verify_source_request(answer, result, citations, source_request, expected_proposition, expected_question)
    if strict_language or source_request is not None:
        verify_translation(formulas, expected_proposition, [citation["matched_excerpt"] for citation in citations])
    return {"assignments_checked": 1 << len(atoms), "selected_models": selected_models, "complete_models": complete_models}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("file", help="JSON Decisions answer or response")
    parser.add_argument("--question", help="Question ID when input is a full response")
    parser.add_argument("--proposition", required=True, help="Expected original proposition")
    parser.add_argument("--strict-language", action="store_true", help="Also require independent reconstruction in the restricted English/Portuguese grammar")
    parser.add_argument("--source-request", help="Independently retained original Decisions request; implies strict language and requires all nonretired records plus verified replacement history")
    parser.add_argument("--source-request-sha256", help="Optional independently trusted SHA-256 of the exact original request file bytes")
    parser.add_argument("--source-request-signature", help="Raw detached 64-byte Ed25519 signature of the original request")
    parser.add_argument("--trusted-public-key", help="Independently trusted Ed25519 public key in PEM format (required with signature)")
    parser.add_argument("--evidence-signatures", help="Detached JSON bundle of individual evidence signatures")
    parser.add_argument("--evidence-trust-registry", help="Independently trusted JSON registry with exact signer scopes")
    parser.add_argument("--evidence-key-verification-time", help="Independently trusted verification instant; requires a v2 evidence trust registry")
    args = parser.parse_args()
    try:
        if args.source_request_sha256 is not None and args.source_request is None:
            raise ValueError("--source-request-sha256 requires --source-request")
        signed = args.source_request_signature is not None or args.trusted_public_key is not None
        if signed and not (args.source_request and args.source_request_signature and args.trusted_public_key):
            raise ValueError("signed request mode requires --source-request, --source-request-signature and --trusted-public-key")
        attest = args.evidence_signatures is not None or args.evidence_trust_registry is not None
        if attest and not (args.source_request and args.evidence_signatures and args.evidence_trust_registry):
            raise ValueError("evidence signature mode requires --source-request, --evidence-signatures and --evidence-trust-registry")
        if args.evidence_key_verification_time is not None and not attest:
            raise ValueError("key lifecycle verification requires evidence signature mode")
        with open(args.file, "rb") as source:
            answer = load_json_bytes(source.read())
        if args.question is not None:
            answer = answer["answers"][args.question]
        original_request = None
        request_digest = None
        signer_key_sha256 = None
        attestation_report = {"verified_evidence_signature_count": 0, "evidence_signer_key_sha256": [], "verified_evidence_key_lifecycle": False, "evidence_key_verification_time": None}
        if args.source_request is not None:
            with open(args.source_request, "rb") as source:
                raw_request = source.read()
            if signed:
                with open(args.source_request_signature, "rb") as signature_file:
                    signature = signature_file.read(65)
                with open(args.trusted_public_key, "rb") as key_file:
                    public_key = key_file.read(16385)
                require(len(public_key) <= 16384, "trusted public key exceeds size limit")
                signer_key_sha256 = verify_request_signature(raw_request, signature, public_key)
            original_request, request_digest = load_source_request(raw_request, args.source_request_sha256)
            require(isinstance(original_request, dict), "invalid original request")
        if attest:
            with open(args.evidence_signatures, "rb") as bundle_file, open(args.evidence_trust_registry, "rb") as registry_file:
                attestation_report = verify_evidence_attestations(original_request, load_json_bytes(bundle_file.read()), load_json_bytes(registry_file.read()), verification_time=args.evidence_key_verification_time)
        counts = verify(answer, args.proposition, strict_language=args.strict_language, source_request=original_request, expected_question=args.question)
    except (OSError, ValueError, TypeError, KeyError, IndexError, RecursionError) as error:
        print(f"INVALID: {error}", file=sys.stderr)
        return 1
    print(json.dumps({"verified_formal_consequence": True, "verified_language_translation": args.strict_language or original_request is not None, "verified_submitted_source_set": original_request is not None, "verified_declared_temporal_scope": original_request is not None, "verified_replacement_history": original_request is not None, "verified_pinned_request_digest": args.source_request_sha256 is not None, "verified_request_signature": signer_key_sha256 is not None, "signer_key_sha256": signer_key_sha256, "source_request_sha256": request_digest, "verified_evidence_signatures": attest, **attestation_report, **counts}))
    return 0


if __name__ == "__main__":
    sys.exit(main())

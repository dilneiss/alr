"""Bind a portable certificate to an independently retained Decisions request.

The full-set contract permits independently verified retirements, but
rejects other omissions. It checks exact source bytes, submitted metadata and
declared temporal scope, not authorship or the authority of trust labels.
"""

import hashlib
import hmac
import json
import re

from verify_certificate_time import verify_temporal_scope
from verify_certificate_history import verify_history


def require(condition, message):
    if not condition:
        raise ValueError(message)


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, f"duplicate JSON key: {key}")
        result[key] = value
    return result


def load_json_bytes(raw):
    def reject_constant(value):
        raise ValueError(f"invalid JSON constant: {value}")

    return json.loads(raw.decode("utf-8"), object_pairs_hook=unique_object, parse_constant=reject_constant)


def load_source_request(raw, expected_sha256=None):
    digest = hashlib.sha256(raw).hexdigest()
    if expected_sha256 is not None:
        require(isinstance(expected_sha256, str) and re.fullmatch(r"[0-9a-f]{64}", expected_sha256), "invalid pinned request digest")
        require(hmac.compare_digest(digest, expected_sha256), "pinned request digest mismatch")
    return load_json_bytes(raw), digest


def verify_source_request(answer, result, citations, request, expected_proposition, expected_question=None):
    require(isinstance(request, dict), "invalid original request")
    question_id = answer.get("question_id")
    require(isinstance(question_id, str) and question_id, "missing answer question ID")
    if expected_question is not None:
        require(question_id == expected_question, "original question ID mismatch")
    questions = request.get("questions")
    require(isinstance(questions, dict) and question_id in questions, "original question not found")
    question = questions[question_id]
    require(isinstance(question, dict) and question.get("type") in ("noul", "boolean"), "unsupported original question type")
    proposition = question.get("proposition")
    require(isinstance(proposition, str) and proposition.strip() and proposition.strip() == expected_proposition.strip(), "original proposition mismatch (explicit proposition required)")
    require(answer.get("question_type") == "noul", "answer question type mismatch")
    records = request.get("evidence")
    require(isinstance(records, list) and 2 <= len(records) <= 64, "original evidence set size unsupported")
    by_id = {}
    for record in records:
        require(isinstance(record, dict), "invalid original record")
        identifier = record.get("id")
        require(isinstance(identifier, str) and identifier.strip() and identifier not in by_id, "duplicate or invalid original evidence ID")
        aliases = [key for key in ("excerpt", "text", "content") if key in record]
        require(len(aliases) == 1, "original record must supply exactly one excerpt field")
        excerpt = record[aliases[0]]
        require(isinstance(excerpt, str) and excerpt.strip(), "invalid original excerpt")
        digest = hashlib.sha256(excerpt.encode("utf-8")).hexdigest()
        supplied_digest = record.get("sha256")
        require(supplied_digest is None or supplied_digest == digest, "original supplied digest mismatch")
        source_type, uri, trust = record.get("source_type", "document"), record.get("uri"), record.get("trust_tier", "unverified")
        require(isinstance(source_type, str) and (uri is None or isinstance(uri, str)) and trust in ("verified_internal", "trusted_external", "unverified", "untrusted"), "invalid original source metadata")
        require(trust != "untrusted", "untrusted original source unsupported")
        snapshot = {"id": identifier, "excerpt": excerpt, "sha256": digest, "source_type": source_type, "uri": uri, "trust_tier": trust}
        for field in ("subject_id", "published_at", "retrieved_at", "valid_from", "valid_until"):
            value = record.get(field)
            require(value is None or isinstance(value, str), "invalid original source metadata")
            snapshot[field] = value
        if record.get("supersedes") is not None:
            require(isinstance(record["supersedes"], str), "invalid predecessor ID")
            snapshot["supersedes"] = record["supersedes"]
        by_id[identifier] = snapshot
    subject = request.get("subject")
    if subject is not None:
        require(isinstance(subject, dict) and isinstance(subject.get("id"), str), "invalid original subject")
        aliases = subject.get("aliases", [])
        require(isinstance(aliases, list) and all(isinstance(alias, str) for alias in aliases), "invalid original subject aliases")
        allowed = [subject["id"], subject.get("name"), *aliases]
        require(all(record["subject_id"] is None or (record["subject_id"].strip() and record["subject_id"] in allowed) for record in by_id.values()), "original subject scope mismatch")
    retired = verify_history(by_id, result, request.get("reference_time"))
    active = set(by_id) - retired
    require(active == {citation["evidence_id"] for citation in citations}, "original evidence set mismatch: every nonretired record must be present")
    require(len({by_id[identifier]["subject_id"] for identifier in active}) == 1, "mixed active subject binding")
    for citation in citations:
        record = by_id[citation["evidence_id"]]
        require(citation["sha256"] == record["sha256"], "original source bytes mismatch")
        # Deliberately allow only trimming, never rewritten/sanitized text.
        require(citation["matched_excerpt"] == record["excerpt"].strip(), "original excerpt mismatch")
        require(all(citation.get(field) == record[field] for field in ("source_type", "uri", "trust_tier")), "original source metadata mismatch")
    verify_temporal_scope({**request, "evidence": [record for identifier, record in by_id.items() if identifier in active]}, result)

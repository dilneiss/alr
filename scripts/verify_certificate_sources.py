"""Bind a portable certificate to an independently retained Decisions request.

The initial full-set contract deliberately rejects omitted, retired, or
filtered records. It checks exact source bytes, submitted metadata and
declared temporal scope, not authorship or the authority of trust labels.
"""

import hashlib
import hmac
import json
import re

from verify_certificate_time import verify_temporal_scope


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
    require(not result.get("replacement_context"), "source-request mode does not support replacement history")
    records = request.get("evidence")
    require(isinstance(records, list) and 2 <= len(records) <= 10, "original evidence set size unsupported")
    by_id = {}
    for record in records:
        require(isinstance(record, dict), "invalid original record")
        identifier = record.get("id")
        require(isinstance(identifier, str) and identifier.strip() and identifier not in by_id, "duplicate or invalid original evidence ID")
        require(record.get("supersedes") is None, "source-request mode does not support replacement declarations")
        aliases = [key for key in ("excerpt", "text", "content") if key in record]
        require(len(aliases) == 1, "original record must supply exactly one excerpt field")
        excerpt = record[aliases[0]]
        require(isinstance(excerpt, str) and excerpt.strip(), "invalid original excerpt")
        digest = hashlib.sha256(excerpt.encode("utf-8")).hexdigest()
        supplied_digest = record.get("sha256")
        require(supplied_digest is None or supplied_digest == digest, "original supplied digest mismatch")
        source_type, uri, trust = record.get("source_type", "document"), record.get("uri"), record.get("trust_tier", "unverified")
        require(isinstance(source_type, str) and (uri is None or isinstance(uri, str)) and trust in ("verified_internal", "trusted_external", "unverified", "untrusted"), "invalid original source metadata")
        by_id[identifier] = (excerpt, digest, source_type, uri, trust)
    require(set(by_id) == {citation["evidence_id"] for citation in citations}, "original evidence set mismatch: every submitted record must be present")
    for citation in citations:
        excerpt, digest, source_type, uri, trust = by_id[citation["evidence_id"]]
        require(citation["sha256"] == digest, "original source bytes mismatch")
        # Deliberately allow only trimming, never rewritten/sanitized text.
        require(citation["matched_excerpt"] == excerpt.strip(), "original excerpt mismatch")
        require(citation.get("source_type") == source_type and citation.get("uri") == uri and citation.get("trust_tier") == trust, "original source metadata mismatch")
    verify_temporal_scope(request, result)

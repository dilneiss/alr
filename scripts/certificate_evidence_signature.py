"""Independent Ed25519 attestations of individual Decisions evidence records.

The registry is supplied by the relying party, never by the response. Each
key is authorized for exact (URI, subject, source type, trust tier) tuples.
This is a separate protocol from signing the entire request.
"""

import hashlib
import json
import re

from certificate_request_signature import _backend

DOMAIN = b"ALR\x00decisions-evidence-record\x00v1\x00"
FIELDS = {"id", "excerpt", "text", "content", "sha256", "source_type", "uri", "trust_tier", "subject_id", "published_at", "retrieved_at", "valid_from", "valid_until", "supersedes"}
SCOPE_FIELDS = ("uri", "subject_id", "source_type", "trust_tier")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def record_message(record):
    require(isinstance(record, dict) and set(record) <= FIELDS, "unsupported signed evidence fields")
    require(all(value is None or isinstance(value, str) for value in record.values()), "signed evidence fields must be strings or null")
    require(isinstance(record.get("id"), str) and record["id"].strip(), "invalid signed evidence ID")
    aliases = [name for name in ("excerpt", "text", "content") if name in record]
    require(len(aliases) == 1 and isinstance(record[aliases[0]], str) and record[aliases[0]].strip(), "invalid signed excerpt")
    require(all(isinstance(record.get(field), str) and record[field].strip() for field in SCOPE_FIELDS), "signed evidence requires explicit source scope")
    require(record["trust_tier"] in ("verified_internal", "trusted_external", "unverified"), "invalid signed trust tier")
    # All fields are strings/null; ASCII escapes and sorted keys define the
    # exact versioned representation. Missing and null remain distinct.
    return DOMAIN + json.dumps(record, ensure_ascii=True, sort_keys=True, separators=(",", ":"), allow_nan=False).encode("ascii")


def sign_evidence(record, private_pem, password=None):
    serialization, private_type, _, _ = _backend()
    key = serialization.load_pem_private_key(private_pem, password=password)
    require(isinstance(key, private_type), "expected Ed25519 private key")
    fingerprint = hashlib.sha256(key.public_key().public_bytes_raw()).hexdigest()
    return {"key_sha256": fingerprint, "signature_hex": key.sign(record_message(record)).hex()}


def verify_evidence_attestations(request, bundle, registry):
    """Require one authorized signature for every submitted record, retired or not."""
    require(isinstance(bundle, dict) and set(bundle) == {"format", "signatures"} and bundle["format"] == "alr_evidence_ed25519_v1", "invalid evidence signature bundle")
    require(isinstance(registry, dict) and set(registry) == {"format", "keys"} and registry["format"] == "alr_evidence_trust_v1", "invalid evidence trust registry")
    signatures, keys = bundle["signatures"], registry["keys"]
    require(isinstance(signatures, dict) and isinstance(keys, dict) and 1 <= len(keys) <= 64, "invalid signature inventory")
    require(isinstance(request, dict) and isinstance(request.get("evidence"), list) and 2 <= len(request["evidence"]) <= 64, "invalid signed evidence set")
    records = {}
    for record in request["evidence"]:
        message = record_message(record)
        require(record["id"] not in records, "duplicate signed evidence ID")
        records[record["id"]] = (record, message)
    require(set(signatures) == set(records), "evidence signature coverage mismatch")
    _, _, public_type, invalid_signature = _backend()
    trusted = {}
    for fingerprint, entry in keys.items():
        require(isinstance(fingerprint, str) and re.fullmatch(r"[0-9a-f]{64}", fingerprint), "invalid key fingerprint")
        require(isinstance(entry, dict) and set(entry) == {"public_key_hex", "scopes"}, "invalid trusted key entry")
        public_hex, scopes = entry["public_key_hex"], entry["scopes"]
        require(isinstance(public_hex, str) and re.fullmatch(r"[0-9a-f]{64}", public_hex), "invalid Ed25519 public key")
        raw = bytes.fromhex(public_hex)
        require(hashlib.sha256(raw).hexdigest() == fingerprint, "trusted key fingerprint mismatch")
        require(isinstance(scopes, list) and 1 <= len(scopes) <= 64, "invalid key scopes")
        allowed = set()
        for scope in scopes:
            require(isinstance(scope, dict) and set(scope) == set(SCOPE_FIELDS) and all(isinstance(value, str) and value.strip() for value in scope.values()), "invalid exact key scope")
            require(scope["trust_tier"] in ("verified_internal", "trusted_external", "unverified"), "invalid key trust scope")
            allowed.add(tuple(scope[field] for field in SCOPE_FIELDS))
        trusted[fingerprint] = (public_type.from_public_bytes(raw), allowed)
    used = set()
    for identifier, (record, message) in records.items():
        entry = signatures[identifier]
        require(isinstance(entry, dict) and set(entry) == {"key_sha256", "signature_hex"}, "invalid evidence signature entry")
        fingerprint, signature = entry["key_sha256"], entry["signature_hex"]
        require(isinstance(fingerprint, str) and fingerprint in trusted, "untrusted evidence signer")
        require(isinstance(signature, str) and re.fullmatch(r"[0-9a-f]{128}", signature), "invalid evidence signature encoding")
        key, scopes = trusted[fingerprint]
        require(tuple(record[field] for field in SCOPE_FIELDS) in scopes, "evidence signer outside authorized scope")
        try:
            key.verify(bytes.fromhex(signature), message)
        except invalid_signature as error:
            raise ValueError("evidence signature verification failed") from error
        used.add(fingerprint)
    return {"verified_evidence_signature_count": len(records), "evidence_signer_key_sha256": sorted(used)}

"""Detached Ed25519 signatures over exact Decisions request bytes.

The relying party supplies an independently trusted public key. No public key
from the response, request, or signature is accepted as a trust anchor.
Cryptographic operations are delegated to the maintained cryptography library.
"""

import hashlib


DOMAIN = b"ALR\x00decisions-source-request\x00v1\x00"


def _backend():
    try:
        from cryptography.exceptions import InvalidSignature
        from cryptography.hazmat.primitives import serialization
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey, Ed25519PublicKey
    except ImportError as error:
        raise ValueError("signed request mode requires cryptography (see scripts/requirements-signatures.txt)") from error
    return serialization, Ed25519PrivateKey, Ed25519PublicKey, InvalidSignature


def sign_request(raw, private_pem, password=None):
    serialization, private_type, _, _ = _backend()
    key = serialization.load_pem_private_key(private_pem, password=password)
    if not isinstance(key, private_type):
        raise ValueError("expected Ed25519 private key")
    return key.sign(DOMAIN + raw)


def verify_request_signature(raw, signature, trusted_public_pem):
    """Verify exact bytes, returning the SHA-256 fingerprint of the raw key."""
    serialization, _, public_type, invalid_signature = _backend()
    if len(signature) != 64:
        raise ValueError("invalid Ed25519 signature length")
    key = serialization.load_pem_public_key(trusted_public_pem)
    if not isinstance(key, public_type):
        raise ValueError("expected trusted Ed25519 public key")
    try:
        key.verify(signature, DOMAIN + raw)
    except invalid_signature as error:
        raise ValueError("request signature verification failed") from error
    public_bytes = key.public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw)
    return hashlib.sha256(public_bytes).hexdigest()

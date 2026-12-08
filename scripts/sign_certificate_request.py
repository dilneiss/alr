"""Sign a retained Decisions request offline with an existing Ed25519 key."""

import argparse
import getpass
from pathlib import Path
import sys

from certificate_request_signature import sign_request
from verify_certificate_sources import load_json_bytes


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("request", type=Path)
    parser.add_argument("--private-key", required=True, type=Path, help="Existing PEM Ed25519 private key; never distributed with the request")
    parser.add_argument("--signature-out", required=True, type=Path, help="New raw detached signature file (64 bytes)")
    parser.add_argument("--encrypted-key", action="store_true", help="Prompt for the PEM password without echo")
    args = parser.parse_args()
    try:
        raw = args.request.read_bytes()
        request = load_json_bytes(raw)
        if not isinstance(request, dict) or not isinstance(request.get("evidence"), list) or not isinstance(request.get("questions"), dict):
            raise ValueError("expected Decisions request object with evidence and questions")
        password = getpass.getpass("Private key password: ").encode("utf-8") if args.encrypted_key else None
        signature = sign_request(raw, args.private_key.read_bytes(), password)
        with args.signature_out.open("xb") as target:
            target.write(signature)
    except (OSError, ValueError, TypeError) as error:
        print(f"SIGNING FAILED: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())

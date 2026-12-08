"""Sign one evidence record from a retained request; never sign other records."""

import argparse
import getpass
import json
from pathlib import Path
import sys

from certificate_evidence_signature import sign_evidence
from verify_certificate_sources import load_json_bytes


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("request", type=Path)
    parser.add_argument("--evidence-id", required=True)
    parser.add_argument("--private-key", required=True, type=Path)
    parser.add_argument("--signature-out", required=True, type=Path)
    parser.add_argument("--encrypted-key", action="store_true")
    args = parser.parse_args()
    try:
        request = load_json_bytes(args.request.read_bytes())
        if not isinstance(request, dict) or not isinstance(request.get("evidence"), list):
            raise ValueError("expected Decisions evidence list")
        matches = [record for record in request["evidence"] if isinstance(record, dict) and record.get("id") == args.evidence_id]
        if len(matches) != 1:
            raise ValueError("evidence ID must identify exactly one record")
        password = getpass.getpass("Private key password: ").encode("utf-8") if args.encrypted_key else None
        entry = sign_evidence(matches[0], args.private_key.read_bytes(), password)
        bundle = {"format": "alr_evidence_ed25519_v1", "signatures": {args.evidence_id: entry}}
        with args.signature_out.open("x", encoding="utf-8") as target:
            json.dump(bundle, target, indent=2)
            target.write("\n")
    except (OSError, ValueError, TypeError) as error:
        print(f"SIGNING FAILED: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())

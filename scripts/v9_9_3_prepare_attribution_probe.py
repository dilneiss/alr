#!/usr/bin/env python3
"""Materialize the verified regression inventory for a read-only layer diagnostic."""
import argparse
import json
from pathlib import Path

from v9_9_2_eval_decisions import MANIFESTS, load_inventory, load_json


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', required=True, type=Path)
    args = parser.parse_args()
    inventory = load_inventory('regression', MANIFESTS['regression'])
    rows = [dict(id=r['id'], family=r['family'], request=load_json(r['path']), gold=r['gold']) for r in inventory]
    with args.output.open('x', encoding='utf8') as out:
        json.dump(rows, out, ensure_ascii=False, separators=(',', ':'))
    print(f'Verified {len(rows)} scenarios')


if __name__ == '__main__':
    main()

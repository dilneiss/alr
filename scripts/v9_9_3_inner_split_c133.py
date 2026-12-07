"""Create a train-only, class-disjoint inner development split.

Do not open registered calibration, validation, or final query files. This
split supports model selection, not qualification. A future training runner
must fit on inner-fit only and lock its selection before any external screen.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import re
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DOMAINS = ('banking77', 'clinc150')
SALT = 'alr-v9.9.3-c133-inner-split-v1'
PER_CLASS = 16
PINS = {
    'target/c100-token-interaction/train-inventory.json': '6a5a080ad1985eaaf78e0a6e11df4f354dcf215df7ea4a28c103c665cfb9092d',
    'data/eval/v9/natural_splits.json': '238e6d8f4bc9cc93b16ded789224a7d6f1f5f66341e8bc7ccc266157a5c61c9c',
    'data/eval/v9/banking77_descriptions.json': 'c029dcb6d84ac9575840cdca6b2ec188488ff9f2726644ac47bf13d8284b6339',
    'data/eval/v9/clinc150_descriptions.json': 'e59fbce91fa10c6760fc3abdfb48f8296ede8308bdc3c79a6c5598f6a08f8df8',
    'data/datasets/dev_export/banking77/train.jsonl': '69709bd38d70dc435c9972ce233a093b7b6b35fb23505a60ea00a86f9468b036',
    'data/datasets/dev_export/clinc150/train.jsonl': '1849b421571fbc7e3545301cbfb4aa2980245470ab9b56ffd3509f35724123d8',
}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def digest(value):
    return hashlib.sha256(json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(',', ':')).encode('utf8')).hexdigest()


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def normalized(text):
    return ' '.join(re.findall(r'\w+', text.casefold()))


def split_classes(labels, domain):
    require(len(labels) == len(set(labels)) and len(labels) >= 5, 'invalid class inventory')
    ordered = sorted(labels, key=lambda label: (digest([SALT, domain, label]), label))
    n = max(1, len(ordered) // 5)
    return {'inner-fit': sorted(ordered[n:]), 'inner-selection': sorted(ordered[:n])}


def prepare(registry, allowed, domains, per_class=PER_CLASS):
    """Return data and audit counts; discard cross-class duplicate text globally."""
    require(type(per_class) is int and per_class > 0, 'invalid sample size')
    require(set(domains) == set(registry), 'domain inventory mismatch')
    owners = defaultdict(set)
    candidates = defaultdict(list)
    surfaces = {}
    split_by_class = {}
    seen_ids = set()
    for domain, (rows, descriptions) in sorted(domains.items()):
        meta = registry[domain]
        labels = meta['train_intents']
        require(not set(labels) & (set(meta['calibration_intents']) | set(meta['unseen_eval_intents'])), 'registered class overlap')
        excluded = set(meta.get('excluded_train_ids', []))
        for role, classes in split_classes(labels, domain).items():
            for label in classes:
                identity = (domain, label)
                split_by_class[identity] = role
                values = {k: descriptions[label][k] for k in ('primary', 'paraphrase')}
                require(all(isinstance(t, str) and normalized(t) for t in values.values()), 'empty description')
                surfaces[identity] = values
                for text in values.values():
                    owners[normalized(text)].add(identity)
        for row in rows:
            if row['id'] in excluded or row['label'] not in labels or row['is_oos'] or row['text'] not in allowed:
                continue
            identity = (domain, row['label'])
            ident = (domain, row['id'])
            require(ident not in seen_ids, 'duplicate training ID')
            seen_ids.add(ident)
            key = normalized(row['text'])
            require(bool(key), 'empty training text')
            owners[key].add(identity)
            candidates[identity].append(row)
    # Ambiguous descriptions cannot be silently removed from a candidate pool.
    for identity, values in surfaces.items():
        require(all(owners[normalized(t)] == {identity} for t in values.values()), 'cross-class description collision')
    result = {role: [] for role in ('inner-fit', 'inner-selection')}
    discarded = 0
    for identity, role in sorted(split_by_class.items()):
        domain, label = identity
        distinct = {}
        for row in sorted(candidates[identity], key=lambda r: (digest([SALT, domain, r['id']]), r['id'])):
            key = normalized(row['text'])
            if owners[key] != {identity} or key in distinct:
                discarded += 1
                continue
            distinct[key] = row
        require(len(distinct) >= per_class, f'insufficient clean rows for {domain}/{label}')
        rows = list(distinct.values())[:per_class]
        result[role].append(dict(domain=domain, label=label, descriptions=surfaces[identity],
                                 queries=[dict(id=r['id'], text=r['text']) for r in rows]))
    validate(result)
    return result, discarded


def validate(result):
    require(set(result) == {'inner-fit', 'inner-selection'}, 'invalid roles')
    identities = {}; texts = {}; ids = set()
    for role, classes in result.items():
        require(bool(classes), 'empty partition')
        for group in classes:
            identity = (group['domain'], group['label'])
            require(identity not in identities, 'class repeated across partitions')
            identities[identity] = role
            query_keys = set()
            for row in group['queries']:
                ident = (group['domain'], row['id'])
                require(ident not in ids, 'duplicate query ID'); ids.add(ident)
                k = normalized(row['text'])
                require(bool(k) and k not in query_keys, 'duplicate normalized query')
                query_keys.add(k)
            for t in [r['text'] for r in group['queries']] + list(group['descriptions'].values()):
                k = normalized(t)
                require(bool(k) and texts.get(k, identity) == identity, 'cross-class text collision')
                texts[k] = identity


def write(path, value):
    with path.open('x', encoding='utf8') as f:
        json.dump(value, f, ensure_ascii=False, indent=2, allow_nan=False)
        f.write('\n')


def canonical_inventory():
    """Reconstruct the deterministic split from the independently pinned inputs."""
    require(all(re.fullmatch(r'[0-9a-f]{64}', h) is not None for h in PINS.values()),
            'malformed historical SHA-256 pin')
    require(all(sha(ROOT/rel) == h for rel,h in PINS.items()), 'historical input drift')
    def read(rel): return json.loads((ROOT/rel).read_text(encoding='utf8'))
    registry = read('data/eval/v9/natural_splits.json')
    allowed = set(read('target/c100-token-interaction/train-inventory.json')['train_documents'])
    domains = {}
    for domain in DOMAINS:
        rows = [json.loads(line) for line in (ROOT/f'data/datasets/dev_export/{domain}/train.jsonl').read_text(encoding='utf8').splitlines() if line.strip()]
        domains[domain] = (rows, read(f'data/eval/v9/{domain}_descriptions.json'))
    result, discarded = prepare({d:registry[d] for d in DOMAINS}, allowed, domains)
    require(all(sha(ROOT/rel) == h for rel,h in PINS.items()), 'input changed')
    return result, discarded


def role_document(role, groups):
    require(role in ('inner-fit', 'inner-selection'), 'invalid role')
    return dict(schema=1, role=role, classes=groups)


def canonical_role_digests(result):
    validate(result)
    return {role: digest(role_document(role, groups)) for role, groups in result.items()}


def verify_role_document(document, role, expected):
    """Reject a substituted query, description, class or ordering even if rehashed."""
    require(role in expected and document.get('role') == role, 'role mismatch')
    require(digest(document) == expected[role], 'canonical role content mismatch')
    return document['classes']


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--out-dir', type=Path, required=True)
    args = p.parse_args()
    require(not args.out_dir.exists(), 'output exists')
    result, discarded = canonical_inventory()
    args.out_dir.mkdir(parents=True, exist_ok=False)
    files = {}
    for role, groups in result.items():
        name = role+'.json'; path = args.out_dir/name
        write(path, role_document(role, groups))
        files[name] = sha(path)
    manifest = dict(schema=1, development_only=True, formal_qualification=False, promotion_eligible=False,
                    salt=SALT, per_class=PER_CLASS, inputs=PINS, files=files, script_sha256=sha(Path(__file__)),
                    canonical_role_sha256=canonical_role_digests(result),
                    discarded_duplicate_or_ambiguous_rows=discarded,
                    counts={role:{d:dict(classes=sum(g['domain']==d for g in groups),queries=sum(len(g['queries']) for g in groups if g['domain']==d)) for d in DOMAINS} for role,groups in result.items()})
    write(args.out_dir/'manifest.json',manifest)
    print(json.dumps(manifest['counts']))


if __name__ == '__main__':
    main()

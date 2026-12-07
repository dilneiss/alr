"""Fixed contextual-anchor screen on C133 inner classes only.

Offline research: the raw teacher is a comparator, not an approved teacher.
No registered calibration/validation inference or student training.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path

import numpy as np

VARIANTS = ('direct', 'anchors', 'equal_blend')
VIEWS = ('primary', 'paraphrase')


def require(ok, message):
    if not ok:
        raise ValueError(message)


def unit(x):
    x = np.asarray(x, dtype=np.float64)
    require(x.ndim == 2 and x.shape[0] > 0 and x.shape[1] > 0 and np.isfinite(x).all(), 'invalid vectors')
    norms = np.linalg.norm(x, axis=1, keepdims=True)
    require(np.isfinite(norms).all() and (norms > 1e-12).all(), 'zero or invalid vector')
    return x / norms


def fit_anchors(groups):
    """One paired query/description prototype per inner-fit class."""
    require(bool(groups), 'empty fit classes')
    q, c = [], []
    for queries, descriptions in groups:
        queries, descriptions = unit(queries), unit(descriptions)
        require(len(descriptions) == 2 and queries.shape[1] == descriptions.shape[1], 'invalid fit class')
        q.append(queries.mean(axis=0))
        c.append(descriptions.mean(axis=0))
    return unit(q), unit(c)


def score_views(queries, candidates, q_anchors, c_anchors):
    q, c, a, b = map(unit, (queries, candidates, q_anchors, c_anchors))
    require(q.shape[1] == c.shape[1] == a.shape[1] == b.shape[1] and len(a) == len(b), 'anchor shape mismatch')
    direct = q @ c.T
    # Center the similarity coordinates per item to reduce common-mode bias.
    qa, ca = q @ a.T, c @ b.T
    qa -= qa.mean(axis=1, keepdims=True)
    ca -= ca.mean(axis=1, keepdims=True)
    qn, cn = np.linalg.norm(qa, axis=1, keepdims=True), np.linalg.norm(ca, axis=1, keepdims=True)
    valid = (qn[:, 0] > 1e-12)[:, None] & (cn[:, 0] > 1e-12)[None, :]
    projected = (qa / np.maximum(qn, 1e-12)) @ (ca / np.maximum(cn, 1e-12)).T
    # Degenerate anchor coordinates are not evidence against a candidate.
    projected = np.where(valid, projected, direct)
    return {'direct': direct, 'anchors': projected, 'equal_blend': (direct + projected) / 2}


def tally(scores, gold):
    gold = np.asarray(gold)
    require(gold.ndim == 1 and len(gold) > 0 and np.issubdtype(gold.dtype, np.integer), 'invalid gold indices')
    result = {}
    require(set(scores) == set(VARIANTS), 'incomplete score variants')
    shape = np.asarray(scores['direct']).shape
    for name in VARIANTS:
        m = np.asarray(scores[name])
        require(m.ndim == 2 and m.shape == shape and len(m) == len(gold) and np.isfinite(m).all() and (gold >= 0).all() and (gold < m.shape[1]).all(), 'invalid score inventory')
        # Ties are deliberately counted as unresolved, not broken by label ID.
        maximum = m.max(axis=1, keepdims=True)
        unique = (np.abs(m - maximum) <= 1e-12).sum(axis=1) == 1
        correct = unique & (m.argmax(axis=1) == gold)
        result[name] = dict(total=len(gold), correct=int(correct.sum()), tied=int((~unique).sum()))
    return result


def select(metrics, expected_views):
    require(set(metrics) == set(expected_views) and len(expected_views) == 4, 'incomplete inner views')
    outcomes = {}
    for view, rows in metrics.items():
        require(set(rows) == set(VARIANTS), 'missing variant')
        total = rows['direct']['total']
        require(type(total) is int and total > 0, 'invalid total')
        for row in rows.values():
            require(row['total'] == total and type(row['correct']) is int and type(row['tied']) is int and 0 <= row['correct'] <= total and 0 <= row['tied'] <= total - row['correct'], 'invalid counts')
    for name in VARIANTS[1:]:
        deltas = [(m[name]['correct'] - m['direct']['correct']) / m['direct']['total'] for m in metrics.values()]
        macro = sum(deltas) / len(deltas)
        outcomes[name] = dict(worst_delta=min(deltas), macro_delta=macro, eligible=min(deltas) >= 0 and macro >= .01)
    eligible = [name for name in VARIANTS[1:] if outcomes[name]['eligible']]
    selected = max(eligible, key=lambda name: outcomes[name]['macro_delta']) if eligible else None
    return dict(selected=selected, outcomes=outcomes, teacher_eligible=False, promotion_eligible=False)


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def verify_pins(pins):
    """Reject missing or changed artifacts instead of accepting a repinned run."""
    for path, expected in pins.items():
        require(path.is_file() and sha(path) == expected, f'input drift: {path.name}')


def read(path):
    return json.loads(path.read_text(encoding='utf8'))


def write(path, value):
    with path.open('x', encoding='utf8') as f:
        json.dump(value, f, ensure_ascii=False, indent=2, allow_nan=False)
        f.write('\n')


def validate_role(document, role, expected, per_class):
    require(document.get('schema') == 1 and document.get('role') == role, 'role mismatch')
    groups = document['classes']
    identities = [(g['domain'], g['label']) for g in groups]
    require(len(identities) == len(set(identities)) and set(identities) == expected, 'class inventory mismatch')
    for g in groups:
        require(len(g['queries']) == per_class and set(g['descriptions']) == set(VIEWS), 'group inventory mismatch')
    return groups


def main():
    # Import local teacher only when executing the actual offline experiment.
    from v9_9_3_inner_split_c133 import (ROOT, PINS, SALT, PER_CLASS, DOMAINS, split_classes, validate,
        canonical_inventory, canonical_role_digests, verify_role_document)
    from v9_9_3_contextual_screen_c132 import MODEL, Teacher, verify_manifest
    from v9_9_3_build_evidence import source_snapshot
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--split', type=Path, required=True)
    parser.add_argument('--work', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    args = parser.parse_args()
    require(not args.work.exists() and not args.out.exists(), 'output exists')
    manifest_path = args.split/'manifest.json'
    manifest = read(manifest_path)
    require(manifest['schema'] == 1 and manifest['development_only'] is True and manifest['formal_qualification'] is False and manifest['promotion_eligible'] is False and manifest['salt'] == SALT and manifest['per_class'] == PER_CLASS and manifest['inputs'] == PINS, 'split manifest mismatch')
    require(manifest['script_sha256'] == sha(ROOT/'scripts/v9_9_3_inner_split_c133.py'), 'split producer mismatch')
    require(set(manifest['files']) == {'inner-fit.json','inner-selection.json'}, 'split file inventory mismatch')
    require(all(sha(ROOT/rel) == h for rel,h in PINS.items()), 'training input drift')
    # The manifest is not a trust root. Reconstruct canonical role content
    # from the pinned train-only corpus, retaining only the expected digests.
    reconstructed, _ = canonical_inventory()
    expected_content = canonical_role_digests(reconstructed)
    del reconstructed
    require(manifest.get('canonical_role_sha256') == expected_content, 'canonical role digest mismatch')
    manifest_hash = sha(manifest_path)
    snapshot = source_snapshot()
    registry = read(ROOT/'data/eval/v9/natural_splits.json')
    expected = {role:{(d,l) for d in DOMAINS for l in split_classes(registry[d]['train_intents'],d)[role]} for role in ('inner-fit','inner-selection')}
    fit_path = args.split/'inner-fit.json'
    require(sha(fit_path) == manifest['files'][fit_path.name], 'fit hash mismatch')
    fit_document = read(fit_path)
    verify_role_document(fit_document, 'inner-fit', expected_content)
    fit = validate_role(fit_document, 'inner-fit', expected['inner-fit'], PER_CLASS)
    teacher_pins = verify_manifest(MODEL)
    implementation_pins = {ROOT / 'scripts' / name: sha(ROOT / 'scripts' / name) for name in (
        'v9_9_3_contextual_anchors_c134.py', 'v9_9_3_inner_split_c133.py',
        'v9_9_3_contextual_screen_c132.py', 'v9_9_3_contrastive_surfaces_c131.py',
        'v9_9_3_lexical_anchor_c97.py', 'v9_9_3_build_evidence.py')}
    require(implementation_pins[ROOT/'scripts/v9_9_3_inner_split_c133.py'] == manifest['script_sha256'], 'split producer changed')
    args.work.mkdir(parents=True, exist_ok=False)
    protocol = dict(schema=1, variants=VARIANTS, views=VIEWS, selection='no per-view regression and >=1pp macro gain vs direct', split_manifest_sha256=manifest_hash, fit_sha256=manifest['files'][fit_path.name], canonical_role_sha256=expected_content, source_snapshot=snapshot, script_sha256=sha(Path(__file__)), teacher_inputs={p.relative_to(ROOT).as_posix():h for p,h in teacher_pins.items()}, implementation_inputs={p.relative_to(ROOT).as_posix():h for p,h in implementation_pins.items()})
    write(args.work/'protocol.json', protocol)
    protocol_pin = sha(args.work/'protocol.json')
    teacher = Teacher(MODEL)
    pairs = []
    for group in sorted(fit,key=lambda g:(g['domain'],g['label'])):
        q = teacher.embed([r['text'] for r in group['queries']], 'query: ').numpy()
        c = teacher.embed([group['descriptions'][v] for v in VIEWS], 'passage: ').numpy()
        pairs.append((q,c))
    a,b = fit_anchors(pairs)
    weights = args.work/'anchors.npz'
    np.savez(weights,query_anchors=a,description_anchors=b)
    verify_pins({**implementation_pins, **teacher_pins, args.work/'protocol.json': protocol_pin})
    lock = dict(protocol_sha256=protocol_pin,weights_sha256=sha(weights))
    lock_path = args.work/'selection-lock.json'
    write(lock_path,lock)
    lock_pin = sha(lock_path)
    # The selection document is first opened after the representation lock.
    selection_path = args.split/'inner-selection.json'
    require(sha(selection_path) == manifest['files'][selection_path.name], 'selection hash mismatch')
    selection_document = read(selection_path)
    verify_role_document(selection_document, 'inner-selection', expected_content)
    selection = validate_role(selection_document,'inner-selection',expected['inner-selection'],PER_CLASS)
    validate({'inner-fit':fit,'inner-selection':selection})
    metrics = {}
    for d in DOMAINS:
        groups = sorted((g for g in selection if g['domain']==d),key=lambda g:g['label'])
        q = teacher.embed([r['text'] for g in groups for r in g['queries']],'query: ').numpy()
        gold = np.repeat(np.arange(len(groups)),PER_CLASS)
        for view in VIEWS:
            c = teacher.embed([g['descriptions'][view] for g in groups],'passage: ').numpy()
            metrics[d+':'+view] = tally(score_views(q,c,a,b),gold)
    decision = select(metrics, [d+':'+v for d in DOMAINS for v in VIEWS])
    require(source_snapshot()==snapshot, 'source drift')
    verify_pins({**implementation_pins, **teacher_pins, manifest_path: manifest_hash,
                 weights: lock['weights_sha256'], args.work/'protocol.json': protocol_pin,
                 lock_path: lock_pin, **{args.split/n:h for n,h in manifest['files'].items()},
                 **{ROOT/r:h for r,h in PINS.items()}})
    write(args.out,dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,source_snapshot=snapshot,protocol=protocol,lock=lock,selection_lock_sha256=lock_pin,teacher_inputs=protocol['teacher_inputs'],metrics=metrics,decision=decision,limitations=['Inner model-selection results only, not an independent external evaluation.','Raw E5 pretraining overlap is not independently established.','No OOS/acceptance, student distillation or Rust deployment.']))
    print(json.dumps(decision))


if __name__ == '__main__':
    main()

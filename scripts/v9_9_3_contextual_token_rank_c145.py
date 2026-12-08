"""C145: contextual token alignment, fixed train-only pair ranking.

Reuse the exposed C133 development selection solely for diagnostic comparison.
No protected partitions, deployment, calibration tuning, or acceptance credit.
"""
from __future__ import annotations

import argparse
from pathlib import Path

import numpy as np

from v9_9_3_contextual_anchors_c134 import read, write, sha, require, verify_pins, unit, VIEWS
from v9_9_3_inner_split_c133 import ROOT, PINS, DOMAINS, PER_CLASS, canonical_inventory, canonical_role_digests, verify_role_document

FEATURES = ('direct', 'query_maxsim', 'candidate_maxsim', 'query_coverage', 'candidate_coverage')
HARD_NEGATIVES = 5
REGULARIZATION = 1.0


def pair_features(query, candidates):
    """Global cosine plus contextual directional token alignment."""
    q, qpool = query
    q = unit(q)
    rows = []
    for c, cpool in candidates:
        c = unit(c)
        m = q @ c.T
        qm, cm = m.max(axis=1), m.max(axis=0)
        rows.append([float(qpool @ cpool), qm.mean(), cm.mean(), (qm >= .7).mean(), (cm >= .7).mean()])
    result = np.asarray(rows, dtype=np.float64)
    require(result.shape == (len(candidates), len(FEATURES)) and np.isfinite(result).all(), 'invalid pair features')
    return result


def contrasts(features, gold):
    """Train on the gold minus each of five fixed direct-ranking negatives."""
    features = np.asarray(features)
    require(features.ndim == 3 and features.shape[2] == len(FEATURES) and len(features) == len(gold) and np.isfinite(features).all(), 'invalid feature tensor')
    require(features.shape[1] > HARD_NEGATIVES and all(0 <= g < features.shape[1] for g in gold), 'invalid candidate pool')
    rows = []
    for f, g in zip(features, gold):
        wrong = [j for j in np.argsort(-f[:, 0], kind='stable') if j != g][:HARD_NEGATIVES]
        rows.extend(f[g] - f[wrong])
    return np.asarray(rows)


def rank_rows(features, gold, weights):
    require(np.asarray(weights).shape == (len(FEATURES),) and np.isfinite(weights).all(), 'invalid weights')
    result = []
    for f, g in zip(features, gold):
        scores = {'direct': f[:, 0], 'contextual_ranker': f @ weights}
        row = {}
        for name, s in scores.items():
            require(np.isfinite(s).all(), 'invalid score')
            top = np.flatnonzero(np.abs(s - s.max()) <= 1e-12)
            row[name] = int(top[0]) if len(top) == 1 else None
        row['gold'] = int(g)
        result.append(row)
    return result


class TokenEncoder:
    def __init__(self, teacher):
        self.teacher = teacher

    def encode(self, texts, prefix):
        t = self.teacher
        result = []
        for start in range(0, len(texts), 32):
            enc = t.tok.encode_batch([prefix + s for s in texts[start:start+32]])
            ids = np.array([e.ids for e in enc], dtype=np.int64)
            mask = np.array([e.attention_mask for e in enc], dtype=np.int64)
            feeds = dict(input_ids=ids, attention_mask=mask)
            if 'token_type_ids' in t.inputs:
                feeds['token_type_ids'] = np.zeros_like(ids)
            hidden = t.session.run(None, feeds)[0]
            require(hidden.shape == (*ids.shape, 384) and np.isfinite(hidden).all(), 'invalid contextual output')
            pooled = unit((hidden * mask[..., None]).sum(1) / np.maximum(mask.sum(1, keepdims=True), 1))
            for i, e in enumerate(enc):
                # Offsets exclude the role prefix and padding/special tokens.
                keep = [j for j, (a,b) in enumerate(e.offsets) if mask[i,j] and not e.special_tokens_mask[j] and b > a and a >= len(prefix)]
                require(bool(keep), 'no content tokens')
                result.append((hidden[i,keep].astype(np.float64), pooled[i]))
        return result


def views(encoder, groups):
    for domain in DOMAINS:
        classes = sorted((g for g in groups if g['domain'] == domain), key=lambda g:g['label'])
        require(len(classes) > HARD_NEGATIVES, 'insufficient classes')
        rows = [r for g in classes for r in g['queries']]
        gold = np.repeat(np.arange(len(classes)), PER_CLASS)
        queries = encoder.encode([r['text'] for r in rows], 'query: ')
        for view in VIEWS:
            candidates = encoder.encode([g['descriptions'][view] for g in classes], 'passage: ')
            features = np.stack([pair_features(q, candidates) for q in queries])
            yield domain+':'+view, rows, gold, features


def main():
    from sklearn.linear_model import LogisticRegression
    from threadpoolctl import threadpool_limits
    from v9_9_3_contextual_screen_c132 import MODEL, Teacher, verify_manifest
    from v9_9_3_build_evidence import source_snapshot

    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--split', type=Path, required=True)
    p.add_argument('--work', type=Path, required=True)
    p.add_argument('--out', type=Path, required=True)
    args = p.parse_args()
    require(not args.work.exists() and not args.out.exists(), 'output exists')
    manifest_path = args.split/'manifest.json'
    manifest = read(manifest_path)
    require(manifest['inputs'] == PINS and manifest['per_class'] == PER_CLASS and manifest['development_only'] is True and manifest['formal_qualification'] is False and manifest['promotion_eligible'] is False, 'invalid split')
    require(set(manifest['files']) == {'inner-fit.json','inner-selection.json'}, 'invalid split inventory')
    data, _ = canonical_inventory()
    canonical = canonical_role_digests(data)
    del data
    require(manifest['canonical_role_sha256'] == canonical, 'noncanonical split')
    implementation = {ROOT/'scripts'/name: sha(ROOT/'scripts'/name) for name in ('v9_9_3_contextual_token_rank_c145.py','v9_9_3_inner_split_c133.py','v9_9_3_contextual_anchors_c134.py','v9_9_3_contextual_screen_c132.py','v9_9_3_contrastive_surfaces_c131.py','v9_9_3_lexical_anchor_c97.py','v9_9_3_build_evidence.py')}
    require(manifest['script_sha256'] == implementation[ROOT/'scripts/v9_9_3_inner_split_c133.py'], 'split producer drift')
    pins = {**implementation, **verify_manifest(MODEL), **{ROOT/r:h for r,h in PINS.items()}, manifest_path:sha(manifest_path), **{args.split/n:h for n,h in manifest['files'].items()}}
    verify_pins(pins)
    snapshot = source_snapshot()
    fit = verify_role_document(read(args.split/'inner-fit.json'), 'inner-fit', canonical)
    args.work.mkdir(parents=True, exist_ok=False)
    protocol = dict(schema=1, source_snapshot=snapshot, features=FEATURES, hard_negatives=HARD_NEGATIVES, regularization=REGULARIZATION, selection='no view regression and macro gain >= 1pp; diagnostic only', reused_development_selection=True, inputs={str(p.relative_to(ROOT)) if p.is_relative_to(ROOT) else str(p):h for p,h in pins.items()})
    protocol_path = args.work/'protocol.json'
    write(protocol_path, protocol)
    pins[protocol_path] = sha(protocol_path)
    encoder = TokenEncoder(Teacher(MODEL))
    with threadpool_limits(limits=4):
        diffs = []
        for name, rows, gold, features in views(encoder, fit):
            diffs.append(contrasts(features,gold))
            print('fit features:',name, len(rows),flush=True)
        x = np.concatenate(diffs)
        # Symmetric pair ordering, fixed regularization, no selection feedback.
        lr = LogisticRegression(C=REGULARIZATION, fit_intercept=False, solver='lbfgs', max_iter=1000, tol=1e-8)
        lr.fit(np.concatenate([x,-x]), np.concatenate([np.ones(len(x)),np.zeros(len(x))]))
        require(int(lr.n_iter_[0]) < 1000, 'fit did not converge')
        weights = lr.coef_[0]
        weights_path = args.work/'weights.json'
        write(weights_path, dict(features=FEATURES, weights=weights.tolist(), contrasts=len(x)))
        pins[weights_path] = sha(weights_path)
        verify_pins(pins)
        lock_path = args.work/'selection-lock.json'
        write(lock_path, dict(protocol_sha256=pins[protocol_path], weights_sha256=pins[weights_path]))
        pins[lock_path] = sha(lock_path)
        selection = verify_role_document(read(args.split/'inner-selection.json'), 'inner-selection', canonical)
        metrics, observations = {}, {}
        for name, rows, gold, features in views(encoder, selection):
            ranked = rank_rows(features,gold,weights)
            observations[name] = [dict(id=r['id'], **o) for r,o in zip(rows,ranked)]
            direct = sum(o['direct']==o['gold'] for o in ranked)
            candidate = sum(o['contextual_ranker']==o['gold'] for o in ranked)
            metrics[name] = dict(total=len(ranked), direct_correct=direct, candidate_correct=candidate, rescued=sum(o['direct']!=o['gold'] and o['contextual_ranker']==o['gold'] for o in ranked), regressed=sum(o['direct']==o['gold'] and o['contextual_ranker']!=o['gold'] for o in ranked))
            print('selection:',name,metrics[name],flush=True)
    deltas = [(m['candidate_correct']-m['direct_correct'])/m['total'] for m in metrics.values()]
    require(len(deltas)==4 and source_snapshot()==snapshot, 'invalid final inventory or source drift')
    verify_pins(pins)
    macro = sum(deltas)/4
    decision = dict(macro_delta=macro, worst_delta=min(deltas), diagnostic_pass=min(deltas)>=0 and macro>=.01, teacher_eligible=False, promotion_eligible=False)
    write(args.out,dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,source_snapshot=snapshot,protocol=protocol,weights_sha256=pins[weights_path],selection_lock_sha256=pins[lock_path],metrics=metrics,observations=observations,decision=decision))
    print(decision,flush=True)


if __name__ == '__main__':
    main()

"""Validate a prior training inventory for continual-learning replay.

Only rows already in the new training split may be replayed. Neither old nor
new holdout texts are eligible. This is a development-only constraint, not
independent qualification.
"""
from v9_9_3_build_mixed_relations import key
from v9_9_3_relation_training_data import fingerprint


def retention_indices(prior, current):
    for corpus in (prior, current):
        if corpus.get('development_only') is not True or corpus.get('formal_qualification') is not False or any(fingerprint(corpus[s]) != corpus[s+'_sha256'] for s in ('train','holdout')):
            raise ValueError('Retention corpus lineage mismatch')
    held = {key(r[k]) for c in (prior,current) for r in c['holdout'] for k in ('state','proposition')}
    lookup = {}
    for i, row in enumerate(current['train']):
        identity = fingerprint(row)
        if identity in lookup:
            raise ValueError('Duplicate current training row')
        lookup[identity] = i
    indices = []
    for row in prior['train']:
        if held.intersection(key(row[k]) for k in ('state','proposition')):
            raise ValueError('Holdout text in retention replay')
        if fingerprint(row) not in lookup:
            raise ValueError('Prior training row missing or changed')
        indices.append(lookup[fingerprint(row)])
    if not indices or len(set(indices)) != len(indices):
        raise ValueError('Empty or duplicate retention inventory')
    return indices


def paired_retention(rows, before, after):
    if not (len(rows) == len(before) == len(after)):
        raise ValueError('Incomplete paired predictions')
    result = {}
    for row, b, a in zip(rows, before, after):
        group = 'new_scope' if row['kind'].startswith('scope24_') else 'previous'
        d = result.setdefault(group, dict(count=0,correct_before=0,correct_after=0,recovered=0,regressed=0,unchanged_prediction=0))
        gold = row['label']; bc, ac = b == gold, a == gold
        d['count'] += 1
        d['correct_before'] += bc
        d['correct_after'] += ac
        d['recovered'] += not bc and ac
        d['regressed'] += bc and not ac
        d['unchanged_prediction'] += b == a
    return result


def correct_teacher_positions(indices, predictions, labels):
    """Distil only where a frozen teacher agrees with clean supervision.

    The returned positions index the replay inventory, not the global corpus.
    Incorrect teacher decisions must remain correctable by supervised loss.
    """
    if not indices or len(indices) != len(predictions) or len(indices) != len(set(indices)):
        raise ValueError('Invalid teacher inventory')
    if any(not 0 <= i < len(labels) for i in indices):
        raise ValueError('Teacher index out of range')
    selected = [pos for pos, (i, pred) in enumerate(zip(indices, predictions)) if pred == labels[i]]
    if not selected:
        raise ValueError('No correct teacher targets')
    return selected

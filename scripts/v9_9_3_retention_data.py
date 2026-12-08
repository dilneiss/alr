"""Validate a prior training inventory for continual-learning replay.

Only rows already in the new training split may be replayed. Neither old nor
new holdout texts are eligible. This is a development-only constraint, not
independent qualification.
"""
import math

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


def hard_example_weights(predictions, labels, weight):
    """Fixed supervised weights from initial predictions on training rows only."""
    if not math.isfinite(weight) or not 1 <= weight <= 16:
        raise ValueError('Hard-example weight must be finite and in [1, 16]')
    if not labels or len(predictions) != len(labels):
        raise ValueError('Incomplete training prediction inventory')
    if any(x not in (0, 1, 2) for x in list(predictions) + list(labels)):
        raise ValueError('Invalid relation label')
    return [1.0 if pred == gold else float(weight) for pred, gold in zip(predictions, labels)]


def retention_groups(rows, retained):
    """Group replay positions by supervision kind, language and gold relation."""
    if not retained or len(set(retained)) != len(retained):
        raise ValueError('Invalid grouped retention inventory')
    groups = {}
    for pos, index in enumerate(retained):
        if not 0 <= index < len(rows):
            raise ValueError('Retention index out of range')
        row = rows[index]
        group = (row['kind'], row['language'], row['label'])
        groups.setdefault(group, []).append(pos)
    return dict(sorted(groups.items()))


def sample_grouped_retention(groups, size, rng):
    """Draw balanced rounds across groups, without replacement within a batch.

    Small groups are exhausted before redistributing their remaining quota.
    The caller owns the RNG so all sampling is reproducible from the seed.
    """
    if not groups or not 0 < size <= sum(map(len, groups.values())):
        raise ValueError('Invalid grouped retention batch size')
    queues = [list(rng.permutation(positions)) for positions in groups.values()]
    batch = []
    while len(batch) < size:
        for index in rng.permutation(len(queues)):
            if queues[index]:
                batch.append(int(queues[index].pop()))
                if len(batch) == size:
                    break
    return batch

#!/usr/bin/env python3
"""Audit frozen corpus-induced lexical predictions without changing selection."""
import json
from v9_9_3_induce_pt_event_morphology_round55 import UD, OUT, MANIFEST, sha

def main():
    assert sha(UD / 'manifest.json') == MANIFEST
    manifest = json.loads((UD / 'manifest.json').read_bytes())
    lexicon = OUT / 'lexicon.json'
    assert sha(lexicon) == '1fda3a07b61427a60a682e8b0e5f0245ed7907f9092ec8d61fbc6047963f4046'
    learned = {e['active']: e['lemma'] for e in json.loads(lexicon.read_bytes())['entries']}
    partitions = {}
    for name in ('pt_dev_seen', 'pt_dev_unseen'):
        source = UD / (name.replace('_', '-', 1) + '.jsonl')
        assert sha(source) == manifest['partitions'][name]['sha256']
        rows = [json.loads(l) for l in source.read_text(encoding='utf-8').splitlines()]
        observations = []
        for row in rows:
            for i, (surface, lemma, pos) in enumerate(zip(row['forms'], row['lemmas'], row['pos'], strict=True)):
                predicted = learned.get(surface.casefold())
                expected = lemma if pos == 'VERB' and lemma.endswith('ar') and surface.casefold() == lemma[:-2] + 'ou' else None
                if predicted or expected:
                    observations.append(dict(id=row['id'], token=i, surface=surface, gold_lemma=lemma,
                                             gold_pos=pos, expected=expected, predicted=predicted))
        gold = sum(bool(r['expected']) for r in observations)
        pred = sum(bool(r['predicted']) for r in observations)
        correct = sum(r['predicted'] is not None and r['predicted'] == r['expected'] for r in observations)
        partitions[name] = dict(rows=len(rows), source_sha256=sha(source), gold=gold, predicted=pred,
                                correct=correct, false_predictions=pred-correct, missed=gold-correct,
                                observations=observations)
        print(name, {k:v for k,v in partitions[name].items() if k != 'observations'})
    with (OUT / 'dev-results.json').open('x', encoding='utf-8') as f:
        json.dump(dict(development_only=True, lexical_diagnostic_only=True, lexicon_sha256=sha(lexicon),
                       promotion_eligible=False, partitions=partitions), f, ensure_ascii=False, sort_keys=True, indent=2)

if __name__ == '__main__':
    main()

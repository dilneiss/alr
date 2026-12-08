#!/usr/bin/env python3
"""Authored contrast controls for action voice; never a qualification corpus."""
import argparse
import json
from pathlib import Path


def inventory():
    rows = []
    for base, past, participle, actor, object_, other_actor, other_object in (
        ('choose', 'chose', 'chosen', 'manager', 'candidate', 'director', 'applicant'),
        ('give', 'gave', 'given', 'museum', 'painting', 'gallery', 'sculpture'),
        ('take', 'took', 'taken', 'visitor', 'brochure', 'guide', 'leaflet'),
    ):
        def active(negated, who=actor, what=object_):
            return f'The {who} {"did not " + base if negated else past} the {what}'

        def passive(negated, who=actor, what=object_):
            return f'The {what} was {"not " if negated else ""}{participle} by the {who}'

        cases = []
        for reverse in (False, True):
            left, right = (passive, active) if reverse else (active, passive)
            for evidence_negative in (False, True):
                for claim_negative in (False, True):
                    cases.append((f'voice_{int(reverse)}_{int(evidence_negative)}_{int(claim_negative)}',
                                  left(evidence_negative), right(claim_negative), evidence_negative == claim_negative))
        cases.extend([
            ('other_actor', passive(False, who=other_actor), active(True), 'UNKNOWN'),
            ('other_object', active(True, what=other_object), passive(False), 'UNKNOWN'),
            ('other_actor_negative', passive(True, who=other_actor), active(True), 'UNKNOWN'),
            ('other_object_positive', active(False, what=other_object), passive(False), 'UNKNOWN'),
        ])
        for name, evidence, claim, gold in cases:
            for profile in ('fast', 'balanced', 'deep_local'):
                polarity = 'supporting' if gold is True else 'contradicting' if gold is False else 'contextual'
                rows.append(dict(id=f'{base}_{name}_{profile}', family=base,
                                 request=dict(profile=profile, reference_time='2026-12-02T00:00:00Z',
                                              evidence=[dict(id='e', excerpt=evidence + '.', trust_tier='verified_internal')],
                                              questions={'q': dict(type='noul', proposition=claim)}),
                                 gold={'q': dict(gold_answer=gold, gold_polarity={'e': polarity},
                                                 decisive_evidence=[] if gold == 'UNKNOWN' else ['e'])}))
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    with args.output.open('x', encoding='utf-8') as out:
        json.dump(inventory(), out, separators=(',', ':'))


if __name__ == '__main__':
    main()

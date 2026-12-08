#!/usr/bin/env python3
"""Paired vendor scope diagnostic; independent synthetic development fixtures."""
from v9_9_3_eval_device_citation_scope import main


def inventory():
    for vendor, active in [('R19', True), ('R29', False)]:
        positive = f'Vendor {vendor} holds active SOC 2 Type II certification'
        negative = f'Vendor {vendor} does not hold active SOC 2 Type II certification'
        fact = (f'Active SOC 2 Type II certification is held by Vendor {vendor}.'
                if active else f'Vendor {vendor} SOC 2 Type II certification has expired and is no longer active.')
        evidence = [
            {'id': f'context-{other}', 'excerpt': f'Vendor {other} holds active SOC 2 Type II certification.'}
            for other in ('X11', 'X12', 'X13')
        ]
        evidence.append({'id': 'proof', 'excerpt': fact})
        yield {
            'id': vendor,
            'request': {
                'profile': 'balanced', 'reference_time': '2026-12-02T00:00:00Z',
                'evidence': evidence,
                'questions': {
                    'choice': {'type': 'choice', 'criteria': {'low': negative, 'high': positive}},
                    'score': {'type': 'score', 'criteria': [negative, positive]},
                },
            },
            'gold': {'choice': 'high' if active else 'low', 'score': int(active)},
        }


if __name__ == '__main__':
    main(inventory, __doc__)

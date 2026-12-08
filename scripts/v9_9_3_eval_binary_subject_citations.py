#!/usr/bin/env python3
"""Paired numeric-subject citation diagnostic; synthetic development only."""
from v9_9_3_eval_device_citation_scope import main


def inventory():
    for subject, inactive, active in [
        ('The gateway', 'is inactive', 'is active'),
        ('O motor', 'está desligado', 'está ligado'),
    ]:
        for enabled in (True, False):
            positive = f'{subject} 731 {active}'
            negative = f'{subject} 731 {inactive}'
            evidence = [
                {'id': f'context-{i}', 'excerpt': f'{subject} {i} {active if index % 2 else inactive}.'}
                for index, i in enumerate((732, 733, 734))
            ]
            evidence.append({'id': 'proof', 'excerpt': (positive if enabled else negative) + '.'})
            yield {
                'id': f'{subject}-{enabled}',
                'request': {
                    'profile': 'balanced', 'reference_time': '2026-12-02T00:00:00Z',
                    'evidence': evidence,
                    'questions': {
                        'choice': {'type': 'choice', 'criteria': {'low': negative, 'high': positive}},
                        'score': {'type': 'score', 'criteria': [negative, positive]},
                    },
                },
                'gold': {'choice': 'high' if enabled else 'low', 'score': int(enabled)},
            }


if __name__ == '__main__':
    main(inventory, __doc__)

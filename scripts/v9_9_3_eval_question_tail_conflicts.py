#!/usr/bin/env python3
"""Synthetic paired proof-scope diagnostic; development only, never fitting.

Contradictory and ambiguous suffixes do not uniquely establish a binary
option. This inventory does not score Noul's typed conflict classification,
which is distinct from a missing or non-unique option proof.
"""
from v9_9_3_eval_exact_state_options import case
from v9_9_3_eval_symbolic_measurements import main


def inventory():
    families = [
        ('en', ['The receiver is offline', 'The receiver is online'], [
            ('single', 'The receiver is online, and the inspector asked whether the gate is open.', 1),
            ('later_sentence', 'The receiver is online, and the inspector asked whether the gate is open. The receiver is offline.', None),
            ('later_contrast', 'The receiver is online, and the inspector asked whether the gate is open, but the receiver is offline.', None),
            ('later_line', 'The receiver is online, and the inspector asked whether the gate is open\nThe receiver is offline.', None),
        ]),
        ('pt', ['O sensor está inativo', 'O sensor está ativo'], [
            ('single', 'O sensor está ativo, e a fiscal perguntou se o portão está aberto.', 1),
            ('later_sentence', 'O sensor está ativo, e a fiscal perguntou se o portão está aberto. O sensor está inativo.', None),
            ('later_contrast', 'O sensor está ativo, e a fiscal perguntou se o portão está aberto, mas o sensor está inativo.', None),
            ('later_line', 'O sensor está ativo, e a fiscal perguntou se o portão está aberto\nO sensor está inativo.', None),
        ]),
    ]
    for language, levels, variants in families:
        for name, state, expected in variants:
            row = case(f'question_tail_{language}_{name}', state, levels, expected, 'UNKNOWN' if expected is None else 'TRUE')
            if expected is None:
                del row['request']['questions']['noul']
                del row['gold']['noul']
            yield row


if __name__ == '__main__':
    main(inventory, __doc__)

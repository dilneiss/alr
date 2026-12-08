#!/usr/bin/env python3
"""Paired synthetic mixed-assertion scope diagnostic, never qualification or fitting."""
from v9_9_3_eval_exact_state_options import case
from v9_9_3_eval_symbolic_measurements import main


def inventory():
    families = [
        ('en', ['The receiver is offline', 'The receiver is online'], [
            ('direct', 'The receiver is online.', 1, 'TRUE'),
            ('fact_then_question', 'The receiver is online, and the specialist asked whether the receiver is offline.', 1, 'TRUE'),
            ('negative_then_question', 'The receiver is offline, but the specialist asks if the receiver is online.', 0, 'FALSE'),
            ('embedded_coordination', 'The specialist asked whether the indicator is active, and the receiver is online.', None, 'UNKNOWN'),
            ('conditional', 'If the receiver is online, and the specialist asked whether the indicator is active.', None, 'UNKNOWN'),
        ]),
        ('pt', ['O sensor está inativo', 'O sensor está ativo'], [
            ('direct', 'O sensor está ativo.', 1, 'TRUE'),
            ('fact_then_question', 'O sensor está ativo, e a técnica perguntou se o sensor está inativo.', 1, 'TRUE'),
            ('negative_then_question', 'O sensor está inativo, mas a técnica questiona se o sensor está ativo.', 0, 'FALSE'),
            ('embedded_coordination', 'A técnica perguntou se o motor está ligado, e o sensor está ativo.', None, 'UNKNOWN'),
            ('conditional', 'Se o sensor está ativo, e a técnica perguntou se o motor está ligado.', None, 'UNKNOWN'),
        ]),
    ]
    for lang, levels, variants in families:
        for name, text, expected, noul in variants:
            yield case(f'assertion_question_{lang}_{name}', text, levels, expected, noul)


if __name__ == '__main__':
    main(inventory, __doc__)

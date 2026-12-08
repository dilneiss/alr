#!/usr/bin/env python3
"""Paired synthetic embedded-question diagnostic, never training or qualification."""
from v9_9_3_eval_exact_state_options import case
from v9_9_3_eval_symbolic_measurements import main


def inventory():
    families = [
        ('en', 'The hatch is closed', 'The hatch is open', [
            ('direct', 'The hatch is open.', 1, 'TRUE'),
            ('opposite', 'The hatch is closed.', 0, 'FALSE'),
            ('present', 'The mechanic asks whether the hatch is open.', None, 'UNKNOWN'),
            ('embedded', 'The mechanic asked the inspector whether the sensor is active and the hatch is open.', None, 'UNKNOWN'),
        ]),
        ('pt', 'O portão está fechado', 'O portão está aberto', [
            ('direct', 'O portão está aberto.', 1, 'TRUE'),
            ('opposite', 'O portão está fechado.', 0, 'FALSE'),
            ('present', 'A inspetora questiona se o portão está aberto.', None, 'UNKNOWN'),
            ('embedded', 'A inspetora perguntou ao vigia se o alarme está ativo e o portão está aberto.', None, 'UNKNOWN'),
        ]),
    ]
    for language, low, high, variants in families:
        for name, text, expected, noul in variants:
            yield case(f'embedded_{language}_{name}', text, [low, high], expected, noul)


if __name__ == '__main__':
    main(inventory, __doc__)

#!/usr/bin/env python3
"""Development-only contrastive test of definite Portuguese event identity."""
from v9_9_3_eval_exact_state_options import case
from v9_9_3_eval_symbolic_measurements import main


def inventory():
    levels = ['O técnico não reparou a válvula', 'O técnico reparou a válvula']
    for name, evidence, expected, noul in [
        ('active', 'O técnico reparou a válvula.', 1, 'TRUE'),
        ('passive_denial', 'A válvula não foi reparada pelo técnico.', 0, 'FALSE'),
        ('indefinite_actor', 'Um técnico reparou a válvula.', None, 'UNKNOWN'),
        ('indefinite_object', 'O técnico reparou uma válvula.', None, 'UNKNOWN'),
        ('invalid_agreement', 'Os técnicos reparou a válvula.', None, 'UNKNOWN'),
    ]:
        yield case(f'pt_identity_{name}', evidence, levels, expected, noul)
    levels = ['O inspetor não inspecionou a secretaria', 'O inspetor inspecionou a secretaria']
    yield case('pt_identity_accent_distinction', 'A secretária foi inspecionada pelo inspetor.', levels, None, 'UNKNOWN')


if __name__ == '__main__':
    main(inventory, __doc__)

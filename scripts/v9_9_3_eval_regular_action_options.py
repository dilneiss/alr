#!/usr/bin/env python3
"""Paired synthetic regular-event proof diagnostic, not training or qualification."""
from v9_9_3_eval_exact_state_options import case
from v9_9_3_eval_symbolic_measurements import main


def inventory():
    levels = ['Nora did not assemble the cabinet', 'Nora assembled the cabinet']
    for name, evidence, expected, noul in [
        ('direct', 'Nora assembled the cabinet.', 1, 'TRUE'),
        ('denial', 'Nora did not assemble the cabinet.', 0, 'FALSE'),
        ('passive', 'The cabinet was assembled by Nora.', 1, 'TRUE'),
        ('passive_denial', 'The cabinet was not assembled by Nora.', 0, 'FALSE'),
        ('foreign_actor', 'The cabinet was assembled by Lisa.', None, 'UNKNOWN'),
        ('foreign_object', 'Nora assembled the bench.', None, 'UNKNOWN'),
        ('question', 'Did Nora assemble the cabinet?', None, 'UNKNOWN'),
        ('conditional', 'If Nora assembled the cabinet, the inventory must be updated.', None, 'UNKNOWN'),
    ]:
        yield case(f'regular_action_{name}', evidence, levels, expected, noul)


if __name__ == '__main__':
    main(inventory, __doc__)

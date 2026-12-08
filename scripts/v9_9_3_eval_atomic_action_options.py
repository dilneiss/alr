#!/usr/bin/env python3
"""Paired action-frame diagnostic with independent synthetic facts, not training."""
from v9_9_3_eval_exact_state_options import case
from v9_9_3_eval_symbolic_measurements import main


def inventory():
    levels = ['The curator did not send the painting to Nora', 'The curator sent the painting to Nora']
    for name, evidence, expected, noul in [
        ('direct', 'The curator sent the painting to Nora.', 1, 'TRUE'),
        ('denial', 'The curator did not send the painting to Nora.', 0, 'FALSE'),
        ('passive', 'The painting was sent to Nora by the curator.', 1, 'TRUE'),
        ('passive_denial', 'The painting was not sent to Nora by the curator.', 0, 'FALSE'),
        ('foreign_actor', 'The painting was sent to Nora by the assistant.', None, 'UNKNOWN'),
        ('foreign_recipient', 'The painting was sent to Lisa by the curator.', None, 'UNKNOWN'),
        ('question', 'The assistant asked whether the curator sent the painting to Nora.', None, 'UNKNOWN'),
        ('conditional', 'If the curator sent the painting to Nora, an inventory update is required.', None, 'UNKNOWN'),
    ]:
        yield case(f'action_frame_{name}', evidence, levels, expected, noul)


if __name__ == '__main__':
    main(inventory, __doc__)

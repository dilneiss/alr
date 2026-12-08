#!/usr/bin/env python3
"""Paired PT-BR action-frame diagnostic; synthetic development data only."""
from v9_9_3_eval_exact_state_options import case
from v9_9_3_eval_symbolic_measurements import main


def inventory():
    levels = ['O tecnico nao inspecionou a valvula', 'O tecnico inspecionou a valvula']
    for name, evidence, expected, noul in [
        ('active', 'O tecnico inspecionou a valvula.', 1, 'TRUE'),
        ('active_denial', 'O tecnico nao inspecionou a valvula.', 0, 'FALSE'),
        ('passive', 'A valvula foi inspecionada pelo tecnico.', 1, 'TRUE'),
        ('passive_denial', 'A valvula nao foi inspecionada pelo tecnico.', 0, 'FALSE'),
        ('foreign_actor', 'A valvula foi inspecionada pela tecnica.', None, 'UNKNOWN'),
        ('foreign_object', 'A bomba foi inspecionada pelo tecnico.', None, 'UNKNOWN'),
        ('question', 'O tecnico perguntou se a valvula foi inspecionada.', None, 'UNKNOWN'),
        ('conditional', 'Se a valvula foi inspecionada pelo tecnico, atualize o registro.', None, 'UNKNOWN'),
    ]:
        yield case(f'pt_action_{name}', evidence, levels, expected, noul)


if __name__ == '__main__':
    main(inventory, __doc__)

#!/usr/bin/env python3
"""Authored development contrasts, not independent reviews or training data."""
import argparse
import json
from pathlib import Path


# Each family uses one query and three distinct evidence relations. Explicitly
# retain open-world neutrality rather than treating a missing fact as denial.
FAMILIES = [
    ('en_location', 'The archivist stored the ledger in the north cabinet',
     'The archivist stored the ledger in the north cabinet.',
     'The archivist did not store the ledger in the north cabinet.',
     'The archivist stored the ledger in the south cabinet.'),
    ('pt_location', 'A equipe guardou o laudo no armário azul',
     'A equipe guardou o laudo no armário azul.',
     'A equipe não guardou o laudo no armário azul.',
     'A equipe guardou o laudo no armário verde.'),
    ('en_recipient', 'The curator gave the map to the visitor',
     'The map was given to the visitor by the curator.',
     'The curator did not give the map to the visitor.',
     'The curator gave the map to the assistant.'),
    ('pt_recipient', 'A gerente enviou o formulário para a auditora',
     'A gerente enviou o formulário para a auditora.',
     'A gerente não enviou o formulário para a auditora.',
     'A gerente enviou o formulário para a supervisora.'),
    ('en_predicate', 'The technician calibrated the spare sensor',
     'The technician calibrated the spare sensor.',
     'The technician did not calibrate the spare sensor.',
     'The technician cleaned the spare sensor.'),
    ('pt_predicate', 'O mecânico lubrificou a engrenagem auxiliar',
     'O mecânico lubrificou a engrenagem auxiliar.',
     'O mecânico não lubrificou a engrenagem auxiliar.',
     'O mecânico desmontou a engrenagem auxiliar.'),
    ('en_condition', 'The workshop gate is locked',
     'The workshop gate is locked.',
     'The workshop gate is not locked.',
     'If the workshop gate is locked, use the side entrance.'),
    ('pt_condition', 'A válvula de retorno está fechada',
     'A válvula de retorno está fechada.',
     'A válvula de retorno não está fechada.',
     'Se a válvula de retorno está fechada, desligue a bomba.'),
    ('en_count', 'Two ceramic filters were installed in unit RX-42',
     'Two ceramic filters were installed in unit RX-42.',
     'Exactly one ceramic filter was installed in unit RX-42.',
     'One ceramic filter was installed in the upper compartment of unit RX-42.'),
    ('pt_count', 'Dois lacres foram instalados no compartimento ZX-63',
     'Dois lacres foram instalados no compartimento ZX-63.',
     'Nenhum lacre foi instalado no compartimento ZX-63.',
     'Um lacre foi instalado na porta do compartimento ZX-63.'),
]


def inventory():
    for family, claim, support, denial, contextual in FAMILIES:
        for name, excerpt, answer, polarity in [
            ('support', support, True, 'supporting'),
            ('denial', denial, False, 'contradicting'),
            ('context', contextual, 'UNKNOWN', 'contextual'),
        ]:
            yield dict(id=f'{family}_{name}', family=family,
                       request={'profile': 'balanced', 'reference_time': '2026-12-02T00:00:00Z',
                                'evidence': [{'id': 'e', 'excerpt': excerpt}],
                                'questions': {'q': {'type': 'noul', 'proposition': claim}}},
                       gold={'q': {'gold_answer': answer, 'gold_polarity': {'e': polarity},
                                   'decisive_evidence': [] if name == 'context' else ['e']}})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', required=True, type=Path)
    args = parser.parse_args()
    with args.output.open('x', encoding='utf8') as out:
        json.dump(list(inventory()), out, ensure_ascii=False, indent=2)


if __name__ == '__main__':
    main()

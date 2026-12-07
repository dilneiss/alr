#!/usr/bin/env python3
"""C54: synthetic, context-complete policy pair adjudication.

Each fictional policy has two independent predicates. A true predicate is
applicable, a false one is not, and an unobserved predicate is unknown. A
unique route is licensed only when exactly one is true and the other false.
This corpus is authored development data, not independent qualification.
"""
import argparse
import json
from itertools import product
from pathlib import Path

from v9_9_3_reconstruct_kit_choice import fingerprint


# (family, partition, language, context, (criterion, true fact, false fact, unknown fact), ...)
FAMILIES = (
    ('archive', 'fit', 'en', 'Route a fictional archive request.',
     ('Restore a document only when its backup is verified.', 'The backup has passed verification.', 'The backup failed verification.', 'Backup verification has not been reported.'),
     ('Export a document only when its owner consented.', 'The owner granted consent.', 'The owner declined consent.', 'Owner consent is not documented.')),
    ('warehouse', 'fit', 'pt', 'Encaminhe uma ordem interna de estoque fictícia.',
     ('Separar mercadoria somente quando a reserva está confirmada.', 'A reserva foi confirmada.', 'A reserva foi cancelada.', 'O estado da reserva não foi informado.'),
     ('Despachar mercadoria somente quando a coleta está autorizada.', 'A coleta foi autorizada.', 'A coleta foi negada.', 'Não há registro da autorização de coleta.')),
    ('observatory', 'fit', 'en', 'Choose a fictional observatory maintenance route.',
     ('Open the optical enclosure only when the wind is within its permitted range.', 'Wind is within the permitted range.', 'Wind exceeds the permitted range.', 'There is no current wind reading.'),
     ('Run the radio calibration only when the receiver is ready.', 'The receiver is ready.', 'The receiver is not ready.', 'Receiver readiness is unreported.')),
    ('library', 'fit', 'pt', 'Classifique uma solicitação de biblioteca fictícia.',
     ('Renovar empréstimo somente quando o livro não tem fila de espera.', 'O livro não tem fila de espera.', 'O livro tem fila de espera.', 'A fila de espera não foi consultada.'),
     ('Liberar acesso digital somente quando a licença está vigente.', 'A licença está vigente.', 'A licença expirou.', 'A vigência da licença é desconhecida.')),
    ('printing', 'fit', 'en', 'Route a fictional print shop job.',
     ('Start printing only when the proof is approved.', 'The proof was approved.', 'The proof was rejected.', 'Proof approval is not recorded.'),
     ('Start binding only when the paper batch is dry.', 'The paper batch is dry.', 'The paper batch is damp.', 'The moisture of the paper batch is unknown.')),
    ('garden', 'fit', 'pt', 'Escolha uma tarefa em um jardim experimental fictício.',
     ('Irrigar somente quando o solo está seco.', 'O solo está seco.', 'O solo está úmido.', 'A umidade do solo não foi medida.'),
     ('Replantar somente quando a muda está enraizada.', 'A muda está enraizada.', 'A muda ainda não tem raízes.', 'O estado das raízes não é conhecido.')),
    ('music', 'select', 'en', 'Route an imaginary recording session.',
     ('Record the lead track only when the microphone check passed.', 'The microphone passed its check.', 'The microphone failed its check.', 'The microphone check has not been logged.'),
     ('Publish the mix only when the artist approved it.', 'The artist approved the mix.', 'The artist rejected the mix.', 'The artist has not given a recorded decision.')),
    ('museum', 'select', 'pt', 'Selecione uma tarefa de museu fictício.',
     ('Expor a peça somente quando o laudo de conservação é favorável.', 'O laudo de conservação é favorável.', 'O laudo de conservação é desfavorável.', 'Não há laudo de conservação disponível.'),
     ('Emprestar a peça somente quando o seguro está válido.', 'O seguro está válido.', 'O seguro está vencido.', 'A validade do seguro não foi informada.')),
    ('theater', 'report', 'en', 'Choose a route for a fictional theater rehearsal.',
     ('Raise the curtain only when the stage is clear.', 'The stage is clear.', 'The stage is obstructed.', 'The status of the stage is unknown.'),
     ('Test the lighting only when the lighting rig is inspected.', 'The lighting rig passed inspection.', 'The lighting rig failed inspection.', 'No inspection result is available.')),
    ('laboratory', 'report', 'pt', 'Classifique uma tarefa de um laboratório fictício.',
     ('Etiquetar amostra somente quando a identificação foi conferida.', 'A identificação foi conferida e está correta.', 'A identificação está incorreta.', 'A identificação não foi conferida.'),
     ('Arquivar amostra somente quando a ficha está completa.', 'A ficha está completa.', 'A ficha está incompleta.', 'O estado da ficha não foi registrado.')),
)


def make_corpus():
    groups = {s: [] for s in ('fit','select','report')}
    for family, split, lang, context, a, b in FAMILIES:
        for x,y in product((1,0,-1), repeat=2):
            # Unknown is not negative. Both true is ambiguous; a true rule
            # paired with unknown is also insufficient for a unique decision.
            status = 'unique' if sorted((x,y)) == [0,1] else 'absent' if (x,y)==(0,0) else 'ambiguous' if (x,y)==(1,1) else 'unknown'
            fact = lambda rule,s:rule[{1:1,0:2,-1:3}[s]]
            for variant in range(2):
                facts=[fact(a,x),fact(b,y)]
                if variant: facts.reverse()
                query = context+' '+('Observation: ' if lang=='en' else 'Observação: ')+ ' '.join(facts)
                # Swap both candidate order and fact order, not labels.
                candidates=[a[0],b[0]]; labels=[x,y]
                if variant:candidates.reverse();labels.reverse()
                gold=labels.index(1) if status=='unique' else -1
                groups[split].append(dict(id=f'c54:{family}:{x}:{y}:{variant}',family=family,source='policy',query=query,candidates=candidates,gold=gold,pair_labels=labels,status=status,language=lang))
    validate(groups)
    return dict(schema=1,development_only=True,formal_qualification=False,groups=groups,inventory_sha256=fingerprint(groups),
                limitations=['Fictional author-defined policies and logical adjudication, not independent human review.',
                             'Held families are new to fitting and checkpoint selection, not evidence of general production competence.'])


def validate(groups):
    seen=set(); families=set(); texts=set()
    for split, rows in groups.items():
        current={r['family'] for r in rows}; surface={s for r in rows for s in [r['query'],*r['candidates']]}
        if not rows or families&current or texts&surface:raise ValueError('Cross-partition family/text overlap')
        families|=current; texts|=surface
        for r in rows:
            if r['id'] in seen or len(r['candidates'])!=2 or len(set(r['candidates']))!=2:raise ValueError('Invalid row')
            seen.add(r['id']); labels=r['pair_labels']
            expected='unique' if sorted(labels)==[0,1] else 'absent' if labels==[0,0] else 'ambiguous' if labels==[1,1] else 'unknown'
            if any(x not in (-1,0,1) for x in labels) or len(labels)!=2 or r['status']!=expected or r['gold']!=(labels.index(1) if expected=='unique' else -1):raise ValueError('Adjudication mismatch')


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--out',type=Path,required=True);a=p.parse_args()
    corpus=make_corpus()
    with a.out.open('x',encoding='utf8') as f:json.dump(corpus,f,ensure_ascii=False,indent=2);f.write('\n')
    print({k:len(v) for k,v in corpus['groups'].items()})


if __name__=='__main__':main()

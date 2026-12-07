#!/usr/bin/env python3
"""Extend C23 with explicitly exclusive state contrasts and scoped paraphrases.

All new labels are controlled synthetic supervision. Domains are fixed before
evaluation. No Decisions request, answer, or evaluation label is read here.
"""
import argparse
import hashlib
import json
from collections import Counter, defaultdict
from pathlib import Path

from v9_9_3_build_mixed_relations import key
from v9_9_3_relation_training_data import fingerprint

# Language, subject, state A, paraphrase A, exclusive state B, paraphrase B.
# Both states describe the same instant and the same identified object.
FAMILIES = {
    'train': [
        ('en','valve','is fully open','is completely opened','is fully closed','is completely shut'),
        ('en','battery','is completely empty','has no remaining charge','is fully charged','has a full charge'),
        ('en','gate','is locked','is secured by its lock','is unlocked','is not locked'),
        ('en','switch','is switched on','is in the on position','is switched off','is in the off position'),
        ('en','package','is sealed','has an intact seal','is unsealed','has no intact seal'),
        ('en','lamp','is emitting light','is illuminated','is not emitting light','is dark'),
        ('pt','válvula','está totalmente aberta','está completamente aberta','está totalmente fechada','está completamente fechada'),
        ('pt','bateria','está sem carga','não tem carga restante','está totalmente carregada','tem carga completa'),
        ('pt','portão','está trancado','está fechado à chave','está destrancado','não está trancado'),
        ('pt','interruptor','está ligado','está na posição ligada','está desligado','está na posição desligada'),
        ('pt','pacote','está lacrado','tem o lacre intacto','está sem lacre','não tem lacre'),
        ('pt','lâmpada','está emitindo luz','está iluminada','não está emitindo luz','está apagada'),
    ],
    'holdout': [
        ('en','reservoir','is completely full','contains its maximum volume','is completely empty','contains no liquid'),
        ('en','screen','is displaying an image','shows an image','is displaying no image','shows no image'),
        ('en','door','is completely open','is wide open','is completely closed','is fully shut'),
        ('pt','reservatório','está completamente cheio','contém seu volume máximo','está completamente vazio','não contém líquido'),
        ('pt','tela','está exibindo uma imagem','mostra uma imagem','não está exibindo imagem','não mostra imagem'),
        ('pt','janela','está completamente aberta','está totalmente aberta','está completamente fechada','está totalmente fechada'),
    ],
}


def build(split):
    rows=[]
    for lang,subject,a,ap,b,bp in FAMILIES[split]:
        family=f'scope24:{lang}:{subject}'
        for code,other in [('K14','M27'),('N36','P49'),('Q58','R67'),('S72','T89')]:
            article='The' if lang=='en' else ('A' if subject in ('válvula','bateria','lâmpada','tela','janela') else 'O')
            def assertion(state, ident=code):return f'{article} {subject} {ident} {state}'
            for state,para,opposite,opposite_para in [(a,ap,b,bp),(b,bp,a,ap)]:
                p,h,contra,other_h=assertion(state),assertion(para),assertion(opposite_para),assertion(para,other)
                if lang=='en':
                    uncertain=f'It is not known whether {p[0].lower()+p[1:]}.'
                    reported=f'The inspection is pending. It is possible that {p[0].lower()+p[1:]}.'
                    conditional=f'If {p[0].lower()+p[1:]}, the log will be updated.'
                    corrected=f'{assertion(opposite)}. Correction: {p[0].lower()+p[1:]}.'
                    unrelated='The inspection log was archived.'
                else:
                    uncertain=f'Não se sabe se {p[0].lower()+p[1:]}.'
                    reported=f'A inspeção está pendente. É possível que {p[0].lower()+p[1:]}.'
                    conditional=f'Se {p[0].lower()+p[1:]}, o registro será atualizado.'
                    corrected=f'{assertion(opposite)}. Correção: {p[0].lower()+p[1:]}.'
                    unrelated='O registro da inspeção foi arquivado.'
                cases=[(p+'.',h,0,'paraphrase'),(p+'.',contra,2,'exclusive_state'),(p+'.',other_h,1,'other_entity'),(uncertain,h,1,'uncertain'),(reported,contra,1,'uncertain_opposite'),(conditional,h,1,'conditional'),(f'{assertion(opposite,other)}. {p}.',h,0,'multi_entity_support'),(f'{assertion(state,other)}. {assertion(opposite)}.',h,2,'multi_entity_contradiction'),(f'{assertion(state,other)}. {unrelated}',h,1,'multi_entity_unknown'),(corrected,h,0,'correction')]
                for premise,hypothesis,label,kind in cases:
                    rows.append(dict(state=premise,proposition=hypothesis,label=label,language=lang,family=family,kind='scope24_'+kind,split=split))
    return rows


def extend(base):
    if base.get('development_only') is not True or base.get('formal_qualification') is not False or any(fingerprint(base[s])!=base[s+'_sha256'] for s in ('train','holdout')):
        raise ValueError('Base corpus lineage mismatch')
    out={}; counts={}
    for split in ('train','holdout'):
        new=build(split); by=defaultdict(list)
        for r in base[split]+new:by[(key(r['state']),key(r['proposition']))].append(r)
        if any(len({r['label'] for r in group})>1 for group in by.values()):raise ValueError('Contradictory supervision')
        out[split]=[group[0] for group in by.values()];counts[split]=dict(Counter(r['kind'] for r in out[split]))
    if {key(r[k]) for r in out['train'] for k in ('state','proposition')} & {key(r[k]) for r in out['holdout'] for k in ('state','proposition')}:
        raise ValueError('Cross-partition text overlap')
    return {**out,'development_only':True,'formal_qualification':False,'train_sha256':fingerprint(out['train']),'holdout_sha256':fingerprint(out['holdout']),'counts':counts,'limitations':base['limitations']+['New scope contrasts are synthetic, including exclusive state assumptions. Separate predicate families do not establish independent human validation.']}


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--base',type=Path,required=True);p.add_argument('--output',type=Path,required=True);a=p.parse_args()
    raw=a.base.read_bytes();r=extend(json.loads(raw));r['base_corpus_sha256']=hashlib.sha256(raw).hexdigest();r['generator_sha256']=hashlib.sha256(Path(__file__).read_bytes()).hexdigest()
    with a.output.open('x',encoding='utf8') as f:json.dump(r,f,ensure_ascii=False,indent=2);f.write('\n')
    print({s:{'rows':len(r[s]),'new_scope_rows':sum(x['kind'].startswith('scope24_') for x in r[s]),'labels':dict(Counter(x['label'] for x in r[s]))} for s in ('train','holdout')})


if __name__=='__main__':main()

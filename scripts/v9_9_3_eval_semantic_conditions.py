#!/usr/bin/env python3
"""C39: compare scoped lexical atoms and guarded semantic fallback.

No fitting. Fresh authored contrast families, not independent qualification.
Evaluate the unchanged C38 inventory as a retention control before crediting
any improvement. Keep pair-level evidence attribution and choice errors.
"""
import argparse
import collections
import itertools
import json
import subprocess
import tempfile
from pathlib import Path

from v9_9_3_build_evidence import source_snapshot
from v9_9_3_eval_choice_document_windows import digest
from v9_9_3_eval_scoped_conditions import AND, OR, NOT, STATES, REF, record, inventory as control_inventory, assess, summarize
from v9_9_3_reconstruct_kit_choice import fingerprint

# Each atom has an independent affirmative paraphrase, explicit opposite,
# unrelated observation, and a hedged mention. No evaluation-derived tuning.
FAMILIES=(
    ('en','clockwork',('The clock is running.','The clock continues ticking.','The clock has stopped.','The clock has a wooden case.','The clock might be running.'),('The dial is visible.','The dial can be seen clearly.','The dial is hidden from view.','The dial has Roman numerals.','The dial may be visible.')),
    ('en','weaving',('The fabric is dry.','The cloth contains no remaining moisture.','The fabric is soaking wet.','The fabric has a striped pattern.','The fabric may be dry.'),('The loom is operating.','The loom is actively weaving.','The loom is shut down.','The loom is made of wood.','The loom might be operating.')),
    ('en','aviary',('The enclosure is locked.','The enclosure has been secured with its lock.','The enclosure is unlocked.','The enclosure has a steel frame.','The enclosure might be locked.'),('The feeder is empty.','There is no food remaining in the feeder.','The feeder contains food.','The feeder is painted red.','The feeder may be empty.')),
    ('en','printshop',('The printer has paper.','Paper is loaded into the printer.','The printer has run out of paper.','The printer has a metal chassis.','The printer may have paper.'),('The image is sharp.','The image has clearly defined details.','The image is blurred.','The image depicts a forest.','The image might be sharp.')),
    ('pt','relogio',('O relógio está funcionando.','O relógio continua marcando as horas.','O relógio parou de funcionar.','O relógio tem uma caixa dourada.','O relógio talvez esteja funcionando.'),('O mostrador está iluminado.','Há luz incidindo sobre o mostrador.','O mostrador está no escuro.','O mostrador tem números romanos.','O mostrador pode estar iluminado.')),
    ('pt','encadernacao',('O livro está fechado.','As capas do livro estão juntas.','O livro está aberto.','O livro tem capa azul.','O livro talvez esteja fechado.'),('A página está rasgada.','A folha apresenta um rasgo.','A página está intacta.','A página tem uma ilustração.','A página talvez esteja rasgada.')),
    ('pt','tecelagem',('O tecido está seco.','Não resta umidade no tecido.','O tecido está encharcado.','O tecido possui listras.','O tecido talvez esteja seco.'),('O tear está ligado.','O tear recebe energia e está em funcionamento.','O tear está desligado.','O tear é de madeira.','O tear pode estar ligado.')),
    ('pt','oficina_otica',('A lente está limpa.','A lente não apresenta sujeira.','A lente está suja.','A lente possui formato circular.','A lente talvez esteja limpa.'),('A imagem está nítida.','Os detalhes da imagem são bem definidos.','A imagem está borrada.','A imagem representa uma montanha.','A imagem pode estar nítida.')),
)


def inventory():
    rows=[]
    for lang,family,a,b in FAMILIES:
        atoms=[{'op':'atom','proposition':x[0]} for x in (a,b)]
        for op in ('all','any','all_with_exception'):
            expr={'op':'any' if op=='any' else 'all','terms':[atoms[0],{'op':'not','term':atoms[1]} if op=='all_with_exception' else atoms[1]]}
            for x,y in itertools.product(STATES,repeat=2):
                evidence=[]
                for prefix,state,terms in [('a',x,a),('b',y,b)]:
                    if state in ('true','conflicting'):evidence.append(record(family,prefix+'_pos',terms[1]))
                    if state in ('false','conflicting'):evidence.append(record(family,prefix+'_neg',terms[2]))
                    if state=='unknown':evidence.append(record(family,prefix+'_neutral',terms[3]))
                table=OR if op=='any' else AND;expected=table[STATES.index(x)][STATES.index(NOT[y] if op=='all_with_exception' else y)]
                rows.append(dict(id=f'{family}:{op}:{x}:{y}',kind='paraphrase_composition',family=family,language=lang,request=dict(subject_id=family,reference_time=REF,evidence=evidence,alternatives={'apply':expr,'reject':{'op':'not','term':expr}}),expected_states={'apply':expected,'reject':NOT[expected]},expected_atoms={a[0]:x,b[0]:y},expected_excluded={},expected_choice={'true':'apply','false':'reject'}.get(expected)))
        for prefix,terms in [('a',a),('b',b)]:
            prop=terms[0];expr={'op':'atom','proposition':prop}
            for kind,text,state,extra,excluded in [('hedge',terms[4],'unknown',{},{}),('wrong_subject',terms[1],'unknown',{'subject_id':'other'},{'obs':'subject_not_explicitly_matched'}),('expired',terms[1],'unknown',{'valid_until':'2026-12-01T01:00:00Z'},{'obs':'outside_validity'}),('policy',terms[1],'unknown',{'source_type':'policy_document'},{'obs':'not_factual_source'})]:
                rows.append(dict(id=f'{family}:{prefix}:{kind}',kind=kind,family=family,language=lang,request=dict(subject_id=family,reference_time=REF,evidence=[record(family,'obs',text,**extra)],alternatives={'apply':expr,'reject':{'op':'not','term':expr}}),expected_states={'apply':state,'reject':NOT[state]},expected_atoms={prop:state},expected_excluded=excluded,expected_choice=None))
    return rows


def atomic_summary(rows):
    counts=collections.Counter();matrix=collections.Counter();fallback=0;bad=0
    for r in rows:
        for prop,expected in r['expected']['expected_atoms'].items():
            actual=r['outcome']['atoms'][prop];state=actual['state'];counts['atoms']+=1;counts['correct']+=state==expected;matrix[expected+'->'+state]+=1
            if actual.get('semantic_fallback_ids'):
                fallback+=1;bad+=state!=expected
    return dict(counts=counts,transitions=matrix,atoms_using_fallback=fallback,incorrect_atoms_using_fallback=bad)


def compare(old,new):
    if [(r['id'],r['expected']) for r in old]!=[(r['id'],r['expected']) for r in new]:raise ValueError('Paired inventory mismatch')
    return dict(collections.Counter(('correct' if a['all_correct'] else 'incorrect')+'_to_'+('correct' if b['all_correct'] else 'incorrect') for a,b in zip(old,new)))


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('probe','base','specialist','control','output'):p.add_argument('--'+name,type=Path,required=True)
    a=p.parse_args()
    if a.output.exists():raise ValueError('Refusing overwrite')
    paths={k:getattr(a,k).resolve() for k in ('probe','base','specialist','control')};hashes={k:digest(v) for k,v in paths.items()};source=source_snapshot();control=json.loads(paths['control'].read_bytes());controls=control_inventory();rows=inventory()
    if control['inventory_sha256']!=fingerprint(controls) or control['summary']['all_correct']!=len(controls) or control['formal_qualification']:raise ValueError('Invalid C38 control')
    if len({r['id'] for r in rows})!=len(rows):raise ValueError('Duplicate scenario')
    def run(inventory,model):
        with tempfile.TemporaryDirectory(prefix='alr-c39-') as tmp:
            path=Path(tmp)/'batch.json';path.write_text(json.dumps([r['request'] for r in inventory],ensure_ascii=False),encoding='utf8');cmd=[str(paths['probe']),str(path)]+([str(paths[model])] if model else []);out=json.loads(subprocess.check_output(cmd,encoding='utf8',timeout=180))
            if out['request_sha256']!=digest(path) or out['candidate_sha256']!=(hashes[model] if model else None) or not out['research_only'] or out['formal_qualification'] or out['action_authorized'] or len(out['outcomes'])!=len(inventory):raise ValueError('Probe binding failure')
            return [assess(r,o) for r,o in zip(inventory,out['outcomes'])]
    outputs={};lexical=None
    for name,model in [('lexical',None),('base_hybrid','base'),('specialist_hybrid','specialist')]:
        baseline=run(controls,model);fresh=run(rows,model)
        for r in baseline+fresh:
            for atom in r['outcome']['atoms'].values():
                if not set(atom.get('semantic_fallback_ids',[]))<=set(atom['support_ids']+atom['contradiction_ids']):raise ValueError('Unattributed semantic fallback')
        if name=='lexical':
            lexical=fresh
            if [r['outcome'] for r in baseline]!=[r['outcome'] for r in control['observations']]:raise ValueError('Lexical control drift')
        outputs[name]=dict(control_summary=summarize(baseline),control_observations=baseline,summary=summarize(fresh),atomic=atomic_summary(fresh),by_kind={k:summarize([r for r in fresh if r['kind']==k]) for k in sorted({r['kind'] for r in fresh})},paired_vs_lexical=compare(lexical,fresh),observations=fresh)
        print(name,{k:outputs[name][k] for k in ('control_summary','summary','atomic','paired_vs_lexical')},flush=True)
    if any(digest(v)!=hashes[k] for k,v in paths.items()) or source_snapshot()!=source:raise ValueError('Inputs changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,diagnostic_only=True,input_sha256=hashes,source_snapshot_sha256=source,inventory_sha256=fingerprint(rows),control_inventory_sha256=fingerprint(controls),outputs=outputs,limitations=['Authored synthetic paraphrases and contrast labels; no independent review, no fitting or threshold search.','Semantic fallback applies only to lexically insufficient individual records with conservative existing NLI and structural guards; lexical errors remain possible.','Repeated compositions share atom observations and are correlated, not independent samples.','Explicit structured conditions and asserted scope metadata, not automatic rule parsing or verified evidence.','No serving activation, no new global gate or Decisions results.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,ensure_ascii=False,indent=2);f.write('\n')


if __name__=='__main__':main()

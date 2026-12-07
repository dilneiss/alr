#!/usr/bin/env python3
"""C30 controlled ordinal curriculum with domain-disjoint reserved families.

Each level has an independently phrased observation. The authored rubric
defines the classification; no benchmark requests or gold labels are read.
Synthetic labels are not independent human review or factual NLI labels.
"""
import argparse
import json
from pathlib import Path

from v9_9_3_reconstruct_kit_choice import fingerprint
from v9_9_3_build_mixed_relations import key

# (language, domain, [(criterion, observation A, observation B), ...]).
# Criteria are mutually exclusive within the authored scenario, rather than
# generic adjectives whose ordering must be guessed from a severity keyword.
FAMILIES = {
    'train': [
        ('en','museum_inventory',[
            ('object catalog entry has no identifier or description','The object is on a shelf without any catalog entry.','The inventory clerk cannot find a number or description for the object.'),
            ('identifier exists but descriptive record is missing','A numbered tag is attached; the description field is blank.','The catalog lists only accession code R17.'),
            ('identifier and description exist but location is unrecorded','The entry describes the object and its code, but not its storage location.','The accession details are complete except for the shelf reference.'),
            ('identifier description and storage location are recorded','The catalog includes the code, a description and cabinet location.','A clerk can identify and locate the object using its completed entry.')]),
        ('en','bread_proofing',[
            ('dough has not visibly expanded','The dough remains at its original volume.','No rise is visible since mixing.'),
            ('dough has expanded but remains below its intended volume','The loaf has risen slightly but still falls short of its target size.','The baker observes some expansion, with more rising needed.'),
            ('dough has reached its intended volume and retains structure','The loaf has reached its target size and holds its shape.','Proofing is complete and the dough is still stable.'),
            ('dough has exceeded intended volume and begun collapsing','The loaf rose past its target and is now sinking.','The overexpanded dough has started to lose its shape.')]),
        ('en','parcel_protection',[
            ('contents are exposed with no protective packaging','The fragile item is loose on the shipping tray.','There is no carton or wrapping around the item.'),
            ('contents enclosed but free to move inside the container','The item rattles inside the closed carton.','A box surrounds the item but there is no padding.'),
            ('contents cushioned but outer closure is incomplete','Padding holds the item in place; one flap remains open.','The wrapped object is secure inside an unsealed carton.'),
            ('contents immobilized with cushioning and outer closure intact','The item is padded and the carton is sealed on every side.','The packaged object cannot shift and all flaps are secured.')]),
        ('en','garden_water',[
            ('soil dry throughout the root zone','A probe finds dry soil around the entire root system.','The roots have no moist soil around them.'),
            ('soil moist near surface but dry at root depth','The top layer is damp, but the roots remain dry.','Recent sprinkling wet only the uppermost soil.'),
            ('root zone moist without standing water','The soil around the roots is evenly damp and drains freely.','The plant bed has adequate moisture and no puddles.'),
            ('root zone saturated with standing water','Water pools over the bed and the root soil is saturated.','The roots sit in waterlogged ground.')]),
        ('en','library_binding',[
            ('book intact with all pages and secure binding','All pages are present and firmly attached.','The returned volume has an undamaged spine.'),
            ('cover damaged but pages and binding intact','The cover is scuffed; every page remains firmly attached.','Only the outer jacket is torn.'),
            ('binding loosened but all pages present','The spine is separating, although no pages are missing.','Several sheets are loose but the volume is complete.'),
            ('one or more pages missing','The volume lacks several numbered sheets.','A page count confirms missing leaves.')]),
        ('en','ceramic_finish',[
            ('surface remains unglazed','The clay surface has no glaze coating.','The piece is bare fired clay.'),
            ('glaze applied unevenly with exposed areas','Glaze covers only portions of the surface.','Bare patches remain between coated sections.'),
            ('glaze covers the surface but final firing is pending','The coating is complete and the piece awaits the kiln.','The glazed piece has not yet undergone its final firing.'),
            ('glaze fully fired and surface intact','The final firing is finished and the coating is undamaged.','A finished ceramic piece has a continuous fired glaze.')]),
        ('pt','horta_colheita',[
            ('frutos ainda verdes e firmes','Os frutos estão verdes e não cederam ao toque.','A colheita ainda não atingiu a maturação inicial.'),
            ('frutos iniciaram mudança de cor sem maturação completa','Parte da casca mudou de cor, mas os frutos ainda não amadureceram.','Os frutos começaram a amadurecer e precisam permanecer na planta.'),
            ('frutos maduros e íntegros prontos para colheita','A cor de maturação está completa e os frutos não têm danos.','Os frutos chegaram ao ponto de colher sem sinais de deterioração.'),
            ('frutos passaram da maturação e apresentam deterioração','Os frutos estão além do ponto de colheita e começaram a apodrecer.','Há frutos maduros demais com áreas de decomposição.')]),
        ('pt','marcenaria_acabamento',[
            ('madeira bruta sem lixamento','A superfície está áspera e ainda não foi lixada.','A peça saiu do corte sem preparação superficial.'),
            ('madeira lixada sem revestimento','A superfície foi alisada, mas não recebeu acabamento.','A peça está pronta para receber a primeira demão.'),
            ('revestimento aplicado com secagem pendente','A tinta já cobre a peça e permanece úmida.','O acabamento foi aplicado e precisa secar.'),
            ('revestimento seco e superfície sem falhas','A peça está seca e o acabamento não apresenta defeitos.','A inspeção final confirmou uma cobertura uniforme e seca.')]),
        ('pt','arquivo_fotografico',[
            ('fotografia sem registro digital','A imagem existe apenas no papel.','Nenhuma cópia digital foi criada.'),
            ('imagem digitalizada sem identificação','O arquivo foi criado, mas não possui identificação.','A fotografia está no computador com os metadados vazios.'),
            ('imagem identificada sem cópia de segurança','A imagem tem nome e descrição, mas existe em apenas um disco.','O cadastro digital está completo e ainda falta o backup.'),
            ('imagem identificada com cópia de segurança verificada','A imagem tem metadados e o backup foi restaurado em teste.','A fotografia cadastrada possui uma segunda cópia cuja leitura foi confirmada.')]),
        ('pt','lavanderia_secagem',[
            ('tecido encharcado com água livre','A roupa pinga água quando levantada.','O tecido saiu da lavagem saturado de água.'),
            ('tecido úmido sem água livre','A roupa não pinga, mas ainda está bastante úmida.','A centrifugação removeu a água livre e restou umidade no tecido.'),
            ('tecido quase seco com pontos úmidos','A maior parte da roupa está seca, exceto algumas áreas.','As costuras continuam levemente úmidas.'),
            ('tecido completamente seco','Não há umidade detectável na roupa.','Todas as partes do tecido estão secas.')]),
        ('pt','viveiro_raizes',[
            ('semente ainda sem raiz visível','A semente permanece fechada e sem emissão de raiz.','Não há sinais de germinação no substrato.'),
            ('raiz primária recém-emergida','Uma pequena raiz saiu da semente.','A germinação começou com a emissão da primeira raiz.'),
            ('raízes laterais presentes sem preencher o recipiente','A muda possui ramificações radiculares, mas ainda sobra espaço.','As raízes cresceram e não ocupam todo o vaso.'),
            ('raízes ocupam o recipiente inteiro','O torrão está tomado pelas raízes.','A planta desenvolveu raízes por todo o volume do recipiente.')]),
        ('pt','exposicao_montagem',[
            ('suportes da exposição ainda não montados','As estruturas permanecem desmontadas.','Os suportes estão guardados em peças separadas.'),
            ('suportes montados sem objetos expostos','As bases estão montadas e ainda vazias.','A equipe instalou os suportes, mas não colocou as obras.'),
            ('objetos instalados sem identificação para visitantes','As obras estão nas bases, porém faltam as etiquetas.','A montagem física terminou e as legendas ainda não foram instaladas.'),
            ('objetos instalados e identificados para visitantes','Cada obra está no suporte com sua legenda.','A exposição possui todas as peças montadas e identificadas.')]),
    ],
    'holdout': [
        ('en','theater_rehearsal',[
            ('performers have not rehearsed together','The cast has only practiced separately.','There has been no group rehearsal.'),
            ('cast rehearsed scenes separately without transitions','Individual scenes have been practiced but not linked.','The performers rehearsed each scene in isolation.'),
            ('cast completed a continuous rehearsal without costumes','The actors ran the entire play in ordinary clothing.','A full run-through took place before the costumes arrived.'),
            ('cast completed a continuous rehearsal with costumes','The company performed the whole play wearing its costumes.','The dress rehearsal was completed from beginning to end.')]),
        ('en','map_survey',[
            ('area not surveyed','No measurements have been collected for the site.','The survey team has not visited the area.'),
            ('measurements collected but not plotted','The field readings are available and the map is blank.','Survey measurements remain in the notebook.'),
            ('measurements plotted but not checked','A draft map exists without a verification pass.','The survey has been drawn but not reviewed.'),
            ('map plotted and checked against measurements','The completed drawing was verified against field readings.','The final map matches the recorded survey.')]),
        ('en','instrument_tuning',[
            ('instrument unadjusted and pitches substantially incorrect','Several notes are far from their intended pitches.','The instrument has not been tuned.'),
            ('instrument partly tuned with remaining incorrect notes','Some notes match their targets while others remain off pitch.','The tuning process is incomplete.'),
            ('all notes adjusted but stability not checked','Every note now matches its target; a stability test remains.','Initial tuning is complete without a follow-up measurement.'),
            ('all notes adjusted and stable after rechecking','The second measurement confirms every note stayed in tune.','The instrument passed its post-tuning stability check.')]),
        ('pt','costura_peca',[
            ('tecido ainda não cortado','O tecido permanece inteiro antes do corte.','As peças do molde ainda não foram recortadas.'),
            ('tecido cortado sem costuras','Os recortes estão prontos e separados.','Nenhuma parte da roupa foi unida.'),
            ('peça costurada sem acabamento das bordas','As partes estão unidas e as bordas permanecem sem acabamento.','A roupa está montada, mas faltam as bainhas.'),
            ('peça costurada com acabamento completo','A roupa tem todas as costuras e bainhas concluídas.','A peça está pronta após a finalização das bordas.')]),
        ('pt','mosaico_restauro',[
            ('fragmentos soltos sem organização','As pedras estão misturadas fora do painel.','Os fragmentos ainda não foram separados.'),
            ('fragmentos organizados sem montagem','As peças foram separadas por posição e ainda estão fora do painel.','O desenho está planejado, mas as pedras não foram colocadas.'),
            ('fragmentos montados sem fixação final','As pedras ocupam seus lugares, porém ainda estão soltas.','O mosaico foi recomposto antes da aplicação da fixação.'),
            ('fragmentos montados e fixados','Todas as pedras estão na posição e presas ao suporte.','A recomposição está completa com as peças firmemente fixadas.')]),
        ('pt','observatorio_preparo',[
            ('equipamento ainda guardado','O telescópio permanece desmontado no depósito.','O equipamento não foi preparado para uso.'),
            ('equipamento montado sem alinhamento','O telescópio está no suporte, mas ainda não foi alinhado.','A montagem terminou antes da regulagem óptica.'),
            ('equipamento alinhado sem teste de observação','O alinhamento foi concluído e falta verificar a imagem.','O instrumento foi regulado, mas ainda não observou um alvo.'),
            ('equipamento alinhado e testado com imagem nítida','O teste confirmou uma imagem clara após o alinhamento.','A observação de verificação demonstrou foco adequado.')]),
    ],
}


def build(split):
    rows=[]
    for lang,domain,entries in FAMILIES[split]:
        levels=[v[0] for v in entries]
        for i,(_,a,b) in enumerate(entries):
            for j,obs in enumerate((a,b)):
                for presentation,text in [('plain',obs),('record',('Current observation: ' if lang=='en' else 'Observação atual: ')+obs)]:
                    rows.append(dict(text=text,levels=levels,gold_level=i,language=lang,source='c30_authored_synthetic_ordinal',family=domain,observation_id=f'{domain}:{i}:{j}',presentation=presentation))
    return rows


def validate(train,held):
    if {r['family'] for r in train}&{r['family'] for r in held}:raise ValueError('Overlapping domain families')
    texts=lambda rows:{key(s) for r in rows for s in [r['text'],*r['levels']]}
    if texts(train)&texts(held):raise ValueError('Overlapping normalized texts')
    for rows in (train,held):
        seen={}
        for r in rows:
            k=(key(r['text']),tuple(map(key,r['levels'])))
            if k in seen or not 0<=r['gold_level']<len(r['levels']):raise ValueError('Duplicate or invalid ordinal example')
            seen[k]=r['gold_level']


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--output',type=Path,required=True);a=p.parse_args()
    train,held=build('train'),build('holdout');validate(train,held)
    report=dict(development_only=True,formal_qualification=False,train=train,holdout=held,train_sha256=fingerprint(train),holdout_sha256=fingerprint(held),limitations=['Authored controlled synthetic ordinal supervision, not independent human review.','Two observations per level and two presentations; presentation variants are correlated.','All authored rubrics have four levels; natural ordinal transfer still requires varied rubric lengths and independent domains.','No registered Decisions cases or gold labels were used to create this curriculum.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,ensure_ascii=False,indent=2);f.write('\n')
    print('train',len(train),'holdout',len(held),'families',len(FAMILIES['train']),len(FAMILIES['holdout']))


if __name__=='__main__':main()

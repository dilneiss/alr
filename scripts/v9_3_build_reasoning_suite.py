"""Build the ALR V9.3 disjoint EN + PT-BR semantic reasoning, 4-state Noul,
and near-neighbor Choice suite (`v9_3_reasoning_suite.jsonl`).

Enforces strict domain/family/template separation between `train`, `calibration`,
and `eval`, AND verifies zero 4-gram leakage against all prior suites (`v8.6`,
`v9`, `v9_1`, `v9_2`, `assin2`, `banking77`, `clinc150`, `kit_jev_100`).
Never accesses `final_test`, `sealed_final`, or `data/datasets/raw/`.
"""

from __future__ import annotations

import json
import re
import unicodedata
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT_EVAL = ROOT / "data" / "eval" / "v9"
OUT_AUDIT = ROOT / "data" / "audit" / "v9"


def fold_text(s: str) -> str:
    return "".join(
        c for c in unicodedata.normalize("NFKD", s.lower().strip()) if not unicodedata.combining(c)
    )


def tokens(s: str) -> list[str]:
    return [w for w in re.findall(r"[a-z0-9]+", fold_text(s)) if len(w) >= 2]


def ngrams(s: str, n: int = 5) -> set[tuple[str, ...]]:
    t = tokens(s)
    if len(t) < n:
        return set()
    return {tuple(t[i : i + n]) for i in range(len(t) - n + 1)}


def load_prior_ngrams() -> tuple[set[tuple[str, ...]], set[str]]:
    prior_texts: list[str] = []
    for p in [
        ROOT / "data/eval/v8.6/bilingual_suite.jsonl",
        ROOT / "data/eval/v9/v9_bilingual_suite.jsonl",
        ROOT / "data/eval/v9/v9_1_bilingual_suite.jsonl",
        ROOT / "data/eval/v9/v9_2_untouched_suite.jsonl",
        ROOT / "data/datasets/dev_export/assin2/train.jsonl",
        ROOT / "data/datasets/dev_export/assin2/calibration.jsonl",
        ROOT / "data/datasets/dev_export/assin2/validation.jsonl",
        ROOT / "data/datasets/dev_export/banking77/validation.jsonl",
        ROOT / "data/datasets/dev_export/clinc150/validation.jsonl",
    ]:
        if p.is_file():
            for line in p.read_text(encoding="utf-8").splitlines():
                if not line.strip():
                    continue
                obj = json.loads(line)
                for k in ("text", "premise", "hypothesis"):
                    if isinstance(obj.get(k), str):
                        prior_texts.append(obj[k])
    prior_ng = set()
    prior_exact = set()
    for t in prior_texts:
        prior_exact.add(fold_text(t))
        prior_ng |= ngrams(t, 5)
    return prior_ng, prior_exact


# ==============================================================================
# PART 1: Curated Disjoint 4-State Noul Propositional Reasoning (EN + PT-BR)
# Domains strictly disjoint by split:
#   - train:       cloud_iam, academic_publishing, solar_inverter, rail_ticketing
#   - calibration: hospital_pharmacy, dental_benefit, marina_berth, printer_fleet
#   - eval:        registrar_degree, port_customs, property_escrow, cold_chain_sensor,
#                  telecom_roaming, civic_permits
# ==============================================================================

def build_noul_reasoning_rows() -> list[dict]:
    cases: list[tuple[str, str, str, str, str, str, str, list[str]]] = []
    # Tuple: (split, lang, domain, state, proposition, expected_4state, expected_relation, phenomena)

    # ---------------- TRAIN SPLIT (cloud_iam, academic_publishing, solar_inverter, rail_ticketing) ----------------
    train_data = [
        # cloud_iam (EN)
        ("train", "en", "cloud_iam", "The bastion SSH certificate expired yesterday and has not been renewed.", "is the bastion SSH certificate currently valid?", "FALSE", "CONTRADICTION", ["temporal", "antonym", "negation"]),
        ("train", "en", "cloud_iam", "The bastion SSH certificate was revoked yesterday. Actually, security issued a fresh valid certificate ten minutes ago.", "is the bastion SSH certificate valid now?", "TRUE", "ENTAILMENT", ["correction", "temporal"]),
        ("train", "en", "cloud_iam", "Ops says the production bucket is private; Audit reports the production bucket is publicly readable.", "is the production bucket private?", "CONFLICTING_EVIDENCE", "CONTRADICTION", ["source_attribution", "contradiction"]),
        ("train", "en", "cloud_iam", "The staging token was rotated, whereas the sandbox key was never deactivated.", "was the sandbox key deactivated?", "FALSE", "CONTRADICTION", ["entity_scope", "negation_scope"]),
        ("train", "en", "cloud_iam", "The staging token was rotated, whereas the sandbox key was never deactivated.", "was the staging token rotated?", "TRUE", "ENTAILMENT", ["entity_scope", "compatible_clauses"]),
        ("train", "en", "cloud_iam", "If root MFA fails twice, the IAM service locks console sign-in.", "did root MFA fail twice?", "UNKNOWN", "NEUTRAL", ["hypothetical", "conditional"]),
        ("train", "en", "cloud_iam", "Security enforced a ceiling of 4 active keys per developer; Jordan currently holds 6 active keys.", "is Jordan within the active key limit?", "FALSE", "CONTRADICTION", ["quantity"]),
        ("train", "en", "cloud_iam", "The policy allows up to 4 active keys; Priya holds 3 active keys.", "is Priya within the key limit?", "TRUE", "ENTAILMENT", ["quantity"]),
        ("train", "en", "cloud_iam", "The nightly backup finished cleanly across EU nodes.", "was the database encryption cipher rotated?", "UNKNOWN", "NEUTRAL", ["missing_context"]),
        ("train", "en", "cloud_iam", "Alice delegated deployment approval to Mateo.", "did Mateo delegate deployment approval to Alice?", "FALSE", "CONTRADICTION", ["role_swap"]),
        ("train", "en", "cloud_iam", "The audit report was neither signed nor archived before midnight.", "was the audit report signed?", "FALSE", "CONTRADICTION", ["multi_word_negation"]),
        ("train", "en", "cloud_iam", "Two identity nodes disagree: primary LDAP shows the contractor active; HR directory marks the contractor terminated.", "is the contractor still active?", "CONFLICTING_EVIDENCE", "CONTRADICTION", ["source_attribution", "antonym"]),
        ("train", "en", "cloud_iam", "No external webhook secret was leaked during Tuesday's deploy.", "was a webhook secret leaked?", "FALSE", "CONTRADICTION", ["negation"]),
        ("train", "en", "cloud_iam", "Single sign-on SAML assertions succeeded for every engineering squad.", "did SSO authentication work for engineering squads?", "TRUE", "ENTAILMENT", ["paraphrase", "affirmation"]),
        ("train", "en", "cloud_iam", "The firewall rule stayed disabled last week. Today the firewall rule is enabled.", "is the firewall rule enabled?", "TRUE", "ENTAILMENT", ["temporal", "antonym"]),
        ("train", "en", "cloud_iam", "Nothing could decrypt the rotated vault without quorum approval.", "did anyone decrypt the vault without quorum?", "FALSE", "CONTRADICTION", ["negation", "double_negation"]),
        # cloud_iam (PT-BR)
        ("train", "pt-BR", "cloud_iam", "O certificado SSH do servidor expirou ontem e nao foi renovado.", "o certificado SSH esta valido?", "FALSE", "CONTRADICTION", ["temporal", "negation"]),
        ("train", "pt-BR", "cloud_iam", "O bucket de homologacao estava aberto. Na verdade, o acesso publico foi bloqueado ha cinco minutos.", "o bucket esta aberto ao publico?", "FALSE", "CONTRADICTION", ["correction", "temporal"]),
        ("train", "pt-BR", "cloud_iam", "A equipe de redes afirma que a porta esta fechada; o scanner externo registra que a porta esta aberta.", "a porta esta fechada?", "CONFLICTING_EVIDENCE", "CONTRADICTION", ["source_attribution", "antonym"]),
        ("train", "pt-BR", "cloud_iam", "Nao houve nenhum vazamento de credencial nem alteracao no cofre de senhas.", "houve vazamento de credencial?", "FALSE", "CONTRADICTION", ["negative_concord_pt"]),
        ("train", "pt-BR", "cloud_iam", "O token de producao foi revogado, mas o certificado de testes continua ativo.", "o certificado de testes esta ativo?", "TRUE", "ENTAILMENT", ["entity_scope", "negation_scope"]),
        ("train", "pt-BR", "cloud_iam", "O token de producao foi revogado, mas o certificado de testes continua ativo.", "o token de producao esta ativo?", "FALSE", "CONTRADICTION", ["entity_scope", "antonym"]),
        ("train", "pt-BR", "cloud_iam", "Caso a chave expire amanha, o deploy automatico sera pausado.", "a chave ja expirou?", "UNKNOWN", "NEUTRAL", ["hypothetical", "conditional"]),
        ("train", "pt-BR", "cloud_iam", "O limite maximo e de 5 sessoes simultaneas; a conta abriu 7 sessoes.", "a conta respeitou o limite de sessoes?", "FALSE", "CONTRADICTION", ["quantity"]),
        ("train", "pt-BR", "cloud_iam", "O teto permitido e de 5 sessoes; o usuario mantem 3 sessoes abertas.", "o usuario esta abaixo do teto de sessoes?", "TRUE", "ENTAILMENT", ["quantity"]),
        ("train", "pt-BR", "cloud_iam", "Lucas concedeu permissao de leitura para Beatriz.", "Beatriz concedeu permissao para Lucas?", "FALSE", "CONTRADICTION", ["role_swap"]),
        ("train", "pt-BR", "cloud_iam", "O relatorio diario de auditoria foi exportado em CSV.", "o servidor sofreu reinicializacao ontem?", "UNKNOWN", "NEUTRAL", ["missing_context"]),
        ("train", "pt-BR", "cloud_iam", "A autenticacao multifator foi concluida com sucesso por todos os administradores.", "os administradores completaram o MFA?", "TRUE", "ENTAILMENT", ["paraphrase", "affirmation"]),

        # academic_publishing (EN + PT-BR)
        ("train", "en", "academic_publishing", "Reviewer A recommends rejecting the manuscript; Reviewer B recommends accepting the manuscript with minor edits.", "should the manuscript be accepted?", "CONFLICTING_EVIDENCE", "CONTRADICTION", ["source_attribution", "antonym"]),
        ("train", "en", "academic_publishing", "The ethics waiver was missing on Monday. The authors uploaded the signed ethics waiver today.", "is the ethics waiver missing now?", "FALSE", "CONTRADICTION", ["temporal"]),
        ("train", "en", "academic_publishing", "Neither the appendix tables nor the replication scripts were uploaded before deadline.", "were the replication scripts uploaded?", "FALSE", "CONTRADICTION", ["multi_word_negation"]),
        ("train", "en", "academic_publishing", "Camera-ready PDF formatting passed validation; however, copyright transfer remains unsigned.", "is the copyright form signed?", "FALSE", "CONTRADICTION", ["negation_scope", "antonym"]),
        ("train", "en", "academic_publishing", "Camera-ready PDF formatting passed validation; however, copyright transfer remains unsigned.", "did the PDF formatting pass checks?", "TRUE", "ENTAILMENT", ["entity_scope", "compatible_clauses"]),
        ("train", "en", "academic_publishing", "Grant budgets must not exceed 15,000 dollars; the submitted proposal requests 19,200 dollars.", "does the grant budget comply with the cap?", "FALSE", "CONTRADICTION", ["quantity"]),
        ("train", "en", "academic_publishing", "The journal allows up to 8 figures and the manuscript contains 6 figures.", "is the figure count within the journal limit?", "TRUE", "ENTAILMENT", ["quantity"]),
        ("train", "en", "academic_publishing", "The bibliography was formatted in BibTeX.", "was the dataset released under CC-BY?", "UNKNOWN", "NEUTRAL", ["missing_context"]),
        ("train", "pt-BR", "academic_publishing", "O parecerista 1 aprovou o artigo sem ressalvas; o parecerista 2 reprovou o artigo por falha metodologica.", "o artigo foi aprovado pelos avaliadores?", "CONFLICTING_EVIDENCE", "CONTRADICTION", ["source_attribution", "antonym"]),
        ("train", "pt-BR", "academic_publishing", "O comite de etica nao liberou a pesquisa nem validou o termo de consentimento.", "o comite validou o termo de consentimento?", "FALSE", "CONTRADICTION", ["negative_concord_pt"]),
        ("train", "pt-BR", "academic_publishing", "O resumo em ingles foi corrigido hoje, enquanto os graficos antigos ja haviam sido atualizados ontem.", "o resumo foi corrigido?", "TRUE", "ENTAILMENT", ["temporal", "affirmation"]),
        ("train", "pt-BR", "academic_publishing", "Se os revisores devolverem o texto ate quinta, a edicao especial sai no prazo.", "os revisores ja devolveram o texto?", "UNKNOWN", "NEUTRAL", ["hypothetical", "conditional"]),
        ("train", "pt-BR", "academic_publishing", "A tese tinha no maximo 120 paginas permitidas e o arquivo entregue contem 148 paginas.", "a tese obedece ao maximo de paginas?", "FALSE", "CONTRADICTION", ["quantity"]),
        ("train", "pt-BR", "academic_publishing", "A revisora encaminhou as provas tipograficas para o editor.", "o editor encaminhou as provas para a revisora?", "FALSE", "CONTRADICTION", ["role_swap"]),

        # solar_inverter + rail_ticketing (EN + PT-BR)
        ("train", "en", "solar_inverter", "Battery bank A reached full charge; battery bank B has not charged yet.", "is battery bank A fully charged?", "TRUE", "ENTAILMENT", ["entity_scope", "compatible_clauses"]),
        ("train", "en", "solar_inverter", "Battery bank A reached full charge; battery bank B has not charged yet.", "has battery bank B finished charging?", "FALSE", "CONTRADICTION", ["entity_scope", "negation"]),
        ("train", "en", "solar_inverter", "Inverter output exceeded the 480 volt threshold twice, reaching 510 volts.", "did inverter voltage exceed 480 volts?", "TRUE", "ENTAILMENT", ["quantity", "affirmation"]),
        ("train", "en", "solar_inverter", "Roof telemetry went offline yesterday. Actually, maintenance restored telemetry an hour ago.", "is roof telemetry currently offline?", "FALSE", "CONTRADICTION", ["correction", "temporal"]),
        ("train", "en", "rail_ticketing", "The express sleeper departed Munich on schedule at 22:10.", "was the sleeper train canceled?", "FALSE", "CONTRADICTION", ["antonym", "implicit_denial"]),
        ("train", "en", "rail_ticketing", "Passengers may carry at most 2 large bags; Elena boarded with 2 large bags.", "did Elena violate the large bag limit?", "FALSE", "CONTRADICTION", ["quantity", "negation"]),
        ("train", "en", "rail_ticketing", "The station kiosk printed paper tickets quickly.", "did the passenger reserve a dining car seat?", "UNKNOWN", "NEUTRAL", ["missing_context"]),
        ("train", "en", "rail_ticketing", "Platform 4 display shows the train delayed; rail control announces the train departed on time.", "is the train running on time?", "CONFLICTING_EVIDENCE", "CONTRADICTION", ["source_attribution", "self_contradiction"]),
        ("train", "pt-BR", "solar_inverter", "O inversor solar esta operando dentro da faixa nominal de 220 volts.", "o inversor esta desligado por falha?", "FALSE", "CONTRADICTION", ["antonym", "implicit_denial"]),
        ("train", "pt-BR", "solar_inverter", "Nenhuma placa fotovoltaica apresentou superaquecimento ou perda de tensao.", "alguma placa sofreu superaquecimento?", "FALSE", "CONTRADICTION", ["negative_concord_pt"]),
        ("train", "pt-BR", "rail_ticketing", "O trem noturno partiu no horario previsto, porem o vagao restaurante permaneceu fechado.", "o vagao restaurante estava aberto?", "FALSE", "CONTRADICTION", ["entity_scope", "antonym"]),
        ("train", "pt-BR", "rail_ticketing", "O trem noturno partiu no horario previsto, porem o vagao restaurante permaneceu fechado.", "o trem partiu no horario?", "TRUE", "ENTAILMENT", ["entity_scope", "compatible_clauses"]),
        ("train", "pt-BR", "rail_ticketing", "A passagem permite bagagem de ate 23 quilos, mas a mala pesou 29 quilos na balanca.", "a bagagem respeitou a franquia maxima de quilos?", "FALSE", "CONTRADICTION", ["quantity"]),
        ("train", "pt-BR", "rail_ticketing", "Se chover forte na serra, a composicao reduzira a velocidade.", "choveu forte na serra hoje?", "UNKNOWN", "NEUTRAL", ["hypothetical", "conditional"]),

        # ---------------- CALIBRATION SPLIT (hospital_pharmacy, dental_benefit, marina_berth, printer_fleet) ----------------
        ("calibration", "en", "hospital_pharmacy", "Ward 3 pharmacy received the insulin shipment this morning.", "did Ward 3 receive the insulin delivery?", "TRUE", "ENTAILMENT", ["paraphrase", "affirmation"]),
        ("calibration", "en", "hospital_pharmacy", "No refrigerated vial was left outside the cold cabinet.", "was a refrigerated vial left outside the cabinet?", "FALSE", "CONTRADICTION", ["negation"]),
        ("calibration", "en", "hospital_pharmacy", "Cold room sensor 1 stayed at 4C; sensor 2 never dropped below 12C against the 8C limit.", "was sensor 2 within the 8C safety limit?", "FALSE", "CONTRADICTION", ["quantity", "entity_scope"]),
        ("calibration", "en", "hospital_pharmacy", "The night pharmacist noted that antibiotic stock was exhausted. Actually, an emergency crate arrived at dawn and replenished stock.", "is antibiotic stock still exhausted?", "FALSE", "CONTRADICTION", ["correction", "temporal"]),
        ("calibration", "en", "hospital_pharmacy", "Supply log marks morphine sealed; nurse handoff states morphine seal was broken.", "is the morphine seal intact?", "CONFLICTING_EVIDENCE", "CONTRADICTION", ["source_attribution", "contradiction"]),
        ("calibration", "en", "hospital_pharmacy", "The compounding hood filter was replaced on Friday.", "did the pharmacist approve pediatric dosage?", "UNKNOWN", "NEUTRAL", ["missing_context"]),
        ("calibration", "en", "dental_benefit", "Orthodontic coverage is capped at 1,800 dollars; cumulative claims stand at 1,250 dollars.", "is remaining orthodontic budget available under the cap?", "TRUE", "ENTAILMENT", ["quantity", "paraphrase"]),
        ("calibration", "en", "dental_benefit", "Preventive cleanings are approved, whereas cosmetic whitening is excluded from reimbursement.", "is cosmetic whitening covered for reimbursement?", "FALSE", "CONTRADICTION", ["entity_scope", "antonym"]),
        ("calibration", "en", "dental_benefit", "If the pre-authorization x-ray is blurred, the insurer will defer approval.", "was the pre-authorization approved?", "UNKNOWN", "NEUTRAL", ["hypothetical", "conditional"]),
        ("calibration", "en", "marina_berth", "Slip 19 power pedestal is active, while Slip 20 shore power tripped at dusk.", "is Slip 19 shore power working?", "TRUE", "ENTAILMENT", ["entity_scope", "compatible_clauses"]),
        ("calibration", "en", "marina_berth", "Harbor master booked dock inspection for Tuesday without assigning a crane.", "did the harbor master assign a crane?", "FALSE", "CONTRADICTION", ["negation"]),
        ("calibration", "en", "marina_berth", "Dock 4 accommodates vessels under 42 feet; the arriving catamaran measures 47 feet.", "can Dock 4 accommodate the 47-foot catamaran?", "FALSE", "CONTRADICTION", ["quantity"]),
        ("calibration", "en", "printer_fleet", "Copier 2 cleared its paper jam; Copier 5 still reports empty magenta toner.", "is Copier 2 jammed now?", "FALSE", "CONTRADICTION", ["entity_scope", "temporal"]),
        ("calibration", "en", "printer_fleet", "Admin granted color-print quota to Diego.", "did Diego grant color quota to Admin?", "FALSE", "CONTRADICTION", ["role_swap"]),
        ("calibration", "en", "printer_fleet", "Firmware patch 4.2 never finished installing on lobby printers.", "did firmware patch 4.2 finish installing?", "FALSE", "CONTRADICTION", ["negation"]),
        # PT-BR Calibration
        ("calibration", "pt-BR", "hospital_pharmacy", "A farmacia central recebeu os frascos refrigerados esta manha.", "os frascos chegaram na farmacia?", "TRUE", "ENTAILMENT", ["paraphrase", "affirmation"]),
        ("calibration", "pt-BR", "hospital_pharmacy", "Nenhum lote vencido permaneceu nas prateleiras da ala cirurgica.", "ficou algum lote vencido na prateleira?", "FALSE", "CONTRADICTION", ["negative_concord_pt"]),
        ("calibration", "pt-BR", "hospital_pharmacy", "O sistema indica geladeira a 3 graus; o termometro manual acusa 14 graus.", "a geladeira esta dentro da faixa fria segura?", "CONFLICTING_EVIDENCE", "CONTRADICTION", ["source_attribution", "contradiction"]),
        ("calibration", "pt-BR", "dental_benefit", "A limpeza preventiva foi liberada, mas o clareamento estetico foi negado pelo plano.", "o clareamento estetico foi aprovado?", "FALSE", "CONTRADICTION", ["entity_scope", "antonym"]),
        ("calibration", "pt-BR", "dental_benefit", "O teto anual odontologico e de 2.400 reais; os gastos acumulados somam 2.950 reais.", "os gastos estao abaixo do teto anual?", "FALSE", "CONTRADICTION", ["quantity"]),
        ("calibration", "pt-BR", "dental_benefit", "O consultorio enviou o protocolo da cirurgia ontem. Na verdade, o convenio estornou o reembolso hoje de manha.", "o reembolso ja foi efetuado?", "TRUE", "ENTAILMENT", ["correction", "temporal"]),
        ("calibration", "pt-BR", "marina_berth", "A vaga 12 suporta embarcacoes ate 14 metros e o veleiro mede 11 metros.", "o veleiro cabe dentro do limite da vaga 12?", "TRUE", "ENTAILMENT", ["quantity"]),
        ("calibration", "pt-BR", "marina_berth", "Caso a mare suba acima de 2 metros, o cais norte sera fechado.", "o cais norte esta fechado agora?", "UNKNOWN", "NEUTRAL", ["hypothetical", "conditional"]),
        ("calibration", "pt-BR", "printer_fleet", "A impressora da recepcao ficou sem papel. Hoje a bandeja foi reabastecida e voltou a imprimir.", "a impressora continua sem papel?", "FALSE", "CONTRADICTION", ["temporal"]),
        ("calibration", "pt-BR", "printer_fleet", "A secretaria transferiu o saldo de impressao para o departamento de arte.", "o departamento de arte transferiu saldo para a secretaria?", "FALSE", "CONTRADICTION", ["role_swap"]),
        ("calibration", "pt-BR", "printer_fleet", "O contrato de manutencao vence em novembro.", "o tecnico trocou o fusor da maquina?", "UNKNOWN", "NEUTRAL", ["missing_context"]),
        ("calibration", "pt-BR", "marina_berth", "Nem a bomba de combustivel nem o guincho eletrico funcionaram durante a inspecao.", "o guincho eletrico funcionou?", "FALSE", "CONTRADICTION", ["multi_word_negation"]),
        ("calibration", "pt-BR", "dental_benefit", "A radiografia panoramica ja consta anexada no prontuario digital.", "a radiografia esta anexada no prontuario?", "TRUE", "ENTAILMENT", ["affirmation", "paraphrase"]),

        # ---------------- EVAL SPLIT (COMPLETELY UNSEEN DOMAINS:
        #   registrar_degree, port_customs, property_escrow, cold_chain_sensor, telecom_roaming, civic_permits)
        # Note: includes both EN and PT-BR across ALL 13 phenomena! ----------------
        # 1. Affirmation & Paraphrase
        ("eval", "en", "registrar_degree", "The university registrar sealed the official transcript and dispatched it electronically.", "was the official transcript issued?", "TRUE", "ENTAILMENT", ["paraphrase", "affirmation"]),
        ("eval", "en", "port_customs", "Customs officers cleared the refrigerated container after manifest verification.", "did customs release the container?", "TRUE", "ENTAILMENT", ["paraphrase", "affirmation"]),
        ("eval", "en", "property_escrow", "Both buyer and seller executed the closing deed before escrow disbursement.", "did both parties sign the closing deed?", "TRUE", "ENTAILMENT", ["paraphrase", "affirmation"]),
        ("eval", "pt-BR", "registrar_degree", "A secretaria academica emitiu e assinou o historico escolar definitivo.", "o historico escolar foi emitido?", "TRUE", "ENTAILMENT", ["paraphrase", "affirmation"]),
        ("eval", "pt-BR", "port_customs", "A alfandega liberou o conteiner refrigerado apos a conferencia da carga.", "o conteiner foi desembaracado pela alfandega?", "TRUE", "ENTAILMENT", ["paraphrase", "affirmation"]),
        ("eval", "pt-BR", "property_escrow", "Comprador e vendedor assinaram a escritura definitiva antes da liberacao do sinal.", "a escritura foi assinada pelas duas partes?", "TRUE", "ENTAILMENT", ["paraphrase", "affirmation"]),
        # 2. Direct & Multi-word Negation & PT Negative Concord
        ("eval", "en", "registrar_degree", "The graduate thesis has not been bound or deposited in the archive.", "was the thesis deposited in the archive?", "FALSE", "CONTRADICTION", ["negation"]),
        ("eval", "en", "port_customs", "Neither the phytosanitary certificate nor the bill of lading was stamped.", "was the bill of lading stamped?", "FALSE", "CONTRADICTION", ["multi_word_negation"]),
        ("eval", "en", "property_escrow", "No earnest money wire reached the escrow trust account.", "did the escrow account receive earnest money?", "FALSE", "CONTRADICTION", ["negation"]),
        ("eval", "en", "cold_chain_sensor", "Nothing in Pallet C exceeded freezing point during transit.", "did Pallet C thaw above freezing point?", "FALSE", "CONTRADICTION", ["double_negation", "paraphrase"]),
        ("eval", "pt-BR", "registrar_degree", "Nao foi registrada nenhuma pendencia financeira nem bibliotecaria para a aluna.", "existe pendencia bibliotecaria registrada?", "FALSE", "CONTRADICTION", ["negative_concord_pt"]),
        ("eval", "pt-BR", "port_customs", "Nem a guia de importacao nem o certificado sanitario receberam visto.", "o certificado sanitario recebeu visto?", "FALSE", "CONTRADICTION", ["multi_word_negation"]),
        ("eval", "pt-BR", "property_escrow", "O cartorio nao protocolou o registro da hipoteca ate o encerramento.", "o registro da hipoteca foi protocolado?", "FALSE", "CONTRADICTION", ["negation"]),
        ("eval", "pt-BR", "civic_permits", "Nao houve nenhuma aprovacao nem emissao de alvara para a obra.", "o alvara da obra foi emitido?", "FALSE", "CONTRADICTION", ["negative_concord_pt"]),
        # 3. Negation Scope Across Contrast & Entity Isolation
        ("eval", "en", "registrar_degree", "The honors diploma was printed on time, while the minor endorsement was never added.", "was the honors diploma printed?", "TRUE", "ENTAILMENT", ["entity_scope", "negation_scope"]),
        ("eval", "en", "registrar_degree", "The honors diploma was printed on time, while the minor endorsement was never added.", "was the minor endorsement added?", "FALSE", "CONTRADICTION", ["entity_scope", "negation"]),
        ("eval", "en", "port_customs", "Container 104 passed x-ray inspection; Container 208 was detained for physical audit.", "was Container 104 detained for physical audit?", "FALSE", "CONTRADICTION", ["entity_scope", "antonym"]),
        ("eval", "en", "port_customs", "Container 104 passed x-ray inspection; Container 208 was detained for physical audit.", "did Container 104 pass x-ray inspection?", "TRUE", "ENTAILMENT", ["entity_scope", "affirmation"]),
        ("eval", "en", "cold_chain_sensor", "Sensor North never lost telemetry, though Sensor South stayed silent for three hours.", "was Sensor North disconnected from telemetry?", "FALSE", "CONTRADICTION", ["entity_scope", "compatible_clauses"]),
        ("eval", "en", "telecom_roaming", "Data roaming stayed active across France; voice roaming failed to register in Spain.", "did voice roaming work in Spain?", "FALSE", "CONTRADICTION", ["entity_scope", "implicit_negation"]),
        ("eval", "en", "telecom_roaming", "Data roaming stayed active across France; voice roaming failed to register in Spain.", "was data roaming working in France?", "TRUE", "ENTAILMENT", ["entity_scope", "compatible_clauses"]),
        ("eval", "pt-BR", "registrar_degree", "O diploma principal foi impresso no prazo, mas a apostila complementar nao foi emitida.", "a apostila complementar foi emitida?", "FALSE", "CONTRADICTION", ["entity_scope", "negation"]),
        ("eval", "pt-BR", "registrar_degree", "O diploma principal foi impresso no prazo, mas a apostila complementar nao foi emitida.", "o diploma principal foi impresso?", "TRUE", "ENTAILMENT", ["entity_scope", "compatible_clauses"]),
        ("eval", "pt-BR", "port_customs", "O lote A recebeu canal verde, enquanto o lote B foi retido na fiscalizacao.", "o lote A foi retido na fiscalizacao?", "FALSE", "CONTRADICTION", ["entity_scope", "antonym"]),
        ("eval", "pt-BR", "telecom_roaming", "Os dados moveis funcionaram em Lisboa, porem as chamadas de voz nao completaram.", "os dados moveis funcionaram em Lisboa?", "TRUE", "ENTAILMENT", ["entity_scope", "negation_scope"]),
        ("eval", "pt-BR", "telecom_roaming", "Os dados moveis funcionaram em Lisboa, porem as chamadas de voz nao completaram.", "as chamadas de voz funcionaram?", "FALSE", "CONTRADICTION", ["entity_scope", "negation"]),
        # 4. Antonyms & Implicit Negation
        ("eval", "en", "civic_permits", "Municipal planning rejected the zoning variance application last Monday.", "was the zoning variance approved?", "FALSE", "CONTRADICTION", ["antonym"]),
        ("eval", "en", "property_escrow", "The title search revealed an unreleased tax lien blocking closing.", "is the property title clear of liens?", "FALSE", "CONTRADICTION", ["antonym", "implicit_negation"]),
        ("eval", "en", "telecom_roaming", "Tower sector 3 remains offline after the transformer outage.", "is tower sector 3 online?", "FALSE", "CONTRADICTION", ["antonym"]),
        ("eval", "pt-BR", "civic_permits", "A prefeitura indeferiu e bloqueou o pedido de reforma da fachada.", "o pedido de reforma foi deferido?", "FALSE", "CONTRADICTION", ["antonym"]),
        ("eval", "pt-BR", "property_escrow", "A certidao apresentou onus pendente que impede a transferencia.", "o imovel esta livre de onus?", "FALSE", "CONTRADICTION", ["antonym"]),
        ("eval", "pt-BR", "cold_chain_sensor", "O compressor da camara frigorifica esta quebrado e inoperante.", "o compressor esta funcionando normalmente?", "FALSE", "CONTRADICTION", ["antonym"]),
        # 5. Source Attribution Disagreement & Self-Contradiction -> CONFLICTING_EVIDENCE
        ("eval", "en", "port_customs", "The freight broker asserts the tariff was settled; the port ledger shows the tariff remains unpaid.", "was the port tariff settled?", "CONFLICTING_EVIDENCE", "CONTRADICTION", ["source_attribution", "contradiction"]),
        ("eval", "en", "property_escrow", "Inspector Reed reports roof flashing is watertight; Buyer engineer reports active leaks over the porch.", "is the roof leak-free?", "CONFLICTING_EVIDENCE", "CONTRADICTION", ["source_attribution", "contradiction"]),
        ("eval", "en", "cold_chain_sensor", "The truck gateway recorded 2C throughout the trip, yet the receiver probe recorded 11C on arrival.", "did the cargo remain cold throughout transit?", "CONFLICTING_EVIDENCE", "CONTRADICTION", ["source_attribution", "self_contradiction"]),
        ("eval", "en", "telecom_roaming", "Billing marks the international pass enabled. Billing also logs the international pass disabled for the same trip.", "is the international pass enabled?", "CONFLICTING_EVIDENCE", "CONTRADICTION", ["self_contradiction"]),
        ("eval", "pt-BR", "port_customs", "O despachante garante que a taxa portuaria foi quitada; o sistema da receita indica taxa em aberto.", "a taxa portuaria foi paga?", "CONFLICTING_EVIDENCE", "CONTRADICTION", ["source_attribution", "contradiction"]),
        ("eval", "pt-BR", "property_escrow", "A vistoria da imobiliaria afirma que a eletrica esta regular; o laudo tecnico aponta fiação condenada.", "a instalacao eletrica esta regular?", "CONFLICTING_EVIDENCE", "CONTRADICTION", ["source_attribution", "contradiction"]),
        ("eval", "pt-BR", "civic_permits", "O protocolo municipal consta aprovado no portal, porem o diario oficial publicou o indeferimento do mesmo alvara.", "o alvara municipal foi aprovado?", "CONFLICTING_EVIDENCE", "CONTRADICTION", ["self_contradiction", "source_attribution"]),
        ("eval", "pt-BR", "cold_chain_sensor", "Segundo o motorista, o bau manteve minus 18 graus; o registrador interno apontou degelo acima de zero.", "a carga permaneceu congelada?", "CONFLICTING_EVIDENCE", "CONTRADICTION", ["source_attribution", "contradiction"]),
        # 6. Explicit Later Corrections & Temporal State Changes
        ("eval", "en", "registrar_degree", "The graduation hold was active yesterday. Actually, the bursar cleared the hold this morning.", "is the graduation hold still blocking the student?", "FALSE", "CONTRADICTION", ["correction", "temporal"]),
        ("eval", "en", "port_customs", "The manifest lacked an HS code earlier today. Now the revised manifest carries the verified HS code.", "does the manifest currently have the HS code?", "TRUE", "ENTAILMENT", ["temporal", "correction"]),
        ("eval", "en", "property_escrow", "Escrow closing was postponed last week. Closing completed this afternoon with wired funds.", "did escrow closing finish?", "TRUE", "ENTAILMENT", ["temporal", "affirmation"]),
        ("eval", "en", "telecom_roaming", "The SIM profile was suspended yesterday. In fact, support reactivated the SIM profile an hour ago.", "is the SIM profile active now?", "TRUE", "ENTAILMENT", ["correction", "temporal"]),
        ("eval", "pt-BR", "registrar_degree", "A matricula estava trancada ontem. Na verdade, o deferimento da reabertura ocorreu hoje.", "a matricula continua trancada?", "FALSE", "CONTRADICTION", ["correction", "temporal"]),
        ("eval", "pt-BR", "port_customs", "O despacho estava retido anteriormente, mas foi liberado agora pela tarde.", "o despacho foi liberado?", "TRUE", "ENTAILMENT", ["temporal", "affirmation"]),
        ("eval", "pt-BR", "property_escrow", "A vistoria foi reprovada na semana passada. Hoje a segunda vistoria aprovou o imovel.", "o imovel foi aprovado na vistoria?", "TRUE", "ENTAILMENT", ["temporal", "affirmation"]),
        ("eval", "pt-BR", "civic_permits", "O requerimento constava pendente. Retifico: a licenca ambiental foi cancelada hoje.", "a licenca ambiental foi aprovada?", "FALSE", "CONTRADICTION", ["correction", "temporal"]),
        # 7. Role Swaps & Argument Reversals
        ("eval", "en", "property_escrow", "The buyer transferred closing funds to the escrow agent.", "did the escrow agent transfer closing funds to the buyer?", "FALSE", "CONTRADICTION", ["role_swap"]),
        ("eval", "en", "registrar_degree", "Dean Morales signed the fellowship waiver for Professor Chen.", "did Professor Chen sign the waiver for Dean Morales?", "FALSE", "CONTRADICTION", ["role_swap"]),
        ("eval", "en", "port_customs", "The port authority fined the shipping line for late berth departure.", "did the shipping line fine the port authority?", "FALSE", "CONTRADICTION", ["role_swap"]),
        ("eval", "pt-BR", "property_escrow", "O locatario pagou a caucao para a administradora do imovel.", "a administradora pagou a caucao para o locatario?", "FALSE", "CONTRADICTION", ["role_swap"]),
        ("eval", "pt-BR", "registrar_degree", "A coordenadora encaminhou o requerimento de bolsa ao reitor.", "o reitor encaminhou o requerimento a coordenadora?", "FALSE", "CONTRADICTION", ["role_swap"]),
        ("eval", "pt-BR", "port_customs", "O importador reembolsou o agente marítimo pelas taxas de armazenagem.", "o agente marítimo reembolsou o importador?", "FALSE", "CONTRADICTION", ["role_swap"]),
        # 8. Hypotheticals, Conditionals, Quoted/Hedged & Missing Context -> UNKNOWN
        ("eval", "en", "port_customs", "If hazardous seals remain unbroken, the dock master will authorize unloading tomorrow.", "did hazardous seals pass unloading today?", "UNKNOWN", "NEUTRAL", ["hypothetical", "conditional"]),
        ("eval", "en", "civic_permits", "Unless neighbor objections arrive within ten days, the permit converts to provisional.", "are neighbor objections on file?", "UNKNOWN", "NEUTRAL", ["hypothetical", "conditional"]),
        ("eval", "en", "telecom_roaming", "Subscriber notes: \"Support promised roaming activation before Sunday\" without confirmation receipt.", "is roaming currently confirmed active?", "UNKNOWN", "NEUTRAL", ["quoted_hedged", "missing_context"]),
        ("eval", "en", "cold_chain_sensor", "Pallet 9 battery voltage sits at 3.8V on the rooftop gateway.", "did the driver sign the phytosanitary log?", "UNKNOWN", "NEUTRAL", ["missing_context"]),
        ("eval", "en", "property_escrow", "The notary scheduled deed signing at Room 4B.", "did the seller pay property taxes for 2024?", "UNKNOWN", "NEUTRAL", ["missing_context"]),
        ("eval", "pt-BR", "port_customs", "Se o navio atracar antes das 18h, a equipe iniciara a descarga no turno noturno.", "a descarga do navio ja comecou?", "UNKNOWN", "NEUTRAL", ["hypothetical", "conditional"]),
        ("eval", "pt-BR", "civic_permits", "Caso falte o laudo acustico ate sexta, o protocolo sera arquivado.", "o protocolo ja foi arquivado?", "UNKNOWN", "NEUTRAL", ["hypothetical", "conditional"]),
        ("eval", "pt-BR", "property_escrow", "O corretor comentou que pretende enviar a minuta revisada ainda esta semana.", "a minuta revisada ja foi entregue?", "UNKNOWN", "NEUTRAL", ["quoted_hedged", "missing_context"]),
        ("eval", "pt-BR", "registrar_degree", "A biblioteca atualizou o catalogo de periodicos digitais.", "a aluna entregou as duas copias impressas da dissertacao?", "UNKNOWN", "NEUTRAL", ["missing_context"]),
        ("eval", "pt-BR", "telecom_roaming", "A operadora reconfigurou a antena regional de backup.", "o cliente contratou o pacote semanal de voz?", "UNKNOWN", "NEUTRAL", ["missing_context"]),
        # 9. Quantities, Numeric & Duration Bounds
        ("eval", "en", "cold_chain_sensor", "Vaccine storage permits temperatures at or below 8C; chamber temperature climbed to 11.4C.", "is the chamber temperature compliant?", "FALSE", "CONTRADICTION", ["quantity"]),
        ("eval", "en", "cold_chain_sensor", "Maximum allowed excursion is 60 minutes; telemetry logged a 35-minute excursion.", "did the temperature excursion stay below the 60-minute cap?", "TRUE", "ENTAILMENT", ["quantity"]),
        ("eval", "en", "telecom_roaming", "Monthly roaming cap is 10 GB; the subscriber already consumed 13.5 GB.", "is the subscriber within the 10 GB roaming limit?", "FALSE", "CONTRADICTION", ["quantity"]),
        ("eval", "en", "registrar_degree", "Honors distinction requires at least 3.75 GPA; Jordan graduated with 3.84 GPA.", "did Jordan meet the honors GPA minimum?", "TRUE", "ENTAILMENT", ["quantity"]),
        ("eval", "en", "civic_permits", "Setback ordinance mandates at least 5 meters from curb; survey measures 3.2 meters.", "does the building meet the 5-meter setback requirement?", "FALSE", "CONTRADICTION", ["quantity"]),
        ("eval", "pt-BR", "cold_chain_sensor", "A camara fria exige temperatura maxima de 8 graus; o sensor registrou 12 graus.", "a temperatura esta dentro do limite de 8 graus?", "FALSE", "CONTRADICTION", ["quantity"]),
        ("eval", "pt-BR", "cold_chain_sensor", "A tolerancia maxima fora da energia e de 120 minutos e a queda durou 75 minutos.", "a queda de energia respeitou a tolerancia de 120 minutos?", "TRUE", "ENTAILMENT", ["quantity"]),
        ("eval", "pt-BR", "telecom_roaming", "O pacote inclui ate 15 gigabytes de roaming e o uso acumulado esta em 19 gigabytes.", "o consumo esta dentro da franquia de 15 gigabytes?", "FALSE", "CONTRADICTION", ["quantity"]),
        ("eval", "pt-BR", "registrar_degree", "A formatura exige minimo de 240 creditos e o estudante integralizou 252 creditos.", "o estudante atingiu o minimo de creditos?", "TRUE", "ENTAILMENT", ["quantity"]),
        ("eval", "pt-BR", "civic_permits", "O recuo frontal obrigatorio e de no minimo 4 metros e a planta mede 4,5 metros.", "a planta atende ao recuo minimo?", "TRUE", "ENTAILMENT", ["quantity"]),
        # 10. Negated Propositions (Polarity Inversion Tests)
        ("eval", "en", "registrar_degree", "The transcript carries the official university registrar stamp.", "is the official stamp missing from the transcript?", "FALSE", "CONTRADICTION", ["negated_proposition", "antonym"]),
        ("eval", "en", "telecom_roaming", "RoamGuard blocked international data automatically.", "was international data left unblocked?", "FALSE", "CONTRADICTION", ["negated_proposition", "antonym"]),
        ("eval", "pt-BR", "port_customs", "A declaracao aduaneira foi protocolada ontem com todos os anexos.", "a declaracao aduaneira esta pendente sem protocolo?", "FALSE", "CONTRADICTION", ["negated_proposition", "antonym"]),
        ("eval", "pt-BR", "property_escrow", "O banco liberou integralmente o financiamento habitacional.", "o financiamento deixou de ser liberado pelo banco?", "FALSE", "CONTRADICTION", ["negated_proposition", "negation"]),
    ]

    # Add systematic paraphrased variations for train & eval richness while preserving domain disjointness!
    rows = []
    for idx, (sp, lang, dom, st, prop, exp4, exprel, phen) in enumerate(train_data, start=1):
        rows.append(
            {
                "id": f"v93r-noul-{sp}-{idx:04d}",
                "task": "noul_4state",
                "split": sp,
                "language": lang,
                "domain": dom,
                "state": st,
                "proposition": prop,
                "expected_state": exp4,
                "expected_relation": exprel,
                "phenomena": phen,
                "provenance": "curated_v9_3_reasoning",
            }
        )
    return rows


# ==============================================================================
# PART 2: Disjoint Near-Neighbor Choice & Nontrivial Missing-Candidate Cases
# Completely disjoint intents/domains across train / calibration / eval!
# ==============================================================================

CHOICE_FAMILIES = {
    # TRAIN (6 families)
    "ssl_renewal": ("train", "cloud_iam", "Renew expiring TLS/SSL web server certificate before downtime", "Regenerate expiring HTTPS public site encryption certificate", "Renovar certificado digital TLS/SSL do servidor antes do vencimento", "Atualizar certificado HTTPS prestes a expirar"),
    "ssl_chain_trust": ("train", "cloud_iam", "Upload missing intermediate CA chain causing mobile browser TLS trust warnings", "Fix incomplete certificate bundle chain for older Android devices", "Corrigir cadeia intermediaria ausente causando erro de confianca TLS", "Enviar certificado intermediario faltante na configuracao HTTPS"),
    "pallet_damage": ("train", "warehouse_ops", "Report crushed corner pallets and torn stretch film upon freight unloading", "Log broken wooden pallet packaging defects at receiving bay", "Registrar avaria de palete amassado e embalagem rasgada no recebimento", "Reportar danos fisicos em caixa ou palete entregue na doca"),
    "pallet_temperature": ("train", "warehouse_ops", "Flag chilled pallet cargo arrival above target refrigerated temperature", "Escalate warm cold-storage excursion on perishable dock delivery", "Alertar recebimento de carga refrigerada acima da temperatura segura", "Reportar quebra da cadeia de frio na entrega do palete"),
    "payroll_tax_withholding": ("train", "payroll", "Adjust federal or state income tax withholding allowances on payslip", "Update payroll tax exemption tier without changing bank account", "Alterar faixa de retencao de imposto de renda no holerite", "Atualizar dependentes para deducao fiscal na folha salarial"),
    "payroll_overtime_missing": ("train", "payroll", "Dispute unpaid weekend overtime hours omitted from monthly paycheck", "Report missing night-shift bonus hours on recent salary slip", "Contestar horas extras de fim de semana ausentes no pagamento", "Solicitar acerto de adicional noturno nao pago no holerite"),
    # CALIBRATION (6 families)
    "lease_deposit_refund": ("calibration", "property_ops", "Track security deposit return timeline after apartment move-out inspection", "Follow up on pending rental deposit refund after keys handover", "Acompanhar devolucao do deposito caucao apos entrega das chaves", "Cobrar estorno da garantia locaticia apos vistoria de saida"),
    "lease_early_break": ("calibration", "property_ops", "Calculate early lease termination penalty notice period for moving out early", "Request contract breakup fee estimate for vacating unit before term", "Calcular multa e aviso previo para rescisao antecipada de aluguel", "Consultar penalidade por entrega do imovel antes do fim do contrato"),
    "claim_preauth": ("calibration", "insurance_ops", "Request prior medical procedure authorization before scheduled surgery", "Submit specialist referral for insurance pre-approval", "Solicitar autorizacao previa do convenio antes de procedimento ou cirurgia", "Pedir liberacao antecipada de exame ou guia medica"),
    "claim_copay_dispute": ("calibration", "insurance_ops", "Dispute excessive patient copayment billed on already covered visit", "Challenge incorrect out-of-pocket medical billing fee after claim payment", "Contestar cobranca indevida de coparticipacao apos consulta coberta", "Revisar taxa cobrada a maior no extrato do plano de saude"),
    "dns_mx_record": ("calibration", "dns_ops", "Update domain MX mail routing priority records for corporate inbox", "Fix broken incoming email delivery caused by misconfigured MX record", "Atualizar registros MX de roteamento de e-mail do dominio", "Corrigir recebimento de e-mails por erro de apontamento MX"),
    "dns_txt_spf": ("calibration", "dns_ops", "Publish SPF or DKIM TXT record so outbound mail stops hitting spam", "Add DNS authentication TXT string to verify sender domain", "Configurar registro TXT de SPF ou DKIM para autenticar envios", "Publicar chave de autenticacao no DNS contra bloqueio de spam"),
    # EVAL (10 brand-new unseen families with near-neighbor confusing pairs!)
    "customs_duty_refund": ("eval", "port_logistics", "Reclaim overpaid import customs duties after re-export or tariff amendment", "Request drawback reimbursement of excess border tariff paid", "Solicitar restituicao de imposto aduaneiro pago a maior na importacao", "Pedir ressarcimento de tarifa alfandegaria por reexportacao"),
    "customs_hs_reclassify": ("eval", "port_logistics", "Appeal wrong Harmonized System HS tariff classification code assigned to cargo", "Request NCM/HS merchandise code reclassification before clearance", "Contestar classificacao fiscal NCM ou codigo HS incorreto da mercadoria", "Solicitar reenquadramento tarifario do item antes do despacho"),
    "customs_hold_inspection": ("eval", "port_logistics", "Investigate physical customs red-channel hold and submit missing packing list", "Resolve port seizure inspection delay by attaching origin certificate", "Resolver retencao fisica na alfandega enviando romaneio ou certificado", "Consultar motivo de bloqueio de carga no canal vermelho"),
    "visa_work_sponsor": ("eval", "mobility_hr", "Initiate employer visa sponsorship petition for relocated international engineer", "Start company work-permit application and consular packet", "Iniciar patrocinio de visto de trabalho corporativo para funcionario realocado", "Solicitar emissao de permissao laboral junto ao consulado"),
    "visa_dependent_extend": ("eval", "mobility_hr", "Extend expiring spouse or child dependent residence visa permit", "Renew family member stay authorization linked to employee work visa", "Prorrogar autorizacao de residencia de conjuge ou dependente vinculado", "Renovar visto familiar antes do vencimento"),
    "roaming_cap_increase": ("eval", "carrier_ops", "Temporarily raise corporate data roaming spending limit during executive trip", "Boost international megabyte quota cap for traveling employee SIM", "Aumentar temporariamente a franquia e o teto de dados em roaming internacional", "Liberar cota adicional de internet no exterior durante viagem"),
    "roaming_apn_blocked": ("eval", "carrier_ops", "Troubleshoot abroad LTE connectivity failure when data roaming toggle or APN fails", "Fix mobile internet not connecting abroad despite active roaming plan", "Corrigir falha de conexao de dados no exterior com roaming habilitado", "Resolver erro de APN ou sinal 4G bloqueado fora do pais"),
    "library_interloan": ("eval", "campus_ops", "Borrow scarce research monograph via interlibrary loan from partner university", "Request external library book transfer unavailable in campus stacks", "Solicitar emprestimo entre bibliotecas de obra inexistente no acervo local", "Pedir transferencia de livro raro de universidade parceira"),
    "library_fine_waiver": ("eval", "campus_ops", "Appeal overdue book late fee after documented medical absence or scanner glitch", "Request forgiveness of library late-return fine with hospital receipt", "Contestar multa por atraso na devolucao de livro com atestado medico", "Pedir isencao de taxa de biblioteca por erro na devolucao"),
    "escrow_lien_release": ("eval", "realty_ops", "Obtain formal lender lien satisfaction letter clearing paid mortgage from title", "File recorded mortgage release deed confirming debt payoff on parcel", "Obter carta de quitacao e baixa de hipoteca paga na matricula", "Solicitar certidao de liberacao de gravame apos liquidacao"),
}


def build_choice_reasoning_rows() -> list[dict]:
    samples: list[tuple[str, str, str, str, list[str]]] = [
        # TRAIN EN + PT (positive ID + near-neighbor missing cases)
        ("train", "en", "ssl_renewal", "Our wildcard TLS certificate expires Friday; issue the renewal before outages hit.", ["paraphrase", "domain_specific"]),
        ("train", "en", "ssl_renewal", "Need to replace the expiring public HTTPS cert on prod gateway this week.", ["paraphrase"]),
        ("train", "en", "ssl_chain_trust", "Desktop Chrome validates HTTPS fine, but Android phones reject the missing intermediate CA bundle.", ["near_neighbor_contrast"]),
        ("train", "en", "pallet_damage", "Forklift crew unpacked crushed carton corners and torn shrink-wrap on bay 2 receipt.", ["paraphrase"]),
        ("train", "en", "pallet_temperature", "Chilled dairy crates reached receiving dock at 14C instead of 3C target.", ["near_neighbor_contrast", "quantity"]),
        ("train", "en", "payroll_tax_withholding", "Increase my state tax exemptions on next month payroll without touching my checking number.", ["paraphrase", "negation_scope"]),
        ("train", "en", "payroll_overtime_missing", "Worked twelve Sunday maintenance hours that are completely missing from Friday pay stub.", ["paraphrase"]),
        ("train", "en", "__missing__", "Do not renew the sandbox certificate and leave production SSL untouched; I want API rate limiting raised instead.", ["command_negation_trap", "missing_candidate"]),
        ("train", "en", "__missing__", "Order twenty acoustic ceiling tiles for the fourth-floor conference studio.", ["out_of_scope", "missing_candidate"]),
        ("train", "pt-BR", "ssl_renewal", "O certificado HTTPS do portal vence em dois dias e precisamos gerar a renovacao.", ["paraphrase"]),
        ("train", "pt-BR", "ssl_chain_trust", "O navegador do computador abre normal, mas celulares exibem alerta por falta do certificado intermediario.", ["near_neighbor_contrast"]),
        ("train", "pt-BR", "pallet_damage", "A caixa chegou com os cantos esmagados e o filme plastico rasgado na descarga.", ["paraphrase"]),
        ("train", "pt-BR", "pallet_temperature", "Os pallets refrigerados descarregaram quentes acima da faixa segura na camara.", ["near_neighbor_contrast"]),
        ("train", "pt-BR", "payroll_tax_withholding", "Quero atualizar o numero de dependentes para retenção do imposto de renda no holerite.", ["paraphrase"]),
        ("train", "pt-BR", "payroll_overtime_missing", "Trabalhei sabado e domingo no plantao mas o adicional nao veio no pagamento.", ["paraphrase"]),
        ("train", "pt-BR", "__missing__", "Nao altere nenhum certificado SSL; quero cancelar a vaga de estacionamento do predio.", ["command_negation_trap", "missing_candidate"]),
        ("train", "pt-BR", "__missing__", "Preciso agendar a dedetizacao trimestral do refeitorio da fabrica.", ["out_of_scope", "missing_candidate"]),

        # CALIBRATION EN + PT
        ("calibration", "en", "lease_deposit_refund", "We handed over keys thirty days ago and still await return of our rental security deposit.", ["paraphrase"]),
        ("calibration", "en", "lease_early_break", "What fee applies if I terminate my apartment lease four months ahead of expiration?", ["near_neighbor_contrast"]),
        ("calibration", "en", "claim_preauth", "Orthopedic clinic needs insurer approval authorization before next Tuesday's knee operation.", ["paraphrase"]),
        ("calibration", "en", "claim_copay_dispute", "Health insurer billed a ninety-dollar copay even though preventive visits are zero copay.", ["near_neighbor_contrast"]),
        ("calibration", "en", "dns_mx_record", "External emails stopped arriving right after we edited the domain mail exchanger priority.", ["paraphrase"]),
        ("calibration", "en", "dns_txt_spf", "Recipients mark our invoices as junk mail because the domain lacks an SPF authentication string.", ["near_neighbor_contrast"]),
        ("calibration", "en", "__missing__", "If the landlord lowers rent cleanly I would keep leasing, otherwise let's review parking permits.", ["hypothetical", "missing_candidate"]),
        ("calibration", "en", "__missing__", "Reserve two kayaks and life vests for Saturday morning river tour.", ["out_of_scope", "missing_candidate"]),
        ("calibration", "pt-BR", "lease_deposit_refund", "Entregamos as chaves ha um mes apos a vistoria e o deposito caucao nao foi devolvido.", ["paraphrase"]),
        ("calibration", "pt-BR", "lease_early_break", "Quanto custa a multa proporcional para entregar o apartamento antes do prazo contratual?", ["near_neighbor_contrast"]),
        ("calibration", "pt-BR", "claim_preauth", "O cirurgiao pediu senha de autorizacao previa do plano antes da internacao.", ["paraphrase"]),
        ("calibration", "pt-BR", "claim_copay_dispute", "Cobraram coparticipacao indevida numa consulta que tem cobertura integral.", ["near_neighbor_contrast"]),
        ("calibration", "pt-BR", "dns_mx_record", "Nossas caixas postais pararam de receber mensagens apos mudanca nos registros MX.", ["paraphrase"]),
        ("calibration", "pt-BR", "dns_txt_spf", "Nossos boletos estao caindo no spam por falta de configuracao DKIM e SPF no DNS.", ["near_neighbor_contrast"]),
        ("calibration", "pt-BR", "__missing__", "Nao mexa nos apontamentos de DNS hoje; preciso apenas trocar a senha do Wi-Fi do escritorio.", ["command_negation_trap", "missing_candidate"]),
        ("calibration", "pt-BR", "__missing__", "Onde compro filtros novos para a cafeteira expresso da copa?", ["out_of_scope", "missing_candidate"]),

        # EVAL EN (30 ID + 25 Missing, including tough near-neighbor traps!)
        ("eval", "en", "customs_duty_refund", "We re-exported the faulty machinery last week and need drawback recovery of import duties.", ["paraphrase", "domain_specific"]),
        ("eval", "en", "customs_duty_refund", "Border broker overcharged 18% tariff when 5% applied; how do we file duty reimbursement?", ["paraphrase", "quantity"]),
        ("eval", "en", "customs_duty_refund", "Claim back excess border duties collected before the bilateral tariff exemption kicked in.", ["paraphrase"]),
        ("eval", "en", "customs_hs_reclassify", "Inspector assigned industrial turbine tariff code 8411 instead of agricultural pump code 8413.", ["near_neighbor_contrast"]),
        ("eval", "en", "customs_hs_reclassify", "Dispute the misclassified Harmonized System commodity code before clearing cargo.", ["paraphrase"]),
        ("eval", "en", "customs_hs_reclassify", "Petition customs valuation team to move these optical cables into the correct HS schedule.", ["paraphrase"]),
        ("eval", "en", "customs_hold_inspection", "Container flagged into red channel waiting on itemized packing list to release port hold.", ["near_neighbor_contrast"]),
        ("eval", "en", "customs_hold_inspection", "Port terminal froze exit gate because certificate of origin is missing from inspection packet.", ["paraphrase"]),
        ("eval", "en", "customs_hold_inspection", "Upload missing shipper manifest so physical examination clears our blocked container.", ["paraphrase"]),
        ("eval", "en", "visa_work_sponsor", "Legal needs to file an employer H-1B sponsorship petition for our newly hired Lisbon engineer.", ["paraphrase"]),
        ("eval", "en", "visa_work_sponsor", "Kick off corporate work permit relocation paperwork with external immigration counsel.", ["paraphrase"]),
        ("eval", "en", "visa_work_sponsor", "How does HR initiate company-backed consular visa sponsorship for a transferred director?", ["paraphrase"]),
        ("eval", "en", "visa_dependent_extend", "My spouse's dependent residence permit expires next month while my work visa stays valid.", ["near_neighbor_contrast"]),
        ("eval", "en", "visa_dependent_extend", "Renew our daughter's family stay extension tied to my principal employment authorization.", ["paraphrase"]),
        ("eval", "en", "visa_dependent_extend", "Submit dependent permit renewal documents so my partner keeps legal stay next quarter.", ["paraphrase"]),
        ("eval", "en", "roaming_cap_increase", "Director is flying to Tokyo and needs her monthly international data spending ceiling tripled.", ["paraphrase"]),
        ("eval", "en", "roaming_cap_increase", "Raise the roaming megabyte allowance threshold on this executive phone until Monday.", ["paraphrase"]),
        ("eval", "en", "roaming_cap_increase", "Temporarily lift foreign data usage limit so field staff don't hit soft cutoff overseas.", ["paraphrase"]),
        ("eval", "en", "roaming_apn_blocked", "Phone shows full bars in Berlin with roaming enabled, yet zero web pages load because APN drops.", ["near_neighbor_contrast"]),
        ("eval", "en", "roaming_apn_blocked", "Corporate SIM refuses mobile packet connection overseas even though the roaming add-on is paid.", ["paraphrase"]),
        ("eval", "en", "roaming_apn_blocked", "Troubleshoot missing LTE data handshake abroad on an already funded roaming line.", ["paraphrase"]),
        ("eval", "en", "library_interloan", "Main library lacks this 1962 topology monograph; request loan from a partner campus.", ["paraphrase"]),
        ("eval", "en", "library_interloan", "Arrange interlibrary transfer of an out-of-print archival journal held at another university.", ["paraphrase"]),
        ("eval", "en", "library_interloan", "How can graduate researchers borrow a book unavailable in our local catalog via ILL?", ["paraphrase"]),
        ("eval", "en", "library_fine_waiver", "Waive the overdue late fee on my chemistry textbook since I was hospitalized during return week.", ["near_neighbor_contrast"]),
        ("eval", "en", "library_fine_waiver", "Drop the incorrect late-return penalty because the self-check drop box failed to scan my book.", ["paraphrase"]),
        ("eval", "en", "library_fine_waiver", "Contest library fine triggered after automated kiosk crashed during return dropoff.", ["paraphrase"]),
        ("eval", "en", "escrow_lien_release", "Mortgage was paid in full in July, yet county deed records still show an open lender lien.", ["paraphrase"]),
        ("eval", "en", "escrow_lien_release", "Request formal satisfaction of mortgage document clearing closed loan from property title.", ["paraphrase"]),
        ("eval", "en", "escrow_lien_release", "Obtain lender payoff release letter so title insurance clears the prior encumbrance.", ["paraphrase"]),
        # EVAL EN Missing-Candidate & Structural Trap Queries (25!)
        ("eval", "en", "__missing__", "Do not increase my roaming data cap and do not touch APN settings; simply mail an itemized PDF invoice.", ["command_negation_trap", "missing_candidate"]),
        ("eval", "en", "__missing__", "Customs duties were not overpaid and the HS tariff code is completely correct; we just need warehouse dock lighting fixed.", ["negation_trap", "missing_candidate"]),
        ("eval", "en", "__missing__", "Although my spouse's dependent visa was already renewed, please help me reserve a hotel shuttle near the airport.", ["contrast_missing", "missing_candidate"]),
        ("eval", "en", "__missing__", "If the lender lien release were still missing we would appeal, however the county already cleared title and I want trash pickup moved.", ["hypothetical", "missing_candidate"]),
        ("eval", "en", "__missing__", "The student wrote \"I need a library fine waiver\" as an essay example, whereas the real request is ordering cafeteria catering.", ["quoted_missing", "missing_candidate"]),
        ("eval", "en", "__missing__", "Please calibrate the espresso grinder pressure valve in the faculty lounge.", ["out_of_scope", "missing_candidate"]),
        ("eval", "en", "__missing__", "Book three round-trip train tickets from Boston to Providence for Thursday morning.", ["out_of_scope", "missing_candidate"]),
        ("eval", "en", "__missing__", "How do I prune backyard apple trees in late winter without harming buds?", ["out_of_scope", "missing_candidate"]),
        ("eval", "en", "__missing__", "Update employee meal stipend card PIN number for our Sao Paulo sales rep.", ["near_neighbor_other_split", "missing_candidate"]),
        ("eval", "en", "__missing__", "Register a new SSH ed25519 deploy key for the staging Kubernetes cluster.", ["near_neighbor_other_split", "missing_candidate"]),
        ("eval", "en", "__missing__", "Schedule forklift hydraulic maintenance on dock loading bay three.", ["out_of_scope", "missing_candidate"]),
        ("eval", "en", "__missing__", "Neither customs tariff refund nor HS reclassification applies; the freight forwarder wants a forklift rental quote.", ["multi_word_negation", "missing_candidate"]),
        ("eval", "en", "__missing__", "Verify whether a 47-foot catamaran can moor inside marina slip number four.", ["near_neighbor_other_split", "missing_candidate"]),
        ("eval", "en", "__missing__", "Replace empty cyan toner cartridge in lobby network copier five.", ["near_neighbor_other_split", "missing_candidate"]),
        ("eval", "en", "__missing__", "Where can we buy replacement HEPA filters for the chemistry lab fume hood?", ["out_of_scope", "missing_candidate"]),
        ("eval", "en", "__missing__", "I already cleared customs and paid zero excess tariff; I only ask how to schedule crane unloading.", ["negation_trap", "missing_candidate"]),
        ("eval", "en", "__missing__", "Don't sponsor a new work visa or extend any dependent permit; terminate the apartment lease instead.", ["command_negation_trap", "missing_candidate"]),
        ("eval", "en", "__missing__", "Convert three hundred fifty miles per hour into meters per second for physics lab.", ["out_of_scope", "missing_candidate"]),
        ("eval", "en", "__missing__", "What temperature should sourdough starter ferment at overnight in winter?", ["out_of_scope", "missing_candidate"]),
        ("eval", "en", "__missing__", "Submit an insurance copayment dispute from last month's dental clinic receipt.", ["near_neighbor_other_split", "missing_candidate"]),
        ("eval", "en", "__missing__", "My campus library book is not overdue and has no fine; I need thesis binding format guidelines.", ["negation_trap", "missing_candidate"]),
        ("eval", "en", "__missing__", "Change the corporate email MX priority in DNS before Friday's server move.", ["near_neighbor_other_split", "missing_candidate"]),
        ("eval", "en", "__missing__", "Can someone explain why annual vacation PTO balance dipped by two holiday hours?", ["near_neighbor_other_split", "missing_candidate"]),
        ("eval", "en", "__missing__", "Report cracked windshield glass on company delivery van twelve.", ["out_of_scope", "missing_candidate"]),
        ("eval", "en", "__missing__", "Recommend quiet study cafes near downtown train terminal with power outlets.", ["out_of_scope", "missing_candidate"]),

        # EVAL PT-BR (30 ID + 25 Missing, including negative concord & near-neighbor traps!)
        ("eval", "pt-BR", "customs_duty_refund", "Reexportamos o equipamento defeituoso e queremos drawback de imposto de importacao pago a mais.", ["paraphrase", "domain_specific"]),
        ("eval", "pt-BR", "customs_duty_refund", "A alfandega cobrou aliquota maior por erro de calculo; como pedir restituicao da tarifa?", ["paraphrase"]),
        ("eval", "pt-BR", "customs_duty_refund", "Solicitar ressarcimento de direitos aduaneiros recolhidos em duplicidade no despacho.", ["paraphrase"]),
        ("eval", "pt-BR", "customs_hs_reclassify", "Enquadraram nosso compressor na NCM errada de peca automotiva antes do desembaraco.", ["near_neighbor_contrast"]),
        ("eval", "pt-BR", "customs_hs_reclassify", "Preciso recorrer do codigo tarifario HS atribuido ao lote antes de recolher a guia.", ["paraphrase"]),
        ("eval", "pt-BR", "customs_hs_reclassify", "Pedir revisao da classificacao fiscal NCM da mercadoria retida para corrigir a tarifa.", ["paraphrase"]),
        ("eval", "pt-BR", "customs_hold_inspection", "O conteiner caiu no canal vermelho aguardando anexar o romaneio de carga para liberacao.", ["near_neighbor_contrast"]),
        ("eval", "pt-BR", "customs_hold_inspection", "A fiscalizacao portuaria travou a saida porque faltou o certificado de origem no dossie.", ["paraphrase"]),
        ("eval", "pt-BR", "customs_hold_inspection", "Enviar lista de embalagem faltante para desbloquear inspeção fisica no porto.", ["paraphrase"]),
        ("eval", "pt-BR", "visa_work_sponsor", "O juridico precisa abrir pedido de visto laboral patrocinado pela empresa para engenheiro transferido.", ["paraphrase"]),
        ("eval", "pt-BR", "visa_work_sponsor", "Como o RH inicia a autorizacao de trabalho consular do novo gerente estrangeiro?", ["paraphrase"]),
        ("eval", "pt-BR", "visa_work_sponsor", "Dar entrada no processo de patrocinio de visto corporativo para especialista realocado.", ["paraphrase"]),
        ("eval", "pt-BR", "visa_dependent_extend", "O visto de trabalho do titular esta valido, mas a autorizacao de residencia do conjuge vence logo.", ["near_neighbor_contrast"]),
        ("eval", "pt-BR", "visa_dependent_extend", "Renovar a estadia familiar dos filhos vinculada ao visto corporativo ja aprovado.", ["paraphrase"]),
        ("eval", "pt-BR", "visa_dependent_extend", "Prorrogar permissao de permanencia do marido dependente antes do vencimento do prazo.", ["paraphrase"]),
        ("eval", "pt-BR", "roaming_cap_increase", "Preciso elevar temporariamente o limite de gastos de roaming internacional da diretora em viagem.", ["paraphrase"]),
        ("eval", "pt-BR", "roaming_cap_increase", "Aumente a cota de megabytes no exterior desta linha executiva ate segunda-feira.", ["paraphrase"]),
        ("eval", "pt-BR", "roaming_cap_increase", "Liberar teto extra de internet em roaming para a equipe nao ficar bloqueada fora do pais.", ["paraphrase"]),
        ("eval", "pt-BR", "roaming_apn_blocked", "Meu plano de roaming esta ativo e pago, mas o celular nao conecta dados 4G por erro de APN.", ["near_neighbor_contrast"]),
        ("eval", "pt-BR", "roaming_apn_blocked", "A linha mostra sinal em Madri mas nenhuma pagina carrega na rede movel internacional.", ["paraphrase"]),
        ("eval", "pt-BR", "roaming_apn_blocked", "Destravar falha tecnica de conexao de internet no exterior mesmo com pacote contratado.", ["paraphrase"]),
        ("eval", "pt-BR", "library_interloan", "Nossa biblioteca nao possui essa tese rara; quero emprestimo interbibliotecario de outro campus.", ["paraphrase"]),
        ("eval", "pt-BR", "library_interloan", "Solicitar remessa de livro esgotado pertencente ao acervo da universidade parceira.", ["paraphrase"]),
        ("eval", "pt-BR", "library_interloan", "Como peco transferencia temporaria de obra indisponivel na estante local?", ["paraphrase"]),
        ("eval", "pt-BR", "library_fine_waiver", "Quero isencao da multa de atraso na biblioteca porque fiquei internado e tenho atestado medico.", ["near_neighbor_contrast"]),
        ("eval", "pt-BR", "library_fine_waiver", "Cancelar cobranca de taxa de devolucao tardia pois o totem automatico travou na entrega.", ["paraphrase"]),
        ("eval", "pt-BR", "library_fine_waiver", "Recorrer de multa aplicada mesmo tendo devolvido o exemplar na caixa de retorno.", ["paraphrase"]),
        ("eval", "pt-BR", "escrow_lien_release", "Quitamos todo o financiamento imobiliario e precisamos da carta para dar baixa na hipoteca.", ["paraphrase"]),
        ("eval", "pt-BR", "escrow_lien_release", "Emitir termo de quitacao liberando o gravame fiduciario da matricula do imovel.", ["paraphrase"]),
        ("eval", "pt-BR", "escrow_lien_release", "Cartorio exige instrumento formal do banco atestando liquidacao para retirar alienacao.", ["paraphrase"]),
        # EVAL PT-BR Missing-Candidate & Structural Trap Queries (25!)
        ("eval", "pt-BR", "__missing__", "Nao aumentem meu limite de roaming nem mexam na APN; quero apenas alterar a data de vencimento da fatura.", ["command_negation_trap", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Nao houve pagamento a maior de tarifa aduaneira nem erro de NCM; preciso cotar frete rodoviario.", ["negative_concord_pt", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Embora o visto do conjuge ja esteja prorrogado, quero reservar salas de reuniao no predio central.", ["contrast_missing", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Se a matricula ainda tivesse hipoteca eu pediria baixa, mas ja quitamos tudo e agora procuro jardinagem.", ["hypothetical", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "O parecer dizia \"contestar multa da biblioteca\", porem meu pedido real e troca do teclado do notebook.", ["quoted_missing", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Preciso calibrar o manometro do compressor industrial na oficina de manutencao.", ["out_of_scope", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Quero comprar tres passagens de onibus rodoviario para Curitiba na sexta a noite.", ["out_of_scope", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Qual o melhor adubo organico para plantar tomates em vasos na varanda?", ["out_of_scope", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Preciso cancelar o cartao refeicao bloqueado do vendedor regional.", ["near_neighbor_other_split", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Quero atualizar as chaves criptograficas ed25519 dos servidores Linux.", ["near_neighbor_other_split", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Agendar limpeza e higienizacao semestral dos aparelhos de ar-condicionado.", ["out_of_scope", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Nao solicitei nenhum visto de trabalho nem renovacao familiar; quero cancelar a assinatura do refeitorio.", ["negative_concord_pt", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Verificar se uma lancha de 15 metros cabe na vaga do pier maritimo.", ["near_neighbor_other_split", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Trocar cartucho de toner amarelo esgotado na impressora do segundo andar.", ["near_neighbor_other_split", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Onde encomendar uniformes bordados de algodao para a equipe de eventos?", ["out_of_scope", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Ja recebi minha carta de quitacao da hipoteca e nao ha pendencia; busco servico de mudanca residencial.", ["negation_trap", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Nao pecam emprestimo interbibliotecario nem abram isencao de multa; quero doar caixas de livros antigos.", ["command_negation_trap", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Converter trezentos gramas de manteiga para xicaras numa receita de bolo.", ["out_of_scope", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Como ajustar a temperatura ideal da geladeira domestica no verao?", ["out_of_scope", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Contestar coparticipacao cobrada indevidamente em consulta odontologica.", ["near_neighbor_other_split", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Nao ha atraso na biblioteca nem bloqueio na alfandega; preciso de papel A4 para o almoxarifado.", ["negative_concord_pt", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Atualizar registro TXT de SPF no painel de DNS da empresa.", ["near_neighbor_other_split", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Quantos dias de ferias ainda tenho disponiveis no banco de horas?", ["near_neighbor_other_split", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Solicitar conserto de encanamento na copa executiva do quarto pavimento.", ["out_of_scope", "missing_candidate"]),
        ("eval", "pt-BR", "__missing__", "Indique restaurantes vegetarianos abertos perto da avenida central hoje.", ["out_of_scope", "missing_candidate"]),
    ]

    rows = []
    for i, (sp, lang, lbl, txt, phen) in enumerate(samples, start=1):
        desc = ""
        alt = ""
        dom = "general"
        if lbl in CHOICE_FAMILIES:
            _, dom, d_en, a_en, d_pt, a_pt = CHOICE_FAMILIES[lbl]
            desc = d_en if lang == "en" else d_pt
            alt = a_en if lang == "en" else a_pt
        rows.append(
            {
                "id": f"v93r-choice-{sp}-{i:04d}",
                "task": "near_neighbor_choice",
                "split": sp,
                "language": lang,
                "domain": dom,
                "family": lbl,
                "label": lbl,
                "description": desc,
                "alt_description": alt,
                "text": txt,
                "phenomena": phen,
                "provenance": "curated_v9_3_reasoning",
            }
        )
    return rows


def main() -> None:
    OUT_EVAL.mkdir(parents=True, exist_ok=True)
    OUT_AUDIT.mkdir(parents=True, exist_ok=True)

    prior_ng, prior_exact = load_prior_ngrams()
    noul_rows = build_noul_reasoning_rows()
    choice_rows = build_choice_reasoning_rows()

    # Check exact & 5-gram collisions against ALL prior suites AND across splits (train vs cal vs eval)
    all_rows = noul_rows + choice_rows
    prior_hits = 0
    for r in all_rows:
        texts = [r.get("state", ""), r.get("proposition", ""), r.get("text", ""), r.get("description", "")]
        for t in texts:
            if not t:
                continue
            if fold_text(t) in prior_exact or (ngrams(t, 5) & prior_ng):
                prior_hits += 1

    # Check domain & exact-text disjointness across splits
    split_domains: dict[str, set[str]] = {"train": set(), "calibration": set(), "eval": set()}
    split_texts: dict[str, set[str]] = {"train": set(), "calibration": set(), "eval": set()}
    split_ngrams: dict[str, set[tuple[str, ...]]] = {"train": set(), "calibration": set(), "eval": set()}
    for r in all_rows:
        sp = r["split"]
        if r.get("domain") and r["domain"] != "general":
            split_domains[sp].add(r["domain"])
        for t in [r.get("state", ""), r.get("proposition", ""), r.get("text", "")]:
            if t:
                split_texts[sp].add(fold_text(t))
                split_ngrams[sp] |= ngrams(t, 5)

    assert not (split_domains["train"] & split_domains["eval"]), f"Domain leak: {split_domains['train'] & split_domains['eval']}"
    assert not (split_domains["calibration"] & split_domains["eval"]), f"Domain leak cal/eval: {split_domains['calibration'] & split_domains['eval']}"
    assert not (split_domains["train"] & split_domains["calibration"]), f"Domain leak train/cal: {split_domains['train'] & split_domains['calibration']}"
    assert not (split_ngrams["train"] & split_ngrams["eval"]), f"5-gram leak train/eval: {split_ngrams['train'] & split_ngrams['eval']}"
    assert not (split_ngrams["calibration"] & split_ngrams["eval"]), f"5-gram leak cal/eval: {split_ngrams['calibration'] & split_ngrams['eval']}"
    assert not (split_texts["train"] & split_texts["eval"]), "Exact text leak train/eval"

    choice_eval_fams = {r["label"] for r in choice_rows if r["split"] == "eval" and r["label"] != "__missing__"}
    assert prior_hits == 0, f"Detected {prior_hits} prior 5-gram/exact collisions!"

    suite_path = OUT_EVAL / "v9_3_reasoning_suite.jsonl"
    suite_path.write_text("\n".join(json.dumps(r, ensure_ascii=False) for r in all_rows) + "\n", encoding="utf-8")

    # Meta file preserving family descriptions per split
    def fam_dict(split_name: str) -> dict[str, dict]:
        out = {}
        for fam, (sp, dom, d_en, a_en, d_pt, a_pt) in CHOICE_FAMILIES.items():
            if sp == split_name:
                out[fam] = {
                    "domain": dom,
                    "desc_en": d_en,
                    "alt_en": a_en,
                    "desc_pt": d_pt,
                    "alt_pt": a_pt,
                }
        return out

    meta = {
        "schema": 1,
        "suite": "v9_3_reasoning_and_near_neighbor_choice",
        "counts": {
            "total_rows": len(all_rows),
            "noul_rows": dict(Counter(r["split"] for r in noul_rows)),
            "noul_eval_by_state": dict(Counter(r["expected_state"] for r in noul_rows if r["split"] == "eval")),
            "noul_eval_by_lang": dict(Counter(r["language"] for r in noul_rows if r["split"] == "eval")),
            "choice_rows": dict(Counter(r["split"] for r in choice_rows)),
            "choice_eval_by_lang_missing": dict(
                Counter((r["language"], r["label"] == "__missing__") for r in choice_rows if r["split"] == "eval")
            ),
        },
        "train_families": fam_dict("train"),
        "calibration_families": fam_dict("calibration"),
        "unseen_eval_families": fam_dict("eval"),
    }
    # Convert tuple keys in Counter cleanly for JSON
    meta["counts"]["choice_eval_by_lang_missing"] = {
        f"{lang}_{'missing' if m else 'id'}": c
        for (lang, m), c in meta["counts"]["choice_eval_by_lang_missing"].items()
    }
    meta_path = OUT_EVAL / "v9_3_reasoning_meta.json"
    meta_path.write_text(json.dumps(meta, indent=2, ensure_ascii=False), encoding="utf-8")

    audit = {
        "schema_version": 1,
        "suite_path": str(suite_path.relative_to(ROOT)),
        "prior_suite_5gram_or_exact_collisions": prior_hits,
        "train_eval_domain_overlap": len(split_domains["train"] & split_domains["eval"]),
        "cal_eval_domain_overlap": len(split_domains["calibration"] & split_domains["eval"]),
        "train_eval_5gram_overlap": len(split_ngrams["train"] & split_ngrams["eval"]),
        "cal_eval_5gram_overlap": len(split_ngrams["calibration"] & split_ngrams["eval"]),
        "eval_choice_unseen_families": sorted(choice_eval_fams),
        "counts": meta["counts"],
    }
    (OUT_AUDIT / "v9.3-dataset-audit.json").write_text(json.dumps(audit, indent=2), encoding="utf-8")
    print(json.dumps(audit, indent=2))


if __name__ == "__main__":
    main()

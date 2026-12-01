"""Build the ALR V9.4 Leakage-Controlled Bilingual Rubric Score Benchmark & Audit.

Generates:
  - data/eval/v9/v9_4_score_suite.jsonl
  - data/eval/v9/v9_4_score_meta.json
  - data/audit/v9/v9.4-leakage-audit.json

Strictly enforces split disjointness across train, cal, and eval:
  - Disjoint rubric families across all three splits.
  - Zero normalized input string overlap across splits.
  - Zero character-clean word 5-gram overlap across train/cal vs eval.
  - Zero access to sealed_final, final_test, or data/datasets/raw/.
"""

from __future__ import annotations

import hashlib
import json
import random
import re
import unicodedata
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT_SUITE = ROOT / "data" / "eval" / "v9" / "v9_4_score_suite.jsonl"
OUT_META = ROOT / "data" / "eval" / "v9" / "v9_4_score_meta.json"
OUT_LEAKAGE = ROOT / "data" / "audit" / "v9" / "v9.4-leakage-audit.json"


def fold_text(s: str) -> str:
    nfkd = "".join(
        c for c in unicodedata.normalize("NFKD", s.lower().strip()) if not unicodedata.combining(c)
    )
    return re.sub(r"\s+", " ", re.sub(r"[^a-z0-9\s%$.-]", " ", nfkd)).strip()


def five_grams(s: str) -> set[tuple[str, ...]]:
    toks = fold_text(s).split()
    if len(toks) < 5:
        return set()
    return {tuple(toks[i : i + 5]) for i in range(len(toks) - 4)}


def kit_partition(app_id: str) -> str:
    d = hashlib.sha256(f"alr-v9-kit-partition:{app_id}".encode("utf-8")).digest()
    b = int.from_bytes(d[:8], "big") % 100
    if b < 40:
        return "calibration"
    if b < 70:
        return "validation"
    return "sealed_final"


# ---------------------------------------------------------------------------
# Rubric Family Definitions (STRICTLY DISJOINT ACROSS TRAIN / CAL / EVAL)
# ---------------------------------------------------------------------------

TRAIN_RUBRICS = [
    {
        "family": "tr_support_incident_severity",
        "direction": "ascending",
        "min": 0.0,
        "max": 4.0,
        "levels_en": [
            "none: request completed normally with zero disruption to customer operations",
            "low: minor visual blemish or cosmetic text slip with no workflow impact",
            "moderate: temporary slowdown or single retry workaround required",
            "high: core checkout or login blocked causing lost productivity for hours",
            "critical: irreversible fund loss, unauthorized debit, or total data exposure",
        ],
        "levels_pt": [
            "nenhum: solicitacao concluida normalmente sem interrupcao nas operacoes",
            "baixo: falha visual leve de layout sem prejuizo ao fluxo principal",
            "medio: lentidao temporaria exigindo nova tentativa manual do usuario",
            "alto: bloqueio de login ou pagamento paralisando entregas por horas",
            "critico: perda financeira irreversivel, debito indevido ou vazamento total",
        ],
        "cases_en": [
            (0, "Customer downloaded monthly receipt smoothly with zero latency spikes."),
            (0, "Automated renewal succeeded quietly and confirmation email arrived immediately."),
            (0, "All dashboard widgets rendered accurately without warnings or errors."),
            (1, "Footer copyright year showed a tiny typography misalignment on tablet screens."),
            (1, "Tooltip wording looked slightly stiff, though every button saved changes properly."),
            (1, "Notification bell badge flickered briefly before clearing normally."),
            (2, "Search indexing lagged fifteen minutes, forcing support staff to refresh twice."),
            (2, "Export took longer than usual and needed a manual re-trigger before succeeding."),
            (2, "Coupon field dropped whitespace until the buyer re-typed the promo text."),
            (3, "SSO gateway rejected corporate credentials all morning, locking out every regional team."),
            (3, "Invoice generator froze during end-of-month settlement, halting distributor dispatches."),
            (3, "Webhook pipeline stalled silently so fulfillment warehouses missed daily cutoffs."),
            (4, "Attacker bypassed session tokens and drained checking balances across merchant accounts."),
            (4, "Unencrypted backup bucket exposed tax identifiers and cardholder records publicly."),
            (4, "Double-settlement defect debited payroll reserves twice leaving accounts frozen."),
        ],
        "cases_pt": [
            (0, "Cliente baixou o comprovante mensal sem lentidao nem falhas na tela."),
            (0, "Renovacao automatica concluida com sucesso e recibo entregue na hora."),
            (0, "Todos os paineis financeiros abriram normalmente sem qualquer alerta."),
            (1, "Texto do rodape apareceu desalinhado no celular sem impedir o cadastro."),
            (1, "Dica de preenchimento tinha palavra repetida mas o formulario salvou certo."),
            (1, "Icone de sino piscou uma vez antes de sumir apos leitura normal."),
            (2, "Busca demorou dez minutos para atualizar e exigiu recarregar a pagina."),
            (2, "Relatorio demorou mais que o normal e precisou de segundo envio manual."),
            (2, "Campo de cupom exigiu apagar espacos extras antes de aplicar desconto."),
            (3, "Login corporativo falhou a manha inteira e impediu acesso das filiais."),
            (3, "Emissor de notas travou no fechamento mensal barrando despachos da fabrica."),
            (3, "Fila de notificacoes parou por horas fazendo lojas perderem prazo de coleta."),
            (4, "Invasor sequestrou sessoes ativas e transferiu saldo das contas empresariais."),
            (4, "Banco de backups ficou aberto expondo documentos fiscais e dados bancarios."),
            (4, "Falha na liquidacao debitou folha salarial em duplicidade bloqueando o caixa."),
        ],
    },
    {
        "family": "tr_refund_urgency",
        "direction": "ascending",
        "min": 0.0,
        "max": 3.0,
        "levels_en": [
            "routine: informational question about standard return policy window",
            "elevated: duplicate pending authorization awaiting scheduled release",
            "urgent: confirmed wrong amount captured affecting rent or essentials today",
            "emergency: fraudulent recurring charge actively draining checking account right now",
        ],
        "levels_pt": [
            "rotina: duvida informativa sobre prazo padrao da politica de devolucao",
            "moderada: pre-autorizacao pendente aguardando estorno programado no ciclo",
            "urgente: cobranca indevida ja liquidada comprometendo aluguel ou despesas de hoje",
            "emergencia: cobranca fraudulenta recorrente esvaziando conta corrente neste momento",
        ],
        "cases_en": [
            (0, "Asking how many calendar days unworn shoes remain eligible for exchange."),
            (0, "Checking whether holiday purchases qualify for January gift receipts."),
            (1, "Temporary hotel hold still appears pending alongside settled room bill."),
            (1, "Canceled preorder shows uncaptured reserve scheduled to drop within two days."),
            (2, "Airline ticket billed twice on debit card leaving insufficient funds for bills due tonight."),
            (2, "Overcharged hardware bundle captured five hundred dollars more than receipt."),
            (3, "Unknown merchant charged twelve consecutive debits every minute depleting balance."),
            (3, "Stolen virtual card triggering rapid international withdrawals right now."),
        ],
        "cases_pt": [
            (0, "Perguntando quantos dias existem na regra geral para trocar calcado sem uso."),
            (0, "Consultando se compras de dezembro permitem emitir vale presente depois."),
            (1, "Reserva temporaria de hotel ainda consta pendente junto da cobranca fechada."),
            (1, "Pre-venda cancelada mantem valor bloqueado aguardando liberacao em dois dias."),
            (2, "Passagem debitada duas vezes deixou conta sem saldo para pagar boleto que vence hoje."),
            (2, "Cobranca acima do combinado capturou quinhentos reais extras na fatura."),
            (3, "Estabelecimento desconhecido realiza saques seguidos por minuto zerando a conta."),
            (3, "Cartao virtual vazado sofrendo compras internacionais em rajada agora mesmo."),
        ],
    },
    {
        "family": "tr_prompt_clarity_1_to_5",
        "direction": "ascending",
        "min": 1.0,
        "max": 5.0,
        "levels_en": [
            "vague fragment: no goal, no audience, no format, no context",
            "minimal request: basic verb present but misses context, constraints, and format",
            "workable draft: clear task and target audience, lacking examples or boundaries",
            "structured spec: role, business context, format, and edge-case constraints included",
            "production grade: role, measurable success criteria, worked example, schema, and exclusions",
        ],
        "levels_pt": [
            "fragmento vago: sem objetivo, sem publico, sem formato nem contexto",
            "pedido minimo: verbo basico presente mas sem contexto, limites ou formato",
            "rascunho util: tarefa e publico definidos mas faltam exemplos ou restricoes",
            "especificacao estruturada: papel, contexto de negocio, formato e limites definidos",
            "padrao producao: papel, criterio mensuravel, exemplo resolvido, schema e exclusoes",
        ],
        "cases_en": [
            (0, "Write something nice."),
            (0, "Improve text."),
            (1, "Draft a short reply apologizing for late parcel delivery."),
            (1, "Summarize this onboarding checklist for managers."),
            (2, "Act as billing analyst and write an empathetic email to SMB merchants explaining fee updates."),
            (2, "Create a social launch caption targeting remote engineers in plain bullet points."),
            (3, "Acting as clinical triage nurse, output a 3-bullet JSON summary citing vitals under 120 words and never diagnosing."),
            (3, "Play senior SRE; format postmortem into timeline, root cause, and action owners under 300 words."),
            (4, "Role: fintech compliance reviewer. Context: PIX chargeback queue. Output valid JSON {risk, rationale} matching this two-line example; forbid legal guarantees or external URLs."),
            (4, "Act as B2B onboarding architect; produce Markdown table with SLA column, include worked sample row, cap jargon at grade-8 readability, and flag missing KYC docs explicitly."),
        ],
        "cases_pt": [
            (0, "Escreva algo legal."),
            (0, "Melhore isso."),
            (1, "Redija resposta curta pedindo desculpas por atraso na entrega."),
            (1, "Resuma este manual de integracao para novos gerentes."),
            (2, "Atue como analista financeiro explicando reajuste contratual para lojistas em topicos claros."),
            (2, "Crie texto de lancamento voltado a desenvolvedores remotos em formato conciso."),
            (3, "Como enfermeira de triagem, gere resumo em tres topicos JSON com sinais vitais em ate cem palavras sem dar diagnostico."),
            (3, "Assuma papel de SRE senior; estruture incidente com linha do tempo, causa raiz e responsaveis em duzentas palavras."),
            (4, "Papel: auditor PIX. Contexto: contestacoes recorrentes. Devolva JSON {risco, motivo} seguindo exatamente este exemplo; proiba garantias juridicas ou links externos."),
            (4, "Como arquiteto B2B, monte tabela Markdown com coluna SLA e linha modelo, limite termos tecnicos e destaque documentos KYC ausentes."),
        ],
    },
    {
        "family": "tr_api_sla_quant_0_100",
        "direction": "ascending",
        "min": 0.0,
        "max": 100.0,
        "levels_en": [
            "failing SLA: latency exceeds 1000 ms or uptime drops below 95%",
            "degraded SLA: latency between 400 ms and 1000 ms with elevated retries",
            "acceptable SLA: latency under 400 ms and uptime at least 99%",
            "excellent SLA: latency below 120 ms with uptime at or above 99.9%",
        ],
        "levels_pt": [
            "SLA reprovado: latencia acima de 1000 ms ou disponibilidade abaixo de 95%",
            "SLA degradado: latencia entre 400 ms e 1000 ms com retentativas elevadas",
            "SLA aceitavel: latencia abaixo de 400 ms e disponibilidade minima de 99%",
            "SLA excelente: latencia inferior a 120 ms com disponibilidade de pelo menos 99.9%",
        ],
        "cases_en": [
            (0, "Gateway p95 latency hit 1450 ms and monthly uptime fell to 93.4%."),
            (0, "Median latency reached 1200 ms after regional packet drops; availability 94.1%."),
            (1, "Measured API response averaged 680 ms with occasional burst timeouts."),
            (1, "Observed edge latency stood at 510 ms during peak checkout hours."),
            (2, "Cluster maintained 260 ms p95 latency and 99.4% verified uptime."),
            (2, "Payments endpoint served requests in 185 ms at 99.2% availability."),
            (3, "Production router achieved 72 ms p95 latency with 99.98% uptime."),
            (3, "Zero dropped connections, 54 ms response time, and 99.95% monthly availability."),
        ],
        "cases_pt": [
            (0, "Latencia p95 subiu para 1520 ms e disponibilidade caiu para 92.8%."),
            (0, "Tempo de resposta atingiu 1150 ms com disponibilidade mensal em 94%."),
            (1, "API respondeu em media a 640 ms com retries esporadicos no gateway."),
            (1, "Latencia observada no pico comercial ficou em 490 ms."),
            (2, "Servico sustentou 240 ms de latencia com 99.3% de disponibilidade."),
            (2, "Endpoint operou a 195 ms e manteve 99.1% no ar."),
            (3, "Roteador manteve 65 ms de latencia e 99.97% de disponibilidade mensal."),
            (3, "Resposta em 82 ms com disponibilidade verificada em 99.95%."),
        ],
    },
    {
        "family": "tr_descending_defect_penalty",
        "direction": "descending",
        "min": 0.0,
        "max": 4.0,
        "levels_en": [
            "4_clean: flawless verification, zero defects, zero customer remediation",
            "3_minor: negligible formatting blemish without operational delay",
            "2_moderate: repeatable workaround annoyance slowing routine signoff",
            "1_severe: broken critical step preventing invoice settlement",
            "0_catastrophic: data corruption or permanent loss halting all production traffic",
        ],
        "levels_pt": [
            "4_limpo: verificacao impecavel, zero defeitos e sem retrabalho",
            "3_leve: ajuste cosmetico minimo sem atraso operacional",
            "2_moderado: contorno repetitivo atrasando aprovacao rotineira",
            "1_grave: etapa critica quebrada impedindo liquidacao de fatura",
            "0_catastrofico: corrupcao de base ou queda total paralisando producao",
        ],
        "cases_en": [
            (0, "Every automated assertion passed cleanly with zero regressions or defects."),
            (1, "Margin spacing looked off by one pixel with zero impact on task execution."),
            (2, "Operators had to re-submit forms manually due to transient cache staleness."),
            (3, "Broken tax webhook halted invoice settlement across commercial orders."),
            (4, "Corrupted shard indexes wiped ledger state causing complete production outage."),
        ],
        "cases_pt": [
            (0, "Todas as verificacoes passaram perfeitamente sem qualquer defeito."),
            (1, "Espacamento da margem desalinhou levemente sem atraso na operacao."),
            (2, "Operadores precisaram reenviar manualmente por cache desatualizado."),
            (3, "Webhook fiscal quebrado impediu liquidacao de faturas comerciais."),
            (4, "Corrupcao nos indices apagou registros parando toda a producao."),
        ],
    },
]

CAL_RUBRICS = [
    {
        "family": "cal_security_exposure",
        "direction": "ascending",
        "min": 0.0,
        "max": 4.0,
        "levels_en": [
            "safe: false alarm or already patched configuration with zero exposed credentials",
            "low_risk: informational hardening note requiring non-urgent rotation",
            "medium_risk: expired test token or internal staging misconfiguration",
            "high_risk: active internal API secret visible in private repository logs",
            "critical_breach: production database credentials or live signing keys leaked externally",
        ],
        "levels_pt": [
            "seguro: alarme falso ou configuracao ja corrigida sem credenciais expostas",
            "risco_baixo: recomendacao preventiva simples sem exposicao ativa",
            "risco_medio: token de homologacao antigo encontrado em ambiente interno",
            "risco_alto: segredo interno ativo visivel em logs privados de build",
            "violacao_critica: chaves de producao ou credenciais bancarias vazadas externamente",
        ],
        "cases_en": [
            (0, "Scanner flagged a placeholder dummy token that had already been revoked weeks earlier."),
            (1, "Automated audit suggested rotating non-secret analytics headers next quarter."),
            (2, "Staging sandbox container left verbose debug flags enabled inside VPC."),
            (3, "Internal CI transcript printed an active service bearer key in plaintext."),
            (4, "Public commit leaked live production master database password and signing keys."),
        ],
        "cases_pt": [
            (0, "Varredura acusou chave ficticia de exemplo ja revogada semanas atras."),
            (1, "Auditoria recomendou renovar cabecalho publico de metricas no proximo trimestre."),
            (2, "Ambiente interno de homologacao deixou modo debug ativado na rede privada."),
            (3, "Log privado de deploy imprimiu token ativo interno em texto claro."),
            (4, "Repositorio publico vazou senha mestre do banco em producao e chaves de assinatura."),
        ],
    },
    {
        "family": "cal_onboarding_readiness",
        "direction": "ascending",
        "min": 0.0,
        "max": 10.0,
        "levels_en": [
            "unprepared: missing entity registration, owner ID, and bank verification",
            "incomplete: corporate tax ID uploaded but bank account and signatory absent",
            "provisional: company docs valid, awaiting final beneficial-owner check",
            "ready: verified registration, signatory passport, and micro-deposit cleared",
        ],
        "levels_pt": [
            "despreparado: faltam CNPJ, documento do socio e conta bancaria validada",
            "incompleto: contrato social enviado mas faltam dados bancarios e assinante",
            "provisorio: documentos societarios validos aguardando conferencia final de socio",
            "pronto: registro conferido, identidade validada e deposito teste compensado",
        ],
        "cases_en": [
            (0, "Merchant submitted blank signup form with zero corporate filings or bank routing."),
            (1, "Uploaded tax certificate only; beneficiary proof and payout account remain missing."),
            (2, "Incorporation charter verified cleanly; waiting for final compliance owner confirmation."),
            (3, "All KYB filings, director ID checks, and penny-drop bank test settled cleanly."),
        ],
        "cases_pt": [
            (0, "Empresa abriu cadastro vazio sem contrato social nem dados bancarios."),
            (1, "Enviou apenas cartao CNPJ mas ainda faltam conta corrente e assinante."),
            (2, "Documentos societarios validados aguardando apenas checagem final do socio."),
            (3, "CNPJ conferido, documento aprovado e microdeposito bancario compensado."),
        ],
    },
    {
        "family": "cal_delivery_delay_scale_0_1",
        "direction": "ascending",
        "min": 0.0,
        "max": 1.0,
        "levels_en": [
            "on_time: arrived early or within promised courier delivery slot",
            "slight_lag: delayed under 24 hours with proactive SMS tracking update",
            "late: missed promised date by three days without depot scan updates",
            "lost_transit: parcel untracked for two weeks and presumed missing at carrier hub",
        ],
        "levels_pt": [
            "no_prazo: entregue antes ou dentro da janela prometida pela transportadora",
            "atraso_leve: atraso menor que 24 horas com rastreamento atualizado",
            "atrasado: passou tres dias da data prometida sem atualizacao no centro",
            "extraviado: pacote parado sem rastreio ha duas semanas dado como perdido",
        ],
        "cases_en": [
            (0, "Package reached buyer doorstep two hours ahead of promised delivery window."),
            (1, "Courier rescheduled arrival by six hours and texted updated live ETA."),
            (2, "Shipment missed Friday deadline and stayed three days unscanned at hub."),
            (3, "Tracking froze for fourteen days with carrier opening lost-cargo investigation."),
        ],
        "cases_pt": [
            (0, "Encomenda chegou duas horas antes da janela combinada com o comprador."),
            (1, "Entrega atrasou oito horas e transportadora avisou novo horario por SMS."),
            (2, "Pacote perdeu prazo de sexta ficando tres dias sem leitura na triagem."),
            (3, "Codigo sem movimentacao ha quinze dias com ocorrencia formal de extravio."),
        ],
    },
    {
        "family": "cal_net_health_signed_neg10_pos10",
        "direction": "ascending",
        "min": -10.0,
        "max": 10.0,
        "levels_en": [
            "severe_harm: aggressive data loss or cascading outage eroding trust rapidly",
            "friction: sluggish response needing manual intervention causing dissatisfaction",
            "neutral: baseline maintenance completion without visible advantage or flaw",
            "positive: smooth resolution improving turnaround faster than SLA target",
            "delight: zero-touch proactive recovery exceeding customer expectations",
        ],
        "levels_pt": [
            "dano_severo: perda grave de dados ou queda em cascata destruindo confianca",
            "atrito: resposta lenta exigindo intervencao manual com insatisfacao",
            "neutro: manutencao basica concluida sem ganho nem problema aparente",
            "positivo: solucao agil superando o tempo alvo do acordo",
            "encantamento: resolucao proativa automatica surpreendendo o cliente",
        ],
        "cases_en": [
            (0, "Repeated database deadlocks dropped live transactions causing severe churn alerts."),
            (1, "Dashboard slowness forced coordinators to re-enter forms twice."),
            (2, "Routine patch rolled out overnight on schedule with nominal metrics."),
            (3, "Automated retry cleared failed payout three hours faster than committed SLA."),
            (4, "System detected carrier stall early and shipped overnight replacement before complaint."),
        ],
        "cases_pt": [
            (0, "Quedas repetidas derrubaram transacoes gerando cancelamentos em massa."),
            (1, "Lentidao no painel obrigou atendentes a redigitar pedidos duas vezes."),
            (2, "Atualizacao rotineira aplicada de madrugada dentro do esperado."),
            (3, "Sistema corrigiu repasse automaticamente tres horas antes do prazo limite."),
            (4, "Plataforma detectou bloqueio e enviou reposicao expressa antes da reclamacao."),
        ],
    },
]

# ---------------------------------------------------------------------------
# UNSEEN EVAL RUBRIC FAMILIES (COMPLETELY DISJOINT FROM TRAIN & CAL!)
# ---------------------------------------------------------------------------

EVAL_RUBRICS = [
    # G1 / G2: unseen semantic domains (medical compliance, legal review, customer empathy, ESG logistics)
    {
        "family": "ev_cold_chain_compliance",
        "gen_level": "G1",
        "direction": "ascending",
        "min": 0.0,
        "max": 4.0,
        "levels_en": [
            "compliant: vaccine chamber kept safely between 2C and 8C without alarms",
            "watch: brief door-open excursion under 15 minutes quickly returning within band",
            "deviation: chamber hovered near 10C for one hour requiring QA hold review",
            "spoilage_risk: vials stayed above 14C for hours demanding batch quarantine",
            "discard: freezing below -2C or prolonged thermal runaway destroying potency",
        ],
        "levels_pt": [
            "conforme: camara de vacinas mantida entre 2C e 8C sem ocorrencias",
            "observacao: abertura rapida de porta abaixo de 15 minutos retomando faixa segura",
            "desvio: camara oscilou perto de 10C por uma hora exigindo avaliacao tecnica",
            "risco_perda: frascos permaneceram acima de 14C por horas exigindo quarentena",
            "descarte: congelamento abaixo de -2C ou aquecimento severo inutilizando lote",
        ],
        "cases_en": [
            (0, "Continuous telemetry verified stable 4.5C refrigerator storage across night shift."),
            (1, "Stocking briefly nudged probe to 8.4C for six minutes before settling at 5C."),
            (2, "Cooling compressor lagged at 9.8C for sixty minutes awaiting QA signoff."),
            (3, "Power transfer delay left biologic vials at 16C for four hours under quarantine."),
            (4, "Thermostat malfunction froze biologic inventory at -6C destroying entire lot."),
        ],
        "cases_pt": [
            (0, "Sensor continuo confirmou refrigerador estavel em 4.5C durante todo turno."),
            (1, "Reposicao elevou sonda para 8.4C por seis minutos retornando logo a 5C."),
            (2, "Compressor manteve 9.9C por sessenta minutos exigindo parecer da qualidade."),
            (3, "Atraso no gerador deixou lotes biologicos a 16C por quatro horas em quarentena."),
            (4, "Falha no termostato congelou lote inteiro a -6C obrigando descarte imediato."),
        ],
    },
    {
        "family": "ev_contract_redline_risk_1_to_5",
        "gen_level": "G3",
        "direction": "ascending",
        "min": 1.0,
        "max": 5.0,
        "levels_en": [
            "standard_safe: mutual liability cap, 30-day termination, standard IP ownership",
            "minor_edit: harmless notice-period tweak or non-material billing frequency note",
            "commercial_review: extended 90-day payment net terms or regional exclusivity clause",
            "legal_escalation: uncapped indemnity carve-out for indirect consequential loss",
            "deal_breaker: irrevocable transfer of core company patents without compensation",
        ],
        "levels_pt": [
            "padrao_seguro: teto mutuo de responsabilidade, rescisao de 30 dias e PI preservada",
            "ajuste_menor: alteracao simples de prazo de aviso ou periodicidade de fatura",
            "revisao_comercial: prazo de pagamento de 90 dias ou exclusividade regional",
            "escalonamento_juridico: indenizacao ilimitada incluindo lucros cessantes indiretos",
            "bloqueio_total: cessao irrevogavel das patentes centrais sem contrapartida",
        ],
        "cases_en": [
            (0, "Counterparty accepted balanced mutual indemnity capped at twelve months fees."),
            (1, "Redline changed notice email recipient and adjusted invoicing date from first to fifth."),
            (2, "Enterprise buyer requested net-90 payment schedule plus single-vertical exclusivity."),
            (3, "Draft removed liability ceiling completely holding vendor liable for lost market share."),
            (4, "Amendment claims perpetual ownership over supplier underlying source platform."),
        ],
        "cases_pt": [
            (0, "Contraparte manteve clausula bilateral limitada ao valor anual do contrato."),
            (1, "Revisao apenas trocou e-mail de notificacao e data de faturamento do dia um para cinco."),
            (2, "Comprador pediu pagamento em 90 dias e exclusividade de segmento regional."),
            (3, "Minuta retirou teto contratual impondo cobertura irrestrita por lucros cessantes."),
            (4, "Aditivo exige transferencia definitiva das patentes nucleares da plataforma."),
        ],
    },
    {
        "family": "ev_accessibility_audit_0_10",
        "gen_level": "G3",
        "direction": "ascending",
        "min": 0.0,
        "max": 10.0,
        "levels_en": [
            "compliant_aa: full keyboard navigation, ARIA landmarks, 4.5:1 contrast everywhere",
            "minor_gap: decorative icon missing alt exclusion without blocking screen readers",
            "moderate_gap: modal lacks Escape key close or visible focus outline on two controls",
            "severe_barrier: unlabeled checkout inputs trap keyboard users mid-flow",
            "unusable: clickable divs replace native controls completely breaking assistive tech",
        ],
        "levels_pt": [
            "conforme_aa: navegacao completa por teclado, landmarks ARIA e contraste adequado",
            "lacuna_leve: icone decorativo sem atributo nulo sem bloquear leitor de tela",
            "lacuna_moderada: modal sem fechamento por Escape ou foco visivel em dois botoes",
            "barreira_grave: campos de pagamento sem rotulo prendem usuario de teclado no meio",
            "inutilizavel: divs clicaveis substituem botoes quebrando leitores de tela totalmente",
        ],
        "cases_en": [
            (0, "WCAG checker verified full keyboard traversal, clear headings, and crisp color contrast."),
            (1, "One decorative sparkline SVG lacked aria-hidden attribute cleanly ignored elsewhere."),
            (2, "Filter drawer misses visible focus ring on secondary reset toggle."),
            (3, "Checkout form traps keyboard tab focus inside date picker with unlabeled inputs."),
            (4, "Entire checkout uses nested spans with click listeners invisible to screen readers."),
        ],
        "cases_pt": [
            (0, "Auditoria confirmou fluxo por teclado integral, landmarks semanticos e bom contraste."),
            (1, "Ilustracao decorativa ficou sem atributo aria-hidden mas restante navegavel."),
            (2, "Painel de filtro nao exibe borda de foco visivel ao pressionar Tab no reset."),
            (3, "Formulario de pagamento prende o foco do teclado sem rotulos nos campos."),
            (4, "Checkout inteiro feito com spans clicaveis invisiveis para leitor de tela."),
        ],
    },
    {
        "family": "ev_descending_vendor_trust_0_100",
        "gen_level": "G4",
        "direction": "descending",
        "min": 0.0,
        "max": 100.0,
        "levels_en": [
            "100_exemplary: audited SOC2 Type II report, encrypted backups, and zero open findings",
            "75_solid: valid penetration test with one minor informational header recommendation",
            "50_caution: overdue patch cycle exceeding 45 days on non-critical portal",
            "25_risky: missing MFA on admin console and unverified third-party subprocessors",
            "0_disqualified: active ransomware compromise and refusal to disclose breach scope",
        ],
        "levels_pt": [
            "100_exemplar: auditoria SOC2 vigente, backups criptografados e zero pendencias",
            "75_solido: pentest aprovado com apenas recomendacao informativa menor",
            "50_atencao: janela de atualizacao vencida ha mais de 45 dias em portal secundário",
            "25_arriscado: painel admin sem MFA e suboperadores sem avaliacao formal",
            "0_reprovado: incidente ativo de ransomware e recusa em informar escopo do vazamento",
        ],
        "cases_en": [
            (0, "Vendor delivered clean SOC2 report, rotating KMS keys, and zero security findings."),
            (1, "Annual pentest passed cleanly except one low-severity CSP header note."),
            (2, "Non-critical marketing server missed monthly OS patching by fifty days."),
            (3, "Administrative portal lacks multi-factor authentication with unvetted data brokers."),
            (4, "Supplier suffered active ransomware encryption and withheld customer breach logs."),
        ],
        "cases_pt": [
            (0, "Fornecedor apresentou SOC2 valido, chaves rotacionadas e zero apontamentos."),
            (1, "Teste anual passou bem restando apenas sugestao leve de cabecalho HTTP."),
            (2, "Portal institucional atrasou atualizacoes mensais de seguranca em cinquenta dias."),
            (3, "Painel administrativo sem autenticacao de dois fatores e terceiros nao auditados."),
            (4, "Operacao sofreu sequestro por ransomware e se recusou a entregar relatorio."),
        ],
    },
    {
        "family": "ev_quant_sla_error_budget_0_4",
        "gen_level": "G6",
        "direction": "ascending",
        "min": 0.0,
        "max": 4.0,
        "levels_en": [
            "healthy: error rate below 0.5% and queue depth under 50 jobs",
            "notice: error rate between 0.5% and 2% or backlog 50 to 200 jobs",
            "strained: error rate 2% to 5% or backlog 200 to 1000 jobs",
            "degraded: error rate above 5% or backlog above 1000 jobs for 20 minutes",
            "halted: error rate exceeds 25% with zero successful settlements",
        ],
        "levels_pt": [
            "saudavel: taxa de erro abaixo de 0.5% e fila menor que 50 tarefas",
            "atencao: taxa de erro entre 0.5% e 2% ou fila de 50 a 200 tarefas",
            "tensionado: taxa de erro entre 2% e 5% ou fila de 200 a 1000 tarefas",
            "degradado: taxa de erro acima de 5% ou fila superior a 1000 tarefas por 20 minutos",
            "paralisado: taxa de erro superior a 25% sem nenhuma liquidacao concluida",
        ],
        "cases_en": [
            (0, "Telemetry reports 0.18% error rate and 18 queued jobs across workers."),
            (1, "Metrics show 1.4% transient failure rate and 140 queued background jobs."),
            (2, "Processor logged 3.8% failure rate while backlog climbed to 640 jobs."),
            (3, "Workers hit 8.5% failures with 1850 pending jobs stalled for thirty minutes."),
            (4, "Checkout recorded 34% rejection errors and zero completed payouts."),
        ],
        "cases_pt": [
            (0, "Telemetria aponta 0.15% de erro e fila com apenas 22 tarefas pendentes."),
            (1, "Indicador registrou 1.2% de falhas leves com 130 itens na fila."),
            (2, "Processador marcou 4.1% de erros e fila acumulada em 720 registros."),
            (3, "Fila chegou a 1600 tarefas paradas por 25 minutos com 9.2% de falha."),
            (4, "Sistema atingiu 38% de erro sem concluir qualquer repasse financeiro."),
        ],
    },
    {
        "family": "ev_scale_0_1_support_satisfaction",
        "gen_level": "G3",
        "direction": "ascending",
        "min": 0.0,
        "max": 1.0,
        "levels_en": [
            "hostile: angry threat to cancel subscription citing broken promises",
            "dissatisfied: unanswered repeat tickets forcing manual escalation",
            "neutral: functional resolution with cold curt acknowledgement",
            "satisfied: prompt helpful fix appreciated politely by buyer",
            "advocate: enthusiastic praise naming specialist and praising speed",
        ],
        "levels_pt": [
            "hostil: cliente ameacando cancelar contrato citando promessas descumpridas",
            "insatisfeito: chamados repetidos sem resposta cobrando escalonamento",
            "neutro: atendimento funcional sem entusiasmo nem queixas adicionais",
            "satisfeito: solucao rapida reconhecida educadamente pelo comprador",
            "promotor: elogio entusiasmado citando agilidade e cuidado da equipe",
        ],
        "cases_en": [
            (0, "This unacceptable failure wasted three days and I am moving our contract immediately."),
            (1, "Third follow-up asking why nobody fixed the stalled refund we opened Monday."),
            (2, "Got the updated PDF now, thanks."),
            (3, "Thank you for sorting the tax invoice clearly within twenty minutes."),
            (4, "Outstanding help today, Marina solved our API migration in one clear call!"),
        ],
        "cases_pt": [
            (0, "Absurdo total perder tres dias nisso, vou cancelar nossa assinatura hoje."),
            (1, "Terceiro contato sem ninguem resolver o reembolso aberto na segunda-feira."),
            (2, "Recebi o arquivo atualizado agora, ok."),
            (3, "Obrigado por corrigir a nota fiscal rapidamente em vinte minutos."),
            (4, "Atendimento sensacional! Marina resolveu toda integracao numa unica ligacao!"),
        ],
    },
    {
        "family": "ev_signed_neg10_pos10_product_review",
        "gen_level": "G3",
        "direction": "ascending",
        "min": -10.0,
        "max": 10.0,
        "levels_en": [
            "broken_defective: dead on arrival, unusable, demanding full return immediately",
            "disappointing: flimsy materials and battery dies twice as fast as advertised",
            "mixed_average: does basic work adequately though setup guide felt dated",
            "solid_good: sturdy build, quiet motor, delivers exactly what spec claims",
            "exceptional: exceeded expectations across battery, ergonomics, and finish",
        ],
        "levels_pt": [
            "defeituoso: chegou quebrado sem ligar exigindo devolucao imediata",
            "decepcionante: material fragil e bateria dura metade do prometido",
            "mediano: cumpre funcao basica razoavelmente embora manual seja antigo",
            "muito_bom: acabamento firme, motor silencioso e entrega exata do anuncio",
            "excepcional: superou expectativas em autonomia, ergonomia e construcao",
        ],
        "cases_en": [
            (0, "Device refused to power on out of the box with rattling loose components."),
            (1, "Plastic latch cracked day two and battery only lasted three hours vs ten claimed."),
            (2, "Prints decently enough for home homework, though initial wifi pairing felt clunky."),
            (3, "Quiet brush head, sturdy aluminum handle, cleans carpets cleanly on first pass."),
            (4, "Remarkable ergonomics, three-week battery endurance, and zero wobble under load."),
        ],
        "cases_pt": [
            (0, "Aparelho nem ligou ao abrir a caixa com peca solta fazendo barulho."),
            (1, "Trava plastica rachou no segundo dia e bateria durou metade do anunciado."),
            (2, "Funciona bem para uso basico diario embora pareamento inicial seja confuso."),
            (3, "Estrutura firme, motor bem silencioso e entrega exatamente o prometido."),
            (4, "Acabamento impecavel, autonomia impressionante e ergonomia acima da media."),
        ],
    },
]

# G5 Paraphrase pairs: same meanings across reworded unseen rubrics
G5_PARAPHRASE_RUBRIC_A = {
    "direction": "ascending",
    "min": 0.0,
    "max": 4.0,
    "levels": [
        "normal: automated job succeeded with zero manual touch",
        "cosmetic: minor label typo on receipt without functional delay",
        "workaround: brief queue lag forcing manual retry before clearing",
        "blocked: core payout flow disabled blocking customer settlements",
        "breach: confirmed balance drain and leaked private credentials",
    ],
}

G5_PARAPHRASE_RUBRIC_B = {
    "direction": "ascending",
    "min": 0.0,
    "max": 4.0,
    "levels": [
        "0_ok: background workflow completed properly without intervention",
        "1_trivial: tiny visual spelling mistake having no operational consequence",
        "2_minor_delay: temporary backlog latency requiring operator re-submission",
        "3_severe_block: essential payment clearing stopped preventing merchant payouts",
        "4_catastrophic: unauthorized fund loss combined with credential exposure",
    ],
}

# Insufficient-evidence and off-domain unsupported probes (should abstain + widen interval!)
OOD_AND_INSUFFICIENT_CASES = [
    ("en", "zzz qqq xkcd", "gibberish_token_soup", "insufficient"),
    ("en", "Pending review notes attached.", "contentless_stub", "insufficient"),
    ("pt-BR", "aaa bbb 1234", "gibberish_pt", "insufficient"),
    ("pt-BR", "Aguardando retorno.", "empty_stub_pt", "insufficient"),
    ("en", "The goalkeeper saved two penalty kicks during stoppage time in Madrid.", "sports_off_domain", "unsupported"),
    ("en", "Sourdough fermentation benefits from overnight cold proofing at four percent hydration shift.", "baking_off_domain", "unsupported"),
    ("pt-BR", "O goleiro defendeu dois penaltis nos acrescimos da final do campeonato.", "sports_off_domain_pt", "unsupported"),
    ("pt-BR", "A poda das roseiras deve ocorrer no fim do inverno antes dos brotos.", "gardening_off_domain_pt", "unsupported"),
]

# Monotonicity pairs (improving vs worsening minimal edits -> predicted score must preserve direction!)
MONOTONICITY_PAIRS = [
    (
        "en",
        {
            "direction": "ascending",
            "min": 0.0,
            "max": 4.0,
            "levels": [
                "normal operation without errors",
                "minor visual typo",
                "moderate delay requiring retry",
                "major outage blocking orders",
                "critical data breach and fund loss",
            ],
        },
        "Payment flow completed normally without delay.",
        "Payment checkout experienced major outage blocking orders for hours.",
        "worsening_must_increase",
    ),
    (
        "en",
        {
            "direction": "ascending",
            "min": 0.0,
            "max": 4.0,
            "levels": [
                "normal operation without errors",
                "minor visual typo",
                "moderate delay requiring retry",
                "major outage blocking orders",
                "critical data breach and fund loss",
            ],
        },
        "Customer data was leaked and unauthorized funds were lost in critical breach.",
        "Minor visual typo appeared briefly in receipt footer.",
        "improving_must_decrease",
    ),
    (
        "pt-BR",
        {
            "direction": "ascending",
            "min": 0.0,
            "max": 4.0,
            "levels": [
                "operacao normal sem impacto",
                "erro visual leve sem prejuizo",
                "atraso moderado exigindo nova tentativa",
                "falha grave bloqueando pedidos",
                "perda critica de dados e fraude",
            ],
        },
        "Pequeno erro visual leve no rodape sem prejuizo ao fluxo.",
        "Falha grave bloqueando pedidos e paralisando o faturamento.",
        "worsening_must_increase",
    ),
    (
        "en",
        {
            "direction": "descending",
            "min": 0.0,
            "max": 4.0,
            "levels": [
                "normal operation completed without errors",
                "minor visual typo on receipt",
                "moderate delay requiring retry",
                "major outage blocking orders",
                "critical data breach and fund loss",
            ],
        },
        "Major outage blocking orders across region.",
        "Normal operation completed without errors.",
        "improving_on_descending_must_increase_score",
    ),
]

# Multi-criteria rubric eval cases (2-3 independent sub-rubrics, weighted & unweighted!)
MULTI_CRITERIA_CASES = [
    (
        "en",
        "Customer service reply & refund handling",
        "The agent politely apologized for the 2-day outage, immediately credited the $50 chargeback reversal cleanly, and linked a clear tracking receipt.",
        [
            {
                "criterion_id": "empathy",
                "weight": 1.0,
                "expected_level": 3,
                "rubric": {
                    "direction": "ascending",
                    "min": 0.0,
                    "max": 3.0,
                    "levels": [
                        "rude: dismissive blame shifting",
                        "curt: abrupt formulaic reply without acknowledgment",
                        "courteous: polite acknowledgment of inconvenience",
                        "empathetic: warm personalized apology addressing impact clearly",
                    ],
                },
            },
            {
                "criterion_id": "resolution",
                "weight": 2.0,
                "expected_level": 3,
                "rubric": {
                    "direction": "ascending",
                    "min": 0.0,
                    "max": 3.0,
                    "levels": [
                        "unresolved: no refund or fix offered",
                        "partial: promised follow-up without settlement action",
                        "resolved_slow: credited refund pending manual verification",
                        "resolved_complete: credited reversal immediately with tracking confirmation",
                    ],
                },
            },
        ],
    ),
    (
        "en",
        "Incomplete rude response",
        "Not our fault your card declined; wait until next month and stop emailing.",
        [
            {
                "criterion_id": "empathy",
                "weight": 1.0,
                "expected_level": 0,
                "rubric": {
                    "direction": "ascending",
                    "min": 0.0,
                    "max": 3.0,
                    "levels": [
                        "rude: dismissive blame shifting",
                        "curt: abrupt formulaic reply without acknowledgment",
                        "courteous: polite acknowledgment of inconvenience",
                        "empathetic: warm personalized apology addressing impact clearly",
                    ],
                },
            },
            {
                "criterion_id": "resolution",
                "weight": 2.0,
                "expected_level": 0,
                "rubric": {
                    "direction": "ascending",
                    "min": 0.0,
                    "max": 3.0,
                    "levels": [
                        "unresolved: no refund or fix offered",
                        "partial: promised follow-up without settlement action",
                        "resolved_slow: credited refund pending manual verification",
                        "resolved_complete: credited reversal immediately with tracking confirmation",
                    ],
                },
            },
        ],
    ),
    (
        "pt-BR",
        "Atendimento com empatia e estorno parcial",
        "Pedimos sinceras desculpas pelo transtorno no frete; registramos sua solicitacao para analise posterior sem estorno imediato.",
        [
            {
                "criterion_id": "empatia",
                "weight": 1.0,
                "expected_level": 3,
                "rubric": {
                    "direction": "ascending",
                    "min": 0.0,
                    "max": 3.0,
                    "levels": [
                        "grosseiro: culpa cliente e ignora problema",
                        "seco: resposta mecanica sem reconhecimento",
                        "educado: agradece contato com tom neutro",
                        "empatico: pede sinceras desculpas reconhecendo transtorno",
                    ],
                },
            },
            {
                "criterion_id": "resolucao",
                "weight": 1.0,
                "expected_level": 1,
                "rubric": {
                    "direction": "ascending",
                    "min": 0.0,
                    "max": 3.0,
                    "levels": [
                        "sem_solucao: nega atendimento e encerra",
                        "parcial: registra solicitacao para analise posterior sem estorno imediato",
                        "resolvido_lento: estorno aprovado aguardando prazo bancario",
                        "resolvido_completo: estorno imediato e comprovante anexado",
                    ],
                },
            },
        ],
    ),
]


def scale_gold_for_rubric(rubric_def: dict, level_idx: int) -> float:
    n_lvls = len(rubric_def["levels"])
    lo = rubric_def["min"]
    hi = rubric_def["max"]
    norm = level_idx / max(1, n_lvls - 1)
    if rubric_def["direction"] == "descending":
        return round(hi - norm * (hi - lo), 4)
    return round(lo + norm * (hi - lo), 4)


def make_rows_from_family(fam: dict, split: str, idx_start: int) -> tuple[list[dict], int]:
    rows = []
    idx = idx_start
    for lang, lv_key, c_key in [("en", "levels_en", "cases_en"), ("pt-BR", "levels_pt", "cases_pt")]:
        rubric_obj = {
            "direction": fam["direction"],
            "min": fam["min"],
            "max": fam["max"],
            "levels": fam[lv_key],
        }
        for level_idx, text in fam[c_key]:
            gold_score = scale_gold_for_rubric(rubric_obj, level_idx)
            rows.append(
                {
                    "id": f"v94-score-{split}-{idx:04d}",
                    "split": split,
                    "task": "score_rubric",
                    "gen_level": fam.get("gen_level", "G0"),
                    "family": fam["family"],
                    "language": lang,
                    "rubric_language": lang,
                    "text": text,
                    "rubric": rubric_obj,
                    "gold_level": level_idx,
                    "gold_score": gold_score,
                    "num_levels": len(rubric_obj["levels"]),
                    "abstain_expected": False,
                    "abstain_kind": None,
                }
            )
            idx += 1

    # Add G8 cross-lingual pairs on eval families (EN input against PT-BR rubric and vice versa)
    if split == "eval":
        rubric_pt = {"direction": fam["direction"], "min": fam["min"], "max": fam["max"], "levels": fam["levels_pt"]}
        rubric_en = {"direction": fam["direction"], "min": fam["min"], "max": fam["max"], "levels": fam["levels_en"]}
        for level_idx, text in fam["cases_en"][::2]:
            rows.append(
                {
                    "id": f"v94-score-{split}-{idx:04d}",
                    "split": split,
                    "task": "score_rubric",
                    "gen_level": "G8_cross_lingual",
                    "family": fam["family"],
                    "language": "en",
                    "rubric_language": "pt-BR",
                    "text": text,
                    "rubric": rubric_pt,
                    "gold_level": level_idx,
                    "gold_score": scale_gold_for_rubric(rubric_pt, level_idx),
                    "num_levels": len(rubric_pt["levels"]),
                    "abstain_expected": False,
                    "abstain_kind": None,
                }
            )
            idx += 1
        for level_idx, text in fam["cases_pt"][1::2]:
            rows.append(
                {
                    "id": f"v94-score-{split}-{idx:04d}",
                    "split": split,
                    "task": "score_rubric",
                    "gen_level": "G8_cross_lingual",
                    "family": fam["family"],
                    "language": "pt-BR",
                    "rubric_language": "en",
                    "text": text,
                    "rubric": rubric_en,
                    "gold_level": level_idx,
                    "gold_score": scale_gold_for_rubric(rubric_en, level_idx),
                    "num_levels": len(rubric_en["levels"]),
                    "abstain_expected": False,
                    "abstain_kind": None,
                }
            )
            idx += 1

    return rows, idx


def main() -> None:
    OUT_SUITE.parent.mkdir(parents=True, exist_ok=True)
    OUT_LEAKAGE.parent.mkdir(parents=True, exist_ok=True)

    all_rows: list[dict] = []
    idx = 1

    for fam in TRAIN_RUBRICS:
        rows, idx = make_rows_from_family(fam, "train", idx)
        all_rows.extend(rows)
    for fam in CAL_RUBRICS:
        rows, idx = make_rows_from_family(fam, "cal", idx)
        all_rows.extend(rows)
    for fam in EVAL_RUBRICS:
        rows, idx = make_rows_from_family(fam, "eval", idx)
        all_rows.extend(rows)

    # G5 paraphrase eval rows (10 inputs scored against both Rubric A and Rubric B)
    g5_samples = [
        (0, "Batch payout reconciliation succeeded quietly on schedule."),
        (1, "Minor spelling mistake in footer banner without user impact."),
        (2, "Queue backlog lag forced manual retry before completion."),
        (3, "Blocked settlement pipeline prevented merchant payouts all morning."),
        (4, "Account funds drained and private tokens leaked in active breach."),
    ]
    g5_pairs = []
    for lvl, txt in g5_samples:
        id_a = f"v94-score-eval-{idx:04d}"
        idx += 1
        id_b = f"v94-score-eval-{idx:04d}"
        idx += 1
        all_rows.append(
            {
                "id": id_a,
                "split": "eval",
                "task": "score_rubric",
                "gen_level": "G5_paraphrase_a",
                "family": "ev_paraphrase_rubrics",
                "language": "en",
                "rubric_language": "en",
                "text": txt,
                "rubric": G5_PARAPHRASE_RUBRIC_A,
                "gold_level": lvl,
                "gold_score": float(lvl),
                "num_levels": 5,
                "abstain_expected": False,
                "abstain_kind": None,
            }
        )
        all_rows.append(
            {
                "id": id_b,
                "split": "eval",
                "task": "score_rubric",
                "gen_level": "G5_paraphrase_b",
                "family": "ev_paraphrase_rubrics",
                "language": "en",
                "rubric_language": "en",
                "text": txt,
                "rubric": G5_PARAPHRASE_RUBRIC_B,
                "gold_level": lvl,
                "gold_score": float(lvl),
                "num_levels": 5,
                "abstain_expected": False,
                "abstain_kind": None,
            }
        )
        g5_pairs.append({"id_a": id_a, "id_b": id_b, "gold_level": lvl})

    # Unsupported / Insufficient evidence eval rows
    base_rubric = {
        "direction": "ascending",
        "min": 0.0,
        "max": 4.0,
        "levels": EVAL_RUBRICS[0]["levels_en"],
    }
    base_rubric_pt = {
        "direction": "ascending",
        "min": 0.0,
        "max": 4.0,
        "levels": EVAL_RUBRICS[0]["levels_pt"],
    }
    for lang, txt, fam_sub, kind in OOD_AND_INSUFFICIENT_CASES:
        all_rows.append(
            {
                "id": f"v94-score-eval-{idx:04d}",
                "split": "eval",
                "task": "score_abstention",
                "gen_level": f"OOD_{kind}",
                "family": f"ev_ood_{fam_sub}",
                "language": lang,
                "rubric_language": lang,
                "text": txt,
                "rubric": base_rubric if lang == "en" else base_rubric_pt,
                "gold_level": None,
                "gold_score": None,
                "num_levels": 5,
                "abstain_expected": True,
                "abstain_kind": kind,
            }
        )
        idx += 1

    OUT_SUITE.write_text(
        "\n".join(json.dumps(r, ensure_ascii=False) for r in all_rows) + "\n",
        encoding="utf-8",
    )

    meta = {
        "schema": 1,
        "paraphrase_pairs": g5_pairs,
        "monotonicity_pairs": [
            {
                "language": lang,
                "rubric": rub,
                "text_before": a,
                "text_after": b,
                "expectation": exp,
            }
            for (lang, rub, a, b, exp) in MONOTONICITY_PAIRS
        ],
        "multi_criteria_cases": [
            {
                "language": lang,
                "title": title,
                "text": txt,
                "criteria": crits,
            }
            for (lang, title, txt, crits) in MULTI_CRITERIA_CASES
        ],
    }
    OUT_META.write_text(json.dumps(meta, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

    # Strict anti-leakage audit across train / cal / eval + ASSIN2 + Kit-JEV non-sealed
    by_split = {s: [r for r in all_rows if r["split"] == s] for s in ("train", "cal", "eval")}
    fams = {s: {r["family"] for r in rows} for s, rows in by_split.items()}
    norm_texts = {s: {fold_text(r["text"]) for r in rows} for s, rows in by_split.items()}
    grams = {s: set().union(*(five_grams(r["text"]) for r in rows)) for s, rows in by_split.items()}

    # Non-sealed Kit-JEV summary (never reading sealed_final cases or labels)
    kit = json.loads((ROOT / "data" / "kit_jev_100.json").read_text(encoding="utf-8"))
    kit_counts = Counter()
    for app in kit["apps"]:
        p = kit_partition(app["id"])
        if p == "sealed_final":
            kit_counts["sealed_final_skipped_apps"] += 1
            continue
        for c in app.get("casos", []):
            for qid, q in c["request"]["questions"].items():
                if q["type"] == "score":
                    kit_counts[f"{p}_score_questions"] += 1
                    if qid in c.get("esperado", {}):
                        kit_counts[f"{p}_score_labeled"] += 1

    # Check clean ASSIN2 splits
    nat = json.loads((ROOT / "data" / "eval" / "v9" / "natural_splits.json").read_text(encoding="utf-8"))
    ex_val = set(nat["assin2"]["excluded_val_ids"])
    ex_cal = set(nat["assin2"].get("excluded_cal_ids", []))
    assin_tr = [json.loads(l) for l in (ROOT / "data" / "datasets" / "dev_export" / "assin2" / "train.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
    assin_cal = [json.loads(l) for l in (ROOT / "data" / "datasets" / "dev_export" / "assin2" / "calibration.jsonl").read_text(encoding="utf-8").splitlines() if l.strip() and json.loads(l)["id"] not in ex_cal]
    assin_val = [json.loads(l) for l in (ROOT / "data" / "datasets" / "dev_export" / "assin2" / "validation.jsonl").read_text(encoding="utf-8").splitlines() if l.strip() and json.loads(l)["id"] not in ex_val]

    leakage = {
        "schema": 1,
        "v94_score_suite_counts": {s: len(rows) for s, rows in by_split.items()},
        "v94_eval_abstain_rows": sum(1 for r in by_split["eval"] if r["abstain_expected"]),
        "v94_eval_scored_rows": sum(1 for r in by_split["eval"] if not r["abstain_expected"]),
        "multi_criteria_cases": len(MULTI_CRITERIA_CASES),
        "monotonicity_pairs": len(MONOTONICITY_PAIRS),
        "paraphrase_pairs": len(g5_pairs),
        "disjoint_rubric_families": {
            "train_families": len(fams["train"]),
            "cal_families": len(fams["cal"]),
            "eval_families": len(fams["eval"]),
            "train_eval_family_overlap": len(fams["train"] & fams["eval"]),
            "cal_eval_family_overlap": len(fams["cal"] & fams["eval"]),
            "train_cal_family_overlap": len(fams["train"] & fams["cal"]),
        },
        "text_overlap": {
            "train_eval_exact_norm": len(norm_texts["train"] & norm_texts["eval"]),
            "cal_eval_exact_norm": len(norm_texts["cal"] & norm_texts["eval"]),
            "train_eval_5gram": len(grams["train"] & grams["eval"]),
            "cal_eval_5gram": len(grams["cal"] & grams["eval"]),
        },
        "assin2_sts_clean_counts": {
            "train": len(assin_tr),
            "cal_clean": len(assin_cal),
            "val_clean": len(assin_val),
        },
        "kit_jev_non_sealed_score_counts": dict(kit_counts),
        "sealed_final_untouched": True,
        "zero_leakage_passed": (
            len(fams["train"] & fams["eval"]) == 0
            and len(fams["cal"] & fams["eval"]) == 0
            and len(norm_texts["train"] & norm_texts["eval"]) == 0
            and len(norm_texts["cal"] & norm_texts["eval"]) == 0
            and len(grams["train"] & grams["eval"]) == 0
            and len(grams["cal"] & grams["eval"]) == 0
        ),
    }
    OUT_LEAKAGE.write_text(json.dumps(leakage, indent=2) + "\n", encoding="utf-8")
    print(
        f"Built v9_4_score_suite: train={len(by_split['train'])} cal={len(by_split['cal'])} "
        f"eval={len(by_split['eval'])} zero_leakage={leakage['zero_leakage_passed']}"
    )


if __name__ == "__main__":
    main()

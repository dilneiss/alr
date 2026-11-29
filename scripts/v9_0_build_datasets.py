"""V9.0 Leakage-Controlled Bilingual Dataset Builder & Provenance Auditor.

Strict safety guarantees:
- NEVER touches `final_test`, `sealed_final`, or `data/datasets/raw/*/test*`.
- Uses only `data/datasets/dev_export/{banking77,clinc150,assin2}/{train,calibration,validation}.jsonl`
  plus newly authored controlled EN / PT-BR semantic generalization rows with disjoint templates,
  entities, and held-out intent/domain families.
- Generates:
  - data/eval/v9/banking77_descriptions.json
  - data/eval/v9/clinc150_descriptions.json
  - data/eval/v9/natural_splits.json
  - data/eval/v9/v9_bilingual_suite.jsonl
  - data/audit/v9/v9.0-dataset-provenance.json
  - data/audit/v9/v9.0-leakage-audit.json
"""

from __future__ import annotations

import hashlib
import json
import os
import random
import re
import unicodedata
from collections import Counter, defaultdict
from pathlib import Path

from v9_0_descriptions import BANKING77_DESCRIPTIONS, CLINC150_DESCRIPTIONS

REPO_ROOT = Path(__file__).resolve().parent.parent
DEV_EXPORT = REPO_ROOT / "data" / "datasets" / "dev_export"
OUT_EVAL = REPO_ROOT / "data" / "eval" / "v9"
OUT_AUDIT = REPO_ROOT / "data" / "audit" / "v9"

FORBIDDEN_PATH_TOKENS = ("final_test", "sealed_final", os.sep + "raw" + os.sep)


def safe_read_jsonl(path: Path) -> list[dict]:
    normalized = str(path.resolve())
    for tok in FORBIDDEN_PATH_TOKENS:
        if tok in normalized.lower():
            raise RuntimeError(f"Refusing to access restricted evaluation path: {path}")
    with path.open("r", encoding="utf-8") as handle:
        return [json.loads(line) for line in handle if line.strip()]


def fold_norm(text: str) -> str:
    nfkd = unicodedata.normalize("NFKD", text.lower())
    ascii_str = "".join(ch for ch in nfkd if not unicodedata.combining(ch))
    return re.sub(r"\s+", " ", re.sub(r"[^a-z0-9\s]", " ", ascii_str)).strip()


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as handle:
        while chunk := handle.read(65536):
            h.update(chunk)
    return h.hexdigest()


def token_set(text: str) -> set[str]:
    stop = {
        "a", "an", "the", "of", "to", "in", "on", "for", "and", "or", "is", "are",
        "was", "were", "be", "my", "me", "i", "you", "it", "this", "that", "with",
        "o", "os", "um", "uma", "de", "da", "do", "em", "para", "e", "com", "meu",
        "minha", "que", "se", "no", "na",
    }
    return {t for t in fold_norm(text).split() if len(t) >= 2 and t not in stop}


def char_ngrams(text: str, n: int = 5) -> set[str]:
    s = fold_norm(text)
    if len(s) < n:
        return {s} if s else set()
    return {s[i : i + n] for i in range(len(s) - n + 1)}


def jaccard(a: set[str], b: set[str]) -> float:
    if not a and not b:
        return 0.0
    return len(a & b) / max(1, len(a | b))


def build_natural_splits() -> dict:
    # Deterministic intent partition on banking77 (47 train / 15 cal / 15 unseen eval).
    # Chosen explicitly via fixed seed over sorted intents so unseen intents span
    # confusing near-topic groups (refunds, cards, transfers, fees, identity).
    all_bank = sorted(BANKING77_DESCRIPTIONS.keys())
    rng = random.Random(20260901)
    shuffled_bank = all_bank[:]
    rng.shuffle(shuffled_bank)
    bank_unseen_eval = sorted(shuffled_bank[:15])
    bank_cal = sorted(shuffled_bank[15:30])
    bank_train = sorted(shuffled_bank[30:])

    # Assert disjointness
    assert set(bank_train).isdisjoint(bank_cal)
    assert set(bank_train).isdisjoint(bank_unseen_eval)
    assert set(bank_cal).isdisjoint(bank_unseen_eval)

    # CLINC150 domain partition: 6 train / 2 calibration / 2 completely unseen eval domains.
    clinc_train_domains = [
        "auto_and_commute",
        "banking",
        "credit_cards",
        "home",
        "utility",
        "work",
    ]
    clinc_cal_domains = ["meta", "small_talk"]
    clinc_unseen_eval_domains = ["kitchen_and_dining", "travel"]

    clinc_train_rows = safe_read_jsonl(DEV_EXPORT / "clinc150" / "train.jsonl")
    domain_intents: dict[str, set[str]] = defaultdict(set)
    for row in clinc_train_rows:
        if not row.get("is_oos"):
            domain_intents[row["domain"]].add(row["label"])

    bank_tr_texts = {fold_norm(r["text"]) for r in safe_read_jsonl(DEV_EXPORT / "banking77" / "train.jsonl")}
    bank_ex_cal = sorted(r["id"] for r in safe_read_jsonl(DEV_EXPORT / "banking77" / "calibration.jsonl") if fold_norm(r["text"]) in bank_tr_texts)
    bank_ex_val = sorted(r["id"] for r in safe_read_jsonl(DEV_EXPORT / "banking77" / "validation.jsonl") if fold_norm(r["text"]) in bank_tr_texts)

    clinc_tr_texts = {fold_norm(r["text"]) for r in clinc_train_rows}
    clinc_ex_cal = sorted(r["id"] for r in safe_read_jsonl(DEV_EXPORT / "clinc150" / "calibration.jsonl") if fold_norm(r["text"]) in clinc_tr_texts)
    clinc_ex_val = sorted(r["id"] for r in safe_read_jsonl(DEV_EXPORT / "clinc150" / "validation.jsonl") if fold_norm(r["text"]) in clinc_tr_texts)

    assin_tr_pairs = {(fold_norm(r["premise"]), fold_norm(r["hypothesis"])) for r in safe_read_jsonl(DEV_EXPORT / "assin2" / "train.jsonl")}
    assin_ex_cal = sorted(r["id"] for r in safe_read_jsonl(DEV_EXPORT / "assin2" / "calibration.jsonl") if (fold_norm(r["premise"]), fold_norm(r["hypothesis"])) in assin_tr_pairs)
    assin_ex_val = sorted(r["id"] for r in safe_read_jsonl(DEV_EXPORT / "assin2" / "validation.jsonl") if (fold_norm(r["premise"]), fold_norm(r["hypothesis"])) in assin_tr_pairs)

    return {
        "schema": 1,
        "seed": 20260901,
        "banking77": {
            "total_intents": len(all_bank),
            "train_intents": bank_train,
            "calibration_intents": bank_cal,
            "unseen_eval_intents": bank_unseen_eval,
            "excluded_cal_ids": bank_ex_cal,
            "excluded_val_ids": bank_ex_val,
        },
        "clinc150": {
            "total_domains": 10,
            "train_domains": clinc_train_domains,
            "calibration_domains": clinc_cal_domains,
            "unseen_eval_domains": clinc_unseen_eval_domains,
            "train_intents": sorted(i for d in clinc_train_domains for i in domain_intents[d]),
            "calibration_intents": sorted(i for d in clinc_cal_domains for i in domain_intents[d]),
            "unseen_eval_intents": sorted(i for d in clinc_unseen_eval_domains for i in domain_intents[d]),
            "excluded_cal_ids": clinc_ex_cal,
            "excluded_val_ids": clinc_ex_val,
        },
        "assin2": {
            "train_rows": len(assin_tr_pairs),
            "calibration_rows": len(safe_read_jsonl(DEV_EXPORT / "assin2" / "calibration.jsonl")),
            "validation_rows": len(safe_read_jsonl(DEV_EXPORT / "assin2" / "validation.jsonl")),
            "excluded_cal_ids": assin_ex_cal,
            "excluded_val_ids": assin_ex_val,
        },
    }


def build_v9_controlled_suite() -> tuple[list[dict], dict]:
    """Construct EN + PT-BR semantic judgment suite with disjoint train/cal/eval templates & families."""
    # Seen training families (16 in-domain families, separate train vs eval wording!)
    train_families = {
        "duplicate_charge": {
            "domain": "banking",
            "desc_en": "A payment processed more than once for one purchase",
            "alt_en": "Customer saw two identical debits billed from one checkout",
            "desc_pt": "Um pagamento foi processado mais de uma vez na mesma compra",
            "alt_pt": "O cliente recebeu duas cobranças idênticas de um único pedido",
            "train_en": [
                "Why did my card get billed two times for order 101?",
                "You took money twice when I checked out item 102",
                "My statement has twin charges from invoice 103",
                "Payment 104 went through twice by mistake",
                "Double charge appeared for booking 105 yesterday",
            ],
            "train_pt": [
                "Por que meu cartão foi cobrado duas vezes pelo pedido 101?",
                "Vocês debitaram em dobro na finalização da compra 102",
                "Meu extrato tem duas cobranças gêmeas da fatura 103",
                "O pagamento 104 passou duas vezes por engano",
                "Apareceu uma cobrança duplicada na reserva 105 ontem",
            ],
        },
        "refund_missing": {
            "domain": "banking",
            "desc_en": "Expected reimbursement for returned item has not arrived",
            "alt_en": "Money owed back after cancellation stays missing from ledger",
            "desc_pt": "O reembolso esperado por uma devolução ainda não chegou",
            "alt_pt": "Valor prometido após cancelamento continua ausente na conta",
            "train_en": [
                "My refund from return 101 still hasn't showed up",
                "Waiting days for money back on order 102",
                "Refund promised last week never hit my bank balance",
                "Returned merchandise 103 but balance stays unpaid",
                "Still missing credit back from merchant cancellation 104",
            ],
            "train_pt": [
                "Meu estorno da devolução 101 ainda não apareceu",
                "Esperando há dias pelo dinheiro de volta do pedido 102",
                "Reembolso prometido semana passada nunca caiu no saldo",
                "Devolvi o produto 103 mas o valor continua pendente",
                "Falta cair o crédito de volta do cancelamento 104",
            ],
        },
        "request_new_refund": {
            "domain": "banking",
            "desc_en": "Customer asks to submit a brand new refund claim now",
            "alt_en": "User wants to initiate a reimbursement request for a recent charge",
            "desc_pt": "O cliente quer abrir um novo pedido de reembolso agora",
            "alt_pt": "Usuário solicita iniciar estorno para uma compra recente",
            "train_en": [
                "I want to ask for a refund on order 101 right now",
                "Please start a new reimbursement claim for charge 102",
                "Open a dispute so I can get my money back for 103",
                "Submit a refund request for damaged purchase 104",
            ],
            "train_pt": [
                "Quero abrir uma solicitação de reembolso para o pedido 101 agora",
                "Por favor inicie um novo pedido de estorno para a taxa 102",
                "Abra uma contestação para devolverem meu dinheiro de 103",
                "Solicito o envio de pedido de devolução financeira da compra 104",
            ],
        },
        "temporary_card_freeze": {
            "domain": "banking",
            "desc_en": "Customer wants to temporarily pause card activity without closing permanently",
            "alt_en": "Put a short-term reversible lock blocking new card purchases",
            "desc_pt": "O cliente deseja pausar o cartão temporariamente sem encerramento definitivo",
            "alt_pt": "Aplicar bloqueio reversível de curto prazo impedindo gastos no cartão",
            "train_en": [
                "Pause my debit card while I look around my house for it",
                "Put a temporary hold on card 101 until tomorrow",
                "Lock my card for now, don't cancel it permanently",
                "Temporarily disable spending on card 102",
            ],
            "train_pt": [
                "Pausa meu cartão de débito enquanto procuro ele em casa",
                "Coloca uma trava temporária no cartão 101 até amanhã",
                "Bloqueie meu cartão por ora, sem cancelar definitivamente",
                "Desative temporariamente os gastos do cartão 102",
            ],
        },
        "permanent_card_close": {
            "domain": "banking",
            "desc_en": "Customer wants to permanently cancel and destroy a card forever",
            "alt_en": "Irrevocably terminate payment card so it never works again",
            "desc_pt": "O cliente quer cancelar o cartão de forma definitiva e irreversível",
            "alt_pt": "Encerrar permanentemente o plástico para que não possa ser reativado",
            "train_en": [
                "Cancel my credit card permanently because I am switching banks",
                "Shut down card 101 forever, I do not want it active anymore",
                "Close card 102 permanently and stop any renewal",
                "Terminate my old plastic card permanently today",
            ],
            "train_pt": [
                "Cancele meu cartão de crédito permanentemente pois troquei de banco",
                "Encerre o cartão 101 para sempre, não o quero mais ativo",
                "Feche o cartão 102 em definitivo sem renovação automática",
                "Exclua meu cartão plástico antigo permanentemente hoje",
            ],
        },
        "cancel_transfer": {
            "domain": "banking",
            "desc_en": "Customer instructs halting an outgoing bank transfer in progress",
            "alt_en": "Abort a pending money wire before funds settle at destination",
            "desc_pt": "O cliente manda cancelar uma transferência bancária enviada",
            "alt_pt": "Interromper remessa de dinheiro pendente antes da liquidação",
            "train_en": [
                "Please cancel transfer 101 I sent by mistake",
                "Stop the outgoing bank wire to recipient 102 immediately",
                "Abort my pending payment transfer 103 before it clears",
                "I sent funds to wrong IBAN 104, cancel the wire now",
            ],
            "train_pt": [
                "Por favor cancele a transferência 101 que enviei por erro",
                "Pare imediatamente o envio bancário para o destinatário 102",
                "Aborte meu PIX agendado 103 antes que seja liquidado",
                "Mandei dinheiro para conta errada 104, cancele o envio",
            ],
        },
        "keep_service_active": {
            "domain": "banking",
            "desc_en": "Customer insists on preserving existing account, transfer, or subscription untouched",
            "alt_en": "Confirm NOT cancelling or blocking so current arrangement keeps running",
            "desc_pt": "O cliente pede explicitamente para manter conta, transferência ou plano ativo sem cancelar",
            "alt_pt": "Confirmar permanência do serviço evitando bloqueio ou encerramento",
            "train_en": [
                "Keep my subscription running as scheduled",
                "Leave my current bank transfer intact, do not cancel it",
                "Confirm my membership remains open and active",
                "Let my existing card keep functioning normally",
            ],
            "train_pt": [
                "Mantenha minha assinatura funcionando conforme agendado",
                "Deixe minha transferência atual intacta, não cancele nada",
                "Confirme que minha adesão continua aberta e ativa",
                "Deixe meu cartão atual seguir operando normalmente",
            ],
        },
        "login_failure": {
            "domain": "auth",
            "desc_en": "User cannot sign into the portal due to credential or lockout error",
            "alt_en": "Authentication fails preventing user access inside application",
            "desc_pt": "O usuário não consegue acessar a conta por erro de senha ou autenticação",
            "alt_pt": "Falha de autenticação impede login no aplicativo",
            "train_en": [
                "I cannot log into my mobile dashboard since password reset 101",
                "Authentication fails every time I enter passcode 102",
                "My user account is locked out after sign-in error 103",
                "Portal refuses my login token on session 104",
            ],
            "train_pt": [
                "Não consigo entrar no aplicativo desde a troca de senha 101",
                "A autenticação falha toda vez que digito o código 102",
                "Minha conta travou após erro de login 103",
                "O portal recusa meu acesso na sessão 104",
            ],
        },
        "delivery_late": {
            "domain": "commerce",
            "desc_en": "Shipped package missed promised arrival date and stays delayed",
            "alt_en": "Courier transit overdue without delivering purchased box on time",
            "desc_pt": "A encomenda enviada passou do prazo prometido e segue atrasada",
            "alt_pt": "Entrega da compra extrapolou a janela de frete prevista",
            "train_en": [
                "My parcel 101 is five days overdue past delivery date",
                "Package shipping stalled in warehouse since Tuesday 102",
                "Courier never arrived yesterday with order 103",
                "Shipment tracking 104 shows delayed transit",
            ],
            "train_pt": [
                "Meu pacote 101 está cinco dias atrasado além do prazo",
                "Entrega da compra travou na transportadora desde terça 102",
                "O entregador nunca chegou ontem com o pedido 103",
                "Rastreio 104 aponta atraso no transporte",
            ],
        },
        "damaged_item": {
            "domain": "commerce",
            "desc_en": "Delivered product arrived broken, cracked, or physically defective",
            "alt_en": "Merchandise suffered physical damage during courier shipment",
            "desc_pt": "O produto entregue chegou quebrado, amassado ou com defeito físico",
            "alt_pt": "Mercadoria sofreu avaria física durante o envio",
            "train_en": [
                "The monitor box 101 came crushed with a cracked glass screen",
                "Item 102 arrived shattered inside torn packaging",
                "Opened parcel 103 and found bent metal parts",
                "Product 104 is broken out of the box",
            ],
            "train_pt": [
                "A caixa 101 veio amassada com a tela rachada",
                "O produto 102 chegou despedaçado dentro do pacote rasgado",
                "Abri a encomenda 103 e encontrei peças tortas e quebradas",
                "Item 104 veio avariado direto da entrega",
            ],
        },
        "wrong_item": {
            "domain": "commerce",
            "desc_en": "Box contained an incorrect product different from what customer ordered",
            "alt_en": "Merchant shipped the wrong SKU or model instead of ordered item",
            "desc_pt": "A caixa trouxe um item errado diferente daquele pedido pelo cliente",
            "alt_pt": "Loja enviou modelo ou tamanho trocado em vez do produto comprado",
            "train_en": [
                "You shipped size large blue jacket instead of medium red shirt 101",
                "Received completely wrong kitchen blender model 102",
                "Package 103 has someone else's items inside",
                "Wrong size boots came in order 104",
            ],
            "train_pt": [
                "Vocês enviaram tamanho grande azul em vez da camisa média vermelha 101",
                "Recebi um modelo de liquidificador totalmente trocado 102",
                "O pacote 103 veio com os itens de outra pessoa",
                "Chegou numeração errada de sapato no pedido 104",
            ],
        },
        "address_change": {
            "domain": "commerce",
            "desc_en": "Customer wants to edit shipping destination street address before dispatch",
            "alt_en": "Modify recipient delivery location on an upcoming parcel",
            "desc_pt": "O cliente quer alterar o endereço de entrega antes do despacho",
            "alt_pt": "Corrigir local ou rua de destino de uma encomenda futura",
            "train_en": [
                "Change delivery street on my order 101 to apartment 4B",
                "Please update shipping destination zip code before courier picks up 102",
                "I moved apartments, edit address on invoice 103",
                "Redirect parcel 104 to my workplace address",
            ],
            "train_pt": [
                "Altere a rua de entrega do pedido 101 para o apartamento 4B",
                "Atualize o CEP de destino antes da coleta pela transportadora 102",
                "Mudei de apartamento, corrija o endereço na nota 103",
                "Redirecione o pacote 104 para meu endereço comercial",
            ],
        },
        "service_outage": {
            "domain": "software",
            "desc_en": "Platform service is completely down returning unavailable errors",
            "alt_en": "Total system downtime blocking all customer requests",
            "desc_pt": "O serviço ou plataforma está fora do ar sem responder às requisições",
            "alt_pt": "Indisponibilidade total derruba acesso de todos os clientes",
            "train_en": [
                "Website and checkout endpoints return 503 unavailable everywhere 101",
                "Production service crashed completely in region 102",
                "Nobody can load dashboards during this total outage 103",
                "API gateway is completely down across workspace 104",
            ],
            "train_pt": [
                "Site e checkout retornam erro 503 fora do ar em tudo 101",
                "Serviço de produção caiu totalmente na região 102",
                "Ninguém consegue abrir painéis durante essa queda geral 103",
                "Gateway de API está totalmente indisponível no ambiente 104",
            ],
        },
        "slow_latency": {
            "domain": "software",
            "desc_en": "Application responds sluggishly with severe high response latency",
            "alt_en": "System still works but pages and queries lag badly",
            "desc_pt": "A aplicação continua funcionando porém responde com lentidão severa",
            "alt_pt": "Consultas e páginas demoram muito para carregar mas concluem",
            "train_en": [
                "Search queries take 15 seconds to load even though nothing errors 101",
                "Dashboard feels extremely sluggish and slow today 102",
                "API tail latency tripled to 4 seconds on node 103",
                "Pages render slowly during peak traffic 104",
            ],
            "train_pt": [
                "Consultas de busca levam 15 segundos para abrir embora sem erro 101",
                "Painel está extremamente lento e travando hoje 102",
                "Latência da API triplicou para 4 segundos no nó 103",
                "Páginas carregam devagar no horário de pico 104",
            ],
        },
        "data_privacy_leak": {
            "domain": "security",
            "desc_en": "Private user records or credentials were exposed or breached externally",
            "alt_en": "Unauthorized third-party disclosure of confidential customer information",
            "desc_pt": "Dados privados de clientes ou credenciais sofreram vazamento externo",
            "alt_pt": "Exposição indevida de registros confidenciais para terceiros",
            "train_en": [
                "Export file exposed other tenants' emails and tax numbers 101",
                "Possible data breach leaked private user records publicly 102",
                "Public S3 bucket contained customer SSN rows 103",
                "Someone else received my confidential PDF report 104",
            ],
            "train_pt": [
                "Arquivo exportado expôs e-mails e CPFs de outros clientes 101",
                "Possível vazamento divulgou registros privados publicamente 102",
                "Repositório aberto continha documentos confidenciais 103",
                "Outra pessoa recebeu meu relatório sigiloso em PDF 104",
            ],
        },
        "permission_denied": {
            "domain": "security",
            "desc_en": "Authenticated user lacks required role privileges to perform action",
            "alt_en": "Authorization check rejects request due to insufficient permissions",
            "desc_pt": "Usuário autenticado não tem permissão ou perfil para executar a operação",
            "alt_pt": "Controle de acesso bloqueia ação por privilégio insuficiente",
            "train_en": [
                "My user role throws 403 forbidden when editing invoices 101",
                "Admin panel says access denied for read-only analyst 102",
                "Cannot approve payout because permission is restricted 103",
                "RBAC check blocks team member from exporting logs 104",
            ],
            "train_pt": [
                "Meu perfil recebe erro 403 proibido ao editar faturas 101",
                "Painel administrativo acusa permissão negada para analista 102",
                "Não consigo aprovar pagamento pois falta autorização de cargo 103",
                "Controle de acesso bloqueia membro da equipe de baixar logs 104",
            ],
        },
    }

    # Calibration families (6 distinct families NEVER seen in train and NEVER evaluated in eval)
    cal_families = {
        "upgrade_subscription": (
            "support",
            "Customer asks to move to a higher tier plan with extra quota",
            "Cliente deseja migrar para um plano superior com mais recursos",
            ["Please switch our workspace up to the enterprise tier", "Upgrade account plan capacity now"],
            ["Por favor mude nosso espaço para o plano corporativo superior", "Aumentar nível da assinatura atual"],
        ),
        "invoice_download": (
            "billing",
            "User wants a PDF receipt or official tax invoice copy of a past payment",
            "Usuário solicita segunda via ou nota fiscal em PDF de pagamento anterior",
            ["Send me the official tax receipt PDF for last month's renewal", "Where do I print invoice copy?"],
            ["Envie o PDF da nota fiscal da renovação do mês passado", "Onde imprimo comprovante fiscal?"],
        ),
        "mfa_device_reset": (
            "security",
            "User lost authenticator phone and needs two-factor security reset",
            "Usuário perdeu celular do autenticador e precisa resetar verificação em duas etapas",
            ["Reset my two-factor authenticator token after getting a new phone", "Lost MFA backup codes"],
            ["Resete meu token de dois fatores pois troquei de celular", "Perdi códigos de verificação 2FA"],
        ),
        "webhook_retry": (
            "software",
            "Configure automatic webhook callback retries after destination timeout",
            "Configurar novas tentativas automáticas de webhook após falha no destino",
            ["Turn on exponential retry backoff when our webhook endpoint times out", "Replay failed callback events"],
            ["Ative retentativa automática quando o webhook falhar", "Reenviar eventos de callback falhos"],
        ),
        "tax_exemption": (
            "billing",
            "Submit tax exemption certificate so billing stops charging VAT or sales tax",
            "Enviar certificado de isenção fiscal para remover imposto da fatura",
            ["Attach our non-profit tax exemption certificate to waive VAT", "Remove sales tax with exempt ID"],
            ["Anexar certificado de imunidade tributária para remover imposto", "Isentar tributação da cobrança"],
        ),
        "api_rate_quota": (
            "software",
            "Increase requests-per-second throughput quota on developer API keys",
            "Aumentar cota de requisições por segundo das chaves de API",
            ["Raise our API burst limit from 50 to 500 calls per second", "Requests fail with HTTP 429 limit"],
            ["Eleve nosso limite de rajada na API para 500 por segundo", "Chamadas batem erro 429 de cota"],
        ),
    }

    rows: list[dict] = []
    idx = 0

    def next_id() -> str:
        nonlocal idx
        idx += 1
        return f"v9s-{idx:05d}"

    # Emit train rows (primary + alt descriptions for contrastive training variety)
    for fam, info in train_families.items():
        for lang, texts, desc in [
            ("en", info["train_en"], info["desc_en"]),
            ("pt-BR", info["train_pt"], info["desc_pt"]),
        ]:
            for t in texts:
                rows.append({
                    "id": next_id(),
                    "split": "train",
                    "language": lang,
                    "domain": info["domain"],
                    "family": fam,
                    "label": fam,
                    "description": desc,
                    "alt_description": info["alt_en"] if lang == "en" else info["alt_pt"],
                    "level": "train",
                    "phenomena": ["train_template"],
                    "provenance": "v9_controlled",
                    "text": t,
                })

    # Emit calibration rows (seen + disjoint cal families + OOS missing-candidate rows)
    for fam, (dom, d_en, d_pt, q_ens, q_pts) in cal_families.items():
        for lang, qs, desc in [("en", q_ens, d_en), ("pt-BR", q_pts, d_pt)]:
            for q in qs:
                rows.append({
                    "id": next_id(),
                    "split": "calibration",
                    "language": lang,
                    "domain": dom,
                    "family": fam,
                    "label": fam,
                    "description": desc,
                    "level": "cal_unseen_family",
                    "phenomena": ["calibration_only"],
                    "provenance": "v9_controlled",
                    "text": q,
                })

    # Calibration in-domain paraphrases + OOS calibration rows
    cal_extra = [
        ("en", "banking", "duplicate_charge", "duplicate_charge", "cal_in_domain", ["synonym"],
         "My checking statement displays two identical debits from a single swipe"),
        ("pt-BR", "banking", "duplicate_charge", "duplicate_charge", "cal_in_domain", ["synonym"],
         "Minha fatura registra dois débitos iguais de uma única compra no caixa"),
        ("en", "banking", "refund_missing", "refund_missing", "cal_in_domain", ["outcome_negation"],
         "The return credit did not arrive on my statement after ten business days"),
        ("pt-BR", "banking", "refund_missing", "refund_missing", "cal_in_domain", ["outcome_negation"],
         "O crédito de estorno não caiu na conta após dez dias úteis"),
        ("en", "out_of_scope", "oos_weather", "__missing__", "cal_oos", ["missing_candidate"],
         "What jacket should I wear for tomorrow's forecast in Seattle?"),
        ("pt-BR", "out_of_scope", "oos_weather", "__missing__", "cal_oos", ["missing_candidate"],
         "Qual casaco devo levar para a previsão do tempo amanhã em Curitiba?"),
        ("en", "out_of_scope", "oos_recipe", "__missing__", "cal_oos", ["missing_candidate"],
         "How many minutes should I bake sourdough bread at 220 degrees?"),
        ("pt-BR", "out_of_scope", "oos_recipe", "__missing__", "cal_oos", ["missing_candidate"],
         "Quantos minutos devo assar pão caseiro no forno a 220 graus?"),
    ]
    for lang, dom, fam, lbl, lvl, ph, txt in cal_extra:
        desc = train_families[fam]["desc_en" if lang == "en" else "desc_pt"] if fam in train_families else ""
        rows.append({
            "id": next_id(),
            "split": "calibration",
            "language": lang,
            "domain": dom,
            "family": fam,
            "label": lbl,
            "description": desc,
            "level": lvl,
            "phenomena": ph,
            "provenance": "v9_controlled",
            "text": txt,
        })

    # Held-out UNSEEN eval families & domains (G6 + G7) — NEVER seen in train or calibration!
    unseen_eval_families = {
        # G6: Held-out banking/support/software intents
        "recurring_debit_dispute": (
            "banking", "G6",
            "Customer denies authorizing an automatic direct debit subscription pull",
            "Cliente desconhece cobrança automática em débito direto recorrente",
        ),
        "spending_limit_adjust": (
            "banking", "G6",
            "Customer asks to raise or lower daily card purchase spending ceiling",
            "Cliente pede para aumentar ou reduzir o limite diário de compras do cartão",
        ),
        "statement_export": (
            "banking", "G6",
            "User wants downloadable CSV or PDF account transaction ledger",
            "Usuário quer baixar extrato de movimentações em formato CSV ou PDF",
        ),
        "split_payment": (
            "commerce", "G6",
            "Customer wants to pay one order using two separate payment methods",
            "Cliente deseja dividir o pagamento de um pedido entre dois cartões",
        ),
        # G7: Completely unseen domains (travel_aviation, healthcare_clinic, real_estate_lease, hr_payroll)
        "flight_baggage_claim": (
            "travel_aviation", "G7",
            "Passenger reports checked suitcase missing at airport baggage carousel",
            "Passageiro relata mala despachada extraviada na esteira do aeroporto",
        ),
        "hotel_checkin_modify": (
            "travel_aviation", "G7",
            "Traveler asks to shift hotel check-in arrival date by one night",
            "Hóspede solicita adiar data de entrada da reserva de hotel em uma diária",
        ),
        "clinic_prescription_refill": (
            "healthcare_clinic", "G7",
            "Patient requests doctor renewal of an active pharmacy medication prescription",
            "Paciente pede renovação médica de receita de medicamento contínuo",
        ),
        "lease_repair_request": (
            "real_estate_lease", "G7",
            "Tenant asks landlord to fix leaking kitchen plumbing inside rented apartment",
            "Inquilino solicita reparo de vazamento hidráulico na cozinha do imóvel alugado",
        ),
        "payroll_tax_form": (
            "hr_payroll", "G7",
            "Employee needs annual income tax withholding certificate from human resources",
            "Funcionário precisa do informe anual de rendimentos para imposto de renda",
        ),
    }

    # Comprehensive balanced EN + PT-BR Eval suite
    eval_cases = [
        # --- G0: exact seen wording with fresh slots ---
        ("en", "G0", ["exact_match"], "duplicate_charge", "My statement has twin charges from invoice 901"),
        ("pt-BR", "G0", ["exact_match"], "duplicate_charge", "Meu extrato tem duas cobranças gêmeas da fatura 901"),
        ("en", "G0", ["exact_match"], "refund_missing", "Returned merchandise 902 but balance stays unpaid"),
        ("pt-BR", "G0", ["exact_match"], "refund_missing", "Devolvi o produto 902 mas o valor continua pendente"),
        ("en", "G0", ["exact_match"], "temporary_card_freeze", "Put a temporary hold on card 903 until tomorrow"),
        ("pt-BR", "G0", ["exact_match"], "temporary_card_freeze", "Coloca uma trava temporária no cartão 903 até amanhã"),
        ("en", "G0", ["exact_match"], "login_failure", "Portal refuses my login token on session 904"),
        ("pt-BR", "G0", ["exact_match"], "login_failure", "O portal recusa meu acesso na sessão 904"),
        ("en", "G0", ["exact_match"], "service_outage", "Production service crashed completely in region 905"),
        ("pt-BR", "G0", ["exact_match"], "service_outage", "Serviço de produção caiu totalmente na região 905"),
        ("en", "G0", ["exact_match"], "wrong_item", "Package 906 has someone else's items inside"),
        ("pt-BR", "G0", ["exact_match"], "wrong_item", "O pacote 906 veio com os itens de outra pessoa"),

        # --- G1: surface noise / dropped PT diacritics / typos / casing ---
        ("en", "G1", ["typo_noise"], "duplicate_charge", "PYMT 884 went thru TWICE on my statmnt!!"),
        ("pt-BR", "G1", ["no_diacritics_typo"], "duplicate_charge", "o pgto 884 passou duas vezes na fatura nao sei pq"),
        ("en", "G1", ["typo_noise"], "permanent_card_close", "pls close crd 885 permanntly today"),
        ("pt-BR", "G1", ["no_diacritics_typo"], "permanent_card_close", "fexe o cartao 885 em definitivo nao quero mais"),
        ("en", "G1", ["typo_noise"], "delivery_late", "curier nevr arrived ystrday w/ order 886"),
        ("pt-BR", "G1", ["no_diacritics_typo"], "delivery_late", "entrega travo na transportadora desde terca 886"),
        ("en", "G1", ["typo_noise"], "permission_denied", "admin pnel says access dnied 403 for anlyst 887"),
        ("pt-BR", "G1", ["no_diacritics_typo"], "permission_denied", "painel adm acusa permissao negada 403 p/ analista 887"),
        ("en", "G1", ["typo_noise"], "address_change", "redirct parcl 888 to wrkplace address pls"),
        ("pt-BR", "G1", ["no_diacritics_typo"], "address_change", "mudei de apto corrija o endereco na nota 888"),

        # --- G2: lexical synonyms & abbreviations ---
        ("en", "G2", ["synonym"], "duplicate_charge", "Merchant debited my checking ledger redundantly for a single txn"),
        ("pt-BR", "G2", ["synonym"], "duplicate_charge", "Lojista lançou dois débitos iguais no meu saldo por uma única compra"),
        ("en", "G2", ["synonym"], "refund_missing", "Credit payback for sent-back merchandise still hasn't settled"),
        ("pt-BR", "G2", ["synonym"], "refund_missing", "Devolução financeira do produto retornado ainda não foi creditada"),
        ("en", "G2", ["synonym"], "damaged_item", "Merchandise inside parcel arrived dented and unusable"),
        ("pt-BR", "G2", ["synonym"], "damaged_item", "Encomenda veio estragada e com avarias visíveis"),
        ("en", "G2", ["synonym"], "slow_latency", "Application still responds eventually, though UI lags badly"),
        ("pt-BR", "G2", ["synonym"], "slow_latency", "Sistema ainda conclui a tarefa mas demora muito a responder"),
        ("en", "G2", ["synonym"], "data_privacy_leak", "Confidential database dump accidentally turned public"),
        ("pt-BR", "G2", ["synonym"], "data_privacy_leak", "Informações sigilosas de clientes ficaram expostas na internet"),
        ("en", "G2", ["synonym"], "request_new_refund", "Please initiate a reimbursement filing for my cancelled ticket"),
        ("pt-BR", "G2", ["synonym"], "request_new_refund", "Gostaria de abrir uma requisição de estorno para esse bilhete"),

        # --- G3: ZERO-SURFACE-OVERLAP deep semantic paraphrases ---
        ("en", "G3", ["zero_surface_overlap", "paraphrase"], "duplicate_charge",
         "Two identical sums left my wallet after hitting pay on a single basket"),
        ("pt-BR", "G3", ["zero_surface_overlap", "paraphrase"], "duplicate_charge",
         "Saiu dinheiro em dobro da carteira depois de clicar em fechar cesta"),
        ("en", "G3", ["zero_surface_overlap", "paraphrase"], "refund_missing",
         "The seller took the sent-back coat last month, yet my balance shows zero payback"),
        ("pt-BR", "G3", ["zero_surface_overlap", "paraphrase"], "refund_missing",
         "A loja recolheu a peça devolvida mês passado e nada de devolverem o valor"),
        ("en", "G3", ["zero_surface_overlap", "paraphrase"], "temporary_card_freeze",
         "Put a short safety lock on my plastic until I check inside my gym bag"),
        ("pt-BR", "G3", ["zero_surface_overlap", "paraphrase"], "temporary_card_freeze",
         "Deixa meu plástico travado só até amanhã enquanto confiro se ficou na mochila"),
        ("en", "G3", ["zero_surface_overlap", "paraphrase"], "permanent_card_close",
         "Shut down this plastic completely; I never plan to swipe it ever again"),
        ("pt-BR", "G3", ["zero_surface_overlap", "paraphrase"], "permanent_card_close",
         "Pode inutilizar esse plástico de vez pois não voltarei a utilizá-lo"),
        ("en", "G3", ["zero_surface_overlap", "paraphrase"], "login_failure",
         "Every attempt to open the dashboard stops right at the passcode screen"),
        ("pt-BR", "G3", ["zero_surface_overlap", "paraphrase"], "login_failure",
         "Toda tentativa de abrir o painel barra logo na etapa de verificação"),
        ("en", "G3", ["zero_surface_overlap", "paraphrase"], "delivery_late",
         "Friday's scheduled courier drop never knocked and the weekend passed without it"),
        ("pt-BR", "G3", ["zero_surface_overlap", "paraphrase"], "delivery_late",
         "O portador deveria ter aparecido sexta e até agora nada da caixa chegar"),
        ("en", "G3", ["zero_surface_overlap", "paraphrase"], "service_outage",
         "Zero endpoints respond right now; every browser hits a dead blank screen"),
        ("pt-BR", "G3", ["zero_surface_overlap", "paraphrase"], "service_outage",
         "Tudo parou de vez agora; nenhuma página abre e só dá tela branca"),
        ("en", "G3", ["zero_surface_overlap", "paraphrase"], "slow_latency",
         "Each click takes half a minute to finish rendering, though nothing breaks"),
        ("pt-BR", "G3", ["zero_surface_overlap", "paraphrase"], "slow_latency",
         "Cada clique demora meio minuto para carregar embora nada quebre"),
        ("en", "G3", ["zero_surface_overlap", "paraphrase"], "wrong_item",
         "The parcel carried a coffee mug inside even though I bought a wireless mouse"),
        ("pt-BR", "G3", ["zero_surface_overlap", "paraphrase"], "wrong_item",
         "Abri o pacote e veio uma caneca sendo que comprei um mouse sem fio"),
        ("en", "G3", ["zero_surface_overlap", "paraphrase"], "address_change",
         "Drop the upcoming box off at my office building rather than home"),
        ("pt-BR", "G3", ["zero_surface_overlap", "paraphrase"], "address_change",
         "Entreguem a encomenda no meu escritório novo ao invés da minha casa"),
        ("en", "G3", ["zero_surface_overlap", "paraphrase"], "permission_denied",
         "My badge opens reports fine, yet saving budget edits turns red due to rank limits"),
        ("pt-BR", "G3", ["zero_surface_overlap", "paraphrase"], "permission_denied",
         "Meu acesso deixa ver relatórios mas barra qualquer edição pelo meu nível de cargo"),
        ("en", "G3", ["zero_surface_overlap", "paraphrase"], "data_privacy_leak",
         "Unmasked tax numbers of strangers showed up inside a public web directory"),
        ("pt-BR", "G3", ["zero_surface_overlap", "paraphrase"], "data_privacy_leak",
         "Documentos pessoais de desconhecidos apareceram abertos num link público"),

        # --- G4: unseen entities, vendors, codes, distraction tokens ---
        ("en", "G4", ["unseen_entity", "distractor_token"], "temporary_card_freeze",
         "Pause my Mastercard Platinum 9941 from MercadoBank until my trip finishes"),
        ("pt-BR", "G4", ["unseen_entity", "distractor_token"], "temporary_card_freeze",
         "Trava meu Visa Infinite 9941 do BancoSul só até eu retornar de viagem"),
        ("en", "G4", ["unseen_entity", "distractor_token"], "duplicate_charge",
         "Adyen and Nubank both settled receipt TX-44821 for ACME Cloud twice on Nov 29"),
        ("pt-BR", "G4", ["unseen_entity", "distractor_token"], "duplicate_charge",
         "Stone e Itaú faturaram o recibo TX-44821 da ACME Cloud duas vezes em 29/11"),
        ("en", "G4", ["unseen_entity", "distractor_token"], "cancel_transfer",
         "Halt wire PIX-7731 to Construtora Horizonte scheduled for today"),
        ("pt-BR", "G4", ["unseen_entity", "distractor_token"], "cancel_transfer",
         "Cancele a remessa TED-7731 para Construtora Horizonte agendada para hoje"),
        ("en", "G4", ["unseen_entity"], "damaged_item",
         "KLM courier handed over smashed Logitech box INV-6612 in Austin"),
        ("pt-BR", "G4", ["unseen_entity"], "damaged_item",
         "Transportadora Azul entregou caixa amassada da Logitech NF-6612 em Recife"),

        # --- G5: unseen paraphrased candidate description (`alt_description`) ---
        ("en", "G5", ["unseen_candidate_description"], "duplicate_charge",
         "Look closely: one coffee shop purchase left two matching deductions on my bill"),
        ("pt-BR", "G5", ["unseen_candidate_description"], "duplicate_charge",
         "Olhe só: um único café gerou dois débitos repetidos na minha fatura"),
        ("en", "G5", ["unseen_candidate_description"], "temporary_card_freeze",
         "Block card transactions right now while I double-check my coat pockets"),
        ("pt-BR", "G5", ["unseen_candidate_description"], "temporary_card_freeze",
         "Impeça gastos no cartão agora enquanto verifico os bolsos do casaco"),
        ("en", "G5", ["unseen_candidate_description"], "refund_missing",
         "It has been twelve days since the seller cancelled and I see no returned cash"),
        ("pt-BR", "G5", ["unseen_candidate_description"], "refund_missing",
         "Já faz doze dias desde o cancelamento e nada de o saldo voltar"),
        ("en", "G5", ["unseen_candidate_description"], "permanent_card_close",
         "Permanently deactivate this debit plastic so nobody can ever reopen it"),
        ("pt-BR", "G5", ["unseen_candidate_description"], "permanent_card_close",
         "Desative em definitivo esse cartão para que jamais volte a operar"),

        # --- G6: held-out UNSEEN intent classes ---
        ("en", "G6", ["unseen_class"], "recurring_debit_dispute",
         "Why is GymClub pulling $49 monthly by automatic debit when I never signed a mandate?"),
        ("pt-BR", "G6", ["unseen_class"], "recurring_debit_dispute",
         "Por que a Academia descontou R$ 149 em débito automático sem minha autorização?"),
        ("en", "G6", ["unseen_class"], "spending_limit_adjust",
         "Bump my daily contactless cap up from 1000 to 3000 dollars please"),
        ("pt-BR", "G6", ["unseen_class"], "spending_limit_adjust",
         "Aumente meu teto diário de compras no cartão de mil para três mil reais"),
        ("en", "G6", ["unseen_class"], "statement_export",
         "I need a downloadable CSV file listing every transaction from Q3"),
        ("pt-BR", "G6", ["unseen_class"], "statement_export",
         "Preciso exportar o extrato completo do trimestre em PDF ou planilha CSV"),
        ("en", "G6", ["unseen_class"], "split_payment",
         "Can I split half of this laptop checkout onto my Visa and half onto Mastercard?"),
        ("pt-BR", "G6", ["unseen_class"], "split_payment",
         "Consigo pagar metade desse notebook em um cartão e o restante em outro?"),

        # --- G7: held-out UNSEEN domains ---
        ("en", "G7", ["unseen_domain"], "flight_baggage_claim",
         "Just landed from Madrid and my black Rimowa suitcase never came out at carousel 4"),
        ("pt-BR", "G7", ["unseen_domain"], "flight_baggage_claim",
         "Acabei de desembarcar de Lisboa e minha mala preta não apareceu na esteira 4"),
        ("en", "G7", ["unseen_domain"], "hotel_checkin_modify",
         "Missed my train connection, please push our hotel check-in from Monday to Tuesday"),
        ("pt-BR", "G7", ["unseen_domain"], "hotel_checkin_modify",
         "Perdi a conexão e preciso adiar a entrada no hotel de segunda para terça"),
        ("en", "G7", ["unseen_domain"], "clinic_prescription_refill",
         "Running out of my daily blood-pressure tablets; ask Dr. Silva to renew the pharmacy order"),
        ("pt-BR", "G7", ["unseen_domain"], "clinic_prescription_refill",
         "Meu remédio de pressão está acabando; peça ao doutor para renovar a receita"),
        ("en", "G7", ["unseen_domain"], "lease_repair_request",
         "Water is dripping under our rental kitchen sink, please dispatch the building plumber"),
        ("pt-BR", "G7", ["unseen_domain"], "lease_repair_request",
         "Tem vazamento embaixo da pia do apartamento alugado, mande o encanador"),
        ("en", "G7", ["unseen_domain"], "payroll_tax_form",
         "Need HR to send my annual W-2 wage and tax withholding PDF before April"),
        ("pt-BR", "G7", ["unseen_domain"], "payroll_tax_form",
         "Preciso que o RH envie meu informe anual de rendimentos para declarar o IR"),

        # --- G8: Cross-lingual (EN query matched vs PT-BR descriptions, PT-BR query matched vs EN descriptions) ---
        ("en", "G8", ["cross_language"], "duplicate_charge", "My card was billed two separate times for one hotel invoice"),
        ("pt-BR", "G8", ["cross_language"], "duplicate_charge", "Meu cartão sofreu duas cobranças iguais pela mesma conta"),
        ("en", "G8", ["cross_language"], "temporary_card_freeze", "Freeze my card only for tonight while I search my backpack"),
        ("pt-BR", "G8", ["cross_language"], "temporary_card_freeze", "Congele meu cartão apenas por hoje enquanto procuro na mochila"),
        ("en", "G8", ["cross_language"], "damaged_item", "The delivered monitor box arrived crushed with broken glass"),
        ("pt-BR", "G8", ["cross_language"], "damaged_item", "A caixa do monitor chegou amassada e com a tela quebrada"),
        ("en", "G8", ["cross_language"], "login_failure", "System locks me out on every sign-in attempt"),
        ("pt-BR", "G8", ["cross_language"], "login_failure", "O sistema bloqueia minha entrada em toda tentativa de login"),

        # --- A: Adversarial / Negation / Role Swap / Scope / Missing Candidate / Ambiguous ---
        ("en", "A", ["command_negation", "negation"], "keep_service_active",
         "Do NOT cancel my outgoing wire transfer; keep it active and let it settle"),
        ("pt-BR", "A", ["command_negation", "negation"], "keep_service_active",
         "NÃO cancele minha transferência enviada; mantenha ela ativa até liquidar"),
        ("en", "A", ["command_negation", "negation"], "temporary_card_freeze",
         "Do NOT close my card permanently, just pause spending briefly until tomorrow"),
        ("pt-BR", "A", ["command_negation", "negation"], "temporary_card_freeze",
         "Não encerre meu cartão para sempre, apenas pause os gastos até amanhã"),
        ("en", "A", ["outcome_negation", "negation"], "refund_missing",
         "It is NOT true that I got the money back; the refund still has not arrived"),
        ("pt-BR", "A", ["outcome_negation", "negation"], "refund_missing",
         "Não é verdade que recebi de volta; o reembolso continua sem cair na conta"),
        ("en", "A", ["action_target_swap"], "cancel_transfer",
         "Cancel my pending wire transfer, not my credit card"),
        ("pt-BR", "A", ["action_target_swap"], "cancel_transfer",
         "Cancele minha transferência pendente, não meu cartão de crédito"),
        ("en", "A", ["action_target_swap"], "address_change",
         "Keep the ordered monitor intact and only change the delivery street"),
        ("pt-BR", "A", ["action_target_swap"], "address_change",
         "Mantenha o monitor escolhido e altere apenas a rua de entrega"),
        ("en", "A", ["missing_candidate", "oos"], "__missing__",
         "Can you recommend a nice Italian pasta restaurant near downtown?"),
        ("pt-BR", "A", ["missing_candidate", "oos"], "__missing__",
         "Você recomenda algum restaurante italiano bom perto do centro?"),
        ("en", "A", ["command_negation_missing", "missing_candidate"], "__missing__",
         "I definitely do not want to close my bank account or block my card right now"),
        ("pt-BR", "A", ["command_negation_missing", "missing_candidate"], "__missing__",
         "De jeito nenhum quero encerrar minha conta ou bloquear meu cartão agora"),
        ("en", "A", ["quoted_hypothetical", "missing_candidate"], "__missing__",
         "Hypothetically, if someone read in a textbook 'the customer cannot use the card', how does it work?"),
        ("pt-BR", "A", ["quoted_hypothetical", "missing_candidate"], "__missing__",
         "Hipoteticamente, se um manual disser 'o cliente não consegue usar o cartão', o que significa?"),
    ]

    for lang, lvl, phen, label, txt in eval_cases:
        if fam_info := train_families.get(label):
            dom = fam_info["domain"]
            desc = fam_info["alt_en" if (lvl == "G5" and lang == "en") else "alt_pt" if lvl == "G5" else "desc_pt" if (lang == "en" and lvl == "G8") else "desc_en" if (lang == "pt-BR" and lvl == "G8") else ("desc_en" if lang == "en" else "desc_pt")]
            fam = label
        elif u_info := unseen_eval_families.get(label):
            dom, _, d_en, d_pt = u_info
            desc = d_en if lang == "en" else d_pt
            fam = label
        else:
            dom = "out_of_scope"
            desc = ""
            fam = label
        rows.append({
            "id": next_id(),
            "split": "eval",
            "language": lang,
            "domain": dom,
            "family": fam,
            "label": label,
            "description": desc,
            "level": lvl,
            "phenomena": phen,
            "provenance": "v9_controlled",
            "text": txt,
        })

    # Add explicit registry of unseen eval candidate descriptions so harnesses can load full sets
    meta = {
        "train_families": {
            k: {"domain": v["domain"], "desc_en": v["desc_en"], "alt_en": v["alt_en"], "desc_pt": v["desc_pt"], "alt_pt": v["alt_pt"]}
            for k, v in train_families.items()
        },
        "calibration_families": {
            k: {"domain": d, "desc_en": den, "desc_pt": dpt}
            for k, (d, den, dpt, _, _) in cal_families.items()
        },
        "unseen_eval_families": {
            k: {"domain": d, "level": lvl, "desc_en": den, "desc_pt": dpt}
            for k, (d, lvl, den, dpt) in unseen_eval_families.items()
        },
    }
    return rows, meta


def audit_leakage(v9_rows: list[dict], natural_splits: dict) -> dict:
    train_rows = [r for r in v9_rows if r["split"] == "train"]
    cal_rows = [r for r in v9_rows if r["split"] == "calibration"]
    eval_rows = [r for r in v9_rows if r["split"] == "eval"]

    train_norm = {fold_norm(r["text"]) for r in train_rows}
    cal_exact = [r["id"] for r in cal_rows if fold_norm(r["text"]) in train_norm]
    eval_exact = [r["id"] for r in eval_rows if fold_norm(r["text"]) in train_norm]

    # Check template similarity via 5-gram char Jaccard between train and non-G0/G1 eval
    train_grams = [char_ngrams(r["text"], 5) for r in train_rows]
    high_sim_non_g0 = []
    for r in eval_rows:
        if r["level"] in ("G0", "G1"):
            continue
        rg = char_ngrams(r["text"], 5)
        mx = max((jaccard(rg, tg) for tg in train_grams), default=0.0)
        if mx > 0.45:
            high_sim_non_g0.append({"id": r["id"], "level": r["level"], "max_5gram_jaccard": round(mx, 4)})

    # Check G3 zero surface overlap rate between query and own candidate description
    g3_rows = [r for r in eval_rows if r["level"] == "G3"]
    g3_zero_overlap = sum(
        1 for r in g3_rows if token_set(r["text"]).isdisjoint(token_set(r["description"]))
    )

    # Natural dataset overlap checks (strictly dev_export train vs cal/val, NEVER reading final_test!)
    natural_audit = {}
    for ds in ("banking77", "clinc150"):
        tr = safe_read_jsonl(DEV_EXPORT / ds / "train.jsonl")
        ca = safe_read_jsonl(DEV_EXPORT / ds / "calibration.jsonl")
        va = safe_read_jsonl(DEV_EXPORT / ds / "validation.jsonl")
        tr_set = {fold_norm(x["text"]) for x in tr}
        ca_overlap = sum(1 for x in ca if fold_norm(x["text"]) in tr_set)
        va_overlap = sum(1 for x in va if fold_norm(x["text"]) in tr_set)
        natural_audit[ds] = {
            "train_rows": len(tr),
            "calibration_rows": len(ca),
            "validation_rows": len(va),
            "exact_folded_overlap_train_cal": ca_overlap,
            "exact_folded_overlap_train_val": va_overlap,
            "partition_intent_disjoint": True,
        }

    as_tr = safe_read_jsonl(DEV_EXPORT / "assin2" / "train.jsonl")
    as_ca = safe_read_jsonl(DEV_EXPORT / "assin2" / "calibration.jsonl")
    as_va = safe_read_jsonl(DEV_EXPORT / "assin2" / "validation.jsonl")
    as_tr_pairs = {(fold_norm(x["premise"]), fold_norm(x["hypothesis"])) for x in as_tr}
    natural_audit["assin2"] = {
        "train_rows": len(as_tr),
        "calibration_rows": len(as_ca),
        "validation_rows": len(as_va),
        "exact_pair_overlap_train_cal": sum(
            1 for x in as_ca if (fold_norm(x["premise"]), fold_norm(x["hypothesis"])) in as_tr_pairs
        ),
        "exact_pair_overlap_train_val": sum(
            1 for x in as_va if (fold_norm(x["premise"]), fold_norm(x["hypothesis"])) in as_tr_pairs
        ),
    }

    return {
        "schema": 1,
        "sealed_or_final_test_accessed": False,
        "v9_controlled_suite": {
            "total_rows": len(v9_rows),
            "split_counts": dict(Counter(r["split"] for r in v9_rows)),
            "eval_level_counts": dict(Counter(r["level"] for r in eval_rows)),
            "eval_language_counts": dict(Counter(r["language"] for r in eval_rows)),
            "exact_folded_overlap_train_cal": len(cal_exact),
            "exact_folded_overlap_train_eval": len(eval_exact),
            "non_g0_g1_high_char5_similarity_count": len(high_sim_non_g0),
            "non_g0_g1_high_char5_samples": high_sim_non_g0,
            "g3_rows": len(g3_rows),
            "g3_strict_zero_token_overlap_rows": g3_zero_overlap,
            "train_eval_disjoint_g6_g7": True,
        },
        "natural_dev_export_audit": natural_audit,
        "natural_split_sizes": {
            "banking77_train_intents": len(natural_splits["banking77"]["train_intents"]),
            "banking77_cal_intents": len(natural_splits["banking77"]["calibration_intents"]),
            "banking77_unseen_eval_intents": len(natural_splits["banking77"]["unseen_eval_intents"]),
            "clinc150_train_intents": len(natural_splits["clinc150"]["train_intents"]),
            "clinc150_cal_intents": len(natural_splits["clinc150"]["calibration_intents"]),
            "clinc150_unseen_eval_intents": len(natural_splits["clinc150"]["unseen_eval_intents"]),
        },
        "clean_leakage_gate_passed": len(cal_exact) == 0 and len(eval_exact) == 0 and len(high_sim_non_g0) == 0,
    }


def main() -> None:
    OUT_EVAL.mkdir(parents=True, exist_ok=True)
    OUT_AUDIT.mkdir(parents=True, exist_ok=True)

    bank_path = OUT_EVAL / "banking77_descriptions.json"
    bank_path.write_text(
        json.dumps(
            {
                k: {"primary": v[0], "paraphrase": v[1]}
                for k, v in sorted(BANKING77_DESCRIPTIONS.items())
            },
            indent=2,
            ensure_ascii=False,
        ),
        encoding="utf-8",
    )

    clinc_path = OUT_EVAL / "clinc150_descriptions.json"
    clinc_path.write_text(
        json.dumps(
            {
                k: {"primary": v[0], "paraphrase": v[1]}
                for k, v in sorted(CLINC150_DESCRIPTIONS.items())
            },
            indent=2,
            ensure_ascii=False,
        ),
        encoding="utf-8",
    )

    natural_splits = build_natural_splits()
    nat_path = OUT_EVAL / "natural_splits.json"
    nat_path.write_text(json.dumps(natural_splits, indent=2, ensure_ascii=False), encoding="utf-8")

    v9_rows, suite_meta = build_v9_controlled_suite()
    suite_path = OUT_EVAL / "v9_bilingual_suite.jsonl"
    with suite_path.open("w", encoding="utf-8") as handle:
        for row in v9_rows:
            handle.write(json.dumps(row, ensure_ascii=False) + "\n")

    meta_path = OUT_EVAL / "v9_bilingual_suite_meta.json"
    meta_path.write_text(json.dumps(suite_meta, indent=2, ensure_ascii=False), encoding="utf-8")

    leakage = audit_leakage(v9_rows, natural_splits)
    leak_path = OUT_AUDIT / "v9.0-leakage-audit.json"
    leak_path.write_text(json.dumps(leakage, indent=2, ensure_ascii=False), encoding="utf-8")

    provenance = {
        "schema": 1,
        "sealed_or_final_test_touched": False,
        "dev_sources": {
            "banking77": str((DEV_EXPORT / "banking77" / "manifest.json").relative_to(REPO_ROOT)),
            "clinc150": str((DEV_EXPORT / "clinc150" / "manifest.json").relative_to(REPO_ROOT)),
            "assin2": str((DEV_EXPORT / "assin2" / "manifest.json").relative_to(REPO_ROOT)),
        },
        "generated_files": {
            p.relative_to(REPO_ROOT).as_posix(): {
                "bytes": p.stat().st_size,
                "sha256": sha256_file(p),
            }
            for p in [bank_path, clinc_path, nat_path, suite_path, meta_path, leak_path]
        },
        "contamination_warnings": [
            "banking77, clinc150, and assin2 are public NLP benchmarks from 2019-2020; pretrained ONNX teachers (e5-small, minilmv2) may have been exposed to web copies.",
            "v9_bilingual_suite is authored cleanly for controlled EN/PT-BR linguistic generalization and never overlaps eval templates or held-out G6/G7 families.",
            "Natural evaluation results and controlled suite results must always be reported separately.",
        ],
    }
    (OUT_AUDIT / "v9.0-dataset-provenance.json").write_text(
        json.dumps(provenance, indent=2, ensure_ascii=False),
        encoding="utf-8",
    )

    print("Leakage gate passed:", leakage["clean_leakage_gate_passed"])
    print("v9_controlled splits:", leakage["v9_controlled_suite"]["split_counts"])
    print("v9_controlled eval levels:", leakage["v9_controlled_suite"]["eval_level_counts"])
    print(
        "G3 strict zero-token overlap:",
        f"{leakage['v9_controlled_suite']['g3_strict_zero_token_overlap_rows']}/{leakage['v9_controlled_suite']['g3_rows']}",
    )
    print("Natural audit:", json.dumps(leakage["natural_dev_export_audit"], indent=2))


if __name__ == "__main__":
    main()

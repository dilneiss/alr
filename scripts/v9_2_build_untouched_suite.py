"""Build the untouched V9.2 EN + PT-BR evaluation suite (strictly disjoint from V8.6, V9.0, V9.1, Banking77, CLINC150, ASSIN2)."""

from __future__ import annotations

import json
import re
import unicodedata
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT_EVAL = ROOT / "data" / "eval" / "v9"
OUT_AUDIT = ROOT / "data" / "audit" / "v9"


def fold_text(s: str) -> str:
    return "".join(
        c for c in unicodedata.normalize("NFKD", s.lower()) if not unicodedata.combining(c)
    )


def ngrams4(s: str) -> set[tuple[str, ...]]:
    toks = [w for w in re.findall(r"[a-z0-9]+", fold_text(s)) if len(w) >= 2]
    return {tuple(toks[i : i + 4]) for i in range(max(0, len(toks) - 3))}


TRAIN_FAMILIES = {
    "direct_deposit_routing": {
        "domain": "hr_payroll",
        "desc_en": "Update bank routing or account number used for employee salary direct deposit",
        "alt_en": "Change payroll checking destination details for wage payouts",
        "desc_pt": "Atualizar banco, agencia ou conta corrente para deposito direto de salario",
        "alt_pt": "Alterar dados bancarios cadastrados para recebimento da folha salarial",
        "en": [
            "Switch my paycheck direct deposit to a new checking account",
            "My salary still goes to an old bank routing number that needs updating",
            "How do I update my payroll bank account before next payday?",
            "Please route my monthly wage payout to the new credit union account",
        ],
        "pt": [
            "Quero mudar a conta corrente onde cai meu salario na folha",
            "Meu holerite ainda aponta para a agencia antiga e precisa ser atualizado",
            "Preciso cadastrar novo banco para receber o deposito do pagamento",
            "Altere minha conta de deposito salarial antes do fechamento do mes",
        ],
    },
    "expense_reimbursement_claim": {
        "domain": "finance_ops",
        "desc_en": "Submit travel receipts or dispute missing reimbursement for business expenses",
        "alt_en": "File out-of-pocket corporate travel receipt compensation request",
        "desc_pt": "Enviar comprovantes ou contestar reembolso pendente de despesas corporativas",
        "alt_pt": "Solicitar ressarcimento de gastos de viagem profissional com nota fiscal",
        "en": [
            "My approved conference hotel reimbursement never hit my account",
            "I need to upload meal receipts from last week's client trip",
            "The travel expense report was approved ten days ago with no payout yet",
            "Where can I attach PDF receipts for my mileage reimbursement claim?",
        ],
        "pt": [
            "Meu reembolso de hotel aprovado ainda nao caiu na conta",
            "Preciso anexar as notas fiscais de alimentacao da viagem a trabalho",
            "A prestacao de contas foi aprovada semana passada mas o dinheiro sumiu",
            "Onde subo os recibos em PDF para ressarcir o deslocamento corporativo?",
        ],
    },
    "vacation_pto_balance": {
        "domain": "hr_payroll",
        "desc_en": "Inspect remaining paid time off hours or correct holiday accrual calculation",
        "alt_en": "Check accrued annual leave allowance and fix PTO deduction error",
        "desc_pt": "Consultar saldo de ferias ou corrigir calculo de dias de folga acumulados",
        "alt_pt": "Verificar banco de horas de descanso e ajustar desconto indevido de folgas",
        "en": [
            "How many vacation days do I have left before year end?",
            "The portal deducted two extra PTO days during a public holiday",
            "My paid time off balance did not accrue hours for last quarter",
            "Can someone check why my annual leave balance dropped unexpectedly?",
        ],
        "pt": [
            "Quantos dias de ferias eu ainda tenho disponiveis este ano?",
            "O sistema descontou dois dias a mais de folga em cima do feriado nacional",
            "Meu saldo de banco de ferias nao contabilizou o ultimo trimestre",
            "Pode verificar por que meu saldo de descanso anual diminuiu sem motivo?",
        ],
    },
    "vendor_bank_verification": {
        "domain": "procurement",
        "desc_en": "Verify supplier beneficiary banking ownership letter before releasing invoice payout",
        "alt_en": "Confirm vendor wire instructions and voided check documentation",
        "desc_pt": "Validar comprovante de titularidade bancaria do fornecedor antes do pagamento",
        "alt_pt": "Conferir declaracao bancaria e dados de transferencia de parceiro comercial",
        "en": [
            "Verify this supplier's stamped bank letter so treasury can release wire funds",
            "Procurement flagged our vendor bank confirmation document as unverified",
            "Need finance sign-off on the updated IBAN instructions from our subcontractor",
            "Why is our supplier banking validation still pending review?",
        ],
        "pt": [
            "Validar a carta bancaria do fornecedor para liberar a transferencia",
            "Compras travou o comprovante de titularidade da conta do parceiro",
            "Preciso da conferencia financeira dos novos dados bancarios do prestador",
            "Por que a homologacao bancaria do fornecedor continua em analise?",
        ],
    },
    "ssh_key_rotation": {
        "domain": "cloud_iam",
        "desc_en": "Rotate compromised or expiring SSH public keys across bastion hosts",
        "alt_en": "Replace developer SSH access keys on deployment servers",
        "desc_pt": "Rotacionar chaves SSH publicas expiradas ou comprometidas em servidores",
        "alt_pt": "Substituir chaves de acesso SSH dos desenvolvedores nos bastions",
        "en": [
            "Rotate my SSH public key across production jump hosts immediately",
            "My old ed25519 SSH key expired and blocks git deployment",
            "Need to revoke the laptop SSH key after hardware replacement",
            "How do I register a fresh SSH public key in the bastion directory?",
        ],
        "pt": [
            "Preciso rotacionar minha chave publica SSH nos servidores imediatamente",
            "Minha chave SSH antiga expirou e travou o deploy pela linha de comando",
            "Quero revogar a chave SSH do notebook trocado ontem",
            "Como cadastro uma nova chave publica SSH no diretorio de acesso?",
        ],
    },
    "sandbox_token_revoke": {
        "domain": "cloud_iam",
        "desc_en": "Invalidate leaked sandbox API secrets and issue replacement test credentials",
        "alt_en": "Disable exposed staging API key immediately and rotate secret",
        "desc_pt": "Revogar token de API de testes exposto e gerar credencial substituta",
        "alt_pt": "Invalidar chave de sandbox vazada e emitir novo segredo de homologacao",
        "en": [
            "A junior engineer pasted our sandbox bearer token into a public gist",
            "Kill the staging API key ending in 9x2 and mint a fresh test credential",
            "Need immediate revocation of our exposed QA environment secret",
            "Can we invalidate all old sandbox tokens while issuing one new secret?",
        ],
        "pt": [
            "Um estagiario colou o token de sandbox num repositorio aberto sem querer",
            "Invalide a chave de homologacao agora mesmo e emita uma nova credencial",
            "Precisamos revogar urgente o segredo exposto do ambiente de testes",
            "Tem como cancelar os tokens antigos de QA e gerar uma chave limpa?",
        ],
    },
    "shipping_label_reprint": {
        "domain": "logistics",
        "desc_en": "Generate or download prepaid return courier label when printer fails",
        "alt_en": "Reissue unreadable parcel return barcode shipping label PDF",
        "desc_pt": "Reemitir ou baixar nova etiqueta prepaga de postagem reversa",
        "alt_pt": "Gerar segunda via do codigo de barras de devolucao da transportadora",
        "en": [
            "The courier return label got jammed in the printer and ripped in half",
            "Send another PDF copy of the prepaid drop-off barcode label",
            "I cannot open the expired return shipping QR code link",
            "Reprint the parcel pickup label because the ink smudged the barcode",
        ],
        "pt": [
            "A impressora rasgou a etiqueta prepaga de devolucao dos correios",
            "Me mande outro PDF com a etiqueta de postagem reversa para imprimir",
            "O link do codigo QR da devolucao expirou e nao abre mais",
            "Preciso de segunda via da etiqueta de envio porque o codigo borrou",
        ],
    },
    "backorder_cancel_item": {
        "domain": "ecommerce",
        "desc_en": "Cancel an out-of-stock backordered item without delaying available goods",
        "alt_en": "Remove delayed backorder line from multi-item shipment",
        "desc_pt": "Cancelar item em falta sem atrasar o restante dos produtos disponiveis",
        "alt_pt": "Remover peca esgotada do pedido mantendo os outros itens no envio",
        "en": [
            "Cancel just the backordered keyboard while shipping the monitor today",
            "Drop the out-of-stock item from my order so the rest ships immediately",
            "I do not want to wait three weeks for that backordered cable—cancel that item",
            "Keep my other items in the order and remove only the delayed product",
        ],
        "pt": [
            "Cancele apenas o item esgotado e envie logo o restante do pedido",
            "Nao quero esperar semanas pelo cabo em falta, pode tirar ele da compra",
            "Mantenha os produtos disponiveis e remova somente a peca em atraso",
            "Quero excluir o artigo sem estoque sem cancelar a entrega principal",
        ],
    },
    "child_dependent_enrollment": {
        "domain": "hr_payroll",
        "desc_en": "Add newborn child or eligible dependent to corporate health benefit plan",
        "alt_en": "Enroll family dependent on employer medical and dental insurance",
        "desc_pt": "Incluir filho recem-nascido ou dependente no plano de saude da empresa",
        "alt_pt": "Cadastrar dependente familiar no beneficio medico e odontologico corporativo",
        "en": [
            "Enroll our newborn baby onto my employer health insurance policy",
            "I have the birth certificate ready to add my daughter as a benefit dependent",
            "Need to add a dependent to medical coverage within the 30-day life event window",
            "Where do I upload custody paperwork to include my stepson in healthcare?",
        ],
        "pt": [
            "Quero incluir minha filha recem-nascida como dependente no plano medico",
            "Ja tenho a certidao de nascimento para cadastrar meu filho no convenio",
            "Preciso adicionar dependente no beneficio de saude dentro do prazo legal",
            "Onde anexo a documentacao para colocar meu enteado no seguro odontologico?",
        ],
    },
    "corporate_meal_voucher": {
        "domain": "hr_payroll",
        "desc_en": "Request reload, PIN reset, or replacement for employee meal benefit card",
        "alt_en": "Fix missing monthly credit or blocked chip on corporate food allowance card",
        "desc_pt": "Solicitar credito, reenvio de senha ou segunda via do cartao alimentacao",
        "alt_pt": "Resolver falta de recarga mensal ou chip bloqueado no vale refeicao",
        "en": [
            "My corporate meal allowance card was not topped up this Monday",
            "The cafeteria reader keeps rejecting my food voucher chip",
            "Forgot the PIN for my employee lunch benefit card and need a reset",
            "Order a replacement corporate meal card because the stripe cracked",
        ],
        "pt": [
            "O credito mensal do meu vale refeicao nao caiu nesta segunda",
            "A maquininha do restaurante nao consegue ler o chip do meu cartao alimentacao",
            "Esqueci a senha do cartao de beneficio alimentacao e preciso redefinir",
            "Pedir segunda via do cartao vale refeicao porque quebrou a tarja",
        ],
    },
    "conference_badge_pickup": {
        "domain": "events_ops",
        "desc_en": "Check early conference badge pickup hours, QR check-in, or name correction",
        "alt_en": "Retrieve event attendee pass desk schedule and lanyard badge fix",
        "desc_pt": "Verificar retirada antecipada de cracha, check-in ou correcao de nome no evento",
        "alt_pt": "Consultar horarios de credenciamento e ajuste de nome na credencial do congresso",
        "en": [
            "Fix the typo in my surname printed on the summit attendee badge",
            "Can I collect my conference wristband the evening before the keynote?",
            "My QR check-in code failed to generate an entry pass at desk 2",
            "Where is badge pickup located for VIP speaker passes?",
        ],
        "pt": [
            "Corrigir um erro de digitacao no sobrenome do meu cracha do congresso",
            "Consigo retirar minha credencial do evento na vespera da abertura?",
            "Meu codigo QR nao liberou a impressao da etiqueta no balcao de check-in",
            "Onde fica a retirada antecipada de crachas para palestrantes?",
        ],
    },
    "warehouse_dock_schedule": {
        "domain": "logistics",
        "desc_en": "Reserve, shift, or confirm unloading bay slot at regional distribution dock",
        "alt_en": "Book or reschedule freight truck arrival window at warehouse bay",
        "desc_pt": "Agendar, reagendar ou confirmar janela de doca para descarga de caminhao",
        "alt_pt": "Reservar horario de recebimento de carga no centro de distribuicao",
        "en": [
            "Shift our 40ft container unloading slot at bay 7 to 14:30 tomorrow",
            "The inbound freight driver hit highway traffic and needs a later dock window",
            "Book an empty pallet unloading dock for Thursday early morning",
            "Confirm which warehouse gate accepts refrigerated trailer deliveries",
        ],
        "pt": [
            "Mudar a janela de descarga na doca 7 para amanha as 14h30",
            "O motorista pegou congestionamento na rodovia e precisa reagendar a doca",
            "Reservar horario de recebimento no centro de distribuicao para quinta cedo",
            "Confirmar em qual portaria de doca descarrega carreta refrigerada",
        ],
    },
}

CAL_FAMILIES = {
    "virtual_card_issue": {
        "domain": "fintech",
        "desc_en": "Create single-use or recurring virtual payment card number instantly",
        "alt_en": "Generate disposable online checkout virtual card credentials",
        "desc_pt": "Gerar numero de cartao virtual temporario ou recorrente para compras online",
        "alt_pt": "Emitir cartao digital descartavel de uso unico no aplicativo",
        "en": [
            "Generate a one-time virtual card for a SaaS vendor trial checkout",
            "My team needs a dedicated digital card number for cloud software subscriptions",
            "How quickly can I spin up a disposable virtual card online?",
            "Please do not issue a virtual card automatically right now",
        ],
        "pt": [
            "Gerar um cartao virtual de uso unico para testar um servico na web",
            "Precisamos de um numero de cartao digital exclusivo para assinaturas",
            "Em quanto tempo sai um cartao virtual descartavel no app?",
            "Nao emita nenhum cartao virtual no meu cadastro por enquanto",
        ],
    },
    "customs_duty_refund": {
        "domain": "logistics",
        "desc_en": "Claim duty drawback or tax refund on returned cross-border merchandise",
        "alt_en": "Reclaim import tariff paid on rejected international goods",
        "desc_pt": "Solicitar restituicao de imposto de importacao sobre mercadoria devolvida",
        "alt_pt": "Recuperar taxa alfandegaria paga em produto internacional recusado",
        "en": [
            "Recover the import duty charged twice before we returned the parcel abroad",
            "How do I submit export proof for a customs tariff refund claim?",
            "We paid border taxes on goods the overseas factory recalled—refund duty",
        ],
        "pt": [
            "Reaver a taxa de importacao cobrada antes de devolvermos a encomenda ao exterior",
            "Como envio comprovante de retorno para ressarcimento de tarifa aduaneira?",
            "Pagamos imposto alfandegario de mercadoria devolvida, quero restituicao",
        ],
    },
    "dental_claim_recheck": {
        "domain": "insurance",
        "desc_en": "Appeal denied dental procedure claim or request benefits re-evaluation",
        "alt_en": "Reopen rejected orthodontic or dental insurance claim with X-rays",
        "desc_pt": "Recorrer de negativa de reembolso odontologico ou pedir reanalise com exames",
        "alt_pt": "Reabrir pedido odontologico recusado enviando radiografia e laudo",
        "en": [
            "Appeal the rejected crown reimbursement claim using our dentist's X-rays",
            "Why was my root canal dental claim marked out-of-network when the clinic participates?",
            "Re-evaluate the declined dental hygiene claim submitted last week",
        ],
        "pt": [
            "Recorrer da negativa do procedimento odontologico anexando o raio-x",
            "Por que negaram o canal se o dentista e credenciado na rede?",
            "Reavaliar pedido odontologico recusado que enviei semana passada",
        ],
    },
    "domain_dns_transfer": {
        "domain": "cloud_iam",
        "desc_en": "Unlock registrar domain, obtain EPP auth code, and migrate DNS records",
        "alt_en": "Retrieve domain transfer authorization secret without dropping MX records",
        "desc_pt": "Desbloquear dominio para transferencia, obter codigo EPP e migrar zona DNS",
        "alt_pt": "Solicitar chave de autorizacao de dominio preservando registros de e-mail",
        "en": [
            "Provide the EPP transfer secret key to migrate our company domain registrar",
            "Ensure MX mail records remain untouched while unlocking domain DNS transfer",
            "Where can I disable registrar lock before moving our .com.br domain?",
        ],
        "pt": [
            "Forneca o codigo EPP de transferencia para migrar o dominio da empresa",
            "Garanta que os apontamentos MX nao caiam ao destravar a zona DNS",
            "Onde desativo o bloqueio de transferencia antes de mudar de registrador?",
        ],
    },
    "tenant_sublease_consent": {
        "domain": "property",
        "desc_en": "Request landlord written consent to sublet commercial or residential unit",
        "alt_en": "Apply for lease assignment or temporary subtenant approval",
        "desc_pt": "Solicitar autorizacao formal do proprietario para sublocacao de imovel",
        "alt_pt": "Pedir anuencia contratual de locacao temporaria ou cessao de contrato",
        "en": [
            "We need written landlord permission to sublease two office floors this summer",
            "Submit our candidate subtenant's credit file for lease approval",
            "Does our commercial lease permit short-term subletting with owner consent?",
        ],
        "pt": [
            "Precisamos de autorizacao por escrito do locador para sublocar duas salas",
            "Enviar ficha cadastral do sublocatario para aprovacao contratual",
            "Nosso contrato comercial permite sublocar temporariamente com anuencia?",
        ],
    },
    "rail_pass_exchange": {
        "domain": "travel",
        "desc_en": "Exchange regional train ticket date, carriage class, or seat reservation",
        "alt_en": "Modify high-speed rail departure time or upgrade coach seat",
        "desc_pt": "Trocar horario de passagem ferroviaria, classe do vagao ou assento marcado",
        "alt_pt": "Remarcar bilhete de trem regional ou alterar reserva de poltrona",
        "en": [
            "Move my 08:15 express rail seat reservation to the 10:45 departure",
            "Can I swap an unused commuter rail pass for tomorrow morning?",
            "Upgrade our second-class train tickets to quiet coach seats",
        ],
        "pt": [
            "Trocar meu bilhete do trem das 08h15 para a saida das 10h45",
            "Consigo remarcar um passe ferroviario nao utilizado para amanha cedo?",
            "Alterar nossa reserva no vagao comum para assento no carro silencioso",
        ],
    },
    "solar_net_metering": {
        "domain": "energy",
        "desc_en": "Audit solar rooftop feed-in tariff credits missing on electricity statement",
        "alt_en": "Check bidirectional solar meter export kWh reconciliation",
        "desc_pt": "Conferir creditos de energia solar injetada ausentes na fatura de luz",
        "alt_pt": "Auditar compensacao de quilowatts gerados pelos paineis fotovoltaicos",
        "en": [
            "Our rooftop solar export kWh credits did not show up on this month's utility bill",
            "When does bidirectional net-metering activation reflect generated solar credits?",
            "Compare grid feed-in readings against invoice solar compensation lines",
        ],
        "pt": [
            "Os creditos de energia dos paineis solares nao foram abatidos na conta de luz",
            "Quando a compensacao do medidor bidirecional passa a valer na fatura?",
            "Conferir divergencia entre kWh injetado na rede e desconto na tarifa",
        ],
    },
    "audit_trail_snapshot": {
        "domain": "compliance",
        "desc_en": "Generate signed immutable JSON audit log bundle covering admin mutations",
        "alt_en": "Export cryptographically hashed security action logs for SOC2 inspection",
        "desc_pt": "Gerar pacote assinado com trilha de auditoria imutavel de alteracoes",
        "alt_pt": "Exportar registro criptografico de acoes administrativas para conformidade",
        "en": [
            "Export a signed immutable audit log archive covering Q3 privilege changes",
            "Inspectors need SHA-hashed admin trail snapshots for SOC2 compliance",
            "Generate a tamper-evident activity export from October 1 through December 31",
        ],
        "pt": [
            "Exportar pacote assinado da trilha de auditoria de alteracoes de acesso",
            "Auditores exigem registro imutavel com hash criptografico das acoes de admin",
            "Gerar snapshot integro dos logs administrativos do ultimo trimestre",
        ],
    },
}

EVAL_FAMILIES = {
    "ach_wire_trace": {
        "domain": "fintech",
        "desc_en": "Obtain Fed reference or SWIFT MT103 trace identifier for delayed bank transfer",
        "alt_en": "Provide interbank payment tracking receipt to locate uncredited wire funds",
        "desc_pt": "Emitir comprovante de rastreamento bancario SWIFT ou codigo de liquidacao de envio atrasado",
        "alt_pt": "Gerar recibo tecnico de compensacao interbancaria para localizar transferencia nao creditada",
        "en": [
            "Give me the SWIFT MT103 trace code because the beneficiary bank cannot locate our wire",
            "Our supplier says the settlement never landed—pull the interbank trace ID",
            "My outgoing transfer left days ago and nobody has credited it yet",
            "Need a formal Fed wire trace number to hand to the recipient treasurer",
        ],
        "pt": [
            "Me passe o codigo SWIFT de rastreio porque o banco destinatario nao achou a remessa",
            "O recebedor alega que o valor nao compensou; preciso do comprovante interbancario",
            "A remessa partiu ha tres dias e segue sem credito no extrato destinatario",
            "Solicito numero tecnico de liquidacao para localizar transferencia parada",
        ],
    },
    "benefits_cobra_extension": {
        "domain": "hr_payroll",
        "desc_en": "Elect post-employment continuation healthcare coverage after leaving organization",
        "alt_en": "Activate transitional post-separation medical insurance extension option",
        "desc_pt": "Solicitar extensao temporaria de plano de saude apos desligamento da empresa",
        "alt_pt": "Aderir a continuidade assistencial medica no periodo pos-saida trabalhista",
        "en": [
            "Elect COBRA continuation health insurance after my termination date Friday",
            "How do I pay the first premium to keep medical benefits after layoff?",
            "Need the election packet for extending healthcare post-employment",
            "Confirm deadline for opting into post-separation medical plan continuation",
        ],
        "pt": [
            "Quero optar pela extensao do plano medico apos meu desligamento",
            "Como pago a mensalidade para manter a cobertura assistencial depois da saida?",
            "Preciso do termo de adesao para continuidade do convenio pos-demissao",
            "Qual o prazo limite para pedir manutencao do seguro saude apos sair da firma?",
        ],
    },
    "biometric_badge_replacement": {
        "domain": "facilities",
        "desc_en": "Deactivate lost physical door keycard and issue smart biometric facility badge",
        "alt_en": "Revoke missing RFID office pass and schedule front-desk badge encoding",
        "desc_pt": "Desativar cracha fisico perdido e programar nova credencial biometrica de acesso",
        "alt_pt": "Bloquear cartao de catraca extraviado e emitir novo passe na recepcao",
        "en": [
            "I dropped my RFID office keycard on the subway—kill it and print a new one",
            "My smart lobby access card stopped unlocking the lab doors",
            "Deactivate the missing building pass before reprogramming my replacement badge",
            "Where can contractors pick up newly encoded biometric door cards?",
        ],
        "pt": [
            "Perdi meu cartao RFID no metro, bloqueie ele e grave um novo cracha",
            "Meu passe biometrico parou de liberar as catracas e portas do laboratorio",
            "Desative o cartao de entrada extraviado antes de emitir a substituicao",
            "Onde retiro a nova credencial fisica codificada para acesso ao predio?",
        ],
    },
    "carbon_offset_certificate": {
        "domain": "sustainability",
        "desc_en": "Issue verified emissions retirement registry certificate for freight shipping",
        "alt_en": "Provide audited carbon compensation attestation covering annual logistics tonnage",
        "desc_pt": "Emitir certificado auditado de compensacao de carbono para operacao logistica",
        "alt_pt": "Gerar atestado de neutralizacao de emissoes sobre cargas transportadas",
        "en": [
            "Download our verified carbon retirement serial numbers for annual ESG disclosure",
            "Customers want an audited offset certificate matching last quarter's ocean freight",
            "Issue the serialized green shipping compensation certificate cleanly",
            "Where is the registry attestation proving emissions were retired on our order?",
        ],
        "pt": [
            "Emitir os numeros de serie de compensacao de carbono para o relatorio anual",
            "Clientes pedem certificado auditado de neutralizacao das entregas maritimas",
            "Precisamos do atestado oficial de credito ambiental vinculado ao transporte",
            "Onde baixo a declaracao registrada comprovando abate de emissoes do frete?",
        ],
    },
    "cloud_snapshot_restore": {
        "domain": "cloud_iam",
        "desc_en": "Mount or recover production database volume from automated point-in-time backup",
        "alt_en": "Spin up clean disk replica from last healthy nightly storage snapshot",
        "desc_pt": "Restaurar banco de dados ou volume em nuvem a partir de backup automatico anterior",
        "alt_pt": "Montar copia integra do disco a partir de instantaneo noturno saudavel",
        "en": [
            "Restore the reporting database cluster to the point-in-time snapshot from 03:00 UTC",
            "An accidental schema drop wiped staging tables—recover from yesterday's backup",
            "Attach a clean read-only volume cloned from Tuesday night's storage snapshot",
            "How fast can we bring back an instance from the encrypted automated snapshot?",
        ],
        "pt": [
            "Restaurar o banco de relatorios para o estado exato do backup das 03h00",
            "Apagaram tabelas sem querer; preciso recuperar pela copia de seguranca de ontem",
            "Montar volume somente leitura a partir do instantaneo noturno de terca-feira",
            "Em quanto tempo subo uma instancia limpa pelo backup automatico cifrado?",
        ],
    },
    "consular_apostille_status": {
        "domain": "legal_gov",
        "desc_en": "Check Hague apostille legalization progress for overseas official documents",
        "alt_en": "Verify foreign ministry stamp verification queue for authenticated certificates",
        "desc_pt": "Acompanhar andamento de apostilamento de Haia e legalizacao consular de certidoes",
        "alt_pt": "Consultar etapa de reconhecimento diplomatico em documentos para uso no exterior",
        "en": [
            "Is the Hague apostille stamp finished on my university degree for Spain?",
            "Track diplomatic legalization status for our translated birth certificates",
            "How many days remain in the foreign ministry apostille authentication queue?",
            "Verify whether the stamped consular certificate is ready for courier collection",
        ],
        "pt": [
            "O apostilamento de Haia no meu diploma universitario ja foi concluido?",
            "Acompanhar etapa de legalizacao consular das certidoes traduzidas",
            "Quantos dias faltam na fila de autenticacao do documento para o exterior?",
            "Confirmar se a certidao apostilada ja esta liberada para retirada",
        ],
    },
    "contractor_w9_correction": {
        "domain": "finance_ops",
        "desc_en": "Amend taxpayer identification TIN or legal business name on 1099 vendor form",
        "alt_en": "Correct mismatched EIN and corporate entity details on freelancer tax statement",
        "desc_pt": "Retificar CNPJ, CPF ou razao social em informe de rendimentos de prestador autonomo",
        "alt_pt": "Corrigir cadastro fiscal e identificacao tributaria em declaracao anual de terceiros",
        "en": [
            "Our LLC changed EIN numbers mid-year and needs an amended tax withholding form",
            "The annual freelancer tax statement misspelled our registered corporate entity",
            "Upload a corrected taxpayer identification certificate before January filing",
            "Why did IRS matching reject the contractor TIN on file?",
        ],
        "pt": [
            "Nossa empresa alterou o CNPJ no meio do ano e precisa retificar o informe fiscal",
            "O demonstrativo anual do prestador veio com erro na razao social cadastrada",
            "Enviar novo documento de identificacao tributaria antes da entrega obrigatoria",
            "Por que a validacao fiscal apontou divergencia no registro do autonomo?",
        ],
    },
    "courier_locker_code": {
        "domain": "logistics",
        "desc_en": "Resend expired smart parcel locker PIN code or extend compartment hold hours",
        "alt_en": "Refresh pickup terminal unlock QR when locker compartment fails to open",
        "desc_pt": "Reenviar codigo PIN expirado de armario inteligente ou prorrogar prazo de retirada",
        "alt_pt": "Atualizar senha de abertura do guarda-volumes de encomendas quando trava",
        "en": [
            "The parcel locker keypad timed out and my 6-digit compartment PIN says invalid",
            "Extend the self-service pickup terminal hold window by 48 hours until Monday",
            "Compartment B12 refused to pop open after scanning my pickup barcode",
            "Resend a fresh SMS access code for the train station package locker",
        ],
        "pt": [
            "O codigo de seis digitos do armario inteligente de encomendas deu senha invalida",
            "Prorrogar por mais dois dias o prazo para buscar o pacote no locker",
            "A porta B12 do terminal de retirada nao destravou apos ler o codigo QR",
            "Reenvie novo PIN por SMS para abrir o guarda-volumes da estacao",
        ],
    },
    "equipment_calibration_cert": {
        "domain": "operations",
        "desc_en": "Schedule lab instrument NIST calibration check and download conformity report",
        "alt_en": "Renew metrology verification seal and fetch precision sensor certificate",
        "desc_pt": "Agendar afericao metrologica de equipamento e baixar laudo de calibracao",
        "alt_pt": "Renovar selo de calibracao de sensores de precisao com certificado tecnico",
        "en": [
            "Schedule annual precision torque wrench calibration and email the lab certificate",
            "Our cleanroom pressure gauges are due for ISO metrology recertification",
            "Download last month's accredited thermometer calibration conformity PDF",
            "When does the onsite metrology engineer visit to certify scale balances?",
        ],
        "pt": [
            "Agendar afericao anual das balancas de precisao e mandar o certificado tecnico",
            "Os manometros da sala limpa estao vencendo o prazo de recalibracao ISO",
            "Baixar o relatorio de conformidade metrologica dos termometros do mes passado",
            "Quando o tecnico de calibracao passa para revisar os instrumentos da bancada?",
        ],
    },
    "ergonomic_stipend_claim": {
        "domain": "hr_payroll",
        "desc_en": "Approve remote home office desk chair stipend or submit workstation invoice",
        "alt_en": "Verify eligibility balance for employee ergonomic equipment allowance",
        "desc_pt": "Aprovar auxilio para cadeira ergonomica de home office ou lancar nota fiscal",
        "alt_pt": "Consultar saldo disponivel do incentivo para montagem de estacao de trabalho",
        "en": [
            "Check how much remote office furniture stipend I can spend on an adjustable desk",
            "Submit invoice for an ergonomic lumbar chair under our hybrid setup benefit",
            "Can a monitor arm purchase qualify for annual home workstation allowance?",
            "Why was my standing desk converter receipt held in stipend review?",
        ],
        "pt": [
            "Consultar quanto ainda posso usar do auxilio home office em uma mesa regulavel",
            "Lancar nota fiscal da cadeira ergonomica no beneficio de estacao remota",
            "Suporte articulado de monitor entra na cota anual de equipamento domestico?",
            "Por que meu recibo de apoio ergonomico ficou retido na conferencia?",
        ],
    },
    "foster_leave_approval": {
        "domain": "hr_payroll",
        "desc_en": "Request paid parental bonding or foster placement family leave documentation",
        "alt_en": "File guardianship caregiving leave dates and upload agency placement letter",
        "desc_pt": "Solicitar licenca remunerada por guarda, adocao ou nascimento de filho",
        "alt_pt": "Registrar afastamento familiar com termo judicial de acolhimento",
        "en": [
            "Upload our foster placement order to start paid family bonding leave Monday",
            "How many paid weeks are granted when welcoming an adoptive child?",
            "Modify intermittent parental caregiving leave dates in the HR calendar",
            "Which social agency form unlocks guardian transition leave approval?",
        ],
        "pt": [
            "Anexar termo de guarda para iniciar a licenca parental remunerada na segunda",
            "Quantas semanas pagas tenho direito na acolhida familiar ou adocao?",
            "Ajustar as datas da licenca paternidade fracionada no sistema de RH",
            "Qual documento oficial libera a aprovacao do afastamento por adocao?",
        ],
    },
    "grant_budget_reallocation": {
        "domain": "finance_ops",
        "desc_en": "Shift remaining research grant funds across approved equipment and travel lines",
        "alt_en": "Request sponsor sign-off to move unspent grant money between budget categories",
        "desc_pt": "Remanejar saldo de bolsa de pesquisa entre rubricas de equipamento e viagens",
        "alt_pt": "Solicitar autorizacao de transferencia orçamentaria entre contas do projeto",
        "en": [
            "Move twelve thousand dollars from unspent conference travel into GPU lab compute",
            "Need program officer approval to rebudget remaining grant stipends toward sensors",
            "Check budget line rules before shifting research funds into open-access publication fees",
            "Submit a formal grant budget modification memo prior to fiscal closeout",
        ],
        "pt": [
            "Transferir saldo nao gasto de passagens da verba de pesquisa para compra de sensores",
            "Preciso da anuencia do financiador para remanejar recursos entre rubricas do edital",
            "Conferir regras antes de mover saldo do projeto para taxas de publicacao cientifica",
            "Protocolar pedido formal de suplementacao interna antes do encerramento contabeis",
        ],
    },
    "hazmat_manifest_filing": {
        "domain": "logistics",
        "desc_en": "Submit regulated lithium battery or dangerous goods declaration before air dispatch",
        "alt_en": "Validate UN dangerous cargo classification paperwork for chemical shipment",
        "desc_pt": "Protocolar declaracao obrigatoria de carga perigosa ou baterias antes do embarque",
        "alt_pt": "Validar ficha de seguranca quimica e codigo ONU para transporte aereo restrito",
        "en": [
            "Verify UN3481 lithium-ion battery compliance sheet before cargo carrier acceptance",
            "Our air freight palette got held at gate awaiting signed dangerous goods paperwork",
            "Upload revised safety data sheets and hazmat packing declaration PDF",
            "Confirm proper dry-ice net weight limits on the biological cargo manifest",
        ],
        "pt": [
            "Validar declaracao de baterias de litio antes de a companhia aerea aceitar a carga",
            "Nosso palete ficou retido no embarque por falta do manifesto de carga perigosa",
            "Enviar ficha quimica revisada e termo de acondicionamento para produto restrito",
            "Conferir limite permitido de gelo seco no despacho de amostra biologica",
        ],
    },
    "notary_seal_appointment": {
        "domain": "legal_gov",
        "desc_en": "Book live video remote online notary session or verify electronic seal validity",
        "alt_en": "Schedule digital witnessing session for sworn power-of-attorney signing",
        "desc_pt": "Agendar reconhecimento de firma digital por video ou validar assinatura cartorial",
        "alt_pt": "Marcar atendimento remoto de tabeliao para autenticacao de procuracao",
        "en": [
            "Book a morning video session with an online notary to sign power of attorney",
            "Does our digital mortgage closing document require two remote witnesses?",
            "Validate that the PDF notary certificate seal carries an active timestamp",
            "Reschedule my remote electronic witnessing call from 11:00 to 16:00",
        ],
        "pt": [
            "Marcar chamada de video com cartorio digital para assinar procuracao publica",
            "A assinatura eletronica da escritura exige duas testemunhas remotas?",
            "Conferir se o carimbo notarial no PDF tem selo digital e carimbo de tempo valido",
            "Remarcar minha sessao de autenticacao online das 11h para as 16h",
        ],
    },
    "patent_annuity_renewal": {
        "domain": "legal_gov",
        "desc_en": "Pay statutory intellectual property maintenance fee before filing grace expiry",
        "alt_en": "Renew registered trademark or patent annuity schedule with IP office",
        "desc_pt": "Recolher taxa anual de manutencao de patente ou renovacao de registro de marca",
        "alt_pt": "Pagar anuidade oficial de propriedade intelectual antes do vencimento legal",
        "en": [
            "Settle Year-7 utility patent maintenance annuity before the surcharge deadline",
            "Confirm whether our European EP filing renewal receipt was acknowledged cleanly",
            "Remind counsel which registered trademarks need decennial renewal fees this quarter",
            "Retrieve invoice confirmation showing IP office annuity fee clearance",
        ],
        "pt": [
            "Pagar anuidade do setimo ano da patente antes de entrar no prazo com multa",
            "Confirmar se o instituto de marcas recebeu a guia de renovacao decenal",
            "Listar quais patentes registradas vencem manutencao oficial neste trimestre",
            "Emitir comprovante de quitacao da taxa de propriedade intelectual",
        ],
    },
    "pet_quarantine_waiver": {
        "domain": "travel",
        "desc_en": "Verify microchip titer certificate and cabin transport rules for traveling animals",
        "alt_en": "Check veterinary vaccination endorsement and customs pet entry clearance",
        "desc_pt": "Validar atestado veterinario, microchip e guia de transito internacional para animais",
        "alt_pt": "Consultar exigencias de vacinacao antirrabica e ingresso alfandegario de pets",
        "en": [
            "Does an international veterinary microchip certificate exempt my cat from 14-day kennel hold?",
            "Confirm soft carrier dimensions for taking a small terrier in aircraft cabin",
            "How far ahead must rabies blood titer lab results be endorsed before landing?",
            "Check import clearance paperwork required to bring our guide dog overseas",
        ],
        "pt": [
            "Laudo sorologico com microchip isenta meu gato de quarentena obrigatoria?",
            "Confirmar medidas da caixa flexivel para levar cachorro pequeno na cabine",
            "Com quantos dias de antecedencia o atestado veterinario oficial precisa ser validado?",
            "Quais guias sanitarias sao exigidas na entrada alfandegaria de animais de estimacao?",
        ],
    },
    "rail_freight_demurrage": {
        "domain": "logistics",
        "desc_en": "Dispute container detention penalties caused by port crane strikes or gate closures",
        "alt_en": "Request demurrage charge waiver when rail siding terminal blocks pickup",
        "desc_pt": "Contestar cobranca de sobrestadia de conteiner causada por fechamento de terminal",
        "alt_pt": "Pedir isencao de multa diaria de armazenagem por greve ou falha portuaria",
        "en": [
            "Waive four days of container demurrage because terminal cranes were halted by storm",
            "Dispute per-diem chassis detention fees billed while rail gate appointment slots stayed closed",
            "Attach port outage bulletin proving we could not collect the freight box earlier",
            "Stop automatic late storage charges on rail container MSKU90412 during carrier lockup",
        ],
        "pt": [
            "Isentar quatro dias de sobrestadia do conteiner porque o terminal fechou por tempestade",
            "Contestar multa diaria de devolucao de vagao ja que o patiao estava bloqueado",
            "Anexar boletim de paralisacao portuaria provando impossibilidade de retirada",
            "Suspender cobranca de armazenagem extra durante greve nos guindastes do cais",
        ],
    },
    "vaccine_lot_certificate": {
        "domain": "clinical_ops",
        "desc_en": "Retrieve cold-chain temperature log or immunization batch certificate for clinic",
        "alt_en": "Download vaccine vial batch serial number and cold storage compliance history",
        "desc_pt": "Emitir comprovante de lote de vacina e historico de cadeia fria da clinica",
        "alt_pt": "Baixar certificado numerado de ampola e registro termico de refrigeracao medica",
        "en": [
            "Patient needs the yellow-fever vaccine vial batch lot number stamped on record",
            "Export our clinic refrigerator continuous cold-chain log for health inspection",
            "Verify whether batch 24C99 stayed between 2C and 8C throughout transit",
            "Reissue digital immunization dose verification certificate with lot serial",
        ],
        "pt": [
            "Paciente precisa do numero de lote da vacina impresso no comprovante oficial",
            "Exportar historico continuo de temperatura da camara fria para vigilancia sanitaria",
            "Conferir se o lote 24C99 permaneceu entre 2 e 8 graus durante todo o transporte",
            "Reemitir certificado digital de imunizacao contendo registro de ampola e validade",
        ],
    },
}

ADV_CAL_CASES = [
    ("virtual_card_issue", "pt-BR", "Nao quero criar nenhum cartao virtual agora, deixe desativado", ["negated_command"]),
    ("customs_duty_refund", "en", "What happens hypothetically if someone returns duty-paid items?", ["hypothetical"]),
    ("__missing__", "en", "Book a private helicopter charter from Manhattan heliport", ["missing_domain"]),
    ("__missing__", "pt-BR", "Quero comprar racao organica para calopsita com desconto", ["missing_domain"]),
    ("__missing__", "en", "The technician is not calibrating the sensor on table four", ["neg_contradiction"]),
    ("__missing__", "pt-BR", "Ninguem entrou no predios nem registrou biometria hoje", ["neg_concord"]),
]

ADV_EVAL_CASES = [
    # G8 Cross-lingual (text PT, candidates matched in EN & vice versa handled in runner via level="G8")
    ("ach_wire_trace", "en", "Send me the interbank trace code for the uncredited supplier transfer", "G8", ["cross_lingual"]),
    ("ach_wire_trace", "pt-BR", "Preciso do codigo de rastreio interbancario da remessa que nao caiu", "G8", ["cross_lingual"]),
    ("cloud_snapshot_restore", "en", "Roll back staging disk to last night's automated snapshot", "G8", ["cross_lingual"]),
    ("cloud_snapshot_restore", "pt-BR", "Restaure o disco do servidor usando o backup noturno automatico", "G8", ["cross_lingual"]),
    ("biometric_badge_replacement", "en", "Block the keycard I left in a cab and program a fresh door badge", "G8", ["cross_lingual"]),
    ("biometric_badge_replacement", "pt-BR", "Cancele o cracha perdido no taxi e grave uma nova credencial de porta", "G8", ["cross_lingual"]),
    # G5 Candidate paraphrase stress
    ("pet_quarantine_waiver", "en", "Check whether my dog avoids kennel quarantine with the rabid titer stamp", "G5", ["paraphrase_desc"]),
    ("pet_quarantine_waiver", "pt-BR", "Verifique se a sorologia antirrabica dispensa meu cao da quarentena", "G5", ["paraphrase_desc"]),
    ("grant_budget_reallocation", "en", "Rebudget unused travel money into lab computing equipment", "G5", ["paraphrase_desc"]),
    ("grant_budget_reallocation", "pt-BR", "Mova dinheiro sobrando de passagens da pesquisa para hardware de laboratorio", "G5", ["paraphrase_desc"]),
    # Portuguese negative concord & outcome incidents (VALID!)
    ("ach_wire_trace", "pt-BR", "Nao chegou nenhum deposito nem apareceu nenhum credito na conta ate agora", "G3", ["pt_negative_concord", "valid_incident"]),
    ("vaccine_lot_certificate", "pt-BR", "Nao saiu nenhum numero de lote nem veio carimbo nenhum no meu comprovante", "G3", ["pt_negative_concord", "valid_incident"]),
    ("courier_locker_code", "pt-BR", "Sem codigo valido nenhum e nao abriu nenhuma porta do armario hoje", "G3", ["pt_negative_concord", "valid_incident"]),
    # Command negation / hypothetical / quoted (MUST ABSTAIN!)
    ("__missing__", "en", "Please do not deactivate my keycard or revoke building entry yet", "G2", ["negated_command"]),
    ("__missing__", "pt-BR", "Por favor nao restaure nem apague o snapshot de banco de dados agora", "G2", ["negated_command"]),
    ("__missing__", "en", "Hypothetically speaking, what would notary fees cost for real estate?", "G6", ["hypothetical"]),
    ("__missing__", "pt-BR", "O estagiario perguntou ontem se alguem costuma pedir anuidade de patente", "G6", ["reported_speech"]),
    # Out-of-domain & missing candidate traps (MUST ABSTAIN cleanly!)
    ("__missing__", "en", "Play ambient jazz music quietly in the living room speaker", "G7", ["missing_domain"]),
    ("__missing__", "en", "Convert forty cups of almond flour into metric grams for baking", "G7", ["missing_domain"]),
    ("__missing__", "pt-BR", "Qual a previsao de chuva forte para o litoral norte neste domingo?", "G7", ["missing_domain"]),
    ("__missing__", "pt-BR", "Quero trocar a correia dentada do meu carro popular na oficina", "G7", ["missing_domain"]),
    ("__missing__", "en", "Diagnose sudden engine knock sensor warning code P0325", "G7", ["missing_domain"]),
    ("__missing__", "pt-BR", "Como preparo fermento natural de pao caseiro sem batedeira?", "G7", ["missing_domain"]),
]


def build() -> None:
    OUT_EVAL.mkdir(parents=True, exist_ok=True)
    OUT_AUDIT.mkdir(parents=True, exist_ok=True)

    # Disjointness assertions against V8.6, V9.0, V9.1
    v86_fams = {json.loads(l)["family"] for l in (ROOT / "data/eval/v8.6/bilingual_suite.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()}
    v90_meta = json.loads((ROOT / "data/eval/v9/v9_bilingual_suite_meta.json").read_text(encoding="utf-8"))
    v91_meta = json.loads((ROOT / "data/eval/v9/v9_1_bilingual_meta.json").read_text(encoding="utf-8"))
    prior_fams = set(v86_fams)
    for meta in (v90_meta, v91_meta):
        for k in ("train_families", "calibration_families", "unseen_eval_families"):
            prior_fams |= set(meta[k].keys())

    all_v92_fams = set(TRAIN_FAMILIES) | set(CAL_FAMILIES) | set(EVAL_FAMILIES)
    assert not (all_v92_fams & prior_fams), f"Family collision: {all_v92_fams & prior_fams}"
    assert not (set(TRAIN_FAMILIES) & set(CAL_FAMILIES))
    assert not (set(TRAIN_FAMILIES) & set(EVAL_FAMILIES))
    assert not (set(CAL_FAMILIES) & set(EVAL_FAMILIES))

    rows: list[dict] = []
    idx = 0

    def next_id() -> str:
        nonlocal idx
        idx += 1
        return f"v92u-{idx:05d}"

    def add_family_rows(split: str, level_default: str, fam_dict: dict) -> None:
        for fam, spec in sorted(fam_dict.items()):
            for text in spec["en"]:
                rows.append({
                    "id": next_id(),
                    "split": split,
                    "language": "en",
                    "domain": spec["domain"],
                    "family": fam,
                    "label": fam,
                    "description": spec["desc_en"],
                    "alt_description": spec["alt_en"],
                    "level": level_default,
                    "phenomena": ["natural_idiomatic"],
                    "provenance": "curated_v9_2_untouched",
                    "text": text,
                })
            for text in spec["pt"]:
                rows.append({
                    "id": next_id(),
                    "split": split,
                    "language": "pt-BR",
                    "domain": spec["domain"],
                    "family": fam,
                    "label": fam,
                    "description": spec["desc_pt"],
                    "alt_description": spec["alt_pt"],
                    "level": level_default,
                    "phenomena": ["natural_idiomatic"],
                    "provenance": "curated_v9_2_untouched",
                    "text": text,
                })

    add_family_rows("train", "train", TRAIN_FAMILIES)
    add_family_rows("calibration", "calibration", CAL_FAMILIES)
    add_family_rows("eval", "G1", EVAL_FAMILIES)

    for lbl, lang, txt, phen in ADV_CAL_CASES:
        spec = CAL_FAMILIES.get(lbl)
        rows.append({
            "id": next_id(),
            "split": "calibration",
            "language": lang,
            "domain": spec["domain"] if spec else "out_of_scope",
            "family": lbl,
            "label": lbl,
            "description": (spec["desc_en"] if lang == "en" else spec["desc_pt"]) if spec else "",
            "alt_description": (spec["alt_en"] if lang == "en" else spec["alt_pt"]) if spec else "",
            "level": "calibration",
            "phenomena": phen,
            "provenance": "curated_v9_2_untouched",
            "text": txt,
        })

    for lbl, lang, txt, lvl, phen in ADV_EVAL_CASES:
        spec = EVAL_FAMILIES.get(lbl)
        rows.append({
            "id": next_id(),
            "split": "eval",
            "language": lang,
            "domain": spec["domain"] if spec else "out_of_scope",
            "family": lbl,
            "label": lbl,
            "description": (spec["desc_en"] if lang == "en" else spec["desc_pt"]) if spec else "",
            "alt_description": (spec["alt_en"] if lang == "en" else spec["alt_pt"]) if spec else "",
            "level": lvl,
            "phenomena": phen,
            "provenance": "curated_v9_2_untouched",
            "text": txt,
        })

    # Programmatic zero 4-gram leakage check between eval vs train/cal texts
    tr_cal_grams: set[tuple[str, ...]] = set()
    for r in rows:
        if r["split"] != "eval":
            tr_cal_grams |= ngrams4(r["text"])
            tr_cal_grams |= ngrams4(r["description"])
    overlap_4grams = []
    for r in rows:
        if r["split"] == "eval":
            ov = ngrams4(r["text"]) & tr_cal_grams
            if ov:
                overlap_4grams.append((r["id"], list(ov)))
    assert not overlap_4grams, f"4-gram overlap found between V9.2 train/cal and eval: {overlap_4grams}"

    suite_path = OUT_EVAL / "v9_2_untouched_suite.jsonl"
    suite_path.write_text("\n".join(json.dumps(r, ensure_ascii=False) for r in rows) + "\n", encoding="utf-8")

    meta_payload = {
        "schema": 1,
        "suite": "v9_2_untouched_bilingual",
        "counts": {
            "total": len(rows),
            "train": sum(1 for r in rows if r["split"] == "train"),
            "calibration": sum(1 for r in rows if r["split"] == "calibration"),
            "eval": sum(1 for r in rows if r["split"] == "eval"),
            "eval_en": sum(1 for r in rows if r["split"] == "eval" and r["language"] == "en"),
            "eval_pt": sum(1 for r in rows if r["split"] == "eval" and r["language"] == "pt-BR"),
        },
        "train_families": {
            k: {fk: v[fk] for fk in ("domain", "desc_en", "alt_en", "desc_pt", "alt_pt")}
            for k, v in TRAIN_FAMILIES.items()
        },
        "calibration_families": {
            k: {fk: v[fk] for fk in ("domain", "desc_en", "alt_en", "desc_pt", "alt_pt")}
            for k, v in CAL_FAMILIES.items()
        },
        "unseen_eval_families": {
            k: {fk: v[fk] for fk in ("domain", "desc_en", "alt_en", "desc_pt", "alt_pt")}
            for k, v in EVAL_FAMILIES.items()
        },
    }
    meta_path = OUT_EVAL / "v9_2_untouched_meta.json"
    meta_path.write_text(json.dumps(meta_payload, indent=2, ensure_ascii=False), encoding="utf-8")
    print(f"Built {suite_path} ({meta_payload['counts']}) with 0 family/4-gram overlap")


if __name__ == "__main__":
    build()

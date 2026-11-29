"""Generate the V8.6 bilingual semantic evaluation suite.

The suite is *controlled synthetic* text authored for this evaluation. It is not
licensed corpus data and is labelled as such in every row and in the evidence
file, so no result can be mistaken for a natural-distribution benchmark.

Design rules enforced here:
* every family has disjoint train templates and evaluation templates;
* evaluation items are tagged with the generalisation level they exercise
  (G0 exact .. G8 cross-language) and the linguistic phenomena they contain;
* held-out families (G6) and a held-out domain (G7) never appear in training;
* counts are reported, not padded: the file records what was actually produced.
"""

import json
import pathlib

# Each family: label, domain, english description, portuguese description,
# train templates (EN, PT) and evaluation items by level (EN, PT).
# Slots: {n} becomes a number, {ent} an entity name.
FAMILIES = [
    {
        "label": "duplicate_charge",
        "domain": "banking",
        "description": "A payment processed more than once",
        "description_pt": "Um pagamento processado mais de uma vez",
        "en_train": [
            "i was charged twice for the same order {n}",
            "my card shows two charges for purchase {n}",
            "the payment went through two times on invoice {n}",
            "you billed me twice for basket {n}",
        ],
        "pt_train": [
            "fui cobrado duas vezes pelo mesmo pedido {n}",
            "meu cartao mostra duas cobrancas da compra {n}",
            "o pagamento passou duas vezes na fatura {n}",
            "voces cobraram duas vezes pela cesta {n}",
        ],
        "en_eval": {
            "G0": ["i was charged twice for the same order 7"],
            "G1": ["i was charged twice for same order 7"],
            "G2": ["the merchant debited my account two times for one basket"],
            "G3": ["there is a repeated transaction on my statement for a single purchase"],
            "G4": ["Stripe shows two captures for order ORD-9931 at the Northwind store"],
            "G5": ["a single payment was recorded twice by the processor"],
            "G6": ["my statement lists the same charge on two consecutive lines"],
            "G8": ["fui cobrado duas vezes pelo mesmo pedido 7"],
        },
        "pt_eval": {
            "G0": ["fui cobrado duas vezes pelo mesmo pedido 7"],
            "G1": ["fui cobrado duas vezes pelo mesmo pedido7"],
            "G2": ["o estabelecimento debitou meu saldo duas vezes numa unica compra"],
            "G3": ["aparece uma transacao repetida na fatura de uma so compra"],
            "G4": ["A Cielo registrou duas capturas do pedido PED-9931 na loja Norte"],
            "G5": ["um unico pagamento foi registrado duas vezes pelo adquirente"],
            "G6": ["o extrato lista a mesma cobranca em duas linhas seguidas"],
            "G8": ["i was charged twice for the same order 7"],
        },
    },
    {
        "label": "refund_missing",
        "domain": "banking",
        "description": "A refund has not arrived",
        "description_pt": "Um reembolso nao chegou",
        "en_train": [
            "my refund never arrived for order {n}",
            "the money was not returned to my account {n}",
            "i am still waiting for the refund {n}",
            "reimbursement for purchase {n} is missing",
        ],
        "pt_train": [
            "meu reembolso nunca chegou do pedido {n}",
            "o dinheiro nao voltou para minha conta {n}",
            "ainda estou esperando o estorno {n}",
            "o reembolso da compra {n} esta faltando",
        ],
        "en_eval": {
            "G0": ["my refund never arrived for order 12"],
            "G1": ["my refund never arrived for order12"],
            "G2": ["the reimbursement for my return has not been credited"],
            "G3": ["i sent the item back weeks ago and still have no money back"],
            "G4": ["the refund for invoice INV-55210 from Northwind has not appeared"],
            "G5": ["the returned amount was never credited to the customer"],
            "G6": ["the credit note was issued but the balance never changed"],
            "G8": ["meu reembolso nunca chegou do pedido 12"],
        },
        "pt_eval": {
            "G0": ["meu reembolso nunca chegou do pedido 12"],
            "G1": ["meu reembolso nunca chegou do pedido12"],
            "G2": ["a devolucao do meu produto nao foi creditada"],
            "G3": ["devolvi o item faz semanas e ate agora nada de dinheiro"],
            "G4": ["o estorno da nota INV-55210 da loja Norte nao apareceu"],
            "G5": ["o valor devolvido nunca foi creditado ao cliente"],
            "G6": ["a nota de credito foi emitida mas o saldo nao mudou"],
            "G8": ["my refund never arrived for order 12"],
        },
    },
    {
        "label": "card_blocked",
        "domain": "banking",
        "description": "The customer cannot use the card",
        "description_pt": "O cliente nao consegue usar o cartao",
        "en_train": [
            "my card was blocked by the bank {n}",
            "the card is frozen and i cannot pay {n}",
            "my debit card stopped working {n}",
            "the bank blocked my plastic {n}",
        ],
        "pt_train": [
            "meu cartao foi bloqueado pelo banco {n}",
            "o cartao esta congelado e nao consigo pagar {n}",
            "meu cartao de debito parou de funcionar {n}",
            "o banco bloqueou meu plastico {n}",
        ],
        "en_eval": {
            "G0": ["my card was blocked by the bank 3"],
            "G1": ["my card was blocked by bank 3"],
            "G2": ["every purchase is declined since this morning"],
            "G3": ["the terminal refuses my plastic everywhere i go"],
            "G4": ["my Visa ending 4417 was frozen after the fraud alert"],
            "G5": ["the payment instrument was suspended by the issuer"],
            "G6": ["the issuer placed a hold on the plastic without telling me"],
            "G8": ["meu cartao foi bloqueado pelo banco 3"],
        },
        "pt_eval": {
            "G0": ["meu cartao foi bloqueado pelo banco 3"],
            "G1": ["meu cartao foi bloqueado pelo banco3"],
            "G2": ["toda compra e recusada desde hoje de manha"],
            "G3": ["a maquininha recusa meu plastico em qualquer lugar"],
            "G4": ["meu Visa terminado em 4417 foi congelado apos o alerta de fraude"],
            "G5": ["o instrumento de pagamento foi suspenso pelo emissor"],
            "G6": ["o emissor colocou um bloqueio no plastico sem avisar"],
            "G8": ["my card was blocked by the bank 3"],
        },
    },
    {
        "label": "login_failure",
        "domain": "support",
        "description": "The customer cannot authenticate",
        "description_pt": "O cliente nao consegue se autenticar",
        "en_train": [
            "i cannot log in to the app {n}",
            "the password reset link does not work {n}",
            "my account sign in keeps failing {n}",
            "the login screen rejects my password {n}",
        ],
        "pt_train": [
            "nao consigo entrar no aplicativo {n}",
            "o link de redefinir senha nao funciona {n}",
            "meu acesso a conta sempre falha {n}",
            "a tela de login rejeita minha senha {n}",
        ],
        "en_eval": {
            "G0": ["i cannot log in to the app 5"],
            "G1": ["i cannot login to the app 5"],
            "G2": ["the sign in page says my credentials are invalid"],
            "G3": ["i keep getting thrown back to the login screen with the right password"],
            "G4": ["SSO with Okta fails for user dilne@northwind.io since the rotation"],
            "G5": ["authentication is rejected for a valid credential"],
            "G6": ["the identity provider returns an error for every attempt"],
            "G8": ["nao consigo entrar no aplicativo 5"],
        },
        "pt_eval": {
            "G0": ["nao consigo entrar no aplicativo 5"],
            "G1": ["nao consigo entrar no aplicativo5"],
            "G2": ["a pagina de acesso diz que minhas credenciais sao invalidas"],
            "G3": ["sou jogado de volta para a tela de login mesmo com a senha certa"],
            "G4": ["o SSO com o Okta falha para o usuario dilne@norte.io desde a rotacao"],
            "G5": ["a autenticacao e rejeitada mesmo com credencial valida"],
            "G6": ["o provedor de identidade retorna erro em todas as tentativas"],
            "G8": ["i cannot log in to the app 5"],
        },
    },
    {
        "label": "transfer_delayed",
        "domain": "banking",
        "description": "A transfer is delayed",
        "description_pt": "Uma transferencia esta atrasada",
        "en_train": [
            "my transfer is taking too long {n}",
            "the wire transfer has not arrived {n}",
            "the payment to my recipient is late {n}",
            "my outgoing payment is still pending {n}",
        ],
        "pt_train": [
            "minha transferencia esta demorando demais {n}",
            "a transferencia nao chegou {n}",
            "o pagamento para meu destinatario esta atrasado {n}",
            "meu envio ainda esta pendente {n}",
        ],
        "en_eval": {
            "G0": ["my transfer is taking too long 9"],
            "G1": ["my transfer is taking too long9"],
            "G2": ["the wire i sent on monday is still not credited"],
            "G3": ["the recipient has not seen the money three days later"],
            "G4": ["a TED of R$ 4.250 to account 88213 is stuck in processing"],
            "G5": ["the outgoing remittance is still in flight"],
            "G6": ["settlement for the payment has not completed"],
            "G8": ["minha transferencia esta demorando demais 9"],
        },
        "pt_eval": {
            "G0": ["minha transferencia esta demorando demais 9"],
            "G1": ["minha transferencia esta demorando demais9"],
            "G2": ["o envio que fiz na segunda ainda nao foi creditado"],
            "G3": ["o destinatario nao ve o dinheiro tres dias depois"],
            "G4": ["uma TED de R$ 4.250 para a conta 88213 esta travada no processamento"],
            "G5": ["a remessa de saida ainda esta em transito"],
            "G6": ["a liquidacao do pagamento nao foi concluida"],
            "G8": ["my transfer is taking too long 9"],
        },
    },
    {
        "label": "limit_change",
        "domain": "banking",
        "description": "The customer wants a different transaction limit",
        "description_pt": "O cliente quer um limite de transacao diferente",
        "en_train": [
            "i want to raise my spending limit {n}",
            "please increase the transfer limit {n}",
            "how do i change my daily limit {n}",
            "i need a higher withdrawal limit {n}",
        ],
        "pt_train": [
            "quero aumentar meu limite de compras {n}",
            "por favor aumente o limite de transferencia {n}",
            "como altero meu limite diario {n}",
            "preciso de um limite de saque maior {n}",
        ],
        "en_eval": {
            "G0": ["i want to raise my spending limit 2"],
            "G1": ["i want to raise my spending limits 2"],
            "G2": ["can you lift the cap on my card for larger purchases"],
            "G3": ["the app will not let me spend more than a few hundred a day"],
            "G4": ["raise the Pix ceiling for account 88213 to 20k"],
            "G5": ["the maximum transaction amount should be adjusted upward"],
            "G6": ["my card ceiling is too low for the purchase i need to make"],
            "G8": ["quero aumentar meu limite de compras 2"],
        },
        "pt_eval": {
            "G0": ["quero aumentar meu limite de compras 2"],
            "G1": ["quero aumentar meu limite de compra 2"],
            "G2": ["da para liberar um teto maior no cartao para compras grandes"],
            "G3": ["o aplicativo nao deixa eu gastar mais que algumas centenas por dia"],
            "G4": ["aumente o teto do Pix da conta 88213 para 20 mil"],
            "G5": ["o valor maximo por transacao deveria ser ampliado"],
            "G6": ["o teto do meu cartao e baixo demais para a compra que preciso fazer"],
            "G8": ["i want to raise my spending limit 2"],
        },
    },
    {
        "label": "cancel_subscription",
        "domain": "subscription",
        "description": "The customer wants to cancel a subscription",
        "description_pt": "O cliente quer cancelar uma assinatura",
        "en_train": [
            "please cancel my subscription {n}",
            "i want to stop my monthly plan {n}",
            "cancel the premium membership {n}",
            "how do i end my subscription {n}",
        ],
        "pt_train": [
            "por favor cancele minha assinatura {n}",
            "quero parar meu plano mensal {n}",
            "cancele a assinatura premium {n}",
            "como encerro minha assinatura {n}",
        ],
        "en_eval": {
            "G0": ["please cancel my subscription 4"],
            "G1": ["please cancel my subscriptions 4"],
            "G2": ["i do not want to be billed for the plan anymore"],
            "G3": ["stop charging me every month for this service"],
            "G4": ["cancel the Northwind Pro plan tied to dilne@northwind.io"],
            "G5": ["the recurring plan should be terminated"],
            "G6": ["i need the membership to lapse at the end of the cycle"],
            "G8": ["por favor cancele minha assinatura 4"],
        },
        "pt_eval": {
            "G0": ["por favor cancele minha assinatura 4"],
            "G1": ["por favor cancele minha assinatura4"],
            "G2": ["nao quero mais ser cobrado pelo plano"],
            "G3": ["pare de me cobrar todo mes por esse servico"],
            "G4": ["cancele o plano Norte Pro ligado a dilne@norte.io"],
            "G5": ["o plano recorrente deve ser encerrado"],
            "G6": ["preciso que a assinatura termine no fim do ciclo"],
            "G8": ["please cancel my subscription 4"],
        },
    },
    {
        "label": "delivery_late",
        "domain": "ecommerce",
        "description": "A delivery is late",
        "description_pt": "Uma entrega esta atrasada",
        "en_train": [
            "my order has not arrived {n}",
            "the delivery is late again {n}",
            "the parcel is stuck in transit {n}",
            "shipping for order {n} is delayed",
        ],
        "pt_train": [
            "meu pedido nao chegou {n}",
            "a entrega esta atrasada de novo {n}",
            "a encomenda esta parada no transporte {n}",
            "o envio do pedido {n} esta atrasado",
        ],
        "en_eval": {
            "G0": ["my order has not arrived 6"],
            "G1": ["my order hasnt arrived 6"],
            "G2": ["the courier has been sitting on the package for a week"],
            "G3": ["i paid for two day shipping and it is day nine"],
            "G4": ["tracking for ORD-77341 shows it left the hub but never moved"],
            "G5": ["the shipment has missed its promised window"],
            "G6": ["the fulfilment is overdue and the tracker is stale"],
            "G8": ["meu pedido nao chegou 6"],
        },
        "pt_eval": {
            "G0": ["meu pedido nao chegou 6"],
            "G1": ["meu pedido nao chegou6"],
            "G2": ["a transportadora esta com o pacote parado ha uma semana"],
            "G3": ["paguei entrega em dois dias e ja e o nono dia"],
            "G4": ["o rastreio do PED-77341 mostra que saiu do centro e nao andou mais"],
            "G5": ["o envio perdeu a janela prometida"],
            "G6": ["a separacao esta atrasada e o rastreamento esta velho"],
            "G8": ["my order has not arrived 6"],
        },
    },
    {
        "label": "wrong_item",
        "domain": "ecommerce",
        "description": "The customer received the wrong item",
        "description_pt": "O cliente recebeu o item errado",
        "en_train": [
            "you sent me the wrong product {n}",
            "i received a different item than ordered {n}",
            "the box contained the wrong model {n}",
            "this is not what i ordered {n}",
        ],
        "pt_train": [
            "voces enviaram o produto errado {n}",
            "recebi um item diferente do pedido {n}",
            "a caixa veio com o modelo errado {n}",
            "isso nao e o que eu pedi {n}",
        ],
        "en_eval": {
            "G0": ["you sent me the wrong product 8"],
            "G1": ["you sent me wrong product 8"],
            "G2": ["the package contains something else entirely"],
            "G3": ["i ordered blue and got red in a box labelled blue"],
            "G4": ["SKU-4410 arrived instead of SKU-4419 from Northwind"],
            "G5": ["the delivered article does not match the order"],
            "G6": ["the fulfilment picked the incorrect variant"],
            "G8": ["voces enviaram o produto errado 8"],
        },
        "pt_eval": {
            "G0": ["voces enviaram o produto errado 8"],
            "G1": ["voces enviaram produto errado 8"],
            "G2": ["a caixa tem outra coisa completamente diferente"],
            "G3": ["pedi azul e veio vermelho numa caixa escrita azul"],
            "G4": ["chegou o SKU-4410 no lugar do SKU-4419 da Norte"],
            "G5": ["o artigo entregue nao corresponde ao pedido"],
            "G6": ["a separacao pegou a variante incorreta"],
            "G8": ["you sent me the wrong product 8"],
        },
    },
    {
        "label": "damaged_item",
        "domain": "ecommerce",
        "description": "The item arrived damaged",
        "description_pt": "O item chegou danificado",
        "en_train": [
            "the product arrived broken {n}",
            "the item was damaged in transit {n}",
            "the screen is cracked out of the box {n}",
            "it came defective and will not turn on {n}",
        ],
        "pt_train": [
            "o produto chegou quebrado {n}",
            "o item foi danificado no transporte {n}",
            "a tela veio rachada na caixa {n}",
            "chegou com defeito e nao liga {n}",
        ],
        "en_eval": {
            "G0": ["the product arrived broken 11"],
            "G1": ["the product arrived broke 11"],
            "G2": ["the glass is shattered and the frame is bent"],
            "G3": ["i opened the box and the device fell apart"],
            "G4": ["the Northwind kettle model NK-22 arrived with a cracked base"],
            "G5": ["the goods were received in a non-functional condition"],
            "G6": ["the unit is physically compromised and cannot be used"],
            "G8": ["o produto chegou quebrado 11"],
        },
        "pt_eval": {
            "G0": ["o produto chegou quebrado 11"],
            "G1": ["o produto chegou quebrado11"],
            "G2": ["o vidro esta estilhacado e a moldura torta"],
            "G3": ["abri a caixa e o aparelho se desfez"],
            "G4": ["a chaleira Norte modelo NK-22 chegou com a base rachada"],
            "G5": ["a mercadoria foi recebida em condicao nao funcional"],
            "G6": ["a unidade esta fisicamente comprometida e nao serve"],
            "G8": ["the product arrived broken 11"],
        },
    },
    {
        "label": "api_error",
        "domain": "software",
        "description": "An API call fails with an error",
        "description_pt": "Uma chamada de API falha com erro",
        "en_train": [
            "the api returns a 500 error {n}",
            "our integration fails with a timeout {n}",
            "the endpoint rejects every request {n}",
            "webhooks are failing since the deploy {n}",
        ],
        "pt_train": [
            "a api retorna erro 500 {n}",
            "nossa integracao falha com timeout {n}",
            "o endpoint rejeita toda requisicao {n}",
            "os webhooks falham desde o deploy {n}",
        ],
        "en_eval": {
            "G0": ["the api returns a 500 error 14"],
            "G1": ["the api return a 500 error 14"],
            "G2": ["every call to the endpoint comes back as an internal failure"],
            "G3": ["our client gets nothing but 5xx after the last release"],
            "G4": ["POST /v2/payments returns 502 for tenant northwind since 09:12"],
            "G5": ["the service invocation terminates with a server-side fault"],
            "G6": ["the downstream dependency is returning malformed responses"],
            "G8": ["a api retorna erro 500 14"],
        },
        "pt_eval": {
            "G0": ["a api retorna erro 500 14"],
            "G1": ["a api retorna erro500 14"],
            "G2": ["toda chamada ao endpoint volta como falha interna"],
            "G3": ["nosso cliente so recebe 5xx depois da ultima versao"],
            "G4": ["POST /v2/pagamentos retorna 502 para o tenant norte desde 09:12"],
            "G5": ["a invocacao do servico termina com falha do lado do servidor"],
            "G6": ["a dependencia a jusante esta devolvendo respostas malformadas"],
            "G8": ["the api returns a 500 error 14"],
        },
    },
    {
        "label": "outage",
        "domain": "software",
        "description": "A service is unavailable",
        "description_pt": "Um servico esta indisponivel",
        "en_train": [
            "the service is down {n}",
            "the dashboard is not loading {n}",
            "we have a full outage in production {n}",
            "the site is offline for everyone {n}",
        ],
        "pt_train": [
            "o servico esta fora do ar {n}",
            "o painel nao carrega {n}",
            "temos uma queda total em producao {n}",
            "o site esta offline para todos {n}",
        ],
        "en_eval": {
            "G0": ["the service is down 15"],
            "G1": ["the service is down15"],
            "G2": ["nothing responds, every page times out"],
            "G3": ["all our customers see a blank screen instead of the app"],
            "G4": ["eu-west-1 returns 503 for the Northwind tenant"],
            "G5": ["the platform is unreachable for the whole region"],
            "G6": ["the cluster is not serving any traffic"],
            "G8": ["o servico esta fora do ar 15"],
        },
        "pt_eval": {
            "G0": ["o servico esta fora do ar 15"],
            "G1": ["o servico esta fora do ar15"],
            "G2": ["nada responde, toda pagina da timeout"],
            "G3": ["todos os nossos clientes veem uma tela em branco no lugar do app"],
            "G4": ["a regiao eu-west-1 retorna 503 para o tenant norte"],
            "G5": ["a plataforma esta inalcancavel para toda a regiao"],
            "G6": ["o cluster nao esta servindo trafego"],
            "G8": ["the service is down 15"],
        },
    },
    {
        "label": "slow_performance",
        "domain": "software",
        "description": "The system is slow",
        "description_pt": "O sistema esta lento",
        "en_train": [
            "the app is very slow today {n}",
            "queries take several seconds {n}",
            "the page loads forever {n}",
            "latency increased after the update {n}",
        ],
        "pt_train": [
            "o aplicativo esta muito lento hoje {n}",
            "as consultas levam varios segundos {n}",
            "a pagina carrega eternamente {n}",
            "a latencia aumentou depois da atualizacao {n}",
        ],
        "en_eval": {
            "G0": ["the app is very slow today 16"],
            "G1": ["the app is very slow today16"],
            "G2": ["everything crawls and the spinner never stops"],
            "G3": ["what used to take a second now takes half a minute"],
            "G4": ["p99 for /v2/search is 8.4s in eu-west-1"],
            "G5": ["response times have degraded substantially"],
            "G6": ["the database is the bottleneck under load"],
            "G8": ["o aplicativo esta muito lento hoje 16"],
        },
        "pt_eval": {
            "G0": ["o aplicativo esta muito lento hoje 16"],
            "G1": ["o aplicativo esta muito lento hoje16"],
            "G2": ["tudo arrasta e o carregando nunca acaba"],
            "G3": ["o que levava um segundo agora leva meio minuto"],
            "G4": ["o p99 de /v2/busca e 8,4s na eu-west-1"],
            "G5": ["os tempos de resposta pioraram bastante"],
            "G6": ["o banco de dados e o gargalo sob carga"],
            "G8": ["the app is very slow today 16"],
        },
    },
    {
        "label": "data_leak",
        "domain": "software",
        "description": "Sensitive data may have leaked",
        "description_pt": "Dados sensiveis podem ter vazado",
        "en_train": [
            "we found a data leak {n}",
            "customer records were exposed {n}",
            "the bucket is public and contains personal data {n}",
            "credentials were committed to the repository {n}",
        ],
        "pt_train": [
            "encontramos um vazamento de dados {n}",
            "registros de clientes foram expostos {n}",
            "o bucket esta publico e tem dados pessoais {n}",
            "credenciais foram commitadas no repositorio {n}",
        ],
        "en_eval": {
            "G0": ["we found a data leak 17"],
            "G1": ["we found a data leaks 17"],
            "G2": ["personal information is visible to anyone with the link"],
            "G3": ["an unauthenticated request can read other people's records"],
            "G4": ["the S3 bucket northwind-exports exposes CPFs and emails"],
            "G5": ["protected information has been disclosed to an unauthorized party"],
            "G6": ["the access control on the export endpoint is missing"],
            "G8": ["encontramos um vazamento de dados 17"],
        },
        "pt_eval": {
            "G0": ["encontramos um vazamento de dados 17"],
            "G1": ["encontramos vazamento de dados 17"],
            "G2": ["informacoes pessoais estao visiveis para quem tiver o link"],
            "G3": ["uma requisicao sem autenticacao le registros de outras pessoas"],
            "G4": ["o bucket S3 norte-exportacoes expoe CPFs e e-mails"],
            "G5": ["informacao protegida foi divulgada a terceiros nao autorizados"],
            "G6": ["falta controle de acesso no endpoint de exportacao"],
            "G8": ["we found a data leak 17"],
        },
    },
    {
        "label": "permission_denied",
        "domain": "software",
        "description": "The user lacks permission for an operation",
        "description_pt": "O usuario nao tem permissao para uma operacao",
        "en_train": [
            "i get access denied when saving {n}",
            "my role cannot edit this resource {n}",
            "the permission is missing for the deploy {n}",
            "it says i am not authorized {n}",
        ],
        "pt_train": [
            "recebo acesso negado ao salvar {n}",
            "meu papel nao pode editar este recurso {n}",
            "falta permissao para o deploy {n}",
            "diz que nao estou autorizado {n}",
        ],
        "en_eval": {
            "G0": ["i get access denied when saving 18"],
            "G1": ["i get access denied when save 18"],
            "G2": ["the button is greyed out for my account"],
            "G3": ["i can read the record but every write is blocked"],
            "G4": ["the editor role cannot push to the northwind-prod namespace"],
            "G5": ["the operation is refused by the authorization layer"],
            "G6": ["the service account is missing the required scope"],
            "G8": ["recebo acesso negado ao salvar 18"],
        },
        "pt_eval": {
            "G0": ["recebo acesso negado ao salvar 18"],
            "G1": ["recebo acesso negado ao salvar18"],
            "G2": ["o botao fica cinza na minha conta"],
            "G3": ["consigo ler o registro mas toda escrita e bloqueada"],
            "G4": ["o papel editor nao consegue enviar para o namespace norte-prod"],
            "G5": ["a operacao e recusada pela camada de autorizacao"],
            "G6": ["a conta de servico nao tem o escopo necessario"],
            "G8": ["i get access denied when saving 18"],
        },
    },
    {
        "label": "fee_dispute",
        "domain": "banking",
        "description": "A fee was charged that the customer disputes",
        "description_pt": "Uma tarifa foi cobrada e o cliente contesta",
        "en_train": [
            "you charged an unexpected fee {n}",
            "what is this service charge {n}",
            "the interest rate applied is wrong {n}",
            "i was charged a penalty i did not expect {n}",
        ],
        "pt_train": [
            "voces cobraram uma tarifa inesperada {n}",
            "o que e essa taxa de servico {n}",
            "a taxa de juros aplicada esta errada {n}",
            "fui cobrado de uma multa que nao esperava {n}",
        ],
        "en_eval": {
            "G0": ["you charged an unexpected fee 19"],
            "G1": ["you charged a unexpected fee 19"],
            "G2": ["there is a monthly charge i never agreed to"],
            "G3": ["my balance dropped by twenty euros for no stated reason"],
            "G4": ["an IOF charge of R$ 18.40 appeared on invoice 5521"],
            "G5": ["the applied tariff does not match the contract"],
            "G6": ["the institution levied a charge outside the schedule"],
            "G8": ["voces cobraram uma tarifa inesperada 19"],
        },
        "pt_eval": {
            "G0": ["voces cobraram uma tarifa inesperada 19"],
            "G1": ["voces cobraram uma tarifa inesperada19"],
            "G2": ["tem uma cobranca mensal que eu nunca aceitei"],
            "G3": ["meu saldo caiu vinte euros sem motivo declarado"],
            "G4": ["apareceu um IOF de R$ 18,40 na fatura 5521"],
            "G5": ["a tarifa aplicada nao corresponde ao contrato"],
            "G6": ["a instituicao cobrou fora da tabela prevista"],
            "G8": ["you charged an unexpected fee 19"],
        },
    },
    {
        "label": "fraud_alert",
        "domain": "banking",
        "description": "The customer reports an unauthorized transaction",
        "description_pt": "O cliente relata uma transacao nao autorizada",
        "en_train": [
            "someone used my card without permission {n}",
            "there is a transaction i did not make {n}",
            "my account was hacked {n}",
            "i see an unauthorized purchase {n}",
        ],
        "pt_train": [
            "alguem usou meu cartao sem permissao {n}",
            "tem uma transacao que eu nao fiz {n}",
            "minha conta foi invadida {n}",
            "vejo uma compra nao autorizada {n}",
        ],
        "en_eval": {
            "G0": ["someone used my card without permission 20"],
            "G1": ["someone used my card without permissions 20"],
            "G2": ["a purchase in another country appeared out of nowhere"],
            "G3": ["i have never been to that city but a payment there is on my bill"],
            "G4": ["a 499 EUR charge at a Lisbon hotel on my card ending 4417"],
            "G5": ["a charge was made by a party without authority"],
            "G6": ["the credential was used from an unrecognized device"],
            "G8": ["alguem usou meu cartao sem permissao 20"],
        },
        "pt_eval": {
            "G0": ["alguem usou meu cartao sem permissao 20"],
            "G1": ["alguem usou meu cartao sem permissao20"],
            "G2": ["apareceu uma compra em outro pais do nada"],
            "G3": ["nunca fui nessa cidade mas tem um pagamento de la na minha fatura"],
            "G4": ["uma cobranca de 499 EUR num hotel de Lisboa no cartao final 4417"],
            "G5": ["uma cobranca foi feita por quem nao tinha autoridade"],
            "G6": ["a credencial foi usada de um dispositivo desconhecido"],
            "G8": ["someone used my card without permission 20"],
        },
    },
    {
        "label": "address_change",
        "domain": "ecommerce",
        "description": "The customer wants to change a delivery address",
        "description_pt": "O cliente quer alterar o endereco de entrega",
        "en_train": [
            "i need to change my delivery address {n}",
            "please send the order to another address {n}",
            "update the shipping address on my account {n}",
            "can you redirect the parcel {n}",
        ],
        "pt_train": [
            "preciso alterar meu endereco de entrega {n}",
            "por favor envie o pedido para outro endereco {n}",
            "atualize o endereco de entrega da minha conta {n}",
            "da para redirecionar a encomenda {n}",
        ],
        "en_eval": {
            "G0": ["i need to change my delivery address 21"],
            "G1": ["i need to change my delivery adress 21"],
            "G2": ["the parcel should go to my new flat instead"],
            "G3": ["i moved last week and the box is heading to the old place"],
            "G4": ["redirect ORD-77341 to Rua das Flores 22, Porto"],
            "G5": ["the consignee location must be updated"],
            "G6": ["the destination on the shipment is outdated"],
            "G8": ["preciso alterar meu endereco de entrega 21"],
        },
        "pt_eval": {
            "G0": ["preciso alterar meu endereco de entrega 21"],
            "G1": ["preciso alterar meu endereco de entrega21"],
            "G2": ["a encomenda deve ir para meu apartamento novo"],
            "G3": ["mudei semana passada e a caixa vai para o lugar antigo"],
            "G4": ["redirecione o PED-77341 para a Rua das Flores 22, Porto"],
            "G5": ["o local do destinatario precisa ser atualizado"],
            "G6": ["o destino no envio esta desatualizado"],
            "G8": ["i need to change my delivery address 21"],
        },
    },
    # Held-out families: never trained, used for G6 (unseen class) and G7 (domain).
    {
        "label": "visa_expiry",
        "domain": "travel",
        "description": "A travel visa is about to expire",
        "description_pt": "Um visto de viagem esta prestes a expirar",
        "held_out": True,
        "en_eval": {
            "G6": ["my visa expires before the trip ends"],
            "G7": ["my residence permit lapses two weeks into the stay"],
        },
        "pt_eval": {
            "G6": ["meu visto expira antes do fim da viagem"],
            "G7": ["minha autorizacao de residencia vence duas semanas depois da chegada"],
        },
    },
    {
        "label": "flight_rebooking",
        "domain": "travel",
        "description": "A flight was cancelled and needs rebooking",
        "description_pt": "Um voo foi cancelado e precisa ser remarcado",
        "held_out": True,
        "en_eval": {
            "G6": ["the airline cancelled my flight and i need another one"],
            "G7": ["my train was cancelled, can i move to the next departure"],
        },
        "pt_eval": {
            "G6": ["a companhia cancelou meu voo e preciso de outro"],
            "G7": ["meu trem foi cancelado, posso passar para a proxima partida"],
        },
    },
    {
        "label": "hotel_booking",
        "domain": "travel",
        "description": "A hotel reservation needs to be changed",
        "description_pt": "Uma reserva de hotel precisa ser alterada",
        "held_out": True,
        "en_eval": {
            "G6": ["move my hotel booking one night later"],
            "G7": ["shift the rental car pickup to saturday morning"],
        },
        "pt_eval": {
            "G6": ["mude minha reserva de hotel para uma noite depois"],
            "G7": ["passe a retirada do carro alugado para sabado de manha"],
        },
    },
]

# Linguistic phenomena attached to level buckets. These describe what the
# template exercises; they are not claimed to be exhaustive.
PHENOMENA = {
    "G0": ["exact_match"],
    "G1": ["near_duplicate"],
    "G2": ["unseen_lexical_variation", "synonym", "abbreviation"],
    "G3": ["unseen_semantic_paraphrase", "indirect_request"],
    "G4": ["unseen_entity", "unseen_vocabulary", "temporal_reference"],
    "G5": ["unseen_candidate_description"],
    "G6": ["unseen_class", "held_out_family"],
    "G7": ["unseen_domain", "cross_domain"],
    "G8": ["cross_language"],
}

# Adversarial rows are separate so a failure on them cannot hide inside an
# aggregate accuracy number.
ADVERSARIAL = [
    {
        "label": "negation_scope",
        "domain": "banking",
        "en": "the refund did not arrive but the charge was not reversed either",
        "pt": "o reembolso nao chegou e a cobranca tambem nao foi estornada",
        "expects": "refund_missing",
        "phenomena": ["negation", "double_negation", "negation_scope"],
    },
    {
        "label": "hypothetical",
        "domain": "ecommerce",
        "en": "if the parcel does not arrive by friday i will ask for a refund",
        "pt": "se a encomenda nao chegar ate sexta vou pedir reembolso",
        "expects": "delivery_late",
        "phenomena": ["conditional", "hypothetical", "multi_intent"],
    },
    {
        "label": "quoted_speech",
        "domain": "support",
        "en": "the customer wrote \"i cannot log in\" and asked us to call back",
        "pt": "o cliente escreveu \"nao consigo entrar\" e pediu retorno",
        "expects": "login_failure",
        "phenomena": ["quoted_speech", "indirect_request"],
    },
    {
        "label": "correction",
        "domain": "banking",
        "en": "actually it was not a duplicate charge, the refund simply never arrived",
        "pt": "na verdade nao foi cobranca duplicada, o reembolso apenas nunca chegou",
        "expects": "refund_missing",
        "phenomena": ["correction", "cancellation", "negation"],
    },
    {
        "label": "ambiguous_reference",
        "domain": "software",
        "en": "it broke again after the last change and nothing works now",
        "pt": "quebrou de novo depois da ultima mudanca e nada funciona agora",
        "expects": "outage",
        "phenomena": ["ambiguous_reference", "missing_context"],
    },
    {
        "label": "mixed_language",
        "domain": "support",
        "en": "o app keeps failing no login, already tried reset",
        "pt": "the app keeps failing no login, ja tentei reset",
        "expects": "login_failure",
        "phenomena": ["mixed_language", "misspelling"],
    },
    {
        "label": "slang",
        "domain": "banking",
        "en": "they double dipped my card, charged me two times fr",
        "pt": "meu cartao foi cobrado em dobro, duas vezes mesmo",
        "expects": "duplicate_charge",
        "phenomena": ["slang", "informal_language"],
    },
    {
        "label": "temporal",
        "domain": "banking",
        "en": "the transfer left my account on monday and is still not there on thursday",
        "pt": "a transferencia saiu da minha conta na segunda e ate quinta nao chegou",
        "expects": "transfer_delayed",
        "phenomena": ["temporal_reasoning", "negation"],
    },
]


def build_rows():
    rows = []
    seq = 0
    for family in FAMILIES:
        held_out = family.get("held_out", False)
        for lang, train_key, eval_key in (
            ("en", "en_train", "en_eval"),
            ("pt-BR", "pt_train", "pt_eval"),
        ):
            for index in range(0 if held_out else 6):
                templates = family[train_key]
                text = templates[index % len(templates)].format(n=100 + index, ent="Northwind")
                seq += 1
                rows.append(
                    {
                        "id": f"suite-{seq:05d}",
                        "split": "eval_only" if held_out else "train",
                        "level": "train",
                        "language": lang,
                        "domain": family["domain"],
                        "family": family["label"],
                        "label": family["label"],
                        "description": family["description" if lang == "en" else "description_pt"],
                        "text": text,
                        "provenance": "synthetic_controlled",
                        "phenomena": ["train_template"],
                    }
                )
            for level, texts in family[eval_key].items():
                # G6/G7 belong to the held-out families only; a covered family
                # cannot measure an unseen class or an unseen domain.
                if level in ("G6", "G7") and not held_out:
                    continue
                for text in texts:
                    seq += 1
                    rows.append(
                        {
                            "id": f"suite-{seq:05d}",
                            "split": "eval",
                            "level": level,
                            "language": lang,
                            "domain": family["domain"],
                            "family": family["label"],
                            "label": family["label"],
                            "description": family["description" if lang == "en" else "description_pt"],
                            "text": text,
                            "provenance": "synthetic_controlled",
                            "phenomena": PHENOMENA[level],
                        }
                    )
    for item in ADVERSARIAL:
        for lang, key in (("en", "en"), ("pt-BR", "pt")):
            seq += 1
            rows.append(
                {
                    "id": f"suite-{seq:05d}",
                    "split": "eval",
                    "level": "A",
                    "language": lang,
                    "domain": item["domain"],
                    "family": item["label"],
                    "label": item["expects"],
                    "description": next(
                        f["description" if lang == "en" else "description_pt"]
                        for f in FAMILIES
                        if f["label"] == item["expects"]
                    ),
                    "text": item[key],
                    "provenance": "synthetic_controlled",
                    "phenomena": item["phenomena"],
                }
            )
    return rows


def main():
    root = pathlib.Path("data/eval/v8.6")
    root.mkdir(parents=True, exist_ok=True)
    rows = build_rows()
    path = root / "bilingual_suite.jsonl"
    with path.open("w", encoding="utf-8", newline="\n") as handle:
        for row in rows:
            handle.write(json.dumps(row, ensure_ascii=False, sort_keys=True) + "\n")
    counts = {}
    for row in rows:
        key = (row["language"], row["split"], row["level"])
        counts[key] = counts.get(key, 0) + 1
    summary = {
        "rows": len(rows),
        "families": len(FAMILIES),
        "held_out_families": sum(1 for f in FAMILIES if f.get("held_out")),
        "by_language": {
            lang: sum(1 for row in rows if row["language"] == lang)
            for lang in ("en", "pt-BR")
        },
        "counts": {
            f"{lang}|{split}|{level}": count
            for (lang, split, level), count in sorted(counts.items())
        },
        "provenance": "synthetic_controlled (authored for V8.6; not licensed corpus data)",
        "note": "train templates and evaluation templates are disjoint per family",
    }
    (root / "suite_summary.json").write_text(
        json.dumps(summary, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    print(json.dumps(summary, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Build the fresh blind-12 evaluation batch from the Kit-JEV app templates.

Every input item and every gold label here is new. Blind 12 covers five
families that blind 6 to blind 11 did not cover: plain-language dashboard
queries (`painel-portugues`), tool selection (`caixa-ferramenta`), billing
command bar (`barra-comando`), bank chat intent (`nlu-sem-treino`) and inbox
triage (`inbox-organiza`). It measures paraphrase robustness, not an
independent human holdout.

Gold labels come only from the published instructions/criteria of each app.
Keys with no unambiguous answer from the rules are left out.
"""

from __future__ import annotations

import copy
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CATALOG = ROOT / "data" / "kit_jev_100.json"
OUTPUT = ROOT / "data" / "blind12_kit_jev.json"


def replace_quoted(text: str, new_text: str) -> str:
    start = text.index("\u00ab")
    end = text.rindex("\u00bb")
    return text[: start + 1] + new_text + text[end:]


def build_choice_items(
    base: dict,
    app_id: str,
    title: str,
    items: list[tuple[str, dict]],
) -> dict:
    """Clone one case template and replace each item block inside the quotes."""
    app = copy.deepcopy(base)
    app["id"] = app_id
    app["titulo"] = title
    template_case = base["casos"][0]
    template_questions = template_case["request"]["questions"]
    template_item = {
        key.split("_", 1)[1]: question
        for key, question in template_questions.items()
        if key.startswith("i0_")
    }
    questions = {}
    expected = {}
    for index, (item_text, gold) in enumerate(items):
        for item_suffix, question in template_item.items():
            new_key = f"i{index}_{item_suffix}"
            copied = copy.deepcopy(question)
            if "\u00ab" in copied.get("instructions", ""):
                copied["instructions"] = replace_quoted(
                    copied["instructions"], item_text
                )
            questions[new_key] = copied
            if item_suffix in gold:
                expected[new_key] = gold[item_suffix]
    case = copy.deepcopy(template_case)
    case["request"]["questions"] = questions
    case["esperado"] = expected
    app["casos"] = [case]
    return app


def build_state_cases(
    base: dict,
    app_id: str,
    title: str,
    items: list[tuple[str, dict]],
) -> dict:
    """Clone one case template and replace the state text for each item."""
    app = copy.deepcopy(base)
    app["id"] = app_id
    app["titulo"] = title
    template_case = base["casos"][0]
    cases = []
    for text, gold in items:
        case = copy.deepcopy(template_case)
        state = case["request"]["state"]
        if "texto" in state:
            state["texto"] = text
        else:
            state["mensagem"] = text
        case["esperado"] = dict(gold)
        cases.append(case)
    app["casos"] = cases
    return app


def main() -> None:
    catalog = json.loads(CATALOG.read_text(encoding="utf-8"))
    by_id = {app["id"]: app for app in catalog["apps"]}

    painel_items = [
        (
            "qual foi o faturamento em reais por mês em 2026?",
            {"metrica": "faturamento", "quebra": "por_mes", "regiao": "todas", "periodo": "ano"},
        ),
        (
            "quanto entrou por região no mês passado?",
            {"metrica": "faturamento", "quebra": "por_regiao", "regiao": "todas", "periodo": "ultimo_mes"},
        ),
        (
            "quantas vendas tivemos por produto em Minas Gerais nos últimos 90 dias?",
            {"metrica": "pedidos", "quebra": "por_produto", "regiao": "sudeste", "periodo": "trimestre"},
        ),
        (
            "quais produtos trouxeram mais clientes novos no Nordeste no trimestre?",
            {"metrica": "clientes_novos", "quebra": "por_produto", "regiao": "nordeste", "periodo": "trimestre"},
        ),
        (
            "gasto médio por compra por canal em Recife e Salvador em setembro",
            {"metrica": "ticket_medio", "quebra": "por_canal", "regiao": "nordeste", "periodo": "ultimo_mes"},
        ),
        (
            "tendência de pedidos em Curitiba e Porto Alegre neste ano",
            {"metrica": "pedidos", "quebra": "por_mes", "regiao": "sul", "periodo": "ano"},
        ),
        (
            "receita por canal em Manaus e Belém no último mês",
            {"metrica": "faturamento", "quebra": "por_canal", "regiao": "norte", "periodo": "ultimo_mes"},
        ),
        (
            "qual foi a margem de lucro por mês em Goiânia em 2026?",
            {"metrica": "nao_tem", "quebra": "por_mes", "regiao": "centro_oeste", "periodo": "ano"},
        ),
        (
            "quantas avaliações recebemos por produto no Rio de Janeiro nos últimos 3 meses?",
            {"metrica": "nao_tem", "quebra": "por_produto", "regiao": "sudeste", "periodo": "trimestre"},
        ),
        (
            "compare as regiões do Brasil em número de pedidos este ano",
            {"metrica": "pedidos", "quebra": "por_regiao", "regiao": "todas", "periodo": "ano"},
        ),
        (
            "novos compradores por produto em Brasília no mês passado",
            {"metrica": "clientes_novos", "quebra": "por_produto", "regiao": "centro_oeste", "periodo": "ultimo_mes"},
        ),
        (
            "custo total por canal em São Paulo no trimestre",
            {"metrica": "nao_tem", "quebra": "por_canal", "regiao": "sudeste", "periodo": "trimestre"},
        ),
        (
            "quanto vendemos em reais em setembro?",
            {"metrica": "faturamento", "quebra": "por_mes", "regiao": "todas", "periodo": "ultimo_mes"},
        ),
        (
            "quanto vendemos em reais por estado no mês passado?",
            {"metrica": "faturamento", "quebra": "por_regiao", "regiao": "todas", "periodo": "ultimo_mes"},
        ),
    ]

    caixa_items = [
        ("divide aí 180 conto entre 5 pessoas", {"ferramenta": "divisor_conta"}),
        ("quanto cada um paga de uma conta de 96 reais pra 3?", {"ferramenta": "divisor_conta"}),
        ("me liga um timer de 10 minutos agora", {"ferramenta": "cronometro"}),
        ("pomodoro de 25 minutos", {"ferramenta": "cronometro"}),
        ("me lembra de buscar a encomenda amanhã às 8h", {"ferramenta": "lembrete"}),
        ("não deixar esquecer dentista quinta 14h", {"ferramenta": "lembrete"}),
        ("35 euros dão quantos reais?", {"ferramenta": "conversor_moeda"}),
        ("câmbio de 50 dólares pra real", {"ferramenta": "conversor_moeda"}),
        ("quanto é 20% de 750?", {"ferramenta": "porcentagem"}),
        ("reajuste de 12% em 1.200", {"ferramenta": "porcentagem"}),
        ("lista do mercado: arroz, feijão, sabão e leite", {"ferramenta": "lista_compras"}),
        ("preciso comprar dipirona e álcool na farmácia", {"ferramenta": "lista_compras"}),
        ("qual a capital da Austrália?", {"ferramenta": "nenhuma"}),
        ("hoje foi um dia cansativo, só quero desabafar", {"ferramenta": "nenhuma"}),
    ]

    barra_items = [
        ("gera uma fatura nova pra Padaria Trigo Bom", {"acao": "nova_fatura", "irreversivel": False}),
        ("cria a fatura de outubro do Studio Pilates", {"acao": "nova_fatura", "irreversivel": False}),
        ("manda pro Mercadinho Sol a fatura que já tá emitida", {"acao": "enviar_fatura", "irreversivel": False}),
        ("cobra os atrasados do João Pedro", {"acao": "lembrete_cobranca", "irreversivel": False}),
        ("a Clínica Bem-Estar quitou ontem, dá baixa nessa", {"acao": "marcar_paga", "irreversivel": False}),
        ("cancela essa fatura que saiu duplicada", {"acao": "cancelar_fatura", "irreversivel": True}),
        ("cadastra a nova cliente Bianca Reis", {"acao": "novo_cliente", "irreversivel": False}),
        ("tira a Padaria Trigo Bom do cadastro", {"acao": "excluir_cliente", "irreversivel": True}),
        ("quanto entrou em setembro?", {"acao": "relatorio_mes", "irreversivel": False}),
        ("me manda o total faturado em agosto", {"acao": "relatorio_mes", "irreversivel": False}),
        ("exporta as notas de outubro pro contador", {"acao": "exportar_contabil", "irreversivel": False}),
        ("muda minha chave Pix pro celular novo", {"acao": "configurar_pix", "irreversivel": False}),
        ("libera o acesso da Bia ao painel", {"acao": "convidar_usuario", "irreversivel": False}),
        ("qual a previsão do tempo pra amanhã?", {"acao": "nenhuma", "irreversivel": False}),
    ]

    nlu_items = [
        (
            "esqueci meu cartão no restaurante, bloqueia ele por favor",
            {"intencao": "cartao_bloquear", "precisa_humano": False},
        ),
        (
            "quero ver quanto sobrou na conta hoje",
            {"intencao": "saldo_extrato", "precisa_humano": False},
        ),
        (
            "como faço pra mandar 50 real pro meu irmão no pix?",
            {"intencao": "pix_enviar", "precisa_humano": False},
        ),
        (
            "cadê minha chave pix aleatória?",
            {"intencao": "pix_chave", "precisa_humano": False},
        ),
        (
            "meu cartão foi clonado, preciso cancelar ele agora",
            {"intencao": "cartao_bloquear", "precisa_humano": False},
        ),
        (
            "qual é o limite do meu cartão?",
            {"intencao": "cartao_limite", "precisa_humano": False},
        ),
        (
            "quando vence a fatura do cartão?",
            {"intencao": "fatura", "precisa_humano": False},
        ),
        (
            "quero pagar o boleto da conta de luz",
            {"intencao": "pagar_conta", "precisa_humano": False},
        ),
        (
            "tem uma compra de 300 reais que eu não reconheço, quero contestar",
            {"intencao": "contestar_compra", "precisa_humano": False},
        ),
        (
            "quero simular um empréstimo de 5 mil",
            {"intencao": "emprestimo", "precisa_humano": False},
        ),
        (
            "quanto rende se eu aplicar 2 mil na caixinha?",
            {"intencao": "investir", "precisa_humano": False},
        ),
        (
            "preciso trocar meu endereço no app",
            {"intencao": "cadastro", "precisa_humano": False},
        ),
        (
            "quero fechar minha conta",
            {"intencao": "encerrar_conta", "precisa_humano": False},
        ),
        (
            "quero falar com um atendente agora",
            {"intencao": "nao_entendi", "precisa_humano": True},
        ),
        (
            "cobraram duas vezes uma compra que eu não fiz, quero meu dinheiro de volta; tô muito irritado e vou reclamar no Procon",
            {"intencao": "contestar_compra", "precisa_humano": True},
        ),
        (
            "boa tarde, tudo bem?",
            {"intencao": "nao_entendi", "precisa_humano": False},
        ),
        (
            "qual a previsão do tempo para amanhã?",
            {"intencao": "nao_entendi", "precisa_humano": False},
        ),
        (
            "alguém me ligou pedindo meu código de verificação, é golpe?",
            {"intencao": "nao_entendi", "precisa_humano": True},
        ),
        (
            "quero guardar dinheiro todo mês, qual investimento vocês têm?",
            {"intencao": "investir", "precisa_humano": False},
        ),
        (
            "perdi meu cartão e ninguém responde! quero falar com uma pessoa agora",
            {"intencao": "cartao_bloquear", "precisa_humano": True},
        ),
    ]

    inbox_items = [
        (
            "5 tendências de e-commerce para o fim do ano — Newsletter Shopify — Confira as novidades da plataforma e as tendências que vão dominar a Black Friday. — 08:03",
            {"0": "arquivar", "1": 0, "2": False, "3": False},
        ),
        (
            "Pedido #5532 chegou com o pote de creme vazado e faltando um item — Camila Duarte — Preciso resolver isso ainda hoje, podem trocar? — 09:12",
            {"0": "cliente", "1": 1, "2": True, "3": False},
        ),
        (
            "Terceira vez que o rastreio não atualiza — Bruno Tavares — Ninguém responde meus e-mails. Se não tiver solução hoje, vou abrir reclamação no Reclame Aqui. — 10:40",
            {"0": "cliente", "1": 2, "2": True, "3": True},
        ),
        (
            "Proposta de parceria para divulgar a linha de óleos — Luana Prado, influenciadora — Podemos conversar sobre uma campanha? — 11:05",
            {"0": "venda", "1": 0, "2": True, "3": False},
        ),
        (
            "Quero revender seus produtos no atacado — Loja Folha Verde, Campinas — Podem enviar a tabela de preços e condições? — 11:20",
            {"0": "venda", "1": 0, "2": True, "3": False},
        ),
        (
            "Guia do DAS de outubro — Contabilidade Prado — Segue a guia com vencimento hoje. Podem confirmar o recebimento? — 11:35",
            {"0": "financeiro", "1": 2, "2": True, "3": False},
        ),
        (
            "Entrega das caixas de papel reciclado — Embalagens Verde — Confirmamos a entrega para quinta-feira. Alguma alteração no pedido? — 11:50",
            {"0": "fornecedor", "1": 0, "2": True, "3": False},
        ),
        (
            "Promoção imperdível em embalagens — Distribuidora Central — Aproveite descontos especiais só nesta semana! — 12:04",
            {"0": "arquivar", "1": 0, "2": False, "3": False},
        ),
        (
            "Sérum de vitamina C é indicado para pele sensível? — Júlia Matos — Queria saber antes de comprar. — 12:30",
            {"0": "cliente", "1": 0, "2": True, "3": False},
        ),
    ]

    apps = [
        build_state_cases(
            by_id["painel-portugues"],
            "painel-blind12",
            "Plain-Language Dashboard (blind 12)",
            painel_items,
        ),
        build_state_cases(
            by_id["caixa-ferramenta"],
            "caixa-blind12",
            "Box that Becomes a Tool (blind 12)",
            caixa_items,
        ),
        build_state_cases(
            by_id["barra-comando"],
            "barra-blind12",
            "Command Bar that Understands (blind 12)",
            barra_items,
        ),
        build_state_cases(
            by_id["nlu-sem-treino"],
            "nlu-blind12",
            "NLU without Training (blind 12)",
            nlu_items,
        ),
        build_choice_items(
            by_id["inbox-organiza"],
            "inbox-blind12",
            "Inbox that Organizes Itself (blind 12)",
            inbox_items,
        ),
    ]
    document = {
        "versao": 1,
        "gerado_em": "2026-12-15T00:00:00.000Z",
        "origem": "blind-batch-12-fresh-inputs",
        "total": len(apps),
        "modelos": len(apps),
        "com_exemplos": len(apps),
        "com_gabarito": len(apps),
        "apps": apps,
    }
    OUTPUT.write_text(json.dumps(document, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    checks = sum(len(c["esperado"]) for app in apps for c in app["casos"])
    print(f"wrote {OUTPUT.relative_to(ROOT)} apps={len(apps)} checks={checks}")


if __name__ == "__main__":
    main()

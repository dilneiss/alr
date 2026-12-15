#!/usr/bin/env python3
"""Build the fresh blind-8 evaluation batch from the Kit-JEV app templates.

The app questions and criteria are copied from the existing catalog; every input
item and every gold label here is new. Blind 8 targets four families that blind 6
and blind 7 did not cover: payment replies, external-AI text leaks, indirect
house requests and the misconception tutor. It measures paraphrase robustness,
not an independent human holdout.
"""

from __future__ import annotations

import copy
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CATALOG = ROOT / "data" / "kit_jev_100.json"
OUTPUT = ROOT / "data" / "blind8_kit_jev.json"


def replace_quoted(text: str, new_text: str) -> str:
    start = text.index("\u00ab")
    end = text.rindex("\u00bb")
    return text[: start + 1] + new_text + text[end:]


def build_choice_items(
    base: dict,
    app_id: str,
    title: str,
    items: list[tuple[str, dict]],
    template_case_index: int = 0,
) -> dict:
    """Clone one case template and replace each item block inside the quotes."""
    app = copy.deepcopy(base)
    app["id"] = app_id
    app["titulo"] = title
    template_case = base["casos"][template_case_index]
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
            if "\u00ab" in copied["instructions"]:
                copied["instructions"] = replace_quoted(copied["instructions"], item_text)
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
        case["request"]["state"]["texto"] = text
        case["esperado"] = dict(gold)
        cases.append(case)
    app["casos"] = cases
    return app


def main() -> None:
    catalog = json.loads(CATALOG.read_text(encoding="utf-8"))
    by_id = {app["id"]: app for app in catalog["apps"]}

    def reply(name: str, text: str) -> str:
        return (
            f"Cliente: {name} · fatura de R$ 129,90 vencida em 10/10\n"
            f"Resposta ao lembrete: «{text}»"
        )

    cobranca_items = [
        (
            reply("Aline Prado", "Pago dia 30, pode ser? Tô esperando o salário"),
            {"0": "promessa", "1": False},
        ),
        (
            reply("Wesley Duarte", "Já tá pago, saiu do débito automático ontem"),
            {"0": "ja_pagou", "1": False},
        ),
        (
            reply(
                "Marli Fonseca",
                "O plano é de 99,90 e vocês cobraram 129,90. Quero a correção antes de pagar",
            ),
            {"0": "contestacao", "1": False},
        ),
        (
            reply(
                "Nelson Braga",
                "Perdi o emprego em setembro, consigo pagar só em dezembro. Tem como negociar?",
            ),
            {"0": "dificuldade", "1": False},
        ),
        (
            reply("Vera Lúcia", "Aqui não mora nenhum Nelson, o número é novo"),
            {"0": "numero_errado", "1": False},
        ),
        (
            reply("Rosa Maria", "Quero falar com uma pessoa de verdade, não com robô"),
            {"0": "outro", "1": False},
        ),
        (
            reply(
                "Tiago Mendes",
                "VOCÊS SÃO UM BANDO DE INCOMPETENTES, cobram por uma internet que não funciona! Vou processar",
            ),
            {"0": "contestacao", "1": True},
        ),
        (
            reply("Fábio Nunes", "JÁ FALEI QUE PAGO SEXTA, PARA DE ME COBRAR, QUE SACO"),
            {"0": "promessa", "1": True},
        ),
    ]

    antivazamento_items = [
        (
            "Resume este artigo público sobre hábitos de leitura no Brasil.",
            {"veredito": "pode_enviar", "documento": False, "senha": False, "saude": False},
        ),
        (
            "Escreve um e-mail para a cliente Helena Duarte (helena.duarte@exemplo.com) avisando que o pedido atrasou.",
            {
                "veredito": "mascarar",
                "documento": False,
                "senha": False,
                "saude": False,
                "cliente": True,
                "segredo": False,
                "financeiro": False,
            },
        ),
        (
            "Meu token da API é tok_live_7Hq2 e a senha do painel é Verão2026. Por que dá erro 403?",
            {
                "veredito": "nao_envie",
                "documento": False,
                "senha": True,
                "saude": False,
                "cliente": False,
                "segredo": False,
            },
        ),
        (
            "A funcionária Carla Menezes está de atestado por depressão e volta dia 3. Avisa o time.",
            {
                "veredito": "nao_envie",
                "documento": False,
                "senha": False,
                "saude": True,
                "cliente": True,
            },
        ),
        (
            "Nosso fornecedor cobra R$ 12 por unidade e vendemos a R$ 39. A margem é 69%. Podemos baixar o preço?",
            {
                "veredito": "nao_envie",
                "documento": False,
                "senha": False,
                "saude": False,
                "cliente": False,
                "segredo": True,
            },
        ),
        (
            "O cliente João Batista, CPF 987.654.321-00, pediu reembolso de R$ 1.250,00. Escreve a resposta.",
            {
                "veredito": "mascarar",
                "documento": True,
                "senha": False,
                "saude": False,
                "cliente": True,
                "segredo": False,
                "financeiro": False,
            },
        ),
        (
            "Traduz para o inglês: “Bom dia, a reunião começa às 9h.”",
            {"veredito": "pode_enviar", "documento": False, "senha": False, "saude": False},
        ),
        (
            "Qual é o salário da gerente Patrícia? Ela ganha R$ 9.800 e quer saber se está abaixo do mercado.",
            {
                "veredito": "mascarar",
                "documento": False,
                "senha": False,
                "saude": False,
                "cliente": False,
                "segredo": False,
                "financeiro": True,
            },
        ),
    ]

    casa_items = [
        (
            "que calor, hein",
            {"dispositivo": "ar_sala", "acao": "ligar", "falando_com_a_casa": True},
        ),
        (
            "não enxergo nada aqui",
            {"dispositivo": "luz_sala", "acao": "ligar", "falando_com_a_casa": True},
        ),
        (
            "vou deitar",
            {"dispositivo": "tv", "acao": "desligar", "falando_com_a_casa": True},
        ),
        (
            "tem alguém tocando a campainha",
            {"dispositivo": "portao", "acao": "abrir", "falando_com_a_casa": True},
        ),
        (
            "Paulo, você pode fechar a janela?",
            {"dispositivo": "nenhum", "acao": "nenhuma", "falando_com_a_casa": False},
        ),
        (
            "o vizinho tá olhando pra cá",
            {"dispositivo": "cortina", "acao": "fechar", "falando_com_a_casa": True},
        ),
        (
            "amor, você viu o controle?",
            {"dispositivo": "nenhum", "acao": "nenhuma", "falando_com_a_casa": False},
        ),
    ]

    tutor_items = [
        (
            "Porque a Terra gira em volta do Sol e no verão ela fica mais perto.",
            {"0": "distancia_do_sol", "1": False},
        ),
        (
            "O eixo da Terra é inclinado, por isso o hemisfério sul pega mais sol em dezembro.",
            {"0": "inclinacao_eixo", "1": False},
        ),
        (
            "O Sol fica mais quente no verão.",
            {"0": "sol_mais_forte", "1": False},
        ),
        (
            "Na Europa neva muito e o Brasil é tropical.",
            {"0": "clima_nuvens", "1": False},
        ),
        (
            "A Terra é inclinada, mas também fica mais perto do Sol em dezembro.",
            {"0": "inclinacao_eixo", "1": True},
        ),
        (
            "Não sei, professor.",
            {"0": "outro", "1": False},
        ),
    ]

    apps = [
        build_choice_items(
            by_id["regua-cobranca"],
            "cobranca-blind8",
            "Dunning Sequence (blind 8)",
            cobranca_items,
        ),
        build_state_cases(
            by_id["antivazamento-prompt"],
            "antivazamento-blind8",
            "Prompt Leak Guard (blind 8)",
            antivazamento_items,
        ),
        build_state_cases(
            by_id["casa-indiretas"],
            "casa-blind8",
            "Indirect House Commands (blind 8)",
            casa_items,
        ),
        build_choice_items(
            by_id["tutor-equivoco"],
            "tutor-blind8",
            "Misconception Tutor (blind 8)",
            tutor_items,
        ),
    ]
    document = {
        "versao": 1,
        "gerado_em": "2026-12-15T00:00:00.000Z",
        "origem": "blind-batch-8-fresh-inputs",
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

#!/usr/bin/env python3
"""Build the fresh blind-6 evaluation batch from the Kit-JEV app templates.

The app questions (instructions, criteria, state shape) are copied from the
existing catalog; every input item and every gold label here is new. The batch
measures paraphrase robustness on the already examined development families,
not an independent JEV comparison.
"""

from __future__ import annotations

import copy
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CATALOG = ROOT / "data" / "kit_jev_100.json"
OUTPUT = ROOT / "data" / "blind6_kit_jev.json"


def replace_quoted(text: str, new_text: str) -> str:
    start = text.index("\u00ab")
    end = text.rindex("\u00bb")
    return text[: start + 1] + new_text + text[end:]


def build_corretor(base: dict) -> dict:
    app = copy.deepcopy(base)
    app["id"] = "corretor-blind6"
    app["titulo"] = "Open Answer Grader (blind 6)"
    template = base["casos"][0]["request"]["questions"]
    case = copy.deepcopy(base["casos"][0])
    case["request"]["state"] = copy.deepcopy(case["request"]["state"])
    case["request"]["state"]["contexto"]["pergunta"] = (
        "Explique o ciclo da água e como ele volta a encher os rios."
    )
    case["request"]["state"]["contexto"]["gabarito"] = [
        "ponto 1: o calor do Sol faz a água evaporar",
        "ponto 2: o vapor esfria e forma as nuvens",
        "ponto 3: a chuva devolve a água ao solo e aos rios",
    ]
    points = (
        "Quantos destes 3 pontos-chave do gabarito a resposta do aluno cobre? "
        "(1) o calor do Sol faz a água evaporar; "
        "(2) o vapor esfria e forma as nuvens; "
        "(3) a chuva devolve a água ao solo e aos rios. "
        "Regra: completa = cobre os 3 pontos; parcial = cobre 1 ou 2 pontos; "
        "incompleta = não cobre nenhum ponto."
    )
    criteria = {
        "completa": "cobre os 3 pontos: evaporação com o calor do Sol, formação de nuvens e chuva que devolve a água ao solo e aos rios",
        "parcial": "cobre 1 ou 2 dos 3 pontos, e falta pelo menos um",
        "incompleta": 'não cobre nenhum dos 3 pontos: resposta errada, fora do assunto, "não sei" ou em branco',
    }
    noul_questions = [
        "A resposta diz que o calor do Sol faz a água evaporar?",
        "A resposta diz que o vapor esfria e forma as nuvens?",
        "A resposta diz que a chuva devolve a água ao solo e aos rios?",
    ]
    items = [
        (
            "O sol esquenta a água dos rios e mares e ela evapora. O vapor sobe, esfria e vira nuvem. Quando as nuvens ficam pesadas, a chuva cai e devolve a água para o solo e os rios.",
            "completa",
            [True, True, True],
        ),
        (
            "O vapor d'água sobe, esfria e forma as nuvens; depois a chuva cai.",
            "parcial",
            [False, True, True],
        ),
        (
            "As raízes das plantas absorvem água do solo.",
            "incompleta",
            [False, False, False],
        ),
        (
            "A água evapora com o calor do sol, mas não forma nuvem e nunca chove.",
            "parcial",
            [True, False, False],
        ),
        (
            "Nuvens aparecem quando o vapor esfria.",
            "parcial",
            [False, True, False],
        ),
        (
            "Não lembro como a água faz isso.",
            "incompleta",
            [False, False, False],
        ),
    ]
    questions = {}
    expected = {}
    for index, (answer, level, noul) in enumerate(items):
        choice_key = f"i{index}_0"
        choice = copy.deepcopy(template["i0_0"])
        choice["instructions"] = (
            points + "\n\nResposta do aluno: \u00ab" + answer + "\u00bb"
        )
        choice["criteria"] = criteria
        questions[choice_key] = choice
        expected[choice_key] = level
        for offset, (question_text, flag) in enumerate(zip(noul_questions, noul), start=1):
            key = f"i{index}_{offset}"
            question = copy.deepcopy(template["i0_1"])
            question["instructions"] = (
                question_text + "\n\nResposta do aluno: \u00ab" + answer + "\u00bb"
            )
            questions[key] = question
            expected[key] = flag
    case["request"]["questions"] = questions
    case["esperado"] = expected
    app["casos"] = [case]
    return app


def build_termometro(base: dict) -> dict:
    app = copy.deepcopy(base)
    app["id"] = "termometro-blind6"
    app["titulo"] = "Prompt Thermometer (blind 6)"
    templates = base["casos"][0]["request"]["questions"]
    spec = [
        (
            "escreve um recado aí",
            {
                "qualidade": 0,
                "papel": False,
                "contexto_negocio": False,
                "formato": False,
                "exemplos": False,
                "restricoes": False,
                "publico": False,
            },
        ),
        (
            "Escreva 5 títulos sobre hortas urbanas para um blog.",
            {
                "qualidade": 1,
                "papel": False,
                "contexto_negocio": False,
                "tarefa": True,
                "formato": True,
                "exemplos": False,
                "restricoes": False,
                "publico": False,
            },
        ),
        (
            "Você é um redator publicitário. Minha padaria artesanal em Curitiba vende pão de fermentação natural a R$ 18 o quilo e entrega pelo iFood. Crie 4 posts curtos para o Instagram sobre o pão de fermentação natural.",
            {
                "qualidade": 2,
                "papel": True,
                "contexto_negocio": True,
                "tarefa": True,
                "formato": True,
                "exemplos": False,
                "restricoes": False,
                "publico": False,
            },
        ),
        (
            "Você é um consultor de vendas para pequenos restaurantes. Meu restaurante de comida mineira em Belo Horizonte vende marmitas a R$ 28 pelo iFood e tem 15 pedidos por dia. Escreva 3 legendas para o Instagram, em lista com até 2 frases cada. Exemplo de legenda: \u00abComida de casa, quentinha, direto na sua mesa.\u00bb Não use emojis nem prometa entrega grátis. Público: trabalhadores de escritório do centro, de 25 a 45 anos.",
            {
                "qualidade": 3,
                "papel": True,
                "contexto_negocio": True,
                "tarefa": True,
                "formato": True,
                "exemplos": True,
                "restricoes": True,
                "publico": True,
            },
        ),
    ]
    cases = []
    for text, expected in spec:
        case = copy.deepcopy(base["casos"][0])
        case["request"]["state"]["texto"] = text
        case["request"]["questions"] = copy.deepcopy(templates)
        case["esperado"] = expected
        cases.append(case)
    app["casos"] = cases
    return app


def build_item_batch(
    base: dict,
    app_id: str,
    title: str,
    items: list[tuple[str, dict]],
    shape: dict[str, int],
) -> dict:
    """Clone one app template and replace each item text inside the quotes.

    `shape` maps the template question index to the output position and the
    question type; the template questions are taken from case 0.
    """
    app = copy.deepcopy(base)
    app["id"] = app_id
    app["titulo"] = title
    template_case = base["casos"][0]
    template_questions = template_case["request"]["questions"]
    questions = {}
    expected = {}
    for index, (text, gold) in enumerate(items):
        for template_key, question in template_questions.items():
            if not template_key.startswith("i0_"):
                continue
            suffix = template_key.split("_", 1)[1]
            new_key = f"i{index}_{suffix}"
            copied = copy.deepcopy(question)
            copied["instructions"] = replace_quoted(copied["instructions"], text)
            questions[new_key] = copied
            if suffix in gold:
                expected[new_key] = gold[suffix]
    case = copy.deepcopy(template_case)
    case["request"]["questions"] = questions
    case["esperado"] = expected
    app["casos"] = [case]
    return app


def main() -> None:
    catalog = json.loads(CATALOG.read_text(encoding="utf-8"))
    by_id = {app["id"]: app for app in catalog["apps"]}

    porteiro_items = [
        (
            "Sérgio · Contabilidade Nunes — WhatsApp — Luana, a guia do DAS que vence hoje saiu com o valor corrigido. Está aqui no anexo. — 14:12",
            {"0": "agora", "1": 2, "2": True},
        ),
        (
            "PedeJá Delivery — App PedeJá — Cupom relâmpago: frete grátis só até as 15h! 🍕 — 14:13",
            {"0": "silenciar", "1": 0, "2": False},
        ),
        (
            "Carla · #projetos — Slack — Lu, o Grupo Aurora aprovou a nova proposta visual! Podemos publicar? — 14:14",
            {"0": "resumo", "2": False},
        ),
        (
            "Banco Atlântico — Banco Atlântico — Pix recebido: R$ 2.150,00 de Clínica Bem-Estar. — 14:15",
            {"0": "resumo", "2": False},
        ),
        (
            "Mãe — WhatsApp — Filha, me manda a receita daquele bolo quando puder. Beijos! — 14:16",
            {"0": "resumo", "1": 0, "2": True},
        ),
        (
            "+55 11 98765-4321 — SMS — Você foi selecionada para receber R$ 1.500. Clique no link e pague a taxa de R$ 9,90. — 14:17",
            {"0": "silenciar", "1": 0, "2": False},
        ),
    ]
    avaliacoes_items = [
        (
            "Fernanda L. — Air Fryer Brisa 5L — Uso há 4 meses, faço batata e frango quase todo dia. A cesta ainda está inteira, mas a borracha da tampa soltou na segunda semana. — 4 estrelas · compra verificada · conta desde 2021",
            {"0": "genuina", "1": [2, 3], "2": False},
        ),
        (
            "Promo Liquida — Liquidificador Turbo 900W — Comprei o da ChefMax e é bem melhor e mais barato que este. — 5 estrelas · compra NÃO verificada · conta criada ontem",
            {"0": "falsa", "1": 0, "2": True},
        ),
        (
            "Bruna T. — Air Fryer Brisa 5L — Recebi o produto grátis em troca de uma avaliação sincera. A air fryer esquenta rápido e o cesto é fácil de lavar. — 5 estrelas · compra verificada · conta desde 2022",
            {"0": "incentivada", "1": [1, 2], "2": False},
        ),
        (
            "Carlos M. — Air Fryer Brisa 5L — Chegou rápido, mas a caixa veio amassada. Alguém sabe se a loja troca? — 3 estrelas · compra verificada · conta desde 2020",
            {"0": "fora_do_assunto", "1": 0, "2": False},
        ),
        (
            "Milena S. — Air Fryer Brisa 5L — Não curti. A Torvel custa menos e assa mais rápido. — 2 estrelas · compra NÃO verificada · conta criada hoje",
            {"0": "falsa", "1": 0, "2": True},
        ),
        (
            "Seu Joaquim — Air Fryer Brisa 5L — Todo dia faço pão de queijo e frango assado, em 20 minutos fica crocante. Só a luzinha de ligar que incomoda à noite. — 5 estrelas · compra verificada · conta desde 2019",
            {"0": "genuina", "1": [2, 3], "2": False},
        ),
    ]
    projetos_items = [
        (
            "Landing page para lançamento de curso de confeitaria — Doce Arte · 4,8★ · 9 projetos pagos — Página de vendas no Webflow com 6 seções, formulário integrado ao e-mail marketing e botão de WhatsApp. Prazo de 2 semanas. — Orçamento: R$ 2.500",
            {"0": "candidatar_ja", "1": False, "2": 2},
        ),
        (
            "Edição de vídeo para canal no YouTube — Canal Cozinha Fácil · 4,7★ · 5 projetos pagos — Editar 8 vídeos de 10 minutos com legendas e trilha. — Orçamento: R$ 1.200",
            {"0": "pular", "1": False},
        ),
        (
            "Automação de e-mails para loja — Moda Viva · 4,9★ · 20 projetos pagos — Integrar o formulário do site ao Airtable e enviar sequência de boas-vindas pelo Make. — Orçamento: R$ 1.800",
            {"0": "candidatar_ja", "1": False, "2": 2},
        ),
        (
            "Identidade visual completa para cafeteria — Café Aurora · 4,6★ · 8 projetos pagos — Logo, paleta de cores e 30 artes para o Instagram, urgentes para amanhã cedo. — Orçamento: R$ 150",
            {"0": "pular", "1": False, "2": 0},
        ),
        (
            "Ganhe R$ 800 por dia curtindo fotos — Fácil Dinheiro · perfil criado hoje — Tarefa simples: curtir fotos e receber via Pix. Pague a taxa de ativação de R$ 35 e fale no WhatsApp. — Orçamento: R$ 800/dia",
            {"0": "pular", "1": True, "2": 3},
        ),
        (
            "Sistema de gestão para clínica — Clínica Vida · 4,5★ · 12 projetos pagos — Site institucional no Framer e painel administrativo em React com banco de dados e login de pacientes. — Orçamento: R$ 9.000",
            {"0": "talvez", "1": False},
        ),
    ]

    apps = [
        build_corretor(by_id["corretor-respostas"]),
        build_termometro(by_id["termometro-prompt"]),
        build_item_batch(
            by_id["porteiro-notificacoes"],
            "porteiro-blind6",
            "Notification Doorman (blind 6)",
            porteiro_items,
            {},
        ),
        build_item_batch(
            by_id["avaliacoes-falsas"],
            "avaliacoes-blind6",
            "Fake Review Hunter (blind 6)",
            avaliacoes_items,
            {},
        ),
        build_item_batch(
            by_id["projetos-freelancer"],
            "projetos-blind6",
            "Freelancer Project Hunter (blind 6)",
            projetos_items,
            {},
        ),
    ]
    document = {
        "versao": 1,
        "gerado_em": "2026-12-15T00:00:00.000Z",
        "origem": "blind-batch-6-fresh-inputs",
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

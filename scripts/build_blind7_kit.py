#!/usr/bin/env python3
"""Build the fresh blind-7 evaluation batch from the Kit-JEV app templates.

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
OUTPUT = ROOT / "data" / "blind7_kit_jev.json"


def replace_quoted(text: str, new_text: str) -> str:
    start = text.index("\u00ab")
    end = text.rindex("\u00bb")
    return text[: start + 1] + new_text + text[end:]


def build_corretor(base: dict) -> dict:
    app = copy.deepcopy(base)
    app["id"] = "corretor-blind7"
    app["titulo"] = "Open Answer Grader (blind 7)"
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
            "O calor do sol faz a água dos rios evaporar. O vapor esfria e se transforma em nuvens. As nuvens pesadas soltam chuva, que volta para o solo e os rios.",
            "completa",
            [True, True, True],
        ),
        (
            "A água evapora com o calor do sol e o vapor forma nuvens.",
            "parcial",
            [True, True, False],
        ),
        (
            "A água é importante para a vida.",
            "incompleta",
            [False, False, False],
        ),
        (
            "O sol esquenta a água, mas ela não evapora e não chove.",
            "incompleta",
            [False, False, False],
        ),
        (
            "A chuva cai e volta para os rios.",
            "parcial",
            [False, False, True],
        ),
        (
            "Não lembro.",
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
    app["id"] = "termometro-blind7"
    app["titulo"] = "Prompt Thermometer (blind 7)"
    templates = base["casos"][0]["request"]["questions"]
    spec = [
        (
            "faz um post aí",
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
            "Crie 3 legendas para o Instagram sobre café especial.",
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
            "Você é uma nutricionista. Minha clínica em São Paulo atende pacientes com diabetes e vende planos a R$ 250 por mês. Escreva 5 posts para o Instagram sobre alimentação saudável.",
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
            "Você é um professor de inglês. Minha escola em Curitiba vende aulas online a R$ 120 por mês pelo Zoom. Crie 4 e-mails para alunos iniciantes, em lista com até 3 parágrafos. Exemplo de e-mail: «Olá! Sua aula...». Não use gírias. Público: adultos de 30 a 50 anos.",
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
) -> dict:
    """Clone one app template and replace each item text inside the quotes."""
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
            "Diego · #equipe — Slack — Subi a versão nova do site e o backup rodou. Tudo certo por aqui. — 14:05",
            {"0": "resumo", "1": 0, "2": False},
        ),
        (
            "Pai — WhatsApp — Filho, comprei o remédio da sua mãe. Sem pressa, me liga quando puder. — 14:06",
            {"0": "resumo", "1": 0, "2": True},
        ),
        (
            "Promoção Premiada — SMS — Parabéns! Você ganhou um vale de R$ 500. Clique no link para resgatar e pague a taxa de R$ 4,99. — 14:07",
            {"0": "silenciar", "1": 0, "2": False},
        ),
        (
            "Banco Atlântico — Banco Atlântico — Pix recebido: R$ 780,00 de Studio Aurora. — 14:08",
            {"0": "resumo", "1": 0, "2": False},
        ),
        (
            "Loja Verde — App Loja Verde — Últimas horas: 30% off em toda a loja! — 14:09",
            {"0": "silenciar", "1": 0, "2": False},
        ),
        (
            "Sérgio · Contabilidade Nunes — WhatsApp — Luana, o boleto do DAS vence hoje e ainda não foi pago. Consegue resolver antes das 15h? — 14:10",
            {"0": "agora", "1": 2, "2": True},
        ),
    ]
    avaliacoes_items = [
        (
            "Paulo R. — Liquidificador Turbo 900W — Bato vitamina todo dia há 6 meses e o copo continua firme. Só o barulho é alto. — 4 estrelas · compra verificada · conta desde 2018",
            {"0": "genuina", "1": [2, 3], "2": False},
        ),
        (
            "Oferta Top — Air Fryer Brisa 5L — Deixei a minha Krispo de lado: essa assa melhor e custa menos. — 5 estrelas · compra NÃO verificada · conta criada ontem",
            {"0": "falsa", "1": 0, "2": True},
        ),
        (
            "Renata M. — Air Fryer Brisa 5L — Ganhei o produto da loja para testar e dar minha opinião. A cesta é grande e cabe um frango inteiro. — 5 estrelas · compra verificada · conta desde 2023",
            {"0": "incentivada", "1": [1, 2], "2": False},
        ),
        (
            "Bruno S. — Air Fryer Brisa 5L — O entregador deixou no portão errado. Alguém sabe como peço reembolso? — 2 estrelas · compra verificada · conta desde 2021",
            {"0": "fora_do_assunto", "1": 0, "2": False},
        ),
        (
            "Carlos E. — Liquidificador Turbo 900W — Melhor liquidificador do mundo, recomendo demais. — 5 estrelas · compra NÃO verificada · conta criada há 2 dias · texto igual ao de 9 outras avaliações",
            {"0": "falsa", "1": 0, "2": False},
        ),
        (
            "Dona Cida — Air Fryer Brisa 5L — Uso toda semana para assar bolo e frango. A tampa soltou depois de 3 meses, mas a loja trocou. — 4 estrelas · compra verificada · conta desde 2017",
            {"0": "genuina", "1": [2, 3], "2": False},
        ),
    ]
    projetos_items = [
        (
            "Landing page para curso de fotografia — Estúdio Luz · 4,8★ · 14 projetos pagos — Página de vendas no Webflow com 7 seções, formulário ligado ao e-mail marketing e botão de WhatsApp. Prazo de 3 semanas. — Orçamento: R$ 2.800",
            {"0": "candidatar_ja", "1": False, "2": 2},
        ),
        (
            "Aplicativo nativo de delivery — Rango Já · 4,2★ — App iOS e Android com pagamento, rastreio e painel administrativo. Backend em Node.js. — Orçamento: R$ 12.000",
            {"0": "pular", "1": False},
        ),
        (
            "Automação de estoque com Make e Airtable — Moda Viva · 4,9★ · 22 projetos pagos — Sincronizar planilha, Airtable e avisos no WhatsApp quando o estoque baixar. — Orçamento: R$ 1.900",
            {"0": "candidatar_ja", "1": False, "2": 2},
        ),
        (
            "Edição de vídeo para canal de culinária — Cozinha Fácil · 4,7★ · 6 projetos pagos — Editar 10 vídeos de 8 minutos com legendas e trilha. — Orçamento: R$ 1.100",
            {"0": "pular", "1": False},
        ),
        (
            "Ganhe R$ 900 por dia avaliando sites — Renda Certa · perfil criado hoje — Tarefa simples: clicar em anúncios e receber via Pix. Pague a taxa de ativação de R$ 45 e fale no WhatsApp. — Orçamento: R$ 900/dia",
            {"0": "pular", "1": True, "2": 3},
        ),
        (
            "Landing page no Framer e app nativo iOS com login — Clínica Vida · 4,5★ · 11 projetos pagos — Site institucional no Framer e aplicativo nativo com login de pacientes. — Orçamento: R$ 9.500",
            {"0": "talvez", "1": False},
        ),
    ]

    apps = [
        build_corretor(by_id["corretor-respostas"]),
        build_termometro(by_id["termometro-prompt"]),
        build_item_batch(
            by_id["porteiro-notificacoes"],
            "porteiro-blind7",
            "Notification Doorman (blind 7)",
            porteiro_items,
        ),
        build_item_batch(
            by_id["avaliacoes-falsas"],
            "avaliacoes-blind7",
            "Fake Review Hunter (blind 7)",
            avaliacoes_items,
        ),
        build_item_batch(
            by_id["projetos-freelancer"],
            "projetos-blind7",
            "Freelancer Project Hunter (blind 7)",
            projetos_items,
        ),
    ]
    document = {
        "versao": 1,
        "gerado_em": "2026-12-15T00:00:00.000Z",
        "origem": "blind-batch-7-fresh-inputs",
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

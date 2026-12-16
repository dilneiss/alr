#!/usr/bin/env python3
"""Build the fresh blind-13 evaluation batch from the Kit-JEV app templates.

Every input item and every gold label here is new. Blind 13 covers five
families that blind 6 to blind 12 did not cover: pre-send email review
(`antes-de-enviar`), record deduplication (`deduplicador-cadastros`),
feed filtering (`filtro-feed`), same-product checks (`mesmo-produto`) and
competitor ad analysis (`raio-x-anuncios`). It measures paraphrase
robustness, not an independent human holdout.

Gold labels come only from the published instructions/criteria of each app.
Keys with no unambiguous answer from the rules are left out.
"""

from __future__ import annotations

import copy
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CATALOG = ROOT / "data" / "kit_jev_100.json"
OUTPUT = ROOT / "data" / "blind13_kit_jev.json"


def quoted_spans(text: str) -> list[re.Match[str]]:
    return list(re.finditer(r"\u00ab.*?\u00bb", text, flags=re.S))


def replace_single_quoted(text: str, new_text: str) -> str:
    match = quoted_spans(text)
    if len(match) != 1:
        raise ValueError(f"expected one quoted span, got {len(match)}")
    start, end = match[0].span()
    return text[:start] + "\u00ab" + new_text + "\u00bb" + text[end:]


def replace_two_quoted(text: str, first: str, second: str) -> str:
    matches = quoted_spans(text)
    if len(matches) != 2:
        raise ValueError(f"expected two quoted spans, got {len(matches)}")
    # Replace from the end so earlier offsets stay valid.
    out = text
    for match, value in reversed(list(zip(matches, [first, second]))):
        start, end = match.span()
        out = out[:start] + "\u00ab" + value + "\u00bb" + out[end:]
    return out


def build_state_cases(
    base: dict,
    app_id: str,
    title: str,
    items: list[tuple[str, dict]],
) -> dict:
    app = copy.deepcopy(base)
    app["id"] = app_id
    app["titulo"] = title
    template_case = base["casos"][0]
    cases = []
    for text, gold in items:
        case = copy.deepcopy(template_case)
        case["request"]["state"] = dict(case["request"]["state"])
        case["request"]["state"]["texto"] = text
        case["esperado"] = dict(gold)
        cases.append(case)
    app["casos"] = cases
    return app


def build_single_quoted_items(
    base: dict,
    app_id: str,
    title: str,
    items: list[tuple[str, dict]],
) -> dict:
    """Clone the first question of each suffix and replace one quoted span."""
    app = copy.deepcopy(base)
    app["id"] = app_id
    app["titulo"] = title
    template_case = base["casos"][0]
    templates = template_case["request"]["questions"]
    suffixes: list[str] = []
    for key in templates:
        suffix = key.split("_", 1)[1]
        if suffix not in suffixes:
            suffixes.append(suffix)
    questions = {}
    expected = {}
    for index, (item_text, gold) in enumerate(items):
        for suffix in suffixes:
            template_question = templates[f"i0_{suffix}"]
            question = copy.deepcopy(template_question)
            question["instructions"] = replace_single_quoted(
                question["instructions"], item_text
            )
            key = f"i{index}_{suffix}"
            questions[key] = question
            if suffix in gold:
                expected[key] = gold[suffix]
            elif suffix.isdigit() and int(suffix) in gold:
                expected[key] = gold[int(suffix)]
    case = copy.deepcopy(template_case)
    case["request"]["questions"] = questions
    case["esperado"] = expected
    app["casos"] = [case]
    return app


def build_two_quoted_items(
    base: dict,
    app_id: str,
    title: str,
    items: list[tuple[str, str, dict]],
) -> dict:
    """Clone the first pair of questions and replace the two quoted spans."""
    app = copy.deepcopy(base)
    app["id"] = app_id
    app["titulo"] = title
    template_case = base["casos"][0]
    templates = template_case["request"]["questions"]
    suffixes: list[str] = []
    for key in templates:
        suffix = key.split("_", 1)[1]
        if suffix not in suffixes:
            suffixes.append(suffix)
    questions = {}
    expected = {}
    for index, (first, second, gold) in enumerate(items):
        for suffix in suffixes:
            template_question = templates[f"p0_{suffix}"]
            question = copy.deepcopy(template_question)
            question["instructions"] = replace_two_quoted(
                question["instructions"], first, second
            )
            key = f"p{index}_{suffix}"
            questions[key] = question
            if suffix in gold:
                expected[key] = gold[suffix]
            elif suffix.isdigit() and int(suffix) in gold:
                expected[key] = gold[int(suffix)]
    case = copy.deepcopy(template_case)
    case["request"]["questions"] = questions
    case["esperado"] = expected
    app["casos"] = [case]
    return app


def main() -> None:
    catalog = json.loads(CATALOG.read_text(encoding="utf-8"))
    by_id = {app["id"]: app for app in catalog["apps"]}

    email_items = [
        (
            "Para: cliente@padaria.com.br (1 pessoa)\n"
            "Anexos: proposta.pdf\n"
            "Assunto: Proposta aprovada\n"
            "Olá, Marta! Segue em anexo a proposta aprovada. Pode confirmar o "
            "recebimento até quinta-feira? Qualquer dúvida, fico à disposição. "
            "Abraços, Paula",
            {
                "veredito": "pode",
                "tom": 0,
                "anexo": False,
                "confidencial": False,
                "promessa": False,
                "claro": True,
            },
        ),
        (
            "Para: diretoria@agencia.com.br (lista Diretoria)\n"
            "Anexos: nenhum\n"
            "Assunto: Relatório de mídia\n"
            "Bom dia! Segue em anexo o relatório de mídia de outubro. Podem "
            "revisar até sexta-feira? Obrigada, Paula",
            {
                "veredito": "revisar",
                "tom": 0,
                "anexo": True,
                "confidencial": False,
                "promessa": False,
                "claro": True,
            },
        ),
        (
            "Para: time-todo@agencia.com.br (84 pessoas)\n"
            "Anexos: nenhum\n"
            "Assunto: Mudança na equipe\n"
            "Pessoal, o salário da Carla passa para R$ 12.000 a partir de "
            "dezembro. A demissão do João foi confirmada hoje. Favor não "
            "comentar com ninguém.",
            {
                "veredito": "nao",
                "anexo": False,
                "confidencial": True,
                "promessa": False,
            },
        ),
        (
            "Para: fornecedor@grafica.com.br (1 pessoa)\n"
            "Anexos: nenhum\n"
            "Assunto: Atraso inaceitável\n"
            "Vocês são uns incompetentes! Se o material não chegar amanhã, "
            "podem esquecer nosso contrato. Absurdo total.",
            {
                "veredito": "nao",
                "tom": 3,
                "anexo": False,
                "confidencial": False,
            },
        ),
        (
            "Para: cliente@construtora.com.br (1 pessoa)\n"
            "Anexos: nenhum\n"
            "Assunto: Garantia estendida\n"
            "Olá! Pode ficar tranquilo: garantimos o menor preço do mercado e "
            "a entrega em 3 dias, sem falta. Qualquer coisa, me chame até "
            "amanhã.",
            {
                "veredito": "revisar",
                "tom": 0,
                "anexo": False,
                "confidencial": False,
                "promessa": True,
            },
        ),
        (
            "Para: equipe@agencia.com.br (lista interna)\n"
            "Anexos: nenhum\n"
            "Assunto: Pendências\n"
            "Pessoal, já pedi isso três vezes e ninguém resolveu. Preciso das "
            "planilhas até hoje, sem desculpa.",
            {
                "veredito": "revisar",
                "tom": 2,
                "anexo": False,
                "confidencial": False,
                "promessa": False,
                "claro": True,
            },
        ),
        (
            "Para: maria@agencia.com.br (1 pessoa)\n"
            "Anexos: nenhum\n"
            "Assunto: Reunião de sexta\n"
            "Oi, Maria! Podemos adiantar a reunião de sexta para as 10h? Me "
            "confirme até amanhã, por favor.",
            {
                "veredito": "pode",
                "tom": 0,
                "anexo": False,
                "confidencial": False,
                "promessa": False,
                "claro": True,
            },
        ),
        (
            "Para: contador@escritorio.com.br (1 pessoa)\n"
            "Anexos: nenhum\n"
            "Assunto: Notas de outubro\n"
            "Segue em anexo a planilha de notas de outubro. Pode conferir até "
            "segunda-feira?",
            {
                "veredito": "revisar",
                "tom": 0,
                "anexo": True,
                "confidencial": False,
                "promessa": False,
                "claro": True,
            },
        ),
        (
            "Para: rh@empresaexterna.com.br (fora da empresa)\n"
            "Anexos: nenhum\n"
            "Assunto: Afastamento\n"
            "O Pedro está em afastamento médico por estresse e volta só em "
            "janeiro. Não avisem o time ainda.",
            {
                "veredito": "nao",
                "tom": 0,
                "anexo": False,
                "confidencial": True,
                "promessa": False,
            },
        ),
    ]

    dedup_items = [
        (
            "João Pedro da Silva — joaopedro.silva@gmail.com · (11) 97766-5544 — "
            "Campinas · gerente de vendas",
            "JP Silva — joaopedro.silva@gmail.com · (11) 97766-5544 — Campinas · "
            "palestra no evento",
            {0: True, 1: "apelido"},
        ),
        (
            "Beatriz Nogueira — beatriz.nogueira@outlook.com · (31) 98877-6655 — "
            "Belo Horizonte · cliente desde 2022",
            "Beatris Nogueira — beatriz.nogueira@outlook.com · (31) 98877-6655 — "
            "Belo Horizonte · cliente desde 2022",
            {0: True, 1: "digitacao"},
        ),
        (
            "André Luiz Costa — andre.costa@empresa.com · (21) 97711-2233 — "
            "Rio de Janeiro · gerente",
            "André Luiz Costa — andre.costa@empresa.com · (21) 96655-8899 — "
            "Rio de Janeiro · gerente",
            {0: True, 1: "contato"},
        ),
        (
            "Mário Costa — mario.costa@empresa.com · (31) 99911-2233 — "
            "Belo Horizonte · gerente · 42 anos",
            "Mário Costa — mario.jovem@gmail.com · (31) 98877-6655 — "
            "Belo Horizonte · estudante de 17 anos",
            {0: False, 1: "outra_pessoa"},
        ),
        (
            "Sérgio Antunes — sergio.antunes@outlook.com · (51) 99123-4567 — "
            "Porto Alegre · cliente",
            "Sergio Antunes — sergio.antunes@outlook.com · (51) 99123-4567 — "
            "Porto Alegre · cliente",
            {0: True, 1: "digitacao"},
        ),
        (
            "Larissa Ferreira Ramos — larissa.ramos@gmail.com · (62) 98844-1122 — "
            "Goiânia · cliente",
            "Larissa Ramos — larissa.ramos@gmail.com · (62) 98844-1122 — "
            "Goiânia · cliente",
            {0: True, 1: "apelido"},
        ),
        (
            "Paulo Henrique Dias — paulo.dias@empresa.com · (85) 99677-1144 — "
            "Fortaleza · comprou o curso",
            "Paulo Henrique Dias — paulohdias@gmail.com · (85) 99677-1144 — "
            "Fortaleza · evento",
            {0: True, 1: "contato"},
        ),
        (
            "Tatiane Castro — tatiane.castro@hotmail.com · (27) 98877-3322 — "
            "Vitória · cliente",
            "Tatiane Castro — tatiane.castro@hotmail.com · 27 98877 3322 — "
            "Vitória · cliente",
            {0: True, 1: "nenhuma"},
        ),
    ]

    feed_items = [
        (
            "Canaltech — @canaltech — A nova geração de notebooks com chips de "
            "2 nm chega ao Brasil em março, com bateria de até 20 horas. — 3 min",
            {0: False, 1: "tecnologia"},
        ),
        (
            "Deputado Marcos Vila — @marcosvila — O projeto de lei que muda a "
            "eleição municipal será votado amanhã. Apoie o candidato da sua "
            "região. — 5 min",
            {0: True, 1: "politica"},
        ),
        (
            "Séries & Cia — @seriesecia — No episódio 6 da 2ª temporada de "
            "O Último Refúgio, o personagem principal descobre que o irmão "
            "está vivo. — 1 min",
            {0: True, 1: "spoiler"},
        ),
        (
            "IA Fácil — @iafacil — 7 prompts secretos que vão multiplicar sua "
            "renda em 30 dias! A IA vai substituir todo mundo que não usar "
            "isso agora. — 2 min",
            {0: True, 1: "ia_generica"},
        ),
        (
            "Debate Aberto — @debateaberto — Gente como essa não deveria ter "
            "opinião. Que vergonha, isso sim é lacração pura. — 3 min",
            {0: True, 1: "briga"},
        ),
        (
            "Memes do Dia — @memesdodia — POV: você abriu a geladeira e o "
            "iogurte já venceu há três semanas. — 1 min",
            {0: False, 1: "humor"},
        ),
        (
            "Panela da Vó — @paneladav — Bolo de fubá cremoso: bata 3 ovos, "
            "1 xícara de fubá, leite e açúcar. Asse por 40 minutos. — 4 min",
            {0: False, 1: "receita"},
        ),
        (
            "Esporte Total — @esportetotal — Flamengo vence o clássico por "
            "2 a 1 e assume a liderança do campeonato. — 2 min",
            {0: False, 1: "esporte"},
        ),
        (
            "Dica de Casa — @dicadecasa — Como limpar o fio do chuveiro com "
            "vinagre e bicarbonato em 10 minutos. — 2 min",
            {0: False, 1: "outro"},
        ),
        (
            "Revista Byte — @revistabyte — Análise: o novo celular dobrável "
            "tem câmera melhor, mas a dobradiça ainda deixa marcas na "
            "tela. — 4 min",
            {0: False, 1: "tecnologia"},
        ),
        (
            "Folha Local — @folhalocal — Governo anuncia novo plano de "
            "transporte e eleição para conselhos regionais em novembro. — 3 min",
            {0: True, 1: "politica"},
        ),
        (
            "Cinema em Foco — @cinemafoco — O Último Refúgio: saiba o que "
            "acontece no final da 2ª temporada antes de todo mundo. — 2 min",
            {0: True, 1: "spoiler"},
        ),
    ]

    product_items = [
        (
            "AirFry Chef Pro 4 L, Preto — 110 V · cesto removível · 1800 W",
            "AirFry Chef Pro 4L Preto — 220 V · 1800 W · cesto removível",
            {0: False, 1: "voltagem"},
        ),
        (
            "Bateria de Cozinha Amassar 3 Peças, Aço Inox — cabos de silicone",
            "Bateria de Cozinha Amassar, 3 peças, aço inox — com cabos de silicone",
            {0: True, 1: "nenhuma"},
        ),
        (
            "Cafeteira Elétrica Grão Fino 1,5 L, 12 xícaras, Inox",
            "Cafeteira Elétrica Grão Fino 1,8 L, 12 xícaras, Inox",
            {0: False, 1: "capacidade"},
        ),
        (
            "Smartphone Lumina X 128 GB, Azul",
            "Smartphone Lumina X Pro 128 GB, Azul",
            {0: False, 1: "modelo"},
        ),
        (
            "Tênis Corrida Velo 42, Branco",
            "Tênis Corrida Velo 42, Preto",
            {0: False, 1: "cor"},
        ),
        (
            "Kit Churrasco Aço Inox 8 Peças — faca, garfo, pegador",
            "Pegador de Carne Aço Inox — peça avulsa do kit",
            {0: False, 1: "kit_vs_unidade"},
        ),
        (
            "Câmera de Segurança Vigia 360, Branca — Wi-Fi · visão noturna",
            "Suporte de Teto para Câmera Vigia 360, Branco — suporte metálico · "
            "câmera não inclusa",
            {0: False, 1: "outro_produto"},
        ),
        (
            "Escova Secadora Brisa 1200 W, Rosa — 3 escovas",
            "Escova Secadora Brisa 1200W Rosa — acompanha 3 escovas",
            {0: True, 1: "nenhuma"},
        ),
        (
            "SSD Rápido 512 GB, Sata",
            "SSD Rápido 1 TB, Sata",
            {0: False, 1: "capacidade"},
        ),
        (
            "Liquidificador Solar Mix 900 W, Branco — Bivolt",
            "Liquidificador Solar Mix 900 W, Branco — 110 V",
            {0: False, 1: "voltagem"},
        ),
    ]

    ad_items = [
        (
            "Hidrata+ · Feed · Instagram\nTexto do anúncio: Pele seca? A culpa "
            "não é da sua idade. O Hidrata+ tem ácido hialurônico e manteiga de "
            "karité para devolver o conforto à sua pele. Conheça a linha.",
            {0: "dor", 1: "pergunta", 2: 0},
        ),
        (
            "Colchão Nuvem · Feed · Instagram\nTexto do anúncio: 12 mil "
            "clientes já deram 4,8 estrelas ao Colchão Nuvem. O mais vendido do "
            "site, com entrega para todo o Brasil.",
            {0: "prova_social", 1: "numero", 2: 0},
        ),
        (
            "Tênis Velo · Feed · Instagram\nTexto do anúncio: 50% OFF só até "
            "hoje! Últimas unidades do Tênis Velo com frete grátis. ÚLTIMA "
            "CHANCE, compre agora antes que acabe.",
            {0: "oferta_urgencia", 1: "numero", 2: 2},
        ),
        (
            "Travesseiro Ortoplus · Feed · Instagram\nTexto do anúncio: Quer "
            "dormir melhor? O travesseiro Ortoplus foi desenvolvido por "
            "fisioterapeutas e aprovado pela Associação Brasileira do Sono. "
            "Durma com apoio de especialistas.",
            {0: "autoridade", 1: "pergunta", 2: 0},
        ),
        (
            "Grão da Serra · Feed · Instagram\nTexto do anúncio: Acorde com o "
            "aroma de café fresco na sua cozinha. O grão da Serra é colhido à "
            "mão e torrado toda semana. Transforme seu ritual da manhã.",
            {0: "desejo", 1: "promessa", 2: 0},
        ),
        (
            "Chef Vila · Feed · Instagram\nTexto do anúncio: Por que seu bolo "
            "de cenoura nunca fica fofinho? O segredo está em um ingrediente "
            "que quase ninguém usa. Descubra na aula gratuita do Chef Vila.",
            {0: "curiosidade", 1: "pergunta", 2: 0},
        ),
        (
            "Vila Design · Feed · Instagram\nTexto do anúncio: Estamos "
            "contratando designer gráfico para nossa equipe em São Paulo. "
            "Envie seu portfólio para vagas@vila.com.",
            {0: "outro", 1: "direto", 2: 0},
        ),
        (
            "Limpa Tudo · Feed · Instagram\nTexto do anúncio: Pare de gastar "
            "dinheiro com detergente que não limpa nada. O Limpa Tudo "
            "concentrado dissolve a gordura com metade da dose. Peça pelo site.",
            {0: "dor", 1: "polemica", 2: 1},
        ),
        (
            "Fogão Chef · Feed · Instagram\nTexto do anúncio: 5 mil famílias já "
            "escolheram o Fogão Chef. Avaliação média de 4,9 estrelas. Conheça "
            "o modelo.",
            {0: "prova_social", 1: "numero", 2: 0},
        ),
        (
            "Aspirador Turbo · Feed · Instagram\nTexto do anúncio: 99% do pó é "
            "recolhido pelo Aspirador Turbo, campeão do teste do Inmetro. "
            "Aprovado por engenheiros.",
            {0: "autoridade", 1: "numero"},
        ),
    ]

    apps = [
        build_state_cases(
            by_id["antes-de-enviar"],
            "enviar-blind13",
            "Before You Send (blind 13)",
            email_items,
        ),
        build_two_quoted_items(
            by_id["deduplicador-cadastros"],
            "dedup-blind13",
            "Record Deduplicator (blind 13)",
            dedup_items,
        ),
        build_single_quoted_items(
            by_id["filtro-feed"],
            "feed-blind13",
            "Feed Filter (blind 13)",
            feed_items,
        ),
        build_two_quoted_items(
            by_id["mesmo-produto"],
            "produto-blind13",
            "Same Product? (blind 13)",
            product_items,
        ),
        build_single_quoted_items(
            by_id["raio-x-anuncios"],
            "anuncios-blind13",
            "Competitor Ad X-Ray (blind 13)",
            ad_items,
        ),
    ]
    document = {
        "versao": 1,
        "gerado_em": "2026-12-16T00:00:00.000Z",
        "origem": "blind-batch-13-fresh-inputs",
        "total": len(apps),
        "modelos": len(apps),
        "com_exemplos": len(apps),
        "com_gabarito": len(apps),
        "apps": apps,
    }
    OUTPUT.write_text(
        json.dumps(document, ensure_ascii=False, indent=1) + "\n", encoding="utf-8"
    )
    checks = sum(len(c["esperado"]) for app in apps for c in app["casos"])
    print(f"wrote {OUTPUT.relative_to(ROOT)} apps={len(apps)} checks={checks}")


if __name__ == "__main__":
    main()

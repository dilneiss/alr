#!/usr/bin/env python3
"""Build the fresh blind-14 evaluation batch from the Kit-JEV app templates.

Every input item and every gold label here is new. Blind 14 covers five
families that blind 6 to blind 13 did not cover: voice assistant commands
(`assistente-voz-age`), clothing-store WhatsApp intents (`banco-de-provas`),
YouTube ad skipping (`pula-publi`), context compaction (`compactacao-instantanea`)
and ENEM essay coaching (`redacao-enem`). It measures paraphrase robustness,
not an independent human holdout.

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
OUTPUT = ROOT / "data" / "blind14_kit_jev.json"


def quoted_spans(text: str) -> list[re.Match[str]]:
    return list(re.finditer(r"\u00ab.*?\u00bb", text, flags=re.S))


def replace_single_quoted(text: str, new_text: str) -> str:
    match = quoted_spans(text)
    if len(match) != 1:
        raise ValueError(f"expected one quoted span, got {len(match)}")
    start, end = match[0].span()
    return text[:start] + "\u00ab" + new_text + "\u00bb" + text[end:]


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


def build_example_items(
    base: dict,
    app_id: str,
    title: str,
    items: list[tuple[str, str]],
    key_prefix: str = "e",
) -> dict:
    """Clone one quoted question template for each example message."""
    app = copy.deepcopy(base)
    app["id"] = app_id
    app["titulo"] = title
    template_case = base["casos"][0]
    templates = template_case["request"]["questions"]
    template_question = templates[f"{key_prefix}0"]
    questions = {}
    expected = {}
    for index, (item_text, gold) in enumerate(items):
        question = copy.deepcopy(template_question)
        question["instructions"] = replace_single_quoted(
            question["instructions"], item_text
        )
        key = f"{key_prefix}{index}"
        questions[key] = question
        expected[key] = gold
    case = copy.deepcopy(template_case)
    case["request"]["questions"] = questions
    case["esperado"] = expected
    app["casos"] = [case]
    return app


def main() -> None:
    catalog = json.loads(CATALOG.read_text(encoding="utf-8"))
    by_id = {app["id"]: app for app in catalog["apps"]}

    voice_items = [
        (
            "me lembra de pagar a conta de luz amanhã às dez",
            {"acao": "criar_lembrete", "falando_com_o_computador": True},
        ),
        (
            "toca minha playlist de foco no Spotify",
            {"acao": "tocar_musica", "falando_com_o_computador": True},
        ),
        (
            "manda um recado pra Carla dizendo que a reunião mudou pra três",
            {"acao": "mandar_mensagem", "falando_com_o_computador": True},
        ),
        (
            "abre o navegador na página do banco",
            {"acao": "abrir_app", "falando_com_o_computador": True},
        ),
        (
            "procura a foto do contrato na pasta Downloads",
            {"acao": "buscar_arquivo", "falando_com_o_computador": True},
        ),
        (
            "anota aí: comprar café e filtro",
            {"acao": "ditado", "falando_com_o_computador": True},
        ),
        (
            "Amor, você viu minha carteira?",
            {"acao": "nenhuma", "falando_com_o_computador": False},
        ),
        (
            "Júlia, me passa o sal depois?",
            {"acao": "nenhuma", "falando_com_o_computador": False},
        ),
        (
            "Pode mandar pro meu e-mail quando eu te ligar",
            {"acao": "nenhuma", "falando_com_o_computador": False},
        ),
        (
            "Nossa, preciso comprar pão depois",
            {"acao": "nenhuma", "falando_com_o_computador": False},
        ),
        (
            "pausa a música, por favor",
            {"acao": "tocar_musica", "falando_com_o_computador": True},
        ),
        (
            "marca reunião com o contador quinta às nove",
            {"acao": "criar_lembrete", "falando_com_o_computador": True},
        ),
    ]

    store_items = [
        ("vocês têm essa saia no tamanho G?", "compra"),
        ("qual o valor da camisa listrada?", "compra"),
        ("queria saber se tem a calça preta em estoque", "compra"),
        ("meu vestido chegou com a costura solta, quero trocar", "troca"),
        ("comprei ontem e veio manchado, como faço pra devolver?", "troca"),
        ("a blusa que recebi está com defeito no zíper", "troca"),
        ("meu pedido 4521 já saiu pra entrega?", "entrega"),
        ("qual o prazo de entrega pra Belo Horizonte?", "entrega"),
        ("não consigo rastrear meu pedido, pode me mandar o código?", "entrega"),
        ("amei o atendimento de vocês, parabéns!", "outro"),
        ("somos influenciadores e queremos parceria com a loja", "outro"),
        ("ganhe seguidores baratos, chama no direct", "outro"),
    ]

    skip_items = [
        (
            "[0:00–0:18 de 15:00] [vinheta] E aí, pessoal! Sejam bem-vindos ao "
            "canal Teste Sincero.",
            {0: "abertura_encerramento", 1: True},
        ),
        (
            "[0:18–0:50 de 15:00] Fiquei 30 dias usando o Sonora Air no metrô e "
            "no home office para ver se ele aguenta o dia inteiro.",
            {0: "conteudo", 1: False},
        ),
        (
            "[1:10–1:35 de 15:00] Este vídeo é patrocinado pela Casa Tech: use o "
            "cupom SINCERO10 e ganhe 15% no site deles.",
            {0: "publi", 1: True},
        ),
        (
            "[2:05–2:30 de 15:00] Antes de continuar, deixa o like, se inscreve "
            "no canal e ativa o sininho para não perder os próximos reviews.",
            {0: "autopromocao", 1: True},
        ),
        (
            "[3:40–4:05 de 15:00] No grave, o Sonora Air segurou bem o ruído, "
            "mas o microfone deixou a voz um pouco abafada.",
            {0: "conteudo", 1: False},
        ),
        (
            "[5:10–5:40 de 15:00] Ainda sobre o som: os graves são fortes e os "
            "agudos são limpos; para o preço, o equilíbrio me surpreendeu.",
            {0: "conteudo", 1: False},
        ),
        (
            "[6:00–6:25 de 15:00] O link do patrocinador está na descrição: a "
            "TechMais está com desconto especial no teclado Mecânico Pro.",
            {0: "publi", 1: True},
        ),
        (
            "[8:00–8:20 de 15:00] O veredito é: o Sonora Air vale a pena se você "
            "quer um fone barato com boa bateria; não vale se precisa de "
            "cancelamento forte.",
            {0: "conteudo", 1: False},
        ),
        (
            "[9:30–9:50 de 15:00] Conheça também o meu curso de edição de vídeo, "
            "com vagas abertas no meu site.",
            {0: "autopromocao", 1: True},
        ),
        (
            "[10:40–11:00 de 15:00] [música]",
            {0: "outro", 1: True},
        ),
        (
            "[12:10–12:35 de 15:00] A bateria durou 9 horas no volume máximo e "
            "carregou em 1h20 pelo USB-C.",
            {0: "conteudo", 1: False},
        ),
        (
            "[13:00–13:25 de 15:00] Segue a gente no Instagram @testesincero "
            "para ver os bastidores dos testes.",
            {0: "autopromocao", 1: True},
        ),
        (
            "[4:50–5:05 de 15:00] Ah, e este trecho é um oferecimento da "
            "Redesul: confira o pacote deles de internet fibra, patrocinador "
            "do vídeo.",
            {0: "publi", 1: True},
        ),
        (
            "[14:40–15:00 de 15:00] Então é isso, pessoal! Obrigado por assistir "
            "e até o próximo vídeo.",
            {0: "abertura_encerramento", 1: True},
        ),
    ]

    compact_items = [
        (
            "Read · src/checkout/cupom.ts — 180 linhas · versão atual do arquivo "
            "(linha 42: aplicar cupom antes do frete grátis). — passo 8 · 2.100 "
            "tokens",
            {0: "manter"},
        ),
        (
            "Bash · npm test — 412 testes, 1 falhou: checkout/frete.test.ts › "
            "'não deve cobrar frete com cupom acima de R$ 199' (esperado 199, "
            "recebido 214). — passo 12 · 3.400 tokens",
            {0: "manter", 1: True},
        ),
        (
            "Grep · 'frete grátis' em src/ — 47 ocorrências em 12 arquivos; "
            "resultado longo; só a ocorrência de cupom.ts importa. — passo 5 · "
            "1.800 tokens",
            {0: "resumir", 1: False},
        ),
        (
            "Bash · npm ci — added 1.284 packages em 38 s; 3 avisos de pacote "
            "obsoleto; 0 vulnerabilidades. — passo 2 · 1.420 tokens",
            {0: "descartar", 1: False},
        ),
        (
            "Read · src/checkout/cupom.ts — versão anterior do arquivo, antes da "
            "última edição (linhas desatualizadas). — passo 3 · 2.000 tokens",
            {0: "descartar"},
        ),
        (
            "Bash · npm test — log com 412 linhas; resumo: 412 passaram, 0 "
            "falharam. — passo 14 · 4.200 tokens",
            {0: "resumir", 1: False},
        ),
        (
            "Read · docs/checkout/regras-de-frete.md — 20 páginas; só a seção "
            "'Cupom e frete grátis' importa. — passo 4 · 5.600 tokens",
            {0: "resumir"},
        ),
        (
            "Bash · npm run dev — servidor iniciado em http://localhost:3000, "
            "aguardando mudanças... ruído de inicialização — passo 1 · 600 tokens",
            {0: "descartar"},
        ),
        (
            "Bash · rg 'cupom' tests/ — busca longa, nenhuma ocorrência "
            "relevante nos testes atuais (resultado vazio). — passo 6 · 200 tokens",
            {0: "descartar"},
        ),
        (
            "Task · Plano atualizado: 1) corrigir cupom.ts 2) criar teste em "
            "tests/checkout/frete.test.ts 3) rodar npm test — passo 7 · 240 tokens",
            {0: "manter", 1: False},
        ),
        (
            "Bash · cat logs/erro-antigo.log — erro de 2024 já corrigido em "
            "outro commit, fora do assunto atual. — passo 2 · 3.000 tokens",
            {0: "descartar"},
        ),
        (
            "Read · src/checkout/cupom.ts — 180 linhas · versão atual do arquivo "
            "que será editado (linha 42: if (cupom) frete = calcularFrete(); // "
            "aplica cupom antes do frete grátis). — passo 8 · 2.100 tokens",
            {0: "manter", 1: True},
        ),
    ]

    essay_items = [
        (
            "O desperdício de alimentos é um problema grave no Brasil. Todos os "
            "dias, toneladas de comida são jogadas fora enquanto muitas pessoas "
            "passam fome. É preciso refletir sobre essa questão.",
            {
                "c5": "ausente",
                "tese": False,
                "repertorio": False,
                "agente": False,
                "acao": False,
                "meio": False,
                "finalidade": False,
                "detalhamento": False,
            },
        ),
        (
            "Segundo dados da FAO, cerca de um terço dos alimentos produzidos no "
            "mundo é desperdiçado. No Brasil, esse cenário é causado, sobretudo, "
            "pela falta de educação para o consumo e pela cadeia de distribuição "
            "precária.",
            {
                "c5": "ausente",
                "tese": True,
                "repertorio": True,
                "agente": False,
                "acao": False,
                "meio": False,
                "finalidade": False,
                "detalhamento": False,
            },
        ),
        (
            "O governo federal deve criar uma campanha para reduzir o "
            "desperdício de alimentos.",
            {
                "c5": "parcial",
                "tese": False,
                "repertorio": False,
                "agente": True,
                "acao": True,
                "meio": False,
                "finalidade": True,
                "detalhamento": False,
            },
        ),
        (
            "Cabe ao Ministério do Meio Ambiente, em parceria com as prefeituras, "
            "implementar programas de coleta seletiva de alimentos, por meio de "
            "oficinas comunitárias semanais, a fim de destinar as sobras a "
            "famílias em situação de insegurança alimentar.",
            {
                "c5": "completa",
                "tese": False,
                "repertorio": False,
                "agente": True,
                "acao": True,
                "meio": True,
                "finalidade": True,
                "detalhamento": True,
            },
        ),
        (
            "A Constituição Federal de 1988 garante a alimentação como direito "
            "social. Esse cenário é causado, sobretudo, pela falta de políticas "
            "públicas de redistribuição de alimentos e pelo desperdício nas "
            "etapas de transporte e armazenamento.",
            {
                "c5": "ausente",
                "tese": True,
                "repertorio": True,
                "agente": False,
                "acao": False,
                "meio": False,
                "finalidade": False,
                "detalhamento": False,
            },
        ),
        (
            "As escolas públicas devem distribuir cartilhas sobre aproveitamento "
            "integral dos alimentos, por meio de aulas práticas de culinária, com "
            "acompanhamento de nutricionistas.",
            {
                "c5": "parcial",
                "tese": False,
                "repertorio": False,
                "agente": True,
                "acao": True,
                "meio": True,
                "finalidade": False,
                "detalhamento": True,
            },
        ),
        (
            "É urgente que medidas sejam tomadas para acabar com o desperdício "
            "de alimentos no país.",
            {
                "c5": "ausente",
                "tese": False,
                "repertorio": False,
                "agente": False,
                "acao": False,
                "meio": False,
                "finalidade": False,
                "detalhamento": False,
            },
        ),
    ]

    apps = [
        build_state_cases(
            by_id["assistente-voz-age"],
            "voz-blind14",
            "Voice Assistant that Acts (blind 14)",
            voice_items,
        ),
        build_example_items(
            by_id["banco-de-provas"],
            "provas-blind14",
            "Proof Bench (blind 14)",
            store_items,
        ),
        build_single_quoted_items(
            by_id["pula-publi"],
            "publi-blind14",
            "YouTube Ad Skipper (blind 14)",
            skip_items,
        ),
        build_single_quoted_items(
            by_id["compactacao-instantanea"],
            "compactacao-blind14",
            "Instant Compaction (blind 14)",
            compact_items,
        ),
        build_state_cases(
            by_id["redacao-enem"],
            "redacao-blind14",
            "Live Essay Coach (blind 14)",
            essay_items,
        ),
    ]
    document = {
        "versao": 1,
        "gerado_em": "2026-12-16T00:00:00.000Z",
        "origem": "blind-batch-14-fresh-inputs",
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

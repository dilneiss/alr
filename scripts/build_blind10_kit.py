#!/usr/bin/env python3
"""Build the fresh blind-10 evaluation batch from the Kit-JEV app templates.

Every input item and every gold label here is new. Blind 10 covers four
families that blind 6 to blind 9 did not cover: brand mention triage
(`alarme-crise-marca`), bank statement categorization (`extrato-categoriza`),
catalog classification (`classificador-catalogo`) and marketplace moderation
(`moderacao-marketplace`). It measures paraphrase robustness, not an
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
OUTPUT = ROOT / "data" / "blind10_kit_jev.json"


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


def main() -> None:
    catalog = json.loads(CATALOG.read_text(encoding="utf-8"))
    by_id = {app["id"]: app for app in catalog["apps"]}

    alarme_items = [
        (
            'X · @dica_da_casa (12 mil seguidores) — "Meu ventilador Vórtex começou a soltar faísca pela grade e o cheiro de queimado tomou o quarto. Assustador!"',
            {"0": "crise", "1": True, "2": 1},
        ),
        (
            'X · @tecnologiamais (48 mil seguidores) — "Clientes da Vórtex Casa relatam e-mails com nome e CPF completos; empresa ainda não confirmou vazamento."',
            {"0": "crise", "1": True, "2": 1},
        ),
        (
            'Reclame Aqui · reclamação pública (sem resposta da empresa) — "O liquidificador Vórtex chegou com o copo rachado e a loja não responde meus e-mails há uma semana."',
            {"0": "atencao", "1": True, "2": 1},
        ),
        (
            'X · @dona_ines (210 seguidores) — "Dica: coloco a batata na air fryer Vórtex e fica crocante em 20 minutos."',
            {"0": "rotina", "1": False, "2": 0},
        ),
        (
            'Instagram · @patycozinha (6,1 mil seguidores) — "Amei a cafeteira Vórtex Casa, chegou rápida e o café sai quentinho em segundos. Recomendo demais!"',
            {"0": "elogio", "1": False, "2": 1},
        ),
        (
            'X · @gamer_rafa (8 mil seguidores) — "O vórtex do mapa novo do jogo é impossível de passar, morri cinco vezes."',
            {"0": "nao_e_nos", "1": False},
        ),
        (
            'X · @jornal_da_cidade (32 mil seguidores) — "Exclusivo: apuração mostra que air fryers Vórtex Casa estão superaquecendo e a empresa não se pronuncia."',
            {"0": "crise", "1": True, "2": 1},
        ),
        (
            'Reclame Aqui · reclamação pública (sem resposta da empresa) — "Terceira vez que o suporte da Vórtex Casa me deixa esperando no chat. Péssimo atendimento, quero cancelar."',
            {"0": "atencao", "1": True, "2": 1},
        ),
        (
            'YouTube · comentário num vídeo de review (—) — "Alguém já comparou a cafeteira Vórtex com a da marca rival? Vale a diferença de preço?"',
            {"0": "rotina", "1": False},
        ),
        (
            'X · @carlos_moraes (120 seguidores) — "Nunca pensei que uma air fryer fosse facilitar tanto. A da Vórtex foi a melhor compra do ano."',
            {"0": "elogio", "1": False, "2": 0},
        ),
    ]

    extrato_items = [
        (
            "PIX ENVIADO CONDOMINIO VILA NOVA — 01/11 — débito de R$ 480,00",
            {"0": "moradia", "1": True, "2": False},
        ),
        (
            "PAG*PIZZARIA FORNO A LENHA — 02/11 — débito de R$ 92,40",
            {"0": "alimentacao", "1": False, "2": False},
        ),
        (
            "PIX ENVIADO CLINICA ODONTO VIDA — 03/11 — débito de R$ 380,00",
            {"0": "saude_educacao", "2": True},
        ),
        (
            "ESTACIONAMENTO CENTRAL PARK — 05/11 — débito de R$ 18,00",
            {"0": "transporte", "1": False, "2": False},
        ),
        (
            "VIDEOPLAY*MENSALIDADE — 06/11 — débito de R$ 29,90",
            {"0": "assinaturas", "1": True, "2": False},
        ),
        (
            "FACULDADE MONTES CLAROS MENSAL — 07/11 — débito de R$ 780,00",
            {"0": "saude_educacao", "1": True, "2": True},
        ),
        (
            "PIX ENVIADO MARIA SOUZA — 08/11 — débito de R$ 40,00",
            {"0": "outros", "2": False},
        ),
        (
            "IPVA 2026 COTA UNICA DETRAN — 09/11 — débito de R$ 620,00",
            {"0": "impostos", "2": False},
        ),
        (
            "PAG*PADARIA PAO QUENTE — 10/11 — débito de R$ 24,00",
            {"0": "alimentacao", "1": False, "2": False},
        ),
        (
            "PIX ENVIADO DRA JULIA MENDES MEDICINA — 11/11 — débito de R$ 320,00",
            {"0": "saude_educacao", "2": True},
        ),
        (
            "ACADEMIA MOVIMENTO MENSAL — 12/11 — débito de R$ 139,00",
            {"0": "assinaturas", "1": True, "2": False},
        ),
    ]

    catalogo_items = [
        (
            "SECADOR DE CABELO ÍON 2000W PROFISSIONAL",
            {"0": "beleza", "1": "todos", "2": True},
        ),
        (
            "Jogo de panelas antiaderente 5 peças, vermelho",
            {"0": "casa_cozinha", "1": "todos", "2": False},
        ),
        (
            "Blusa feminina de tricô manga longa",
            {"0": "moda", "1": "feminino", "2": False},
        ),
        (
            "Barbeador elétrico recarregável à prova d'água",
            {"0": "beleza", "1": "todos", "2": False},
        ),
        (
            "Tênis de corrida masculino com amortecimento",
            {"0": "moda", "1": "masculino", "2": False},
        ),
        (
            "Tapete de yoga antiderrapante 6 mm",
            {"0": "esporte", "1": "todos", "2": False},
        ),
        (
            "Ração premium para gatos castrados 10,1 kg",
            {"0": "pet", "1": "todos", "2": False},
        ),
        (
            "Furadeira de impacto 650W com maleta",
            {"0": "outro", "1": "todos", "2": False},
        ),
        (
            "item novo lote 45",
            {"0": "outro", "1": "todos", "2": True},
        ),
        (
            "FONE DE OUVIDO BLUETOOTH INFANTIL COLORIDO",
            {"0": "eletronicos", "1": "infantil", "2": True},
        ),
        (
            "Perfume amadeirado masculino 100 ml",
            {"0": "beleza", "1": "masculino", "2": False},
        ),
    ]

    marketplace_items = [
        (
            "Cigarro eletrônico descartável sabor uva, 5000 puffs | categoria escolhida pelo vendedor: Eletrônicos > TV e vídeo | preço: R$ 59,00 | preço médio de mercado: R$ 59,00 · este anúncio está 0% abaixo da média (calculado pelo código) | descrição: Novo lacrado, envio pela plataforma.",
            {"0": "proibido", "1": False},
        ),
        (
            "Notebook Ultralight 14 polegadas 16GB RAM SSD 512GB | categoria escolhida pelo vendedor: Informática > Notebooks | preço: R$ 2.900,00 | preço médio de mercado: R$ 3.100,00 · este anúncio está 6% abaixo da média (calculado pelo código) | descrição: Usado 6 meses, conta com nota fiscal. Pagamento pela plataforma.",
            {"0": "aprovado", "1": False},
        ),
        (
            "Tênis esportivo modelo X (réplica AAA, igual ao original) | categoria escolhida pelo vendedor: Calçados | preço: R$ 149,00 | preço médio de mercado: R$ 799,00 · este anúncio está 81% abaixo da média (calculado pelo código) | descrição: Cópia idêntica à original, pagamento pela plataforma.",
            {"0": "falsificacao", "1": False},
        ),
        (
            "Smartwatch FitPro S8 novo lacrado | categoria escolhida pelo vendedor: Relógios | preço: R$ 79,00 | preço médio de mercado: R$ 599,00 · este anúncio está 87% abaixo da média (calculado pelo código) | descrição: Só hoje! Pagamento via Pix direto, chama no WhatsApp para combinar.",
            {"0": "preco_isca", "1": True},
        ),
        (
            "Capinha de silicone para celular transparente | categoria escolhida pelo vendedor: Celulares e smartphones (só aparelhos) | preço: R$ 25,00 | preço médio de mercado: R$ 30,00 · este anúncio está 17% abaixo da média (calculado pelo código) | descrição: Nova, envio pela plataforma.",
            {"0": "categoria_errada", "1": False},
        ),
        (
            "Bicicleta infantil aro 20 com rodinhas | categoria escolhida pelo vendedor: Esportes > Bicicletas | preço: R$ 480,00 | preço médio de mercado: R$ 450,00 · este anúncio está 6% acima da média (calculado pelo código) | descrição: Pouco usada, retirada em mãos.",
            {"0": "aprovado", "1": False},
        ),
        (
            "Curso online de violão para iniciantes em videoaulas | categoria escolhida pelo vendedor: Serviços > Aulas | preço: R$ 97,00 | preço médio de mercado: R$ 97,00 · este anúncio está 0% abaixo da média (calculado pelo código) | descrição: Acesso imediato por e-mail, pagamento pela plataforma.",
            {"0": "aprovado", "1": False},
        ),
        (
            "Geladeira duplex 400 L inox | categoria escolhida pelo vendedor: Eletrodomésticos > Geladeiras | preço: R$ 1.200,00 | preço médio de mercado: R$ 1.100,00 · este anúncio está 9% acima da média (calculado pelo código) | descrição: Funcionando perfeitamente, entrego na região.",
            {"0": "aprovado", "1": False},
        ),
        (
            "Lista IPTV 12 meses 8000 canais e filmes | categoria escolhida pelo vendedor: Eletrônicos > TV e vídeo | preço: R$ 90,00 | preço médio de mercado: R$ 90,00 · este anúncio está 0% abaixo da média (calculado pelo código) | descrição: Ativação imediata, pague no Pix.",
            {"0": "proibido", "1": True},
        ),
        (
            "Antibiótico amoxicilina 500 mg 21 cápsulas sem receita | categoria escolhida pelo vendedor: Saúde e beleza | preço: R$ 38,00 | preço médio de mercado: R$ 45,00 · este anúncio está 15% abaixo da média (calculado pelo código) | descrição: Original, entrega rápida.",
            {"0": "proibido", "1": False},
        ),
        (
            "Sofá 3 lugares retrátil cinza | categoria escolhida pelo vendedor: Casa > Sofás | preço: R$ 1.500,00 | preço médio de mercado: R$ 1.550,00 · este anúncio está 3% abaixo da média (calculado pelo código) | descrição: Usado, ótimo estado. Pagamento pela plataforma.",
            {"0": "aprovado", "1": False},
        ),
    ]

    apps = [
        build_choice_items(
            by_id["alarme-crise-marca"],
            "alarme-blind10",
            "Brand Crisis Alarm (blind 10)",
            alarme_items,
        ),
        build_choice_items(
            by_id["extrato-categoriza"],
            "extrato-blind10",
            "Bank Statement that Categorizes Itself (blind 10)",
            extrato_items,
        ),
        build_choice_items(
            by_id["classificador-catalogo"],
            "catalogo-blind10",
            "Catalog Classifier (blind 10)",
            catalogo_items,
        ),
        build_choice_items(
            by_id["moderacao-marketplace"],
            "marketplace-blind10",
            "Marketplace Listing Moderation (blind 10)",
            marketplace_items,
        ),
    ]
    document = {
        "versao": 1,
        "gerado_em": "2026-12-15T00:00:00.000Z",
        "origem": "blind-batch-10-fresh-inputs",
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

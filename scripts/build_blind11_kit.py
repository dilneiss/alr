#!/usr/bin/env python3
"""Build the fresh blind-11 evaluation batch from the Kit-JEV app templates.

Every input item and every gold label here is new. Blind 11 covers four
families that blind 6 to blind 10 did not cover: contract clause review
(`contrato-lupa`), expense auditing (`auditor-despesas`), file organization
(`organizador-arquivos`) and search-term cleanup (`faxina-termos`). It measures
paraphrase robustness, not an independent human holdout.

Gold labels come only from the published instructions/criteria of each app.
Keys with no unambiguous answer from the rules are left out.
"""

from __future__ import annotations

import copy
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CATALOG = ROOT / "data" / "kit_jev_100.json"
OUTPUT = ROOT / "data" / "blind11_kit_jev.json"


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

    contrato_items = [
        (
            "Cláusula 7ª — Pagamento — A CONTRATANTE pagará R$ 3.200,00 mensais por boleto, com vencimento no dia 5 de cada mês.",
            {"0": "ok", "1": "outro", "2": False},
        ),
        (
            "Cláusula 8ª — Confidencialidade — As duas partes mantêm sigilo sobre informações comerciais por 2 anos após o término do contrato.",
            {"0": "ok", "1": "outro", "2": False},
        ),
        (
            "Cláusula 9ª — Rescisão — Se a CONTRATANTE encerrar o contrato antes do prazo, pagará multa de 100% das mensalidades restantes.",
            {"0": "advogado", "1": "rescisao", "2": True},
        ),
        (
            "Cláusula 10ª — Foro — Fica eleito o foro da comarca de Manaus/AM para resolver qualquer disputa judicial.",
            {"0": "advogado", "1": "foro", "2": True},
        ),
        (
            "Cláusula 11ª — Uso de dados — A CONTRATADA poderá compartilhar a lista de clientes da CONTRATANTE com empresas parceiras, sem necessidade de consentimento.",
            {"0": "advogado", "1": "lgpd", "2": True},
        ),
        (
            "Cláusula 12ª — Responsabilidade — A CONTRATADA não responde por danos ou vazamentos de dados causados durante o serviço.",
            {"0": "advogado", "1": "outro", "2": True},
        ),
        (
            "Cláusula 13ª — Reajuste — O valor mensal será corrigido a cada 12 meses pela variação do IPCA.",
            {"0": "ok", "1": "reajuste", "2": False},
        ),
        (
            "Cláusula 14ª — Renovação — O contrato renova automaticamente por períodos iguais, salvo aviso de uma das partes com 30 dias de antecedência.",
            {"0": "atencao", "1": "renovacao_automatica", "2": False},
        ),
        (
            "Cláusula 15ª — Multa — O descumprimento por qualquer das partes gera multa bilateral de 10% do valor anual.",
            {"0": "atencao", "1": "multa", "2": False},
        ),
        (
            "Cláusula 16ª — Exclusividade — A CONTRATANTE não poderá contratar outra agência de marketing por 24 meses após o fim do contrato.",
            {"0": "advogado", "1": "exclusividade", "2": True},
        ),
    ]

    despesa_items = [
        (
            'Almoço com a equipe do cliente Vista Sul (3 pessoas) — valor R$ 110,00 — categoria declarada: Alimentação — justificativa: "Kickoff do projeto de catálogo com o cliente Vista Sul" — acima do limite da categoria (R$ 120,00): não — comprovante anexado: sim',
            {"0": "aprovar", "1": False, "2": "alimentacao"},
        ),
        (
            'Corrida de aplicativo do escritório ao aeroporto — valor R$ 54,90 — categoria declarada: Transporte — justificativa: "Ida ao evento de fotografia em São Paulo" — acima do limite da categoria (R$ 80,00): não — comprovante anexado: sim',
            {"0": "aprovar", "1": False, "2": "transporte"},
        ),
        (
            'Diária de pousada em Campos do Jordão — valor R$ 620,00 — categoria declarada: Hospedagem — justificativa: "Hospedagem para o workshop de fotografia com a cliente Bella Sorveteria" — acima do limite da categoria (R$ 600,00): sim — comprovante anexado: sim',
            {"0": "revisar", "1": False, "2": "hospedagem"},
        ),
        (
            'Jantar de equipe — valor R$ 150,00 — categoria declarada: Alimentação — justificativa: "jantar" — acima do limite da categoria (R$ 120,00): não — comprovante anexado: sim',
            {"0": "revisar", "1": True, "2": "alimentacao"},
        ),
        (
            'Presente de aniversário para meu filho — valor R$ 120,00 — categoria declarada: Outros — justificativa: "aniversário" — acima do limite da categoria (R$ 100,00): não — comprovante anexado: sim',
            {"0": "recusar", "1": True, "2": "pessoal"},
        ),
        (
            'Licença mensal do pacote de fontes Pro — valor R$ 59,90 — categoria declarada: Software — justificativa: "Criação de peças para a campanha da cliente Lume Café" — acima do limite da categoria (R$ 100,00): não — comprovante anexado: sim',
            {"0": "aprovar", "1": False, "2": "software"},
        ),
        (
            'Cabo USB-C e adaptador HDMI — valor R$ 72,00 — categoria declarada: Alimentação — justificativa: "Instalação do monitor na reunião com a cliente Lume Café" — acima do limite da categoria (R$ 150,00): não — comprovante anexado: sim',
            {"0": "revisar", "1": False, "2": "material"},
        ),
        (
            'Curso online de direção de fotografia — valor R$ 340,00 — categoria declarada: Outro — justificativa: "Curso para o projeto de catálogo da Padaria Pão Dourado" — acima do limite da categoria (R$ 400,00): não — comprovante anexado: sim',
            {"0": "aprovar", "1": False, "2": "outro"},
        ),
        (
            'Táxi da reunião até o hotel — valor R$ 48,00 — categoria declarada: Alimentação — justificativa: "Volta da reunião com a cliente Bella Sorveteria" — acima do limite da categoria (R$ 80,00): não — comprovante anexado: sim',
            {"0": "revisar", "1": False, "2": "transporte"},
        ),
        (
            'Cerveja e porções no jantar do time — valor R$ 180,00 — categoria declarada: Alimentação — justificativa: "confraternização" — acima do limite da categoria (R$ 120,00): não — comprovante anexado: sim',
            {"0": "recusar", "1": True, "2": "pessoal"},
        ),
        (
            'Almoço com o cliente Café Serra Alta — valor R$ 85,00 — categoria declarada: Alimentação — justificativa: "Apresentação da proposta de catálogo ao Café Serra Alta" — acima do limite da categoria (R$ 120,00): não — comprovante anexado: não',
            {"0": "recusar", "1": False, "2": "alimentacao"},
        ),
    ]

    arquivo_items = [
        (
            'Arquivo "Contrato_Zenith_Studio_assinado.pdf" (920 KB, de 09/10/2026) — conteúdo: CONTRATO DE SERVIÇOS · estúdio de fotografia Zenith · vigência 12 meses · assinado pelas partes',
            {"0": "contratos", "1": False},
        ),
        (
            'Arquivo "proposta_editorial_Lume_Cafe.pdf" (340 KB, de 10/10/2026) — conteúdo: Proposta de ensaio gastronômico para o Lume Café · 3 diárias · entrega em 20/10',
            {"0": "projetos", "1": False},
        ),
        (
            'Arquivo "IMG_20260914_familia.jpg" (4,1 MB, de 14/09/2026) — conteúdo: foto de aniversário da minha irmã com os sobrinhos na varanda',
            {"0": "fotos", "1": False},
        ),
        (
            'Arquivo "CNH_Marina_Couto.pdf" (280 KB, de 02/03/2026) — conteúdo: CARTEIRA NACIONAL DE HABILITAÇÃO · MARINA COUTO · categoria AB',
            {"0": "documentos_pessoais", "1": False},
        ),
        (
            'Arquivo "apostila_iluminacao_estudio.pdf" (6,4 MB, de 20/08/2026) — conteúdo: Apostila do curso de iluminação de estúdio · aula 3 · exercícios',
            {"0": "estudos", "1": False},
        ),
        (
            'Arquivo "extrato_conta_out2026.pdf" (210 KB, de 31/10/2026) — conteúdo: Extrato de conta corrente · outubro de 2026 · saldo e lançamentos',
            {"0": "financeiro", "1": False},
        ),
        (
            'Arquivo "setup_editor_v3_instalador.exe" (58 MB, de 02/02/2026) — conteúdo: instalador do editor de vídeo · já instalado no computador',
            {"0": "lixo", "1": True},
        ),
        (
            'Arquivo "Contrato_Zenith_Studio_assinado (1).pdf" (920 KB, de 09/10/2026) — conteúdo: CONTRATO DE SERVIÇOS · estúdio de fotografia Zenith · vigência 12 meses · assinado pelas partes',
            {"0": "lixo", "1": True},
        ),
        (
            'Arquivo "cronograma_campanha_Raio_Marketing.pdf" (260 KB, de 12/10/2026) — conteúdo: Cronograma de entregas da campanha para o cliente Raio Marketing · semana 1 a 4',
            {"0": "projetos", "1": False},
        ),
        (
            'Arquivo "temp_backup_antigo.tmp" (0 KB, de 18/10/2026) — conteúdo: arquivo temporário vazio',
            {"0": "lixo", "1": True},
        ),
        (
            'Arquivo "aditivo_contrato_Flores_ME.pdf" (190 KB, de 05/10/2026) — conteúdo: ADITIVO · altera o prazo do contrato para 18 meses · cliente Flores ME',
            {"0": "contratos", "1": False},
        ),
        (
            'Arquivo "artigo_tecnica_retrato.pdf" (1,2 MB, de 18/09/2026) — conteúdo: Artigo sobre luz natural para retrato · dicas de composição',
            {"0": "estudos", "1": False},
        ),
    ]

    termo_items = [
        (
            "inglês online com matrícula aberta",
            {"0": "manter", "1": "comprar"},
        ),
        (
            "aula de inglês grátis para iniciantes",
            {"0": "negativar", "1": "gratis"},
        ),
        (
            "salário de professor de inglês",
            {"0": "negativar", "1": "emprego"},
        ),
        (
            "tradução de texto inglês português online",
            {"0": "negativar", "1": "traduzir"},
        ),
        (
            "curso de francês online para adultos",
            {"0": "negativar", "1": "outro"},
        ),
        (
            "qual o melhor curso de inglês online",
            {"0": "manter", "1": "pesquisar"},
        ),
        (
            "inglês para adolescentes em escola presencial",
            {"0": "negativar"},
        ),
        (
            "o curso de inglês online da Fluent é confiável?",
            {"0": "manter", "1": "pesquisar"},
        ),
        (
            "apostila grátis de inglês para baixar pdf",
            {"0": "negativar", "1": "gratis"},
        ),
        (
            "vaga de emprego para tradutor de inglês",
            {"0": "negativar", "1": "emprego"},
        ),
        (
            "inglês",
            {"0": "revisar"},
        ),
        (
            "significado da palavra saudade em inglês",
            {"0": "negativar", "1": "traduzir"},
        ),
        (
            "letra da música em inglês",
            {"0": "negativar", "1": "traduzir"},
        ),
        (
            "curso de inglês online preço e matrícula",
            {"0": "manter", "1": "comprar"},
        ),
    ]

    apps = [
        build_choice_items(
            by_id["contrato-lupa"],
            "contrato-blind11",
            "Contract Under a Magnifier (blind 11)",
            contrato_items,
        ),
        build_choice_items(
            by_id["auditor-despesas"],
            "despesas-blind11",
            "Expense Auditor (blind 11)",
            despesa_items,
        ),
        build_choice_items(
            by_id["organizador-arquivos"],
            "arquivos-blind11",
            "File Organizer (blind 11)",
            arquivo_items,
        ),
        build_choice_items(
            by_id["faxina-termos"],
            "termos-blind11",
            "Search Term Cleanup (blind 11)",
            termo_items,
        ),
    ]
    document = {
        "versao": 1,
        "gerado_em": "2026-12-15T00:00:00.000Z",
        "origem": "blind-batch-11-fresh-inputs",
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

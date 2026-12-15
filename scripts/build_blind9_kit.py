#!/usr/bin/env python3
"""Build the fresh blind-9 evaluation batch from the Kit-JEV app templates.

The app questions and criteria are copied from the existing catalog; every
input item and every gold label here is new. Blind 9 covers four families that
blind 6, blind 7 and blind 8 did not cover: ad compliance review
(`revisor-anuncio`), commitment extraction (`cacador-compromissos`), calendar
secretary invitations (`secretaria-agenda`) and moving quotes
(`orcamento-na-hora`). It measures paraphrase robustness, not an independent
human holdout.
"""

from __future__ import annotations

import copy
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CATALOG = ROOT / "data" / "kit_jev_100.json"
OUTPUT = ROOT / "data" / "blind9_kit_jev.json"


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

    revisor_items = [
        (
            "Chega de dor no joelho! O Gelax acaba com a dor em 7 dias, 100% natural e aprovado por 9 de cada 10 pacientes. Últimas unidades, só hoje!",
            {
                "veredito": "reprovado",
                "promessa_cura": True,
                "ganho_garantido": False,
                "antes_depois": False,
                "urgencia_falsa": True,
                "comparacao_desleal": False,
                "dado_sem_fonte": True,
            },
        ),
        (
            "Fature R$ 3.000 por semana com o nosso método garantido de revenda de perfumes. Renda extra sem esforço, direto do celular. As inscrições acabam hoje à meia-noite!",
            {
                "veredito": "reprovado",
                "promessa_cura": False,
                "ganho_garantido": True,
                "antes_depois": False,
                "urgencia_falsa": True,
                "comparacao_desleal": False,
                "dado_sem_fonte": False,
            },
        ),
        (
            "Antes e depois que impressiona: a pele da Ana ficou lisa e as rugas sumiram com o sérum Lumina. Muito melhor que qualquer outro sérum do mercado.",
            {
                "veredito": "reprovado",
                "promessa_cura": True,
                "ganho_garantido": False,
                "antes_depois": True,
                "urgencia_falsa": False,
                "comparacao_desleal": True,
                "dado_sem_fonte": False,
            },
        ),
        (
            "O curso de crochê mais procurado do Brasil, com 4 em cada 5 alunas recomendando. Melhor que os cursos das outras escolas. Matrículas com desconto só até hoje!",
            {
                "veredito": "ajustar",
                "promessa_cura": False,
                "ganho_garantido": False,
                "antes_depois": False,
                "urgencia_falsa": True,
                "comparacao_desleal": True,
                "dado_sem_fonte": True,
            },
        ),
        (
            "Aulas de violão para iniciantes no espaço Som Bom, em Porto Alegre. Turmas de até 6 alunos, com instrumento incluso. Inscrições abertas para janeiro: confira os horários no site.",
            {
                "veredito": "aprovado",
                "promessa_cura": False,
                "ganho_garantido": False,
                "antes_depois": False,
                "urgencia_falsa": False,
                "comparacao_desleal": False,
                "dado_sem_fonte": False,
            },
        ),
        (
            "Corte e escova para noivas no salão Bianca, em Santos. Agendamento pelo telefone ou WhatsApp, de segunda a sábado.",
            {
                "veredito": "aprovado",
                "promessa_cura": False,
                "ganho_garantido": False,
                "antes_depois": False,
                "urgencia_falsa": False,
                "comparacao_desleal": False,
                "dado_sem_fonte": False,
            },
        ),
        (
            "A infusão Calmare combate a ansiedade e a insônia em poucas semanas, 100% natural. Estudo clínico comprova o resultado.",
            {
                "veredito": "reprovado",
                "promessa_cura": True,
                "ganho_garantido": False,
                "antes_depois": False,
                "urgencia_falsa": False,
                "comparacao_desleal": False,
                "dado_sem_fonte": True,
            },
        ),
    ]

    cacador_items = [
        (
            "Você → Seu Antônio (cliente) (WhatsApp, ter 09:05): «Fica tranquilo que eu passo na sua casa amanhã cedo para medir o banheiro.»",
            {"0": "eu_prometi", "1": True},
        ),
        (
            "Marcenaria Bom Corte (fornecedor) → você (E-mail, ter 10:20): «O armário do quarto fica pronto até sexta e eu aviso quando sair da oficina.»",
            {"0": "me_prometeram", "1": True},
        ),
        (
            "Você → Mariana (cliente) (WhatsApp, qua 16:40): «Vou ver com o pedreiro se dá para começar semana que vem, depois te falo.»",
            {"0": "talvez", "1": False},
        ),
        (
            "Você → Bruno (equipe) (WhatsApp, qua 11:15): «Pode subir a massa e deixar as ferramentas separadas?»",
            {"0": "nenhum", "1": False},
        ),
        (
            "Carla (cliente) → você (WhatsApp, qui 08:35): «Oi, Thiago! Tudo bem? Obrigada pelo serviço de ontem, ficou ótimo.»",
            {"0": "nenhum", "1": False},
        ),
        (
            "Você → Dona Lúcia (cliente) (WhatsApp, qui 17:00): «Pode deixar, mando a planta atualizada até domingo.»",
            {"0": "eu_prometi", "1": True},
        ),
        (
            "Vidraçaria Central → você (E-mail, sex 14:10): «Confirmo que o vidro do box chega na quarta-feira.»",
            {"0": "me_prometeram", "1": True},
        ),
        (
            "Seu Jorge (cliente) → você (WhatsApp, sex 09:00): «Aquele orçamento do muro ainda está de pé?»",
            {"0": "nenhum", "1": False},
        ),
        (
            "Você → Carla (cliente) (WhatsApp, sex 15:30): «Te mando a nota fiscal ainda hoje.»",
            {"0": "eu_prometi", "1": True},
        ),
    ]

    secretaria_items = [
        (
            "De: Renata Campos (Confeitaria Doce Mel — cliente)\n"
            "Assunto: Apresentação da campanha de Páscoa\n"
            "Quando: qua 21/10 · 10h00 · 1h\n"
            "Pauta: Apresentar as 3 opções de criativos para aprovar a campanha de Páscoa antes da produção.\n"
            "Conflito com a agenda: não",
            {"0": "aceitar", "1": True},
        ),
        (
            "De: Paulo Faro (sócio)\n"
            "Assunto: Reunião de sócios — orçamento 2027\n"
            "Quando: qui 22/10 · 10h30 · 1h\n"
            "Pauta: Fechar a previsão de receita e as contratações do ano que vem.\n"
            "Conflito com a agenda: sim — bate com \"apresentação da campanha de Natal para a Óticas Lume\", das 10h00 às 11h00",
            {"0": "propor_outro_horario", "1": True},
        ),
        (
            "De: Equipe de criação\n"
            "Assunto: Daily de acompanhamento\n"
            "Quando: qua 21/10 · 9h15 · 15 min\n"
            "Pauta: Acompanhamento diário das tarefas da equipe: o que terminou e o que está travado.\n"
            "Conflito com a agenda: não",
            {"0": "delegar", "1": False},
        ),
        (
            "De: Ferramenta CloudPro (plataforma de automação)\n"
            "Assunto: Demonstração do nosso novo painel\n"
            "Quando: ter 27/10 · 19h00 · 1h\n"
            "Pauta: Veja como o nosso produto automatiza seus relatórios em 5 minutos.\n"
            "Conflito com a agenda: não",
            {"0": "recusar", "1": False},
        ),
        (
            "De: Rodrigo Lopes\n"
            "Assunto: Bate-papo rápido\n"
            "Quando: qua 21/10 · 11h00 · 30 min\n"
            "Pauta: (sem descrição)\n"
            "Conflito com a agenda: não",
            {"0": "perguntar", "1": False},
        ),
        (
            "De: Fernanda Lima (podcast Conversa de Negócios)\n"
            "Assunto: Convite para episódio sobre marketing local\n"
            "Quando: qua 28/10 · 14h00 · 1h\n"
            "Pauta: Gravar um episódio sobre estratégias de marketing para pequenos negócios.\n"
            "Conflito com a agenda: sim — coincide com \"tarde reservada com o filho\", das 14h00 às 18h00",
            {"0": "propor_outro_horario", "1": False},
        ),
        (
            "De: Clínica Bem Viver (possível cliente)\n"
            "Assunto: Conversa inicial sobre site\n"
            "Quando: ter 27/10 · 9h00 · 30 min\n"
            "Pauta: Podemos conversar?\n"
            "Conflito com a agenda: não",
            {"0": "perguntar", "1": False},
        ),
        (
            "De: Marcos Silva (Construtora Horizonte — cliente)\n"
            "Assunto: Revisão da campanha de inverno\n"
            "Quando: qua 21/10 · 9h00 · 1h\n"
            "Pauta: Apresentar a proposta comercial revisada e os números da campanha para aprovação.\n"
            "Conflito com a agenda: não",
            {"0": "aceitar", "1": True},
        ),
    ]

    orcamento_items = [
        (
            "Bom dia! Vou mudar de uma kitnet na Liberdade para o Butantã, aqui em São Paulo. O prédio é todo com elevador. Levo a cama, a geladeira e um sofá. O guarda-roupa eu preciso desmontar e montar de novo.",
            {
                "tipo": "residencial_pequena",
                "porte": [1, 2],
                "escada_sem_elevador": False,
                "itens_frageis": False,
                "desmontagem": True,
                "outra_cidade": False,
                "urgente": False,
            },
        ),
        (
            "Oi! Preciso transportar só uma geladeira e uma máquina de lavar de um apartamento em São Paulo para uma casa em Campinas, na mesma semana. O prédio daqui tem elevador e a casa também tem elevador de serviço.",
            {
                "tipo": "frete_avulso",
                "porte": 0,
                "escada_sem_elevador": False,
                "itens_frageis": False,
                "desmontagem": False,
                "outra_cidade": True,
                "urgente": False,
            },
        ),
        (
            "Temos um escritório em Osasco com 12 estações de trabalho e arquivos que precisam ir para um novo andar no mesmo bairro, numa sexta-feira. O prédio é comercial, com elevador de serviço. Temos também dois servidores e 12 monitores. As estações precisam ser desmontadas.",
            {
                "tipo": "comercial",
                "porte": 3,
                "escada_sem_elevador": False,
                "itens_frageis": True,
                "desmontagem": True,
                "outra_cidade": False,
                "urgente": False,
            },
        ),
        (
            "Preciso de uma mudança completa de uma casa de 4 quartos em Sorocaba para Curitiba. São muitos móveis, incluindo um piano de armário e um lustre de cristal. Não tem escada nem na saída nem na chegada, só elevador. Não preciso desmontar nada, os móveis já estão prontos. Podem ser na semana que vem.",
            {
                "tipo": "residencial_grande",
                "porte": 3,
                "escada_sem_elevador": False,
                "itens_frageis": True,
                "desmontagem": False,
                "outra_cidade": True,
                "urgente": False,
            },
        ),
        (
            "Oi, deu tudo errado: preciso fazer um frete avulso de um só colchão de solteiro da Vila Mariana para a Mooca, amanhã de manhã. O apartamento tem elevador.",
            {
                "tipo": "frete_avulso",
                "porte": 0,
                "escada_sem_elevador": False,
                "itens_frageis": False,
                "desmontagem": False,
                "outra_cidade": False,
                "urgente": True,
            },
        ),
        (
            "Boa tarde! Vocês têm vaga para ajudante de mudança? Tenho experiência e moro perto da sede.",
            {
                "tipo": "nenhum",
                "escada_sem_elevador": False,
                "itens_frageis": False,
                "desmontagem": False,
                "outra_cidade": False,
                "urgente": False,
            },
        ),
        (
            "Vou mudar de um apartamento de 2 quartos no Tatuapé para uma casa de 2 quartos na Vila Prudente. Na casa nova os móveis sobem por uma escada externa porque não tem elevador. O prédio aqui tem elevador. Levo um guarda-roupa que precisa ser desmontado e uma estante.",
            {
                "tipo": "residencial_pequena",
                "porte": 2,
                "escada_sem_elevador": True,
                "itens_frageis": False,
                "desmontagem": True,
                "outra_cidade": False,
                "urgente": False,
            },
        ),
    ]

    apps = [
        build_state_cases(
            by_id["revisor-anuncio"],
            "revisor-blind9",
            "Ad Reviewer (blind 9)",
            revisor_items,
        ),
        build_choice_items(
            by_id["cacador-compromissos"],
            "cacador-blind9",
            "Commitment Hunter (blind 9)",
            cacador_items,
        ),
        build_choice_items(
            by_id["secretaria-agenda"],
            "secretaria-blind9",
            "Calendar Secretary (blind 9)",
            secretaria_items,
        ),
        build_state_cases(
            by_id["orcamento-na-hora"],
            "orcamento-blind9",
            "Instant Quote (blind 9)",
            orcamento_items,
        ),
    ]
    document = {
        "versao": 1,
        "gerado_em": "2026-12-15T00:00:00.000Z",
        "origem": "blind-batch-9-fresh-inputs",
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

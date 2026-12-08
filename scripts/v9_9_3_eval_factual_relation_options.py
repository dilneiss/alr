#!/usr/bin/env python3
"""Authored factual-relation diagnostic; development only, not training data.

Every alternative pair is an explicit proposition and its negation. Different
participants or objects do not refute the target proposition in an open world.
Questions, reported questions, and conditions do not assert the target event.
"""
from v9_9_3_eval_exact_state_options import case
from v9_9_3_eval_symbolic_measurements import main


FAMILIES = [
    {
        "id": "loan_en",
        "positive": "Mara lent the projector to Hugo",
        "negative": "Mara did not lend the projector to Hugo",
        "passive": "The projector was lent to Hugo by Mara.",
        "passive_negative": "The projector was not lent to Hugo by Mara.",
        "other_actor": "Hugo lent the projector to Mara.",
        "other_object": "Mara lent the camera to Hugo.",
        "conditional": "If Mara lent the projector to Hugo, the inventory must be updated.",
        "question": "Did Mara lend the projector to Hugo?",
        "reported_question": "Nora asked whether Mara lent the projector to Hugo."
    },
    {
        "id": "inspection_en",
        "positive": "Felix inspected the east generator",
        "negative": "Felix did not inspect the east generator",
        "passive": "The east generator was inspected by Felix.",
        "passive_negative": "The east generator was not inspected by Felix.",
        "other_actor": "Lena inspected the east generator.",
        "other_object": "Felix inspected the west generator.",
        "conditional": "If Felix inspected the east generator, the log must be updated.",
        "question": "Did Felix inspect the east generator?",
        "reported_question": "Nora asked whether Felix inspected the east generator."
    },
    {
        "id": "delivery_pt",
        "positive": "Rita entregou o envelope a Paulo",
        "negative": "Rita não entregou o envelope a Paulo",
        "passive": "O envelope foi entregue a Paulo por Rita.",
        "passive_negative": "O envelope não foi entregue a Paulo por Rita.",
        "other_actor": "Paulo entregou o envelope a Rita.",
        "other_object": "Rita entregou o pacote a Paulo.",
        "conditional": "Se Rita entregou o envelope a Paulo, o registro deve ser atualizado.",
        "question": "Rita entregou o envelope a Paulo?",
        "reported_question": "Lúcia perguntou se Rita entregou o envelope a Paulo."
    },
    {
        "id": "approval_pt",
        "positive": "Aline aprovou a proposta do laboratório",
        "negative": "Aline não aprovou a proposta do laboratório",
        "passive": "A proposta do laboratório foi aprovada por Aline.",
        "passive_negative": "A proposta do laboratório não foi aprovada por Aline.",
        "other_actor": "Bianca aprovou a proposta do laboratório.",
        "other_object": "Aline aprovou a proposta da biblioteca.",
        "conditional": "Se Aline aprovou a proposta do laboratório, o registro deve ser atualizado.",
        "question": "Aline aprovou a proposta do laboratório?",
        "reported_question": "Lúcia perguntou se Aline aprovou a proposta do laboratório."
    }
]


def inventory():
    for family in FAMILIES:
        levels = [family["negative"], family["positive"]]
        variants = [
            ("direct", family["positive"] + ".", 1, "TRUE"),
            ("denial", family["negative"] + ".", 0, "FALSE"),
            ("passive", family["passive"], 1, "TRUE"),
            ("passive_denial", family["passive_negative"], 0, "FALSE"),
            ("actor_or_role", family["other_actor"], None, "UNKNOWN"),
            ("object_scope", family["other_object"], None, "UNKNOWN"),
            ("conditional", family["conditional"], None, "UNKNOWN"),
            ("question", family["question"], None, "UNKNOWN"),
            ("reported_question", family["reported_question"], None, "UNKNOWN"),
        ]
        for variant, evidence, expected, noul in variants:
            yield case(
                f'{family["id"]}_{variant}', evidence, levels, expected, noul
            )


if __name__ == "__main__":
    main(inventory, __doc__)

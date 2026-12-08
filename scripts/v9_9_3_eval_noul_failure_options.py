#!/usr/bin/env python3
"""Authored Noul failure-family diagnostic; development only, never training data.

The cases target paraphrase and relation gaps observed in the frozen 240-question
capture. Counterexamples preserve open-world behavior: a different subject,
property, or reference does not prove or refute the requested proposition.
"""
from v9_9_3_eval_exact_state_options import case
from v9_9_3_eval_symbolic_measurements import main


FAMILIES = [
    {
        "id": "certificate_status_en",
        "negative": "Vendor B1 does not hold active SOC 2 Type II certification",
        "positive": "Vendor B1 holds active SOC 2 Type II certification",
        "variants": [
            ("direct", "Vendor B1 holds active SOC 2 Type II certification.", 1, "TRUE"),
            ("denial", "Vendor B1 does not hold active SOC 2 Type II certification.", 0, "FALSE"),
            ("expired", "Vendor B1 SOC 2 Type II certification expired and is no longer active.", 0, "FALSE"),
            ("passive", "Active SOC 2 Type II certification is held by Vendor B1.", 1, "TRUE"),
            ("other_subject", "Vendor C2 holds active SOC 2 Type II certification.", None, "UNKNOWN"),
            ("other_certificate", "Vendor B1 holds active ISO 27001 certification.", None, "UNKNOWN"),
            ("conditional", "If Vendor B1 holds active SOC 2 Type II certification, onboarding may proceed.", None, "UNKNOWN"),
            ("question", "Does Vendor B1 hold active SOC 2 Type II certification?", None, "UNKNOWN"),
            ("reported_question", "The auditor asked whether Vendor B1 holds active SOC 2 Type II certification.", None, "UNKNOWN"),
        ],
    },
    {
        "id": "device_origin_pt",
        "negative": "O acesso de Cliente 000 não ocorreu de um dispositivo incompatível com o histórico",
        "positive": "O acesso de Cliente 000 ocorreu de um dispositivo incompatível com o histórico",
        "variants": [
            ("direct", "O acesso de Cliente 000 ocorreu de um dispositivo incompatível com o histórico.", 1, "TRUE"),
            ("denial", "O acesso de Cliente 000 não ocorreu de um dispositivo incompatível com o histórico.", 0, "FALSE"),
            ("performed_paraphrase", "O acesso foi realizado de um dispositivo nunca visto e incompatível com o histórico de Cliente 000.", 1, "TRUE"),
            ("performed_denial", "O acesso não foi realizado de um dispositivo incompatível com o histórico de Cliente 000.", 0, "FALSE"),
            ("other_subject", "O acesso de Cliente 001 ocorreu de um dispositivo incompatível com o histórico.", None, "UNKNOWN"),
            ("other_history_subject", "O acesso de Cliente 000 ocorreu de um dispositivo incompatível com o histórico de Cliente 001.", None, "UNKNOWN"),
            ("conditional", "Se o acesso de Cliente 000 ocorreu de um dispositivo incompatível com o histórico, a operação deve passar por triagem.", None, "UNKNOWN"),
            ("question", "O acesso de Cliente 000 ocorreu de um dispositivo incompatível com o histórico?", None, "UNKNOWN"),
            ("reported_question", "O analista perguntou se o acesso de Cliente 000 ocorreu de um dispositivo incompatível com o histórico.", None, "UNKNOWN"),
        ],
    },
    {
        "id": "beneficiary_recurrence_pt",
        "negative": "O destinatário não é um beneficiário recorrente de Cliente 000",
        "positive": "O destinatário é um beneficiário recorrente de Cliente 000",
        "variants": [
            ("direct", "O destinatário é um beneficiário recorrente de Cliente 000.", 1, "TRUE"),
            ("denial", "O destinatário não é um beneficiário recorrente de Cliente 000.", 0, "FALSE"),
            ("repeated_history", "O destinatário recebeu valores de Cliente 000 em doze transferências anteriores.", 1, "TRUE"),
            ("no_prior_history", "O destinatário da transferência nunca havia recebido valores de Cliente 000.", 0, "FALSE"),
            ("other_subject", "O destinatário é um beneficiário recorrente de Cliente 001.", None, "UNKNOWN"),
            ("other_role", "O remetente é um beneficiário recorrente de Cliente 000.", None, "UNKNOWN"),
            ("conditional", "Se o destinatário é um beneficiário recorrente de Cliente 000, a operação pode ser liberada.", None, "UNKNOWN"),
            ("question", "O destinatário é um beneficiário recorrente de Cliente 000?", None, "UNKNOWN"),
            ("reported_question", "O analista perguntou se o destinatário é um beneficiário recorrente de Cliente 000.", None, "UNKNOWN"),
        ],
    },
    {
        "id": "settlement_cardinality_en",
        "negative": "Two settled authorizations do not appear for merchant reference M-1",
        "positive": "Two settled authorizations appear for merchant reference M-1",
        "variants": [
            ("direct", "Two settled authorizations appear for merchant reference M-1.", 1, "TRUE"),
            ("exact_single", "Exactly one settled authorization appears under merchant reference M-1.", 0, "FALSE"),
            ("passive", "Two settled authorizations were recorded under merchant reference M-1.", 1, "TRUE"),
            ("other_reference", "Two settled authorizations appear for merchant reference M-2.", None, "UNKNOWN"),
            ("other_status", "Two pending authorizations appear for merchant reference M-1.", None, "UNKNOWN"),
            ("conditional", "If two settled authorizations appear for merchant reference M-1, a refund is required.", None, "UNKNOWN"),
            ("question", "Do two settled authorizations appear for merchant reference M-1?", None, "UNKNOWN"),
            ("reported_question", "The auditor asked whether two settled authorizations appear for merchant reference M-1.", None, "UNKNOWN"),
            ("unqualified_single", "A single settled authorization appears under merchant reference M-1.", None, "UNKNOWN"),
        ],
    },
]


def inventory():
    for family in FAMILIES:
        levels = [family["negative"], family["positive"]]
        for variant, evidence, expected, noul in family["variants"]:
            yield case(f'{family["id"]}_{variant}', evidence, levels, expected, noul)


if __name__ == "__main__":
    main(inventory, __doc__)

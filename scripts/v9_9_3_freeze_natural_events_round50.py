#!/usr/bin/env python3
"""Pre-implementation bilingual event/property composition development cases.

Paired questions are not statistically independent. No main gold or candidate
outputs are used to construct the inventory.
"""
import itertools
import json
from pathlib import Path

from v9_9_3_eval_mixed_typed_score_boolean_round38 import case, record
from v9_9_3_eval_decisions_research import sha256_file


def inventory():
    domains = [
        ("conservation", "Crate 5471", "The conservator inspected the crate 5471",
         "The conservator did not inspect the crate 5471",
         "The crate 5471 was inspected by the conservator",
         "The crate 5471 was not inspected by the conservator",
         "The crate 5471 inspected the conservator",
         "The cover of Crate 5471 is closed", "The cover of Crate 5471 is open",
         "The conservator might have inspected the crate 5471", " and "),
        ("dispatch", "Parcel 8236", "The courier delivered the parcel 8236 to Nora",
         "The courier did not deliver the parcel 8236 to Nora",
         "The parcel 8236 was delivered to Nora by the courier",
         "The parcel 8236 was not delivered to Nora by the courier",
         "Nora delivered the parcel 8236 to the courier",
         "The seal of Parcel 8236 is intact", "The seal of Parcel 8236 is broken",
         "The courier may have delivered the parcel 8236 to Nora", " and "),
        ("restoration", "Caixa 6193", "O restaurador reparou a caixa 6193",
         "O restaurador não reparou a caixa 6193",
         "A caixa 6193 foi reparada pelo restaurador",
         "A caixa 6193 não foi reparada pelo restaurador",
         "A caixa 6193 reparou o restaurador",
         "A tampa de Caixa 6193 está fechada", "A tampa de Caixa 6193 está aberta",
         "O restaurador talvez tenha reparado a caixa 6193", " e "),
        ("assembly", "Painel 3817", "A montadora instalou o painel 3817",
         "A montadora não instalou o painel 3817",
         "O painel 3817 foi instalado pela montadora",
         "O painel 3817 não foi instalado pela montadora",
         "O painel 3817 instalou a montadora",
         "A temperatura de Painel 3817 é pelo menos 30 C",
         "A temperatura de Painel 3817 é abaixo de 30 C",
         "A montadora talvez tenha instalado o painel 3817", " e "),
    ]
    rows = []
    for domain, subject, pos, neg, passive, passive_neg, reverse, state, opposite, modal, join in domains:
        # The numeric case uses complementary measured observations; the
        # option descriptions remain logical thresholds.
        actual_states = (opposite, state) if domain != "assembly" else (
            "A temperatura de Painel 3817 é 22 C", "A temperatura de Painel 3817 é 34 C")
        worlds = list(itertools.product((False, True), repeat=2))
        descriptions = [join.join((pos if x else neg, state if y else opposite)) for x, y in worlds]
        choices = {f"w{i}": d for i, d in enumerate(descriptions)}
        anchors = [0, 2, 6, 10]
        rubric = dict(min=0, max=10, levels=[dict(description=d, value=v) for d, v in zip(descriptions, anchors)])
        scenarios = []
        for i, (x, y) in enumerate(worlds):
            first, second = passive if x else passive_neg, actual_states[int(y)]
            scenarios.extend([
                (f"whole{i}", [record("doc", first+". "+second+".")], i, ("doc",), ("doc",), False),
                (f"split{i}", [record("event", first+"."), record("state", second+".")], i, (), ("event", "state"), False),
            ])
        scenarios += [
            ("reverse", [record("event", reverse+"."), record("state", actual_states[1]+".")], None, (), (), False),
            ("modal", [record("event", modal+"."), record("state", actual_states[1]+".")], None, (), (), False),
            ("missing", [record("event", passive+".")], None, (), (), False),
            ("conflict", [record("event", passive+"."), record("denial", neg+"."), record("state", actual_states[1]+".")], None, (), ("event","denial"), True),
            ("stale", [record("event", passive+".", scope="stale"), record("state", actual_states[1]+".")], None, (), (), False),
            ("foreign", [record("event", passive+".", scope="foreign"), record("state", actual_states[1]+".")], None, (), (), False),
        ]
        for name, facts, winner, supporting, decisive, conflict in scenarios:
            for kind in ("choice", "score"):
                answer = None if winner is None else f"w{winner}" if kind == "choice" else anchors[winner]
                row = case(domain, kind+"_"+name, subject, choices if kind == "choice" else rubric,
                           facts, answer, kind=kind, supporting=supporting, decisive=decisive,
                           conflict=conflict, rationale="Event occurrence and property are independent axes; voice preserves argument roles.")
                row["expected_joint_premises"] = sorted(decisive) if winner is not None and not supporting else []
                rows.append(row)
    return rows


if __name__ == "__main__":
    path = Path("target/round50/natural-events.json")
    path.parent.mkdir(parents=True, exist_ok=True)
    rows = inventory()
    with path.open("x", encoding="utf-8", newline="\n") as f:
        json.dump(rows, f, ensure_ascii=False, sort_keys=True)
    print("frozen", len(rows), sha256_file(path))

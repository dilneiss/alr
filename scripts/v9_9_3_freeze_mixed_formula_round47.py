#!/usr/bin/env python3
"""Freeze developer-authored mixed-property worlds before candidate evaluation."""
import itertools
import json
from pathlib import Path

from v9_9_3_eval_mixed_typed_score_boolean_round38 import case, record
from v9_9_3_eval_decisions_research import sha256_file


def inventory():
    rows = []
    for domain, subject, pt in [
        ("refrigeration", "Chiller 8741", False),
        ("printing", "Press 6923", False),
        ("aquaculture", "Viveiro 5372", True),
        ("fermentation", "Fermentador 7184", True),
    ]:
        if pt:
            a = f"A tampa de {subject} está fechada"
            a_false = f"A tampa de {subject} está aberta"
            b = f"O volume de {subject} é pelo menos 8 litros"
            low, high = [f"O volume de {subject} é {n} litros" for n in (6, 12)]
            conjunction, disjunction, negation = " e ", " ou ", "não "
        else:
            a = f"The cover of {subject} is closed"
            a_false = f"The cover of {subject} is open"
            b = f"The volume of {subject} is at least 8 liters"
            low, high = [f"The volume of {subject} is {n} liters" for n in (6, 12)]
            conjunction, disjunction, negation = " and ", " or ", "not "
        atom = lambda t: f"({t})"
        negative = lambda t: negation + atom(t)
        worlds = list(itertools.product((False, True), repeat=2))
        descriptions = [
            conjunction.join([atom(a) if x else negative(a), atom(b) if y else negative(b)])
            for x, y in worlds
        ]
        options = {f"w{i}": text for i, text in enumerate(descriptions)}
        anchors = (0, 3, 7, 10)
        rubric = dict(min=0, max=10, levels=[
            dict(description=text, value=value) for text, value in zip(descriptions, anchors)
        ])
        tests = []
        for i, (x, y) in enumerate(worlds):
            first, second = a if x else a_false, high if y else low
            tests += [
                (f"document_{i}", [record("doc", first+". "+second+".")], i, False, ("doc",), ("doc",)),
                (f"split_{i}", [record("a", first+"."), record("b", second+".")], i, False, (), ("a","b")),
            ]
        # The alternative formula itself is evidence, not an independent
        # assertion of both operands. One operand is refuted separately.
        either = disjunction.join([atom(a), atom(b)])
        tests += [
            ("or_elimination", [record("a", either+"."), record("b", low+".")], 2, False, (), ("a","b")),
            ("incomplete", [record("a", a+".")], None, False, (), ()),
            ("modal", [record("a", a+"."), record("b", ("Talvez " if pt else "Possibly ")+high+".")], None, False, (), ()),
            ("opposite", [record("a", a+"."), record("b", a_false+"."), record("c", high+".")], None, True, (), ("a","b")),
            ("foreign_scope", [record("a", a+"."), record("b", high+".",scope="foreign")], None, False, (), ()),
            ("expired_scope", [record("a", a+"."), record("b", high+".",scope="stale")], None, False, (), ()),
            ("numeric_conflict_same_band", [record("a", a+"."), record("b", high+"."), record("c", high.replace("12", "13")+".")], None, True, (), ("b","c")),
        ]
        for name, facts, winner, conflict, support, decisive in tests:
            for kind in ("choice", "score"):
                answer = None if winner is None else f"w{winner}" if kind == "choice" else anchors[winner]
                row = case(domain, kind+"_"+name, subject, options if kind=="choice" else rubric,
                           facts, answer, kind=kind, supporting=support, decisive=decisive,
                           conflict=conflict, rationale="Explicit finite-world mixed-property partition; unknown operands cannot imply truth.")
                row["expected_joint_premises"] = sorted(decisive) if winner is not None and not support else []
                rows.append(row)
    return rows


if __name__ == "__main__":
    path = Path("target/round47/mixed-formula.json")
    path.parent.mkdir(parents=True, exist_ok=True)
    rows = inventory()
    with path.open("x", encoding="utf-8", newline="\n") as out:
        json.dump(rows, out, ensure_ascii=False, sort_keys=True)
    print("frozen", len(rows), sha256_file(path))

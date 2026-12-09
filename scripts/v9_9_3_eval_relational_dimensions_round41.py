#!/usr/bin/env python3
"""Frozen developer-authored challenge for relational properties and decisions.

No registered evaluation gold or candidate predictions are used to construct
the inventory. The author knows the experimental implementation; these are
fresh development controls, not independent human-reviewed qualification.
"""
from __future__ import annotations

import argparse
import copy
import json
from pathlib import Path

from v9_9_3_eval_decisions_research import sha256_file
from v9_9_3_eval_mixed_typed_score_boolean_round38 import case, dim, record
from v9_9_3_eval_policy_applicability_round34 import compare, digest, evaluate


def inventory():
    rows = []
    subject = "Crane 648"
    rubric = dict(min=0, max=100, criteria=[
        dim("reach", 2, 0, 20, [(f"The reach of {subject} is below 1000 meters", 0),
            (f"The reach of {subject} is at least 1000 meters and below 2 km", 10),
            (f"The reach of {subject} is at least 2 km", 20)]),
        dim("mass", 1, 0, 10, [(f"The mass of {subject} is less than 800 kg", 0),
            (f"The mass of {subject} is at least 800 kg", 10)]),
        dim("brake", 1, 0, 5, [(f"The brake of {subject} is disabled", 0),
            (f"The brake of {subject} is enabled", 5)]),
    ])
    reach = record("reach", f"The reach of {subject} is 1.5 km.")
    mass = record("mass", f"The mass of {subject} is 900 kg.")
    brake = record("brake", f"The brake of {subject} is enabled.")
    ids = ("reach", "mass", "brake")

    def add(name, facts, gold, why, *, rub=None, supporting=(), decisive=(), conflict=False):
        rows.append(case("lifting", name, subject, rub or rubric, facts, gold,
                         supporting=supporting, decisive=decisive or supporting,
                         conflict=conflict, rationale=why))

    add("mixed_units", [reach, mass, brake], 75, "Two quantitative properties and one binary property; (2*.5+1+1)/4.", supporting=ids)
    add("mixed_units_reordered", [brake, mass, reach], 75, "Same facts and weights in reversed order.",
        rub=dict(min=0, max=100, criteria=list(reversed(rubric["criteria"]))), supporting=ids)
    add("upper_boundary", [record("reach", f"The reach of {subject} is 2000 meters."), mass, brake], 100,
        "The upper interval endpoint is exclusive; the highest level is inclusive.", supporting=ids)
    add("missing_critical", [reach, brake], None, "No observation establishes the critical mass dimension.")
    add("other_entity", [reach, record("mass", "The mass of Crane 649 is 900 kg."), brake], None,
        "A different explicit entity cannot establish this mass.")
    add("leading_zero_alias", [reach, record("mass", "The mass of Crane 0648 is 900 kg."), brake], None,
        "The identifier spelling is ambiguous; no verified alias mapping exists.")
    add("stale", [reach, record("mass", mass[1], scope="stale"), brake], None, "The mass observation is expired.")
    add("future", [reach, record("mass", mass[1], scope="future"), brake], None, "The mass observation is not valid yet.")
    add("possible", [reach, record("mass", f"The mass of {subject} might be 900 kg."), brake], None,
        "A possible observation is not an established measurement.")
    add("contradictory", [reach, mass, brake, record("opposite", f"The brake of {subject} is disabled.")], None,
        "Simultaneous opposed state observations.", decisive=("brake", "opposite"), conflict=True)
    duplicate = copy.deepcopy(rubric)
    duplicate["criteria"][1] = dim("duplicate_reach", 1, 0, 5, [(f"The reach of {subject} is below 1000 meters", 0),
        (f"The reach of {subject} is at least 1000 meters", 5)])
    add("duplicate_property", [reach, brake], None, "The same property is not an independent evidence dimension.", rub=duplicate)

    subject = "Prensa 582"
    rubric = dict(min=10, max=50, criteria=[
        dim("grade", 2, 0, 10, [(f"A grade da {subject} está aberta", 0), (f"A grade da {subject} está fechada", 10)]),
        dim("comando", 1, 0, 1, [(f"O comando da {subject} está inativo", 0), (f"O comando da {subject} está ativo", 1)]),
        dim("tempo", 1, 0, 2, [(f"O tempo da {subject} é menor que 2 segundos", 0),
            (f"O tempo da {subject} é pelo menos 2 segundos e menor que 3 segundos", 1),
            (f"O tempo da {subject} é pelo menos 3 segundos", 2)]),
    ])
    grade = record("grade", f"A grade da {subject} está fechada.")
    comando = record("comando", f"O comando da {subject} está inativo.")
    tempo = record("tempo", f"O tempo da {subject} é 2500 ms.")
    ids = ("grade", "comando", "tempo")

    def pt(name, facts, gold, why, supporting=()):
        item = case("press", name, subject, rubric, facts, gold,
                    supporting=supporting, decisive=supporting, rationale=why)
        prompt = "Calcule a pontuação exata dos critérios comprovados. Se faltar um critério crítico, abstenha-se."
        item["request"]["decisionPrompt"] = prompt
        item["request"]["questions"]["choice"]["instructions"] = prompt
        rows.append(item)

    pt("same_family", [grade, comando, tempo], 35, "Two independently named binary properties and a duration; 10+40*(2+0+.5)/4.", ids)
    pt("reordered", [tempo, comando, grade], 35, "Record order cannot change the weighted aggregate.", ids)
    pt("foreign_property", [grade, record("comando", "O comando da Prensa 583 está inativo."), tempo], None,
       "Different entity cannot establish the command state.")
    pt("missing", [grade, tempo], None, "A critical dimension is not observed.")

    subject = "Sled 391"
    options = {"a": f"{subject} has a runner and a strap", "b": f"{subject} has a runner and no strap",
               "c": f"{subject} has no runner"}
    def compound(name, facts, gold, why, supporting=(), decisive=(), conflict=False):
        rows.append(case("arctic_transport", name, subject, options, facts, gold, kind="choice",
                         supporting=supporting, decisive=decisive or supporting, conflict=conflict, rationale=why))
    compound("direct", [record("obs", f"{subject} has a runner and a strap.")], "a", "A whole asserted conjunction establishes a single option.", ("obs",))
    compound("separate", [record("runner", f"{subject} has a runner."), record("strap", f"{subject} has no strap.")], "b",
             "Two jointly necessary premises. Neither alone entails the full option.", decisive=("runner", "strap"))
    compound("elimination", [record("either", f"{subject} has a runner or a strap."), record("strap", f"{subject} has no strap.")], "b",
             "Joint disjunction elimination, not individual full entailment.", decisive=("either", "strap"))
    compound("undetermined", [record("strap", f"{subject} has a strap.")], None, "Runner status is not observed.")
    compound("contradiction", [record("one", f"{subject} has a runner."), record("two", f"{subject} has no runner.")], None,
             "Contradictory simultaneous observations.", decisive=("one", "two"), conflict=True)
    compound("foreign", [record("obs", "Sled 392 has a runner and a strap.")], None, "A different explicit identifier is not evidence.")

    subject = "Switchboard 814"
    options = {"a": f"If the disconnect of {subject} is open, then inspect the assembly",
               "b": f"If the disconnect of {subject} is closed, then defer the inspection"}
    def policy(name, facts, gold, why, supporting=(), decisive=(), conflict=False):
        rows.append(case("electrical", name, subject, options, facts, gold, kind="choice", supporting=supporting,
                         decisive=decisive or supporting, conflict=conflict, rationale=why))
    policy("observed", [record("obs", f"The disconnect of {subject} is open.")], "a", "Observed antecedent selects the applicable rule, not an authorized action.", ("obs",))
    policy("opposite", [record("obs", f"The disconnect of {subject} is closed.")], "b", "Complementary observed state.", ("obs",))
    policy("rule_only", [record("rule", options["a"]+".")], None, "A conditional rule does not prove its own antecedent.")
    policy("hypothesis", [record("obs", f"The disconnect of {subject} may be open.")], None, "A hypothesis is not an observed condition.")
    policy("foreign", [record("obs", "The disconnect of Switchboard 815 is open.")], None, "Different textual entity cannot establish applicability.")
    policy("conflict", [record("a", f"The disconnect of {subject} is open."), record("b", f"The disconnect of {subject} is closed.")], None,
           "Conflicting simultaneous antecedents.", decisive=("a", "b"), conflict=True)
    return rows


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("before", "after", "candidate", "output"):
        p.add_argument("--" + name, type=Path)
    p.add_argument("--freeze-only", action="store_true")
    p.add_argument("--expected-inventory-sha256")
    a = p.parse_args()
    rows = inventory()
    assert len({r["id"] for r in rows}) == len(rows)
    frozen = digest(json.dumps(rows, sort_keys=True, ensure_ascii=False, separators=(",", ":")))
    script_sha = sha256_file(Path(__file__))
    if a.freeze_only:
        print(json.dumps(dict(cases=len(rows), inventory_sha256=frozen, script_sha256=script_sha), indent=2))
        return
    if a.expected_inventory_sha256 != frozen:
        p.error("Require the previously frozen inventory SHA-256")
    if not all((a.before, a.after, a.candidate, a.output)) or a.output.exists():
        p.error("Require --before, --after, --candidate and a new --output")
    before = evaluate(a.before.resolve(), a.candidate.resolve(), rows)
    after = evaluate(a.after.resolve(), a.candidate.resolve(), rows)
    report = dict(development_only=True, formal_qualification=False, independent_human_review=False,
                  author_aware_of_implementation=True, gold_frozen_before_predictions=True,
                  training_data=False, inventory_sha256=frozen, script_sha256=script_sha,
                  inventory=rows, before=before, after=after, comparison=compare(before, after))
    with a.output.open("x", encoding="utf-8") as f:
        json.dump(report, f, ensure_ascii=False, indent=2, allow_nan=False)
        f.write("\n")
    print(json.dumps({"before": before["summary"], "after": after["summary"], "comparison": report["comparison"]}, indent=2))


if __name__ == "__main__":
    main()

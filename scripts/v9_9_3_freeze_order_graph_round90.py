#!/usr/bin/env python3
"""Freeze compositional-order development controls using independent worlds.

The inventory is developer-authored, not independent human-reviewed gold.
For three variables, a finite grid containing three points in every gap
between exact constants (and on both exterior intervals) represents every
weak order type. Exhaustive assignments are the reference, not Rust output.
No primary or protected evaluation partition is accessed.
"""
from fractions import Fraction
from hashlib import sha256
from itertools import product
import json
from pathlib import Path
import operator

from v9_9_3_eval_mixed_typed_score_boolean_round38 import case, record


OPERATORS = {
    "lt": operator.lt, "le": operator.le, "eq": operator.eq,
    "ne": operator.ne, "ge": operator.ge, "gt": operator.gt,
}
AXES = ("a", "b", "c")
DOMAINS = (
    ("packaging", "Canister 5281", ("initial mass", "reference mass", "final mass"), "grams"),
    ("hydraulics", "Circuit 7194", ("supply volume", "buffer volume", "return volume"), "ml"),
)


def order_worlds(facts):
    constants = sorted({Fraction(rhs) for _, _, rhs in facts if not isinstance(rhs, str)})
    if not constants:
        grid = [Fraction(i) for i in range(len(AXES))]
    else:
        grid = list(constants)
        grid += [constants[0] - i for i in range(1, len(AXES) + 1)]
        grid += [constants[-1] + i for i in range(1, len(AXES) + 1)]
        for lo, hi in zip(constants, constants[1:]):
            grid += [lo + (hi - lo) * Fraction(i, len(AXES) + 1) for i in range(1, len(AXES) + 1)]
    orders = set()
    for values in product(grid, repeat=len(AXES)):
        world = dict(zip(AXES, values, strict=True))
        if all(OPERATORS[op](world[left], world[rhs] if isinstance(rhs, str) else rhs)
               for left, op, rhs in facts):
            orders.add(0 if world["a"] < world["c"] else 2 if world["a"] > world["c"] else 1)
    return orders


def render(fact, paths, unit):
    left, op, rhs = fact
    if isinstance(rhs, str):
        base = {"lt": "less than", "eq": "equal to", "gt": "greater than"}
        opposite = {"le": "gt", "ge": "lt", "ne": "eq"}
        text = f"{paths[left]} is {base[op if op in base else opposite[op]]} {paths[rhs][0].lower() + paths[rhs][1:]}"
        return f"not ({text})." if op in opposite else text + "."
    marker = {"lt": "below ", "ge": "at least ", "eq": ""}[op]
    return f"{paths[left]} is {marker}{rhs} {unit}."


def inventory():
    # Each tuple is a record ID, one or more typed assertions, and scope.
    def r(key, *facts, scope="current"):
        return key, facts, scope

    gt = ("a", "gt", "b")
    tail_gt = ("b", "gt", "c")
    equal = ("a", "eq", "b")
    tail_equal = ("b", "eq", "c")
    scenarios = [
        ("strict_chain", [r("a", gt), r("b", tail_gt)]),
        ("reverse_chain", [r("a", ("a", "lt", "b")), r("b", ("b", "lt", "c"))]),
        ("equality_chain", [r("a", equal), r("b", tail_equal)]),
        ("strict_and_equal", [r("a", gt), r("b", tail_equal)]),
        ("negation_chain", [r("a", ("a", "ge", "b")), r("b", tail_gt)]),
        ("disequality", [r("a", ("a", "ge", "b")), r("b", tail_equal), r("c", ("a", "ne", "c"))]),
        ("ambiguous_nonstrict", [r("a", ("a", "ge", "b")), r("b", tail_equal)]),
        ("ambiguous_branch", [r("a", gt), r("b", ("c", "gt", "b"))]),
        ("strict_cycle", [r("a", gt), r("b", tail_gt), r("c", ("c", "gt", "a"))]),
        ("equality_conflict", [r("a", equal), r("b", tail_equal), r("c", ("a", "ne", "c"))]),
        ("mixed_bounds", [r("a", gt), r("b", ("b", "ge", 20)), r("c", ("c", "lt", 20))]),
        ("mixed_equality", [r("a", equal), r("b", ("b", "eq", 20)), r("c", ("c", "eq", 20))]),
        ("interval_cycle", [r("a", ("a", "lt", "b")), r("b", ("b", "eq", "c")), r("c", ("c", "lt", 20)), r("d", ("a", "ge", 20))]),
        ("missing_anchor", [r("a", gt), r("b", ("b", "ge", 20))]),
        ("foreign_tail", [r("a", gt), r("b", tail_gt, scope="foreign")]),
        ("stale_tail", [r("a", gt), r("b", tail_gt, scope="stale")]),
        ("one_record", [r("doc", gt, tail_gt)]),
        ("reverse_order", [r("b", tail_gt), r("a", gt)]),
    ]
    rows = []
    for domain, subject, names, unit in DOMAINS:
        paths = {axis: f"The {name} of {subject}" for axis, name in zip(AXES, names, strict=True)}
        options = [render(("a", op, "c"), paths, unit).rstrip(".") for op in ("lt", "eq", "gt")]
        for label, sources in scenarios:
            active = {key: facts for key, facts, scope in sources if scope == "current"}
            facts = [record(key, " ".join(render(f, paths, unit) for f in constraints), scope=scope)
                     for key, constraints, scope in sources]
            def orders(keys):
                return order_worlds([fact for key in keys for fact in active[key]])
            possible = orders(active)
            conflict = not possible
            for kind in ("choice", "score", "noul"):
                def conclusion(poss):
                    if kind == "noul":
                        return True if poss == {2} else False if poss and 2 not in poss else None
                    if len(poss) != 1:
                        return None
                    winner = next(iter(poss))
                    return f"c{winner}" if kind == "choice" else (0, 4, 10)[winner]
                gold = conclusion(possible)
                single = [key for key in active if gold is not None and conclusion(orders([key])) == gold]
                premises = []
                if gold is not None and not single:
                    premises = sorted(active)
                    i = 0
                    while i < len(premises) and len(premises) > 2:
                        trial = premises[:i] + premises[i + 1:]
                        if conclusion(orders(trial)) == gold:
                            premises = trial
                        else:
                            i += 1
                criteria = {f"c{i}": opt for i, opt in enumerate(options)} if kind == "choice" else {
                    "min": 0, "max": 10,
                    "levels": [{"description": opt, "value": value} for opt, value in zip(options, (0, 4, 10), strict=True)],
                }
                decisive = tuple(single or premises or (sorted(active) if conflict else []))
                row = case(domain, f"{kind}_{label}", subject, criteria, facts, gold,
                           kind="choice" if kind == "noul" else kind,
                           supporting=tuple(single) if gold is not False else (), decisive=decisive,
                           conflict=conflict, rationale=f"Independent exact-rational world enumeration; possible order indices: {sorted(possible)}.")
                if kind == "noul":
                    row["request"]["questions"]["choice"] = {"type": "noul", "proposition": options[2]}
                    row["request"].pop("decisionPrompt", None)
                    if gold is False:
                        for key in single:
                            row["gold_polarity"][key] = "contradicting"
                row["expected_joint_premises"] = premises
                rows.append(row)
    return rows


if __name__ == "__main__":
    path = Path("target/round90/order-graph.json")
    path.parent.mkdir(parents=True, exist_ok=True)
    rows = inventory()
    raw = json.dumps(rows, ensure_ascii=False, sort_keys=True).encode("utf-8")
    with path.open("xb") as stream:
        stream.write(raw)
    print(len(rows), sha256(raw).hexdigest())

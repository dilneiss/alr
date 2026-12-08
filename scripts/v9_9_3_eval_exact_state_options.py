#!/usr/bin/env python3
"""Paired closed-state and natural-interval diagnostic (authored development only)."""
from v9_9_3_eval_symbolic_measurements import main


def case(name, text, levels, expected, noul):
    # Opaque labels are intentionally in reverse order relative to anchors.
    return {
        "id": name,
        "request": {
            "profile": "balanced", "reference_time": "2026-12-02T00:00:00Z",
            "evidence": [{"id": "record", "excerpt": text}],
            "questions": {
                "noul": {"type": "noul", "proposition": levels[-1]},
                "choice": {"type": "choice", "criteria": {f"slot_{9-i}": level for i, level in enumerate(levels)}},
                "score": {"type": "score", "criteria": {"min": 0, "max": len(levels)-1, "levels": levels}},
            },
        },
        "gold": {"noul": noul, "choice": None if expected is None else f"slot_{9-expected}", "score": expected},
    }


def inventory():
    states = [
        ("receiver_en", "The receiver is offline", "The receiver is online", "The receiver is not online.", "The receiver is not offline.", "The other receiver is online."),
        ("licenca_pt", "A licença está inválida", "A licença está válida", "A licença não está válida.", "A licença não está inválida.", "A outra licença está válida."),
    ]
    for family, low, high, negative_low, negative_high, foreign in states:
        for variant, text, expected, noul in [
            ("low", low + ".", 0, "FALSE"), ("high", high + ".", 1, "TRUE"),
            ("negative_low", negative_low, 0, "FALSE"), ("negative_high", negative_high, 1, "TRUE"),
            ("question", high + "?", None, "UNKNOWN"), ("foreign", foreign, None, "UNKNOWN"),
        ]:
            yield case(f"{family}_{variant}", text, [low, high], expected, noul)

    intervals = [
        ("transfer_en", ["The transfer duration is less than 30 seconds", "The transfer duration is at least 30 and less than 60 seconds", "The transfer duration is at least 60 seconds"],
         "The transfer duration is", "seconds", "The backup duration is 60 seconds.", "30000 ms", "60000 ms"),
        ("carga_pt", ["A carga é menor que 30 quilogramas", "A carga é pelo menos 30 e menor que 60 quilogramas", "A carga é pelo menos 60 quilogramas"],
         "A carga é", "quilogramas", "A massa é 60 quilogramas.", "30000 gramas", "60000 gramas"),
    ]
    for family, levels, subject, unit, foreign, lower, upper in intervals:
        for variant, text, expected, noul in [
            ("low", f"{subject} 29.99 {unit}.", 0, "FALSE"),
            ("middle_boundary", f"{subject} {lower}.", 1, "FALSE"),
            ("middle", f"{subject} 59.99 {unit}.", 1, "FALSE"),
            ("upper_boundary", f"{subject} {upper}.", 2, "TRUE"),
            ("question", f"{subject} 60 {unit}?", None, "UNKNOWN"),
            ("foreign", foreign, None, "UNKNOWN"),
        ]:
            yield case(f"{family}_{variant}", text, levels, expected, noul)


if __name__ == "__main__":
    main(inventory, __doc__)

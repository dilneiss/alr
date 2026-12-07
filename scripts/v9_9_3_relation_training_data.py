"""Controlled bilingual contrast sets, independent of Decisions inventories.

Synthetic supervision only: facts and their counterfactuals are generated from
explicit propositions. Split by predicate family before expanding entities.
Never infer a contradiction from absence, a different entity or a rule.
"""
from __future__ import annotations

import hashlib
import json

# Disjoint predicate families. Each pair is a complete, affirmative predicate.
FAMILIES = {
    "train": [
        ("en", "The technician", "inspected", "sealed", "the container"),
        ("en", "The librarian", "catalogued", "repaired", "the manuscript"),
        ("en", "The gardener", "watered", "trimmed", "the shrub"),
        ("en", "The mechanic", "cleaned", "replaced", "the filter"),
        ("en", "The curator", "photographed", "restored", "the sculpture"),
        ("en", "The carpenter", "measured", "painted", "the cabinet"),
        ("pt", "O técnico", "inspecionou", "lacrou", "o recipiente"),
        ("pt", "O bibliotecário", "catalogou", "restaurou", "o manuscrito"),
        ("pt", "O jardineiro", "regou", "podou", "o arbusto"),
        ("pt", "O mecânico", "limpou", "substituiu", "o filtro"),
        ("pt", "O curador", "fotografou", "reparou", "a escultura"),
        ("pt", "O carpinteiro", "mediu", "pintou", "o armário"),
    ],
    "holdout": [
        ("en", "The archivist", "indexed", "digitized", "the ledger"),
        ("en", "The electrician", "tested", "disconnected", "the circuit"),
        ("pt", "O arquivista", "indexou", "digitalizou", "o livro"),
        ("pt", "O eletricista", "testou", "desconectou", "o circuito"),
    ],
}

BASE = {"inspected":"inspect", "sealed":"seal", "catalogued":"catalogue", "repaired":"repair", "watered":"water", "trimmed":"trim", "cleaned":"clean", "replaced":"replace", "photographed":"photograph", "restored":"restore", "measured":"measure", "painted":"paint", "indexed":"index", "digitized":"digitize", "tested":"test", "disconnected":"disconnect"}


def build(split):
    rows = []
    for lang, actor, first, second, obj in FAMILIES[split]:
        family = f"{lang}:{actor}:{second}"
        # Codes distinguish objects without introducing a closed-world axiom.
        for code, other in [("A17", "B29"), ("C42", "D83"), ("E65", "F91"), ("G38", "H56")]:
            item, different = f"{obj} {code}", f"{obj} {other}"
            def pos(verb, target=item):
                return f"{actor} {verb} {target}"
            def neg(verb, target=item):
                return f"{actor} did not {BASE[verb]} {target}" if lang == "en" else f"{actor} não {verb} {target}"
            affirmative, negative = pos(second), neg(second)
            if lang == "en":
                contrast = f"{pos(first)} but did not {BASE[second]} it."
                condition = f"If {affirmative[0].lower()+affirmative[1:]}, the log will be updated."
                modal = f"{actor} may have {second} {item}."
                joint = f"{pos(first)}. {affirmative}."
                distractor = f"{pos(second, different)}. {pos(first)}."
            else:
                contrast = f"{pos(first)}, mas não {second} esse item."
                condition = f"Se {affirmative[0].lower()+affirmative[1:]}, o registro será atualizado."
                modal = f"{actor} talvez tenha {second if second.endswith('ado') else {'lacrou':'lacrado','restaurou':'restaurado','podou':'podado','substituiu':'substituído','reparou':'reparado','pintou':'pintado','digitalizou':'digitalizado','desconectou':'desconectado'}[second]} {item}."
                joint = f"{pos(first)}. {affirmative}."
                distractor = f"{pos(second, different)}. {pos(first)}."
            cases = [
                (affirmative+".", affirmative, 0, "assertion"),
                (negative+".", affirmative, 2, "negation"),
                (affirmative+".", negative, 2, "negated_hypothesis"),
                (negative+".", negative, 0, "negative_entailment"),
                (pos(second, different)+".", affirmative, 1, "different_entity"),
                (neg(second, different)+".", negative, 1, "different_entity_negated"),
                (pos(first)+".", affirmative, 1, "missing_predicate"),
                (condition, affirmative, 1, "conditional"),
                (modal, affirmative, 1, "uncertain"),
                (contrast, affirmative, 2, "coordinated_negation"),
                (contrast, negative, 0, "coordinated_negative_entailment"),
                (joint, affirmative, 0, "multi_clause"),
                (distractor, affirmative, 1, "multi_entity"),
                (f"{pos(second, different)}. {negative}.", affirmative, 2, "multi_entity_negation"),
            ]
            for premise, hypothesis, label, kind in cases:
                rows.append(dict(state=premise, proposition=hypothesis, label=label, language=lang, family=family, kind=kind, split=split))
    return rows


def fingerprint(rows):
    return hashlib.sha256(json.dumps(rows, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode()).hexdigest()

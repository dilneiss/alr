"""Independent restricted English/Portuguese Boolean grammar.

This parser deliberately accepts a narrower language than ALR. Unsupported
or ambiguous text fails closed; no inference from synonyms or word overlap.
"""

import re
import unicodedata


PAIRS = (
    ("locked", "unlocked"), ("online", "offline"), ("enabled", "disabled"),
    ("included", "excluded"), ("present", "absent"), ("paid", "unpaid"),
    ("valid", "invalid"), ("active", "inactive"), ("open", "closed"),
    ("ativo", "inativo"), ("ativado", "desativado"), ("incluido", "excluido"),
    ("presente", "ausente"), ("valido", "invalido"), ("aberto", "fechado"),
    ("aberta", "fechada"), ("ativa", "inativa"), ("ativos", "inativos"),
    ("ativas", "inativas"), ("ativada", "desativada"), ("ativados", "desativados"),
    ("ativadas", "desativadas"), ("incluida", "excluida"), ("incluidos", "excluidos"),
    ("incluidas", "excluidas"), ("presentes", "ausentes"), ("valida", "invalida"),
    ("validos", "invalidos"), ("validas", "invalidas"), ("abertos", "fechados"),
    ("abertas", "fechadas"),
)
PREDICATES = {word: (pair, index == 0) for pair in PAIRS for index, word in enumerate(pair)}
CONNECTORS = {"and": "and", "or": "or", "e": "and", "ou": "or"}
VERBS = {"the": {"is", "are", "remains", "remain"}, **{article: {"esta", "estao", "permanece", "permanecem"} for article in ("o", "a", "os", "as")}}
RESERVED = set(CONNECTORS) | set(VERBS) | set(PREDICATES) | {"not", "nao", "either", "never", "nunca", "sem", "no", "none", "all", "every", "any", "each", "todos", "todas", "nenhum", "nenhuma", "if", "se", "when", "quando", "might", "may", "pode", "talvez", "only", "apenas", "the", "of", "de", "do", "da", "is", "are"}


def fold(text):
    return "".join(c for c in unicodedata.normalize("NFD", text.lower()) if unicodedata.category(c) != "Mn")


def reject():
    raise ValueError("unsupported or ambiguous independent language grammar")


def atom(words):
    normalized = [fold(word) for word in words]
    if len(normalized) < 4 or normalized[0] not in VERBS:
        reject()
    article = normalized[0]
    verbs = VERBS[article]
    positions = [i for i, word in enumerate(normalized) if word in verbs]
    if len(positions) != 1:
        reject()
    pos = positions[0]
    prefix = normalized[1:pos]
    pre_negated = article != "the" and prefix[-1:] == ["nao"]
    subject = prefix[:-1] if pre_negated else prefix
    if not 2 <= len(subject) <= 5 or not re.fullmatch(r"[0-9]+", subject[-1]):
        reject()
    if any(not re.fullmatch(r"[a-z0-9]+", word) or word in RESERVED or word in verbs for word in subject):
        reject()
    tail = normalized[pos + 1:]
    post_negated = tail[:1] == ["not" if article == "the" else "nao"]
    if pre_negated and post_negated:
        reject()
    predicate = tail[1:] if post_negated else tail
    if len(predicate) != 1 or predicate[0] not in PREDICATES:
        reject()
    pair, positive = PREDICATES[predicate[0]]
    # Preserve language-specific predicate axes, never merge translations.
    if (article == "the") != (pair in PAIRS[:9]):
        reject()
    return (tuple(subject), *pair), positive ^ pre_negated ^ post_negated, words[:pos + 1], pre_negated or post_negated


def parse(text, depth=0):
    text = text.strip()
    if depth > 12 or not text or len(text.encode("utf-8")) > 4096 or any(not (c.isalnum() or c.isspace() or c in "()") for c in text):
        reject()
    # Tokenize before accent folding: Portuguese 'é' is not conjunction 'e'.
    words = re.findall(r"[^\W_]+|[()]", text.lower())
    level = 0
    splits = []
    outer = words[0] == "(" and words[-1] == ")"
    for i, word in enumerate(words):
        if word == "(":
            level += 1
        elif word == ")":
            level -= 1
            if level < 0:
                reject()
        elif level == 0 and word in CONNECTORS:
            splits.append(i)
        if level == 0 and i < len(words) - 1:
            outer = False
    if level:
        reject()
    if outer:
        return parse(" ".join(words[1:-1]), depth + 1)
    if words[0] == "(":
        level = 0
        close = None
        for i, word in enumerate(words):
            if word == "(":
                level += 1
            elif word == ")":
                level -= 1
                if level == 0:
                    close = i
                    break
        if close is not None and "(" in words[close + 1:]:
            right_open = words.index("(", close + 1)
            connector = tuple(fold(word) for word in words[close + 1:right_open])
            directions = {("only", "if"): 1, ("somente", "se"): 1, ("if",): -1, ("se",): -1, ("if", "and", "only", "if"): 0, ("se", "e", "somente", "se"): 0}
            if connector in directions:
                if words[-1] != ")":
                    reject()
                level = 0
                for i in range(right_open, len(words)):
                    if words[i] == "(":
                        level += 1
                    elif words[i] == ")":
                        level -= 1
                        if level == 0 and i != len(words) - 1:
                            reject()
                left = parse(" ".join(words[1:close]), depth + 1)
                right = parse(" ".join(words[right_open + 1:-1]), depth + 1)
                direction = directions[connector]
                if direction == 1:
                    return left + ["not"] + right + ["or"]
                if direction == -1:
                    return right + ["not"] + left + ["or"]
                # Bound the expanded representation before duplicating either
                # operand; retain the original portable NOT/OR/AND format.
                if 2 * (len(left) + len(right)) + 5 > 512:
                    reject()
                return left + ["not"] + right + ["or"] + right + ["not"] + left + ["or", "and"]
    # Explicitly bounded material implication, independently lowered to
    # postfix NOT/OR. Neither operand is asserted by the rule alone.
    if words[0] in ("if", "se") and words[1:2] == ["("]:
        level = 0
        close = None
        for i in range(1, len(words)):
            if words[i] == "(":
                level += 1
            elif words[i] == ")":
                level -= 1
                if level == 0:
                    close = i
                    break
        connector = "then" if words[0] == "if" else "entao"
        if close is None or close + 4 >= len(words) or fold(words[close + 1]) != connector or words[close + 2] != "(" or words[-1] != ")":
            reject()
        level = 0
        for i in range(close + 2, len(words)):
            if words[i] == "(":
                level += 1
            elif words[i] == ")":
                level -= 1
                if level == 0 and i != len(words) - 1:
                    reject()
        left = parse(" ".join(words[2:close]), depth + 1)
        right = parse(" ".join(words[close + 3:-1]), depth + 1)
        return left + ["not"] + right + ["or"]
    # A natural negation prefix binds exactly one complete explicit group.
    # Reject trailing connectors instead of guessing where negation ends.
    folded = [fold(word) for word in words]
    for prefix in (["it", "is", "not", "true", "that"], ["nao", "e", "verdade", "que"]):
        size = len(prefix)
        if folded[:size] != prefix:
            continue
        rest = words[size:]
        if len(rest) < 3 or rest[0] != "(" or rest[-1] != ")":
            reject()
        nesting = 0
        for i, word in enumerate(rest):
            if word == "(":
                nesting += 1
            elif word == ")":
                nesting -= 1
                if nesting == 0 and i != len(rest) - 1:
                    reject()
        return parse(" ".join(rest[1:-1]), depth + 1) + ["not"]
    if splits:
        connectors = {words[i] for i in splits}
        if len(connectors) != 1 or len(splits) > 7:
            reject()
        connector = connectors.pop()
        op = CONNECTORS[connector]
        parts = [words[a + 1:b] for a, b in zip([-1, *splits], [*splits, len(words)])]
        if any(not part for part in parts):
            reject()
        if "(" in words or ")" in words:
            children = [parse(" ".join(part), depth + 1) for part in parts]
        else:
            first = parts[0]
            if first[0] in ("either", "ou"):
                if op != "or":
                    reject()
                first = first[1:]
            key, value, prefix, negated = atom(first)
            english = fold(first[0]) == "the"
            if english != (connector in ("and", "or")) or (op == "or" and negated) or (op == "and" and len(parts) != 2):
                reject()
            children = [[(key, value)]]
            modes = set()
            for part in parts[1:]:
                if fold(part[0]) in VERBS:
                    expanded = part
                    modes.add("explicit")
                else:
                    modes.add("shared")
                    # Do not inherit a negated copula, or infer a missing
                    # repeated verb. Those cases require explicit syntax.
                    if negated:
                        reject()
                    expanded = prefix + part
                key, value, _, neg = atom(expanded)
                if op == "or" and neg:
                    reject()
                children.append([(key, value)])
            if len(modes) > 1:
                reject()
        out = children[0].copy()
        for child in children[1:]:
            out.extend(child)
            out.append(op)
        return out
    if fold(words[0]) in ("not", "nao") and words[1:2] == ["("] and words[-1:] == [")"]:
        return parse(" ".join(words[1:]), depth + 1) + ["not"]
    key, value, _, _ = atom(words)
    return [(key, value)]


def verify_translation(formulas, proposition, excerpts):
    """Compare independently parsed signed atoms and postfix structure.

    Exact structure comparison is intentionally conservative: logically
    equivalent but differently encoded formulas are not silently accepted.
    """
    atoms = [(tuple(a["subject"]), a["positive"], a["negative"]) for a in formulas["atoms"]]
    used = set()

    def encode(tokens):
        result = []
        for token in tokens:
            if isinstance(token, str):
                result.append(token)
            else:
                key, value = token
                if key not in atoms:
                    raise ValueError("independent translation atom mismatch")
                index = atoms.index(key) + 1
                used.add(index)
                result.append(index if value else -index)
        return result

    query = encode(parse(proposition.strip().rstrip(".")))
    if query != formulas["query"]:
        raise ValueError("independent translation query mismatch")
    for excerpt, expected in zip(excerpts, formulas["records"]):
        parts = re.split(r"[.;]", excerpt.strip().rstrip("."))
        tokens = []
        for i, part in enumerate(parts):
            tokens.extend(parse(part))
            if i:
                tokens.append("and")
        if encode(tokens) != expected:
            raise ValueError("independent translation record mismatch")
    if len(used) != len(atoms):
        raise ValueError("independent translation unused atom")

"""Independently validate a restricted, complete replacement history.

Only fully valid linear components are supported. Reject malformed graphs,
even where ALR could retain them as ordinary evidence. No trust is inferred
from a timestamp, matching URI, or the certificate's retirement markers.
"""

from verify_binary_language import parse
from verify_certificate_time import parse_instant


def require(condition, message):
    if not condition:
        raise ValueError(message)


def replacement_property(record):
    text = record["excerpt"].strip().rstrip(".").strip()
    require(all(c.isalnum() or c.isspace() for c in text), "non-atomic replacement record")
    tokens = parse(text)
    require(len(tokens) == 1 and isinstance(tokens[0], tuple), "non-atomic replacement property")
    return tokens[0][0]


def version_times(record):
    start, end, published = (parse_instant(record.get(field)) for field in ("valid_from", "valid_until", "published_at"))
    retrieved = record.get("retrieved_at")
    available = max(start, published, parse_instant(retrieved) if retrieved is not None else start)
    require(start <= end, "inverted replacement interval")
    return start, published, available


def verify_history(records, result, reference_raw):
    """Return retired IDs after checking every declared edge and witness.

    Strictly increasing start and publication times exclude cycles without
    graph traversal. Unique predecessor references exclude forks. All edges
    are checked before selecting the reference-time retirement map.
    """
    edges = {identifier: record["supersedes"] for identifier, record in records.items() if record.get("supersedes") is not None}
    reported = result.get("replacement_context", [])
    require(isinstance(reported, list), "invalid replacement context")
    if not edges:
        require(not reported, "unexpected replacement history")
        return set()
    require(reference_raw is not None, "replacement reference required")
    reference = parse_instant(reference_raw)
    require(all(isinstance(parent, str) and parent in records for parent in edges.values()), "missing or invalid predecessor")
    require(len(set(edges.values())) == len(edges), "replacement fork")
    participants = set(edges) | set(edges.values())
    properties = {}
    times = {}
    for identifier in participants:
        record = records[identifier]
        require(record["trust_tier"] == "verified_internal", "replacement trust mismatch")
        require(isinstance(record["uri"], str) and record["uri"].strip(), "missing replacement source URI")
        require(isinstance(record["subject_id"], str) and record["subject_id"].strip(), "missing replacement subject")
        properties[identifier] = replacement_property(record)
        times[identifier] = version_times(record)
    retired = {}
    for successor, predecessor in edges.items():
        old, new = records[predecessor], records[successor]
        require(all(old[field] == new[field] for field in ("uri", "source_type", "subject_id")), "replacement source or subject mismatch")
        require(properties[predecessor] == properties[successor], "replacement property mismatch")
        old_start, old_pub, old_available = times[predecessor]
        new_start, new_pub, new_available = times[successor]
        require(old_start < new_start and old_pub < new_pub and old_available <= new_available, "replacement chronology mismatch")
        if new_available <= reference:
            retired[predecessor] = successor
    expected = []
    if retired:
        for identifier in sorted(participants):
            witness = {"record": records[identifier]}
            if identifier in retired:
                witness["superseded_by"] = retired[identifier]
            expected.append(witness)
    require(reported == expected, "replacement witness mismatch")
    return set(retired)

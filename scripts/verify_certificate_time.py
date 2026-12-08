"""Independent exact UTC temporal checks for full-set certificates.

No floating point timestamps, system clock, Rust parser, or external package.
The supported civil syntax is deliberately restricted to ISO dates and clocks
with explicit timezone (date-only denotes midnight UTC), plus integer epochs.
"""

from datetime import date
import re

NANO = 1_000_000_000
EPOCH_DAY = date(1970, 1, 1).toordinal()
FIELDS = ("valid_from", "valid_until", "published_at", "retrieved_at")
CIVIL = re.compile(r"([0-9]{4})-([0-9]{2})-([0-9]{2})(?:[Tt ]([0-9]{2}):([0-9]{2})(?::([0-9]{2})(?:\.([0-9]{1,9}))?)?([Zz]|[+-][0-9]{2}:[0-9]{2}))?")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def parse_instant(raw):
    require(isinstance(raw, str), "invalid temporal timestamp type")
    value = raw.strip()
    if re.fullmatch(r"unix:[ \t]*[+-]?[0-9]+|[0-9]+", value):
        seconds = int(value[5:] if value.startswith("unix:") else value)
        require(-(1 << 63) <= seconds < (1 << 63), "temporal epoch out of range")
        return seconds * NANO
    match = CIVIL.fullmatch(value)
    require(match is not None, "unsupported temporal timestamp syntax")
    year, month, day, hour, minute, second, fraction, zone = match.groups()
    days = date(int(year), int(month), int(day)).toordinal() - EPOCH_DAY
    h, m, s = int(hour or 0), int(minute or 0), int(second or 0)
    require(h < 24 and m < 60 and s < 60, "invalid temporal clock")
    offset = 0
    if zone and zone.upper() != "Z":
        zh, zm = int(zone[1:3]), int(zone[4:6])
        require(zh < 24 and zm < 60, "invalid temporal offset")
        offset = (1 if zone[0] == "+" else -1) * (zh * 3600 + zm * 60)
    return (days * 86400 + h * 3600 + m * 60 + s - offset) * NANO + int((fraction or "").ljust(9, "0"))


def verify_temporal_scope(request, result):
    """Recompute the complete validity intersection and freshness policy.

    Untimed records remain an explicitly untimed logical assumption; they
    cannot satisfy a requested freshness constraint.
    """
    records = request["evidence"]
    scope = result.get("temporal_scope")
    require(isinstance(scope, dict), "missing temporal scope")
    reference_raw = request.get("reference_time")
    reference = parse_instant(reference_raw) if reference_raw is not None else None
    max_age = request.get("max_evidence_age_secs")
    require(max_age is None or (type(max_age) is int and 0 <= max_age < 1 << 64), "invalid temporal freshness limit")
    if all(record.get(field) is None for record in records for field in FIELDS):
        require(max_age is None, "untimed records cannot satisfy freshness")
        require(scope == {"basis": "untimed"}, "temporal scope mismatch")
        return
    require(reference is not None, "temporal reference required")
    starts, ends = [], []
    for record in records:
        require(record.get("valid_from") is not None and record.get("valid_until") is not None, "complete temporal interval required")
        start = parse_instant(record["valid_from"])
        end = parse_instant(record["valid_until"])
        require(start <= reference <= end, "record outside temporal validity")
        starts.append(start)
        ends.append(end)
        published, retrieved = (parse_instant(record[field]) if record.get(field) is not None else None for field in ("published_at", "retrieved_at"))
        require(all(timestamp is None or timestamp <= reference for timestamp in (published, retrieved)), "future temporal publication or retrieval")
        if max_age is not None:
            observed = published if published is not None else retrieved
            require(observed is not None and reference - observed <= max_age * NANO, "record exceeds temporal freshness limit")
    expected = {"basis": "explicit_validity"}
    for name, instant in (("reference", reference), ("valid_from", max(starts)), ("valid_until", min(ends))):
        seconds, nanos = divmod(instant, NANO)
        expected[name + "_epoch"] = seconds
        if nanos:
            expected[name + "_nanos"] = nanos
    require(all(key == "basis" or type(value) is int for key, value in scope.items()), "invalid temporal scope numeric field")
    require(scope == expected, "temporal scope mismatch")

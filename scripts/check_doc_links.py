#!/usr/bin/env python3
"""Fail-closed broken-link gate for repository documentation.

Scans every tracked Markdown file and verifies that relative links and image
paths point at files that exist in the checkout. Remote URLs (http/https),
anchors, `mailto:`/`tel:` and other non-filesystem schemes are ignored, because
this check runs offline on clean CI runners.

Usage:
    python scripts/check_doc_links.py [--root .] [--max-report 40]
"""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
from pathlib import Path
from urllib.parse import unquote

# [text](target) and ![alt](target), excluding reference-style definitions.
MD_LINK = re.compile(r"!?\[[^\]]*\]\(\s*(<[^>]*>|[^)\s]+)(?:\s+\"[^\"]*\")?\s*\)")
SKIP_PREFIXES = ("http://", "https://", "mailto:", "tel:", "data:", "ftp://", "//")


def tracked_markdown(root: Path) -> list[Path]:
    try:
        listed = subprocess.run(
            ["git", "ls-files", "*.md"],
            cwd=root,
            capture_output=True,
            text=True,
            check=True,
        ).stdout.splitlines()
    except (OSError, subprocess.CalledProcessError):
        listed = [str(p.relative_to(root)) for p in root.rglob("*.md")]
    return [root / Path(name.replace("\\", "/")) for name in listed if name.strip()]


def iter_links(text: str):
    for lineno, line in enumerate(text.splitlines(), start=1):
        for match in MD_LINK.finditer(line):
            yield lineno, match.group(1).strip()


def normalize_target(raw: str) -> str:
    target = raw
    if target.startswith("<") and target.endswith(">"):
        target = target[1:-1]
    target = target.split("#", 1)[0].strip()
    return unquote(target)


def is_external(target: str) -> bool:
    return not target or target.startswith("#") or target.lower().startswith(SKIP_PREFIXES)


def check(root: Path) -> list[str]:
    problems: list[str] = []
    for doc in tracked_markdown(root):
        if not doc.is_file():
            continue
        try:
            text = doc.read_text(encoding="utf-8")
        except UnicodeDecodeError:
            problems.append(f"{doc.relative_to(root).as_posix()}: not valid UTF-8")
            continue
        base = doc.parent
        for lineno, raw in iter_links(text):
            target = normalize_target(raw)
            if is_external(target):
                continue
            resolved = (base / target.replace("\\", "/")).resolve()
            if not resolved.exists():
                rel = doc.relative_to(root).as_posix()
                problems.append(f"{rel}:{lineno}: missing link target '{target}'")
    return problems


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", default=".", help="repository root to scan")
    parser.add_argument("--max-report", type=int, default=40, help="max problems to print")
    args = parser.parse_args()

    root = Path(args.root).resolve()
    problems = check(root)
    for problem in problems[: args.max_report]:
        print(problem)
    if len(problems) > args.max_report:
        print(f"... and {len(problems) - args.max_report} more")
    if problems:
        print(f"\nFAIL: {len(problems)} broken documentation link(s).")
        return 1
    print(f"OK: all relative Markdown links resolve ({len(tracked_markdown(root))} files).")
    return 0


if __name__ == "__main__":
    sys.exit(main())

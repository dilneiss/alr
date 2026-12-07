#!/usr/bin/env python3
"""Deprecated entry point; execute real source-bound checks instead of assuming log success."""

from v9_9_3_engineering_evidence import cli


if __name__ == "__main__":
    raise SystemExit(cli())

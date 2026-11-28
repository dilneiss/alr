#!/usr/bin/env bash
# Deterministic identifier for the tree a measurement was taken from.
#
# A Git SHA alone does not identify a dirty worktree, and this round runs with
# uncommitted changes. The snapshot id is:
#
#   <HEAD[:12]>-<sha256 of: tracked diff + sorted untracked file list and contents>
#
# Artifacts produced by the V4 runners embed it, so two runs can be told apart
# even when both are "on top of the same commit".
set -euo pipefail
cd "$(dirname "$0")/.."

head=$(git rev-parse HEAD)
head_short=${head:0:12}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

git diff --binary --no-color > "$tmp/tracked.diff"
git status --porcelain=v1 | awk '{print $2}' | sort > "$tmp/untracked.list"

{
  cat "$tmp/tracked.diff"
  echo "---untracked---"
  while IFS= read -r path; do
    [ -z "$path" ] && continue
    if [ -f "$path" ] && ! git ls-files --error-unmatch "$path" >/dev/null 2>&1; then
      echo "== $path"
      sha256sum "$path" | awk '{print $1}'
    fi
  done < "$tmp/untracked.list"
} > "$tmp/bundle"

if command -v sha256sum >/dev/null 2>&1; then
  digest=$(sha256sum "$tmp/bundle" | awk '{print $1}')
else
  digest=$(shasum -a 256 "$tmp/bundle" | awk '{print $1}')
fi

echo "${head_short}-${digest:0:24}"

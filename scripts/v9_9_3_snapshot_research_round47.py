#!/usr/bin/env python3
"""Preserve exact experimental source files, dirty patch and artifact hashes."""
import argparse
import json
import shutil
import subprocess
from pathlib import Path

from v9_9_3_build_evidence import source_snapshot
from v9_9_3_relation_round43 import ROOT, json_bytes, sha


def main():
    p=argparse.ArgumentParser()
    p.add_argument("--output",type=Path,required=True)
    p.add_argument("--artifacts",type=Path,nargs="+",required=True)
    args=p.parse_args()
    out=args.output.resolve()
    if ROOT not in out.parents or "target" not in out.relative_to(ROOT).parts:
        raise ValueError("Snapshot must remain in the repository target directory")
    out.mkdir(parents=True,exist_ok=False)
    def git(*args):
        return subprocess.check_output(["git",*args],cwd=ROOT)
    head=git("rev-parse","HEAD").decode().strip()
    patch=out/"tracked.patch"
    patch.write_bytes(git("diff","--binary","HEAD","--"))
    names=set(git("diff","--name-only","-z","HEAD","--").decode().split("\0"))
    names.update(git("ls-files","--others","--exclude-standard","-z").decode().split("\0"))
    manifest={}
    for name in sorted(names):
        if not name:
            continue
        path=ROOT/name
        # Only preserve research source, docs and config; never arbitrary
        # untracked databases, environment or credentials.
        if path.is_file() and (name.startswith(("crates/","scripts/","docs/")) or name in ("Cargo.toml","Cargo.lock","AGENTS.md")):
            target=out/"files"/name
            target.parent.mkdir(parents=True,exist_ok=True)
            shutil.copyfile(path,target)
            manifest[name]=dict(sha256=sha(target),size=target.stat().st_size)
    artifacts={}
    for path in args.artifacts:
        path=path.resolve()
        if ROOT not in path.parents or not path.is_file():
            raise ValueError("Invalid artifact")
        artifacts[path.relative_to(ROOT).as_posix()]=dict(sha256=sha(path),size=path.stat().st_size)
    data=dict(head=head,source_snapshot=source_snapshot(),
              tracked_patch_sha256=sha(patch),files=manifest,artifacts=artifacts)
    report=out/"manifest.json"
    report.write_bytes(json_bytes(data)+b"\n")
    print("snapshot",data["source_snapshot"],"files",len(manifest),"manifest",sha(report))


if __name__=="__main__":
    main()

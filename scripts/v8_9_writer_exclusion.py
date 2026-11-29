"""V8.9 Track A: Real multi-process OS writer-exclusion verification harness.

Exercises single-writer directory locking across real spawned `alr-serve`
processes (not mocked in-process simulations):
1. Two processes starting simultaneously on the same data directory.
2. Equivalent directory paths ('.' / '..' / slash variants).
3. Relative vs absolute path aliases.
4. NTFS directory junction (symlink alias) resolution.
5. Decoupled --artifact-dir conflict leaving fresh --data-dir unmutated.
6. Abrupt process termination (TerminateProcess / SIGKILL) releasing the OS lock.
7. Stale or unrelated-PID metadata in .alr-writer.owner.json not blocking recovery.
8. Explicit read-only mode (`doctor --read-only`) vs write-mode `doctor` during active lock, plus clean restart.
"""

from __future__ import annotations

import argparse
import hashlib
import http.client
import json
import os
import shutil
import subprocess
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data" / "audit" / "v8"


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def snapshot_tree(root: Path, ignore: set[str] | None = None) -> dict[str, str]:
    ignore = ignore or set()
    out: dict[str, str] = {}
    if not root.exists():
        return out
    for p in sorted(root.rglob("*")):
        if p.is_file() and p.name not in ignore:
            out[str(p.relative_to(root)).replace("\\", "/")] = sha256_file(p)
    return out


def base_env(port: int, data_dir: str, principals: Path, extra: dict[str, str] | None = None) -> dict[str, str]:
    env = os.environ.copy()
    env.update({
        "ALR_BIND_HOST": "127.0.0.1",
        "ALR_PORT": str(port),
        "ALR_LOG_LEVEL": "warn",
        "ALR_DATA_DIR": data_dir,
        "ALR_PRINCIPALS": str(principals),
        "ALR_TENANT": "default",
        "ALR_CALIBRATION": "off",
        "ALR_LEARNING": "off",
        "ALR_TEACHER": "off",
    })
    for k in ("ALR_API_KEY", "ALR_ARTIFACT_DIR", "ALR_LEARNING_DIR", "ALR_TRUST_PROXY_SECRET"):
        env.pop(k, None)
    if extra:
        env.update(extra)
    return env


def wait_health(port: int, timeout_s: float = 15.0) -> bool:
    deadline = time.time() + timeout_s
    while time.time() < deadline:
        try:
            conn = http.client.HTTPConnection("127.0.0.1", port, timeout=1)
            conn.request("GET", "/health")
            resp = conn.getresponse()
            resp.read()
            conn.close()
            if resp.status == 200:
                return True
        except OSError:
            time.sleep(0.05)
    return False


def stop_proc(proc: subprocess.Popen, kill: bool = False) -> None:
    if proc.poll() is not None:
        return
    if kill:
        proc.kill()
    else:
        proc.terminate()
    try:
        proc.communicate(timeout=10)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.communicate(timeout=5)


def run_once(binary: Path, args: list[str], env: dict[str, str], cwd: Path | None = None, timeout_s: int = 20) -> tuple[int, str, str]:
    res = subprocess.run(
        [str(binary)] + args,
        env=env,
        cwd=str(cwd or ROOT),
        capture_output=True,
        text=True,
        timeout=timeout_s,
    )
    return res.returncode, res.stdout, res.stderr


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--binary",
        default=str(ROOT / "target" / "debug" / ("alr-serve.exe" if os.name == "nt" else "alr-serve")),
    )
    parser.add_argument("--out", default=str(AUDIT / "v8.9-writer-exclusion.json"))
    args = parser.parse_args()

    binary = Path(args.binary).resolve()
    if not binary.exists():
        raise FileNotFoundError(f"missing binary: {binary}")

    work = ROOT / "target" / "v89-writer-exclusion"
    if work.exists():
        shutil.rmtree(work)
    work.mkdir(parents=True, exist_ok=True)
    principals = work / "principals.json"
    principals.write_text(json.dumps([
        {"actor": "admin", "tenant": "default", "api_key": "v89-writer-lock-test-key-01", "permissions": ["infer", "admin"]},
    ]), encoding="utf-8")

    results: list[dict] = []

    def record(name: str, passed: bool, detail: dict) -> None:
        results.append({"case": len(results) + 1, "name": name, "pass": bool(passed), "detail": detail})

    # Case 1: Simultaneous startup race on identical data directory
    dir1 = work / "c1_simultaneous"
    procs: list[subprocess.Popen | None] = [None, None]
    envs = [
        base_env(3981, str(dir1), principals),
        base_env(3982, str(dir1), principals),
    ]
    barrier = threading.Barrier(2)

    def spawn_idx(i: int) -> None:
        barrier.wait()
        procs[i] = subprocess.Popen(
            [str(binary)],
            env=envs[i],
            cwd=str(ROOT),
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )

    threads = [threading.Thread(target=spawn_idx, args=(i,)) for i in range(2)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()

    deadline = time.time() + 15.0
    exited = {}
    while time.time() < deadline and len(exited) == 0:
        for i, p in enumerate(procs):
            rc = p.poll()
            if rc is not None:
                out, err = p.communicate(timeout=5)
                exited[i] = (rc, out, err)
        if len(exited) == 0:
            time.sleep(0.05)

    survivor_idx = [i for i in (0, 1) if i not in exited]
    c1_ok = False
    c1_detail = {"exited": {k: {"rc": v[0], "stderr_tail": v[2].splitlines()[-5:]} for k, v in exited.items()}, "survivors": survivor_idx}
    if len(exited) == 1 and len(survivor_idx) == 1:
        winner_port = 3981 if survivor_idx[0] == 0 else 3982
        winner_up = wait_health(winner_port)
        loser = list(exited.values())[0]
        c1_ok = winner_up and loser[0] != 0 and ("single-writer exclusion" in loser[2] or "writer lock" in loser[2])
        c1_detail["winner_healthy"] = winner_up
    for p in procs:
        if p is not None:
            stop_proc(p, kill=True)
    record("two_processes_starting_simultaneously", c1_ok, c1_detail)

    # Start persistent writer 1 for alias, junction, decoupled, and read-only checks
    dir2 = work / "c2_aliases"
    p_main = subprocess.Popen(
        [str(binary)],
        env=base_env(3983, str(dir2), principals),
        cwd=str(ROOT),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    main_up = wait_health(3983)
    state_before = snapshot_tree(dir2, ignore={".alr-writer.lock", ".alr-writer.owner.json"})

    # Case 2: Equivalent dot-dot / slash alias path
    eq_path = f"{dir2.parent}\\.\\{dir2.name}"
    rc_eq, _, err_eq = run_once(binary, [], base_env(3984, eq_path, principals))
    state_after_eq = snapshot_tree(dir2, ignore={".alr-writer.lock", ".alr-writer.owner.json"})
    record(
        "equivalent_directory_path_rejected_without_mutation",
        main_up and rc_eq != 0 and ("single-writer exclusion" in err_eq) and (state_before == state_after_eq),
        {"exit": rc_eq, "state_unchanged": state_before == state_after_eq, "stderr_tail": err_eq.splitlines()[-3:]},
    )

    # Case 3: Relative path vs absolute path alias
    rc_rel, _, err_rel = run_once(binary, [], base_env(3985, f".\\{dir2.name}", principals), cwd=work)
    state_after_rel = snapshot_tree(dir2, ignore={".alr-writer.lock", ".alr-writer.owner.json"})
    record(
        "relative_vs_absolute_path_alias_rejected",
        main_up and rc_rel != 0 and ("single-writer exclusion" in err_rel) and (state_before == state_after_rel),
        {"exit": rc_rel, "state_unchanged": state_before == state_after_rel, "stderr_tail": err_rel.splitlines()[-3:]},
    )

    # Case 4: Directory symlink / NTFS junction alias
    alias_link = work / "c2_junction_alias"
    link_created = False
    if os.name == "nt":
        mk = subprocess.run(["cmd", "/c", "mklink", "/J", str(alias_link), str(dir2)], capture_output=True, text=True)
        link_created = mk.returncode == 0
    else:
        os.symlink(dir2, alias_link)
        link_created = True
    rc_link, _, err_link = run_once(binary, [], base_env(3986, str(alias_link), principals)) if link_created else (-1, "", "link_failed")
    record(
        "directory_junction_or_symlink_alias_rejected",
        link_created and rc_link != 0 and ("single-writer exclusion" in err_link),
        {"link_created": link_created, "exit": rc_link, "stderr_tail": err_link.splitlines()[-3:]},
    )

    # Case 5: Decoupled --artifact-dir sharing locked artifact directory from fresh --data-dir
    fresh_data = work / "fresh_unused_data"
    rc_dec, _, err_dec = run_once(
        binary,
        [],
        base_env(3987, str(fresh_data), principals, {"ALR_ARTIFACT_DIR": str(dir2 / "artifacts")}),
    )
    record(
        "decoupled_locked_artifact_dir_rejects_startup_before_creating_fresh_data_dir",
        rc_dec != 0 and ("single-writer exclusion" in err_dec) and (not fresh_data.exists()),
        {"exit": rc_dec, "fresh_data_created": fresh_data.exists(), "stderr_tail": err_dec.splitlines()[-3:]},
    )

    # Case 6: Read-only doctor succeeds without mutation while write-mode doctor fails without writing .alr-serve-doctor
    rc_ro, out_ro, err_ro = run_once(binary, ["--json", "doctor", "--read-only"], base_env(3983, str(dir2), principals))
    rc_wr, out_wr, err_wr = run_once(binary, ["--json", "doctor"], base_env(3988, str(dir2), principals))
    state_after_doc = snapshot_tree(dir2, ignore={".alr-writer.lock", ".alr-writer.owner.json"})
    ro_json = json.loads(out_ro) if rc_ro == 0 and out_ro.strip() else {}
    wr_json = json.loads(out_wr) if out_wr.strip() else {}
    ro_lock_check = next((c for c in ro_json.get("checks", []) if c.get("check") == "writer_locks"), {})
    wr_storage_check = next((c for c in wr_json.get("checks", []) if c.get("check") == "storage"), {})
    record(
        "readonly_inspection_vs_blocked_write_doctor",
        rc_ro == 0
        and rc_wr != 0
        and ro_lock_check.get("status") == "pass"
        and "LockedByActiveWriter" in ro_lock_check.get("detail", "")
        and wr_storage_check.get("status") == "fail"
        and not (dir2 / ".alr-serve-doctor").exists()
        and (state_before == state_after_doc),
        {
            "readonly_exit": rc_ro,
            "write_doctor_exit": rc_wr,
            "readonly_lock_detail": ro_lock_check.get("detail"),
            "write_storage_detail": wr_storage_check.get("detail"),
            "state_unchanged": state_before == state_after_doc,
        },
    )

    # Case 7: Force-kill active writer (SIGKILL / TerminateProcess) and verify immediate OS lock release + stale PID tolerance
    stop_proc(p_main, kill=True)
    owner_file = dir2 / ".alr-writer.owner.json"
    stale_payload = {
        "schema": 1,
        "pid": os.getpid(),  # Even an active unrelated OS PID must never block OS lock!
        "instance_id": "stale-unrelated-pid",
        "canonical_dir": str(dir2.resolve()),
        "requested_dir": str(dir2),
        "service": "alr-serve",
        "roles": ["data"],
        "started_at": "2020-01-01T00:00:00Z",
    }
    owner_file.write_text(json.dumps(stale_payload), encoding="utf-8")

    # Read-only inspection should report Unlocked + stale_owner_metadata
    p_rec = subprocess.Popen(
        [str(binary)],
        env=base_env(3989, str(dir2), principals),
        cwd=str(ROOT),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    rec_up = wait_health(3989)
    new_owner = json.loads(owner_file.read_text(encoding="utf-8")) if owner_file.exists() else {}
    record(
        "crash_kill_releases_lock_and_stale_or_reused_pid_metadata_does_not_block_recovery",
        rec_up and new_owner.get("pid") == p_rec.pid,
        {"recovered_healthy": rec_up, "stale_pid_injected": os.getpid(), "new_owner_pid": new_owner.get("pid")},
    )

    # Case 8: Clean shutdown + restart succeeds cleanly
    stop_proc(p_rec, kill=False)
    rc_ro_after, out_ro_after, _ = run_once(binary, ["--json", "doctor", "--read-only"], base_env(3990, str(dir2), principals))
    ro_after_json = json.loads(out_ro_after) if rc_ro_after == 0 and out_ro_after.strip() else {}
    p_restart = subprocess.Popen(
        [str(binary)],
        env=base_env(3990, str(dir2), principals),
        cwd=str(ROOT),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    restart_up = wait_health(3990)
    stop_proc(p_restart, kill=False)
    record(
        "clean_shutdown_unlocks_and_allows_clean_restart",
        restart_up and rc_ro_after == 0,
        {"restart_healthy": restart_up, "readonly_after_stop_exit": rc_ro_after, "checks": ro_after_json.get("checks", [])},
    )

    if alias_link.exists() and os.name == "nt":
        subprocess.run(["cmd", "/c", "rmdir", str(alias_link)], capture_output=True)

    passed = sum(1 for r in results if r["pass"])
    report = {
        "schema": 1,
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "binary": str(binary.relative_to(ROOT)) if binary.is_relative_to(ROOT) else str(binary),
        "binary_sha256": sha256_file(binary),
        "host": {"os": os.name, "filesystem": "local"},
        "limitations": [
            "Verified on local Windows NTFS filesystem using OS LockFileEx (std::fs::File::try_lock); network filesystems (NFS/SMB) are untested and excluded from guarantees."
        ],
        "cases_total": len(results),
        "cases_passed": passed,
        "cases_failed": len(results) - passed,
        "cases": results,
    }
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(json.dumps({"cases_total": report["cases_total"], "cases_passed": passed, "cases_failed": report["cases_failed"]}, indent=2))
    return 0 if passed == len(results) else 1


if __name__ == "__main__":
    raise SystemExit(main())

# Teacher Adapter (local-first) — operation and rollback

## What it is

`alr teacher-adapter` exposes `POST /api/decide-jev` **on loopback only**. Every
decision first tries the local System 1 engine (`JevTypedJudgeEngine`). The LLM
provider configured through `LLM_BASE_URL`, `LLM_API_KEY` and `LLM_MODEL` is only
called when:

- some local answer falls below `ALR_TEACHER_THRESHOLD` (default `0.70`);
- the local engine fails;
- the local answer is not usable.

The canonical `/v1/systemone` endpoint **was not changed** and remains 100%
local. The adapter is used by the existing ALR teacher path
(`ALR_TEACHER_URL` → `/api/v1/decisions`, `/api/decision` and
`/v1/chat/completions`).

## Files and variables

- Binary: `target/release/alr.exe` (Windows) or `target/release/alr`.
- Adapter token: `data/teacher-adapter.token` (mode `0600` on Unix).
- Configuration: `.env` at the project root, loaded by the process.
- Variables:
  - `ALR_TEACHER_TOKEN_FILE` — token path (default `data/teacher-adapter.token`).
  - `ALR_TEACHER_ADAPTER_TOKEN` — inline token (takes precedence).
  - `ALR_TEACHER_THRESHOLD` — local threshold (default `0.70`).
  - `LLM_BASE_URL`, `LLM_API_KEY`, `LLM_MODEL` — fallback teacher.
  - `ALR_TEACHER_URL`, `ALR_TEACHER_KEY` — how ALR finds the adapter.

Never commit `.env` or the token. Both are already outside Git (`.env` and `data/`
are ignored, except the Kit catalog).

> **State of this host:** no `LLM_*` credential was configured in the
> environment or in `.env`. The adapter starts with `llm_configured: false` and runs
> with the local engine only. To enable the real fallback, fill in
> `LLM_BASE_URL`, `LLM_API_KEY` and `LLM_MODEL` and restart the adapter.

## Starting it manually

```bash
# 1. Build
cargo build --release -p alr-cli --bin alr

# 2. Start the adapter (loopback 127.0.0.1:5273)
./target/release/alr teacher-adapter --port 5273

# 3. Start the ALR Playground/API
./target/release/alr playground --port 3000
```

On Windows the shortcuts are `deploy\run-teacher-adapter.cmd` and
`deploy\run-playground.cmd`.

## Autostart

### Windows (current environment)

`schtasks /Create` was denied on this host (it requires administrative
privilege). Autostart was configured without admin through the user's
**Startup** folder:

```text
%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup\ALR Teacher Adapter.cmd
%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup\ALR Playground.cmd
```

Each shortcut `cd`s to the project root and launches the release binary with
`start`, so logon does not block on the process window. Test without signing out:

```bat
cmd /c call "%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup\ALR Teacher Adapter.cmd"
cmd /c call "%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup\ALR Playground.cmd"
```

Alternative with administrative privilege (not applied here): create the
`ALR_TeacherAdapter` and `ALR_Playground` tasks with `schtasks /SC ONLOGON`.

### Linux (user systemd)

The environment where this implementation was validated is Windows and has no
systemd. On a Linux host, the equivalent unit is:

```ini
# ~/.config/systemd/user/alr-teacher-adapter.service
[Unit]
Description=ALR Teacher Adapter (local-first)
After=network.target

[Service]
Type=simple
WorkingDirectory=/path/to/alr
ExecStart=/path/to/alr/target/release/alr teacher-adapter --port 5273
Restart=on-failure
RestartSec=5

[Install]
WantedBy=default.target
```

```bash
systemctl --user daemon-reload
systemctl --user enable --now alr-teacher-adapter.service
```

The adapter listens on `127.0.0.1` only; do not open the port in the firewall and
do not publish it behind a reverse proxy.

## Automatic updates

No auto-update routine is configured in this environment. If one is created, the
adapter is versioned code (`crates/alr-cli/src/teacher_adapter.rs`), so it
survives `git pull` + rebuild. Reapply only `.env` and the token if the `data/`
directory is recreated.

## Rollback

1. Remove the autostart (Windows):

   ```bash
   rm -f "$APPDATA/Microsoft/Windows/Start Menu/Programs/Startup/ALR Teacher Adapter.cmd"
   rm -f "$APPDATA/Microsoft/Windows/Start Menu/Programs/Startup/ALR Playground.cmd"
   ```

   If the scheduled tasks were created on another host:

   ```bat
   schtasks /Delete /TN "ALR_TeacherAdapter" /F
   schtasks /Delete /TN "ALR_Playground" /F
   ```

2. Stop the running processes:

   ```bash
   # Windows
   taskkill //F //IM alr.exe
   # Linux
   systemctl --user disable --now alr-teacher-adapter.service
   ```

3. Remove only the lines that were added to `.env`:

   ```text
   ALR_TEACHER_URL=...
   ALR_TEACHER_KEY=...
   ALR_TEACHER_LOG=...
   ```

4. Remove the token and the local artifacts:

   ```bash
   rm -f data/teacher-adapter.token data/alr-teacher.log data/test-cookies.txt
   ```

5. Revert the code, if desired:

   ```bash
   git checkout -- crates/alr-cli/src/lib.rs crates/alr-cli/src/main.rs
   rm -f crates/alr-cli/src/teacher_adapter.rs
   rm -rf deploy
   cargo build --release -p alr-cli --bin alr
   ```

`/v1/systemone` and Playground authentication do not depend on the adapter;
removing it does not change those endpoints.

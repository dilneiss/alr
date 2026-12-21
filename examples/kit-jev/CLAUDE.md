@AGENTS.md

## Claude Code only
- When a session starts, the `SessionStart` hook (`.claude/settings.json`) runs `node kit/jev-kit.mjs session --hook`, and the
  result is already in your context. Even so, run `node kit/jev-kit.mjs session` before the first command to get
  the current state. Then guide the next step in your first reply, whatever the message is.
- `/kit-jev` (this folder's skill) restarts or continues setup at any time. The `START-HERE` shortcut opens Claude
  Code already with it.
- The `node kit/jev-kit.mjs …` commands are allowed in `.claude/settings.json` after the person trusts the folder.
  The others ask for permission as usual.
- Long commands (`publish`, `verify`) can take more than 2 minutes: use a 10-minute timeout.

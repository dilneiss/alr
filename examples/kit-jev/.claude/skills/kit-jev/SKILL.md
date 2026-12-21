---
name: kit-jev
description: Starts or continues the Kit Jev setup (100 Jev apps on a Hostinger VPS). Use when opening the kit folder, when the person says "start", "setup", "install", "continue", "where did I stop", or asks to choose, adapt, publish, export, or verify the apps.
---

# Kit Jev setup

1. Run `node kit/jev-kit.mjs session` and read the **NEXT STEP**.
2. Guide that step now, plainly, with one question at a time, following `AGENTS.md` (already in your
   context from `CLAUDE.md`).
3. After each kit command, follow the `NEXT STEP:` it prints, until `verify` passes and you deliver the
   links and the login.

Reminders:
- Without an active Hostinger VPS, the kit does not work. Send the link https://www.hostinger.com/vps-hosting and stop.
- Every write on the Hostinger account and every action that stops programs on the VPS requires a "yes" from the person before `--confirm`.
- Never show tokens or keys. They live in `segredos/`.

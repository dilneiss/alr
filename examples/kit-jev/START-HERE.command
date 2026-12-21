#!/bin/bash
# Mac: double-click. Opens your agent (Claude Code, Codex, or Gemini) in this folder and starts the kit setup.
# If Mac blocks it ("cannot verify"), right-click → Open, or run in Terminal:
#   bash START-HERE.command
cd "$(dirname "$0")" || exit 1
REQUEST="Start the Kit Jev setup now: run node kit/jev-kit.mjs session and guide the next step using AGENTS.md."
if ! command -v node >/dev/null 2>&1; then
  echo "Node.js is missing (version 22 or newer). Download it at https://nodejs.org, install it, and run this file again."
  read -r -p "Press Enter to close…" _; exit 1
fi
if command -v claude >/dev/null 2>&1; then
  exec claude "/kit-jev"
elif command -v codex >/dev/null 2>&1; then
  exec codex "$REQUEST"
elif command -v gemini >/dev/null 2>&1; then
  exec gemini -i "$REQUEST"
else
  echo "No agent installed."
  echo "Install Claude Code (https://claude.com/claude-code) and run this file again."
  echo "Codex or Gemini CLI also work: open the agent in this folder and say \"start the setup\"."
  read -r -p "Press Enter to close…" _
fi

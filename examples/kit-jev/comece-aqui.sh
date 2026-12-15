#!/bin/bash
# Linux (e Mac pelo Terminal): bash comece-aqui.sh # i18n-exempt: legacy script filename
# Opens your agent (Claude Code, Codex ou Gemini) in this folder and starts the kit setup.
cd "$(dirname "$0")" || exit 1
PEDIDO="Start the Kit Jev setup now: run node kit/jev-kit.mjs sessao and guide the next step using AGENTS.md."
command -v node >/dev/null 2>&1 || { echo "Node.js 22 or newer is required: https://nodejs.org"; exit 1; }
if command -v claude >/dev/null 2>&1; then exec claude "/kit-jev"
elif command -v codex >/dev/null 2>&1; then exec codex "$PEDIDO" # i18n-exempt: existing shell variable name
elif command -v gemini >/dev/null 2>&1; then exec gemini -i "$PEDIDO" # i18n-exempt: existing shell variable name
else
echo "No coding agent found. Install Claude Code (https://claude.com/claude-code) and try again."
  exit 1
fi

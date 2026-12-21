@echo off
rem Windows: double-click. Opens your agent (Claude Code, Codex, or Gemini) in this folder and starts the kit setup.
chcp 65001 >nul
cd /d "%~dp0"
set "REQUEST=Start the Kit Jev setup now: run node kit/jev-kit.mjs session and guide the next step using AGENTS.md."
where node >nul 2>nul || (echo Node.js 22 or newer is required: https://nodejs.org & pause & exit /b 1)
where claude >nul 2>nul && (claude "/kit-jev" & exit /b)
where codex >nul 2>nul && (codex "%REQUEST%" & exit /b)
where gemini >nul 2>nul && (gemini -i "%REQUEST%" & exit /b)
echo No agent found. Install Claude Code (https://claude.com/claude-code) and try again.
pause

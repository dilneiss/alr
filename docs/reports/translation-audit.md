# ALR — Repository-Wide Portuguese Translation Audit

**Date:** 2026-12-04
**Commit audited:** `540481a` (`main`)
**Scope:** every tracked text file (3,430 files: 1,388 `.json`, 667 `.svg`, 426 `.rs`, 246 `.md`, 201 `.mjs`, 117 `.py`, 117 `.html`, 99 `.js`, 56 `.ps1`, 37 `.css`, 31 `.txt`, 29 `.toml`, …)
**Policy reference:** [AGENTS.md](../../AGENTS.md) section 2.1 — all code, tests, documentation, commit messages and reports are written in English; natural-language fixtures (pt-BR states, tickets, corpora, accent tables) are exempt data.

---

## 1. Executive summary

| Check | Command | Result |
|---|---|---|
| Repository-wide translation gate | `node scripts/translate_audit.mjs --check` | **FAILS (exit 1)** |
| Playground UI dictionary coverage | `node scripts/i18n_audit.mjs --check` | **PASSES (exit 0)** |

Canonical inventory (`node scripts/translate_audit.mjs`):

> **798 files, 22,757 lines still containing Portuguese** (prose / UI / comments; data fixtures skipped).

An independent marker scan (`≥5` Portuguese markers per file, diacritics + pt-BR stopwords) finds **615 tracked files** with Portuguese content, of which **525 are outside the exempt `data/`, `models/frozen/` and `models/semantic/` trees**. The two totals differ because the canonical audit counts a file as soon as a single line matches, while the marker scan requires a minimum density.

### By area (canonical audit)

| Area | Files | PT lines | Nature of the content | Priority |
|---|---:|---:|---|---|
| `examples/` (mostly `examples/kit-jev/`) | 523 | 16,707 | pt-BR demo/product copy, JS comments, app data | P3 (product decision) |
| `crates/` | 121 | 3,497 | Rust doc comments, comments, CLI help, sample strings | **P1** |
| `static/` | 8 | 602 | Playground/UI HTML pages (+ the i18n dictionary) | **P1** |
| `scripts/` | 56 | 580 | Python/JS/PS1 comments and log messages | P2 |
| `tests/` | 32 | 412 | Test names, comments, inline pt-BR fixtures | P2 |
| `docs/` | 29 | 313 | Prose (small) + pt-BR payload examples inside code fences | **P1** |
| `(root)` | 7 | 268 | Landing page, scratch JS files, README snippets | **P1** |
| `extensions/` | 11 | 248 | `alr-voz` Chrome extension UI + README | P2 |
| `deploy/` | 1 | 43 | `deploy/README.md` runbook | P2 |
| `.omp/`, `skills/` | 1 + 1 | 29 + 29 | `alr-systemone` skill (now English; remaining lines are JSON fixtures) | done |
| `.venv-gpu/` | 8 | 29 | **Untracked/gitignored local venv** — false positive of the FS walk | ignore |

---

## 2. Already English (translated in this round)

- `.github/workflows/ci.yml` (single CI & release pipeline) and the removed `release.yml`.
- `README.md` badge/prose, `docs/V9_EVOLUTION_TRACKER.md`, `docs/EVOLUTION_TRACKER.md` and the report links that pointed at `release.yml`.
- `skills/alr-systemone/SKILL.md` and `.omp/skills/alr-systemone/SKILL.md` — prose translated to English; only the pt-BR JSON payloads remain, which are the fixtures the engine must parse.
- **P1 root/documentation block:** `deploy/README.md` (full runbook), `index.html` (page shell, labels, JS messages and comments; `<html lang="en">`), `server.js` and `teste.js` (comments, log lines, HTTP errors, LLM teacher prompt, console output). `docs/operations.md`, `README.md` and `README_DEMOS.md` were already English; only pt-BR fixtures and proper nouns remained and are now marked inline.
- **Doc comments (`//!`, `///`) of `alr-cli`, `alr-models` and `alr-agent`:** all Portuguese doc comments in `crates/alr-cli/src`, `crates/alr-models/src` and `crates/alr-agent/src` were translated. Inline `//` comments, string literals and pt-BR lexicons in those crates are **not** part of this pass and remain as listed below.

### Translation gate in CI

`quality-gates` now runs `node scripts/translate_audit.mjs --check` with:

- `--allowlist scripts/translate_audit_allowlist.txt` — policy exemptions (`data/**`, `models/**`, the i18n dictionary, `package-lock.json`);
- `--scope deploy,index.html,server.js,teste.js,README.md,README_DEMOS.md` — the areas verified English in this pass. The scope grows as the remaining areas are cleaned, so a translated area cannot regress while the debt areas stay unenforced;
- inline `i18n-exempt:start` / `i18n-exempt:end` markers (and per-line `i18n-exempt`) for pt-BR fixtures that must live inside an English file;
- prose-only counting in code files: `--check` inspects comments and string literals, so identifiers such as `classList.remove` are not read as Portuguese.

---

## 3. What still needs translation

### 3.1 `docs/` — 29 files, 313 PT lines

Prose outside code fences is **small**; the bulk is pt-BR example payloads that are exempt.

| File | PT lines | Verdict |
|---|---:|---|
| `docs/cookbooks-reference.md` | 267 | **Exempt**: English prose (only 4 markers outside fenced blocks); the 267 lines are pt-BR request/response payloads inside ```` ``` ```` fences. |
| `docs/reports/error-analysis.md` | 7 | Mostly **quoted counterexamples** ("Sol para fazer a fotossíntese?…") kept as evidence; add an English gloss or mark as quoted data. |
| `docs/operations.md` | 5 | Already English; the 5 lines are Markdown anchor links to pt-BR `README_DEMOS.md` headings, which must keep matching. |
| `docs/reports/v7-semantic-reliability.md` | 4 | Translate. |
| `docs/reports/semantic-engine-evaluation.md` | 1 | Translate. |
| `docs/reports/v9.1-semantic-distillation-final-report.md`, `v9.1-semantic-distillation-audit.md`, `v9.2-semantic-choice-final-report.md`, `v9.2-semantic-choice-audit.md`, `v9.5-multilingual-intelligence-audit.md`, `v4-semantic-ablation.md`, `v3-noul-evaluation.md`, `v8.8-production-hardening-final-report.md`, `v8.9-final-engineering-report.md`, `v8.9-platform-verification.md`, `learning-generalization.md` | 1–2 each | Translate (single sentences, some are quoted pt-BR inputs). |
| `docs/browser-snake-integration.md`, `docs/browser-skills.md`, `docs/embeddings.md`, `docs/skills.md`, `docs/decisions/security.md`, `docs/V9_EVOLUTION_TRACKER.md`, `docs/superpowers/specs/*.md` | 1 each | Translate. |

### 3.2 `static/` — 8 files, 1,123 PT lines (UI)

| File | PT lines | Verdict |
|---|---:|---|
| `static/alr-i18n-en.json` | 517 | **Exempt**: the pt→en dictionary itself (translation asset for the Playground). |
| `static/trading_desk.html` | 313 | Translate (or route through the i18n dictionary). |
| `static/whatsapp_support.html` | 101 | Translate. |
| `static/showcase.html` | 62 | Translate. |
| `static/install_and_usage.html` | 56 | Translate. |
| `static/alr_cockpit.html` | 37 | Translate. |
| `static/chat.html` | 28 | Translate. |
| `static/alr-i18n.js` | 9 | Comments/keys. |

### 3.3 Repository root — done in this pass

| File | Status |
|---|---|
| `index.html` | **Translated**: shell, phase tracker, cards, drawer, telemetry and JS messages; `<html lang="en">`. Objection catalog and simulated utterances are pt-BR fixtures behind `i18n-exempt` markers. |
| `teste.js` | **Translated**: header, comments, console report and action labels. The 20 customer utterances, the objection catalog and the phase criteria remain pt-BR fixtures (data the engine matches). The filename is retained because it is referenced from the demo documentation; renaming it is a separate change. |
| `server.js` | **Translated**: header, route comments, HTTP errors, proxy/timeout messages, log lines and the LLM teacher prompt. The local objection catalog stays pt-BR (fixture). |
| `README_DEMOS.md` | Already English; the WhatsApp sample-message table is a pt-BR fixture and is now marked inline. |
| `README.md` | Already English; the fenced request/response sample is a pt-BR fixture and is now marked inline. |
| `deploy/README.md` | **Translated** in full (was section 3.5). |

### 3.4 `extensions/alr-voz/` — 11 files, 264 PT lines

`sidepanel.js` (119), `README.md` (44), `sidepanel.html` (25), `popup.html` (20), `background.js` (17), `content.js` (16), `sidepanel.css` (8), `permission.js` (5), `icons/generate_icons.js` (5), `permission.html` (3), `manifest.json` (2). All user-visible Chrome extension UI and its documentation.

### 3.5 `deploy/README.md` — done

Teacher Adapter deployment/rollback runbook, previously entirely in Portuguese, now in English.

### 3.6 `crates/` — 121 files, 3,497 PT lines (Rust)

**Doc comments of `alr-cli`, `alr-models` and `alr-agent` are translated** (all `//!` and `///` lines). What remains in those three crates is inline `//` comments, string literals and pt-BR lexicons; the other crates are untouched. Worst offenders overall (documentation + inline comments):

| File | Comment markers | Note |
|---|---:|---|
| `crates/alr-cli/src/playground_server.rs` | 579 | UI strings are runtime-translated via `static/alr-i18n-en.json` (**not counted** by the audit), but its doc comments are still Portuguese. |
| `crates/alr-cli/src/main.rs` | 416 | CLI `default_value` samples and `title`/`content` demo fixtures are pt-BR (data), plus comments. |
| `crates/alr-models/src/jev_playground.rs` | 367 | Doc comments (a frozen copy exists at `models/frozen/v8.7/intelligence/jev_playground.rs`). |
| `crates/alr-agent/src/lead_intake.rs` | 234 | Comments + pt-BR heuristic vocabularies (data). |
| `crates/alr-agent/src/marketing_ops.rs` | 209 | |
| `crates/alr-agent/src/niche.rs` | 179 | Domain vocabulary (data) + comments. |
| `crates/alr-connectors/src/email.rs` | 137 | |
| `crates/alr-agent/src/sentiment.rs` | 135 | Lexicons (data) + comments. |
| `crates/alr-connectors/src/trading.rs` | 94 | |
| `crates/alr-agent/src/recipes.rs`, `qa_automation.rs`, `domain_cases.rs`, `context_manager.rs`, `a2a.rs`, `background_tasks.rs` | 35–99 | |
| `crates/alr-cli/src/database_explorer.rs`, `real_engines.rs`, `teacher_adapter.rs`, `kit_jev.rs`, `kit_eval.rs` | 33–74 | |
| `crates/alr-spatial/src/city_routing.rs` | 77 | |
| `crates/alr-perception/src/cctv.rs` | 64 | |
| remaining `crates/**` files (≈40) | 5–40 | |

### 3.7 `tests/` — 30 files, 365 PT lines

Portuguese test names, comments and inline pt-BR fixtures. Highest: `phase22_marketing_ops_jev_suite_tests.rs` (58), `phase34_jev_and_agentscope_supremacy_tests.rs` (40), `phase14_multi_niche_omnichannel_tests.rs` (39), `phase19_sentiment_routing_tests.rs` (26), `phase13_whatsapp_omnichannel_tests.rs` (24), `phase2_5_hardening_tests.rs` (22), `phase31_real_engines_playground_tests.rs` (19), `phase43_lead_intake_previdenciario_tests.rs` (18), `phase2_support_tests.rs` (16), `phase21_qdrant_advanced_embeddings_tests.rs` (16), `cognitive_evolution_tests.rs` (13), then 20 more files with 1–10. Inline pt-BR inputs stay (fixtures); names and comments move to English.

### 3.8 `scripts/` — 56 files, 580 PT lines

`play_in_browser.js` (37), `automate_upload_test.ps1` (25), `install-linux.sh` (24), `_pt_scan.mjs` (24), `_pt_lines.mjs` (24), `automate_zapmax_upload.js` (69), `do_upload_step.js` (68), plus ~40 automated-upload `.ps1` helpers. Note: `scripts/translate_audit.mjs` itself is reported with 164 lines — those are the **Portuguese pattern catalogue** used by the audit (data), not prose.

### 3.9 `examples/` — 523 files, 16,707 PT lines (largest block)

`examples/kit-jev/` holds 1,572 tracked files, of which ~350 contain Portuguese:

| Sub-tree | Files with PT |
|---|---:|
| `examples/kit-jev/apps/**` (escape, tron, cidade, carro, suporte, planilha, comentarios, chat, busca, estudio, cluely, vendas, site, qa, modelos/public/*) | 295 |
| `examples/kit-jev/plataforma/**` | 17 |
| `examples/kit-jev/shared/**` | 15 |
| `examples/kit-jev/kit/**` | 15 |
| `examples/kit-jev/docs/**` (`HOSTINGER.md`, `PROBLEMAS.md`, `INTEGRAR.md`, `CREATING-AN-APP.md`) | 4 |
| `examples/kit-jev/{AGENTS.md, CLAUDE.md, catalogo, segredos, .claude}` | 6 |

Worst: `shared/ui/diagramas/*.json` (diagram copy), `apps/modelos/public/plateia-ao-vivo/app.config.mjs` (1,314 markers), `apps/escape/game.mjs` (1,003), `apps/site/public/dados/site.json` (772), `apps/modelos/public/editor-corta/emenda.mjs` (510 comment lines), `apps/modelos/public/narrador-futebol/palco.js` (154), `apps/modelos/public/cena-nasce/palco.js` (147), `apps/qa/agent.mjs` (124).

`examples/kit-jev/AGENTS.md` is already English and explicitly instructs the installer agent to **speak Brazilian Portuguese with the end user** — that is product behavior, not an artifact problem. `examples/kit-jev/CLAUDE.md` (17 PT lines) and `examples/kit-jev/docs/*.md` are addressed to agents/engineers and must be English.

`examples/decisions/pt_br_pix_fraud_triage.json` is a pt-BR fixture — exempt.

---

## 4. Exempt by policy (do not translate)

1. **Data fixtures** — `data/**` and `models/frozen/**` (90 files, 501,077 markers): pt-BR states, tickets, corpora, audit dumps.
2. **Model assets** — `models/semantic/*/tokenizer.json` and `data/cache/*vocab*.json`: tokenizer/vocabulary data.
3. **i18n dictionary** — `static/alr-i18n-en.json`: the pt→en map used at runtime by the Playground.
4. **Payload examples** inside fenced code blocks (`docs/cookbooks-reference.md`, both `SKILL.md` files, README snippets) — they are inputs the engine must parse.
5. **Quoted counterexamples** in `docs/reports/error-analysis.md` (an English gloss is still advisable).
6. **pt-BR lexicons/vocabularies** inside Rust modules (sentiment words, niche keywords, lead-intake patterns).
7. **`.venv-gpu/`** — gitignored local virtualenv; the audit walks the filesystem and picks it up by mistake.

---

## 5. Execution order and status

| Step | Status |
|---|---|
| **P1 root & docs**: `deploy/README.md`, `index.html`, `server.js`, `teste.js` | **Done** |
| **P1 doc comments** in `alr-cli`, `alr-models`, `alr-agent` | **Done** |
| **P1 gate**: `translate_audit.mjs --check` in `quality-gates` with allowlist + inline markers + scope | **Done** |
| **P1 remainder**: inline `//` comments, string literals and lexicons across `crates/` (start with `playground_server.rs`, `jev_playground.rs`, `lead_intake.rs`, `marketing_ops.rs`, `niche.rs`, `email.rs`, `sentiment.rs`), plus the 1–7 line sentences in `docs/reports/*.md` | Pending |
| **P1 `static/` UI** (602 lines minus the dictionary): translate the six HTML pages or move their text into `alr-i18n-en.json` and extend `scripts/i18n_audit.mjs` coverage | Pending |
| **P2 `extensions/alr-voz`** (248) and **`tests/`** (365, names/comments only) | Pending |
| **P2 `scripts/`** (580) | Pending |
| **P3 `examples/kit-jev`** (16,707): decide whether the kit is a pt-BR product (then only its engineering docs are translated) or an English product (then all app copy is translated) | Pending |

Verify progress with:

```bash
node scripts/translate_audit.mjs            # human-readable inventory
node scripts/translate_audit.mjs --check --allowlist scripts/translate_audit_allowlist.txt --scope deploy,index.html,server.js,teste.js,README.md,README_DEMOS.md
node scripts/i18n_audit.mjs --check         # Playground dictionary coverage (currently green)
python scripts/check_doc_links.py           # broken-link gate added to CI
```

When an area listed as Pending is cleaned, add its path to `--scope` in `.github/workflows/ci.yml` so the gate keeps it English.

---

## 6. Methodology and limitations

- Canonical numbers come from `node scripts/translate_audit.mjs` / `--json` executed on this worktree at commit `540481a`.
- The marker scan is a heuristic (`≥5` matches of Portuguese diacritics + a pt-BR stopword list per file); it over-counts files that only carry fixtures and under-counts short Portuguese strings (single words such as "Salvar").
- Per-file line counts in sections 3.1–3.6 come from a line-level scan (`PT` line = line containing a diacritic or a Portuguese stopword).
- The audit walks the filesystem, so gitignored directories (`.venv-gpu/`) appear in its area table; they are not part of the repository and are now skipped.
- `--check` counts **prose only** (comments and string literals in code files; whole lines in markup/docs), while the default report still counts any matching line. Numbers in the tables above come from the default report, so they overstate the gate's remaining work in code files.
- `--allowlist` (policy exemptions) and inline `i18n-exempt` blocks are only honoured by `--check`; the default report lists everything, which keeps the inventory honest.
- No semantic review was performed on the `examples/kit-jev` product copy; the P3 classification is a scoping question for the owner, not a measurement.

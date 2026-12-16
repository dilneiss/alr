# Predictive Spreadsheet

> **In Kit Jev:** this app runs on your Hostinger VPS, at `https://jev-planilha.<your domain>`, behind the kit login. To change anything, edit the files in this folder and run `node kit/jev-kit.mjs publicar`. To take the app to another project: `node kit/jev-kit.mjs exportar planilha`. <!-- i18n-exempt: public CLI commands kept for compatibility. -->


A spreadsheet where you create a column by **writing only the title**, and Jev fills every row in a batch, in
under 1 second. Type `Quer comprar?` over 124 Instagram leads, press Enter and the column fills in a <!-- i18n-exempt: Portuguese sample input. -->
wave: *"124 rows in 0.5 s · 124 decisions · US$ 0.00055 · 10 thousand rows would cost US$ 0.044"*.

Three ready-made spreadsheets (hand-written data, pt-BR): **Instagram Leads** (124 DMs: purchase, price, praise, spam,
partnership, complaint, technical question, curious onlookers, English/Spanish), **Store reviews** (150 reviews rated 1–5,
including irony and sarcasm) and **Dev Candidates** (80 profiles for a full-stack role). You can also **import a
CSV** (paste or upload, up to 300 rows × 12 columns, with `;` `,` tab `|` separator detection).

## Why this is a smart use of Jev
- **It is the batch + cost demo.** Each call carries ~21–25 rows in the `state` (ids `r1`, `r2`…) and **one question per
  row**. Six parallel calls fill the whole spreadsheet in a single ~0.5 s "wave". We measured that batching **does not
  lose quality** compared to one row per call, and makes the cost per row **4.6× lower** (see "Measured").
- **The title becomes a typed question.** `Quer comprar?` → `noul` (probability of yes). `Tema: preço, entrega…` → <!-- i18n-exempt: Portuguese sample inputs. -->
  `choice` with those options + "outro". Any other title (`Urgência`, `Fit para a vaga`, `Risco de cancelar`…) → <!-- i18n-exempt: Portuguese sample inputs. -->
  a **"meta" `choice` question** where Jev picks, among 23 column models written by us, what the person
  meant. The screen shows "Jev understood «Urgência» as: Urgency scale (0–4) — 100%" and a menu to change the type. <!-- i18n-exempt: Portuguese sample title. -->
- **Nothing is invented.** Jev never writes text. Labels, levels and categories are ours; Jev only chooses, scores and
  estimates. Every cell has real probabilities (click the row → panel with the bars and the batch/latency/cost of the call
  that decided it). Uncertainty shows up as uncertainty: `valor???` stays as "? uncertain" with a 59% stamp, not as "yes". <!-- i18n-exempt: Portuguese sample input. -->

## How it works (flow)
1. Enter on the **New AI column** header (the field with the pencil, to the right of the table) → `POST /api/coluna`
   `{ planilha | importada, titulo, modelo? }`.
2. If the title does not fall into a rule (`?` or `Prefix: a, b`), the server asks the meta question (1 call, ~1,900 tokens).
3. The server returns **streaming NDJSON**: `tipo` → `plano` → `lote` (one per call, as it arrives) → `fim`. <!-- i18n-exempt: stable stream event keys. -->
   Batches of `ceil(n/6)` rows (min 8, max 25) with concurrency 6. If the browser disconnects, batches that have not gone out yet are not fired.
4. The browser paints the cells in a wave: each one goes from pencil to ink and gets a stamp with the probability (a batch's wave
   starts within 0.6 s and settles in ~1.5 s; the time shown is the real one, measured when the last batch arrives),
   updates the header distribution bar and logs every call in the inspector.
5. Sort (click the title), filter (⋯ menu or click a segment of the header mini-bar), search, row panel (↑/↓ navigate), change type,
   redo, remove, export CSV (`;`, BOM, decimal comma: opens correctly in Excel).

## Questions sent to Jev (see `lib/colunas.mjs`)
**Batch (one per row).** `state = { planilha, contexto, coluna_nova, linhas: { r1: {Nome, Cidade, Seguidores, "Mensagem na DM"}, … } }` <!-- i18n-exempt: stable request schema and Portuguese sample data. -->
- Rule `?` → `{"type":"noul","instructions":"Row r7: Quer comprar?"}` <!-- i18n-exempt: Portuguese sample input. -->
- Rule `Prefix: a, b, c` → `{"type":"choice","instructions":"Row r7: which option of \"Tema\" best describes this row?","criteria":{"preço":"Theme: price", …, "outro":"None of the other options applies to this row"}}` <!-- i18n-exempt: Portuguese sample input and stable output keys. -->
- Model → `{"type": <kind>, "instructions": "Row r7: <model question>", "criteria": <described levels or options>}`

**Meta (one per column without a rule).** `choice` "modelo" with 23 criteria (description + example titles for each model),
with `state = { titulo_da_nova_coluna, planilha, contexto, colunas_existentes, exemplo_de_linha }`. <!-- i18n-exempt: stable request schema. -->

| model | type | levels / options |
|---|---|---|
| `urgencia` | score 0–4 | none · low · medium · high · critical |
| `sentimento` | choice | positive · neutral · negative · mixed |
| `intencao_compra` | score 0–3 | none · curious · interested · ready |
| `prioridade` | score 0–3 | low · normal · high · maximum |
| `risco_churn` | score 0–4 | none · low · medium · high · critical |
| `senioridade` | score 0–4 | internship · junior · mid · senior · specialist |
| `fit_vaga` | score 0–4 | none · weak · partial · good · excellent (uses the role described in `contexto`) <!-- i18n-exempt: stable model and request keys. --> |
| `tom` | score 0–4 | very informal → very formal |
| `toxicidade` | score 0–3 | respectful · curt · offensive · abusive |
| `qualidade_escrita` | score 0–4 | terrible → excellent |
| `idioma` | choice | Portuguese · English · Spanish · other |
| `spam`, `reembolso`, `concorrente`, `sarcasmo` | noul | is it spam/a scam? · asking for a refund/exchange? · mentions a competitor? · is it ironic? |
| `intencao` | choice | buy · ask the price · partnership · support · praise · spam · other |
| `assunto` | choice | product · price · delivery · service · technical question · sales · other |
| `problema` | choice | none · delay · defect · size · different from the listing · service · billing · other |
| `proxima_acao` | choice | send purchase link · send price · hand to support · hand to partnerships · thank · ignore / block · ask for details |
| `nota_prevista` | score 1–5 | 1 ★ … 5 ★ |
| `potencial` | score 0–4 | none → very high |
| `escala` (generic) | score 0–4 | "how much does this row show «title»": nothing · little · medium · a lot · total |
| `simnao` (generic) | noul | "for this row, is it true that «title»?" |

Each level/option has a concrete description in the code (e.g. urgency "High: needs an answer today (hot sale,
blocking problem)"). Above 150 rows the **compact mode** kicks in: the descriptions go once in the
`state` and each question carries only the short labels (~10–26% fewer tokens; 94–96% agreement with the full mode).

## Measured (2026-09-23, from Brazil, local gateway → OpenRouter)
**Batch size** (`test/bench_lotes.mjs`, 20 rows hand-labeled per case):

| rows/call | "Quer comprar?" hits · agrees with 1 per call · \|Δp\| | "Tema" hits | latency/call | tokens/row <!-- i18n-exempt: Portuguese sample inputs. --> |
|---|---|---|---|---|
| 1 | 19/20 · 20/20 · — | 18/20 | 280–603 ms | 447–520 |
| 10 | 19/20 · 20/20 · 0.024 | 19/20 | 305–379 ms | 126–212 |
| 20 | 19/20 · 20/20 · 0.043 | 19/20 | 325–451 ms | 108–195 |
| 40 | 19/20 · 20/20 · 0.040 | 19/20 | 326–368 ms | 97–187 |

The only "miss" on "Quer comprar?" was the label's: the college that wants to *license* the course (Jev gave 0.75). Whole <!-- i18n-exempt: Portuguese sample input. -->
spreadsheet (124 rows, concurrency 6): batch of 10 = 976 ms; 20 = 708 ms; 30 = 381 ms. Choice: `ceil(n/6)` rows,
between 8 and 25, to fit in a wave of 6 calls.

**Meta question** (`test/bench_modelos.mjs`): 40/40 titles on the right model (including "Urgency", "Lead temperature",
"Rudeness", "Match", "Knows cloud"), p50 433 ms, ~1,900 tokens, US$ 0.00008 per column.

**Per action** (e2e, time = from submit to the last batch):

| action | rows | time | cost | 10 thousand rows |
|---|---|---|---|---|
| Leads · "Quer comprar?" (yes/no) | 124 | 0.43–0.69 s | US$ 0.00055 | US$ 0.044 <!-- i18n-exempt: Portuguese sample input. --> |
| Leads · "Urgência" (+ meta ~300–400 ms) | 124 | 0.58–0.60 s | US$ 0.0012 | US$ 0.097 <!-- i18n-exempt: Portuguese sample input. --> |
| Reviews · "Tema: preço, entrega, qualidade, atendimento" | 150 | 0.46–0.68 s | US$ 0.0012 | US$ 0.081 <!-- i18n-exempt: Portuguese sample input. --> |
| Candidates · "Fit para a vaga" (+ meta) | 80 | 0.52–0.68 s | US$ 0.00078 | US$ 0.097 <!-- i18n-exempt: Portuguese sample input. --> |
| Imported (12 rows) · "Urgência" | 12 | 0.34–0.51 s | US$ 0.00014 | — <!-- i18n-exempt: Portuguese sample input. --> |
| Worst case: 300 rows of 480 characters | 300 | ~1.0 s (2 waves) | yes/no US$ 0.0016 · scale US$ 0.0024 · 7 categories US$ 0.0036 | — |

e2e quality: the 21 DMs from people clearly wanting to buy stay ≥ 70% (spam/praise/complaint: 48/48 < 30%);
"Tema" matches the manual label on 97/98 reviews; average fit of the ideal candidates 3.7 vs. 0.7 for off-profile ones.
Jev latency measured at the local gateway (all 742 calls of this app during development, 0 errors): p50 389 ms,
p90 530 ms. Total Jev spend to build and test the app: US$ 0.094.

## 60 s video script
1. **0–5 s** — Open the page, the green ledger with the red margin: "an ordinary spreadsheet, 124 leads that arrived
   in the DM".
2. **5–15 s** — Click the blank **New AI column** header (the field with the pencil, to the right of the table), type
   `Quer comprar?`, Enter. The column goes from pencil to ink in a wave, with a % stamp on every cell; read the <!-- i18n-exempt: Portuguese sample input. -->
   totals line (Σ): "124 rows in 0.5 s · US$ 0.0005 · 10 thousand rows would cost US$ 0.04".
3. **15–22 s** — Click the **Quer comprar?** title (sorts: buyers on top) and then a row with **✓ sim** → the row <!-- i18n-exempt: Portuguese sample input and fixture value. -->
   panel opens on the right with the 94% stamp.
4. **22–32 s** — Type `Urgência`, Enter → "Jev understood «Urgência» as: Urgency scale (0–4) — 100%". <!-- i18n-exempt: Portuguese sample input. -->
5. **32–42 s** — Index tab **B · Store reviews** → pencil suggestion **Tema: preço, entrega, qualidade, <!-- i18n-exempt: Portuguese sample input. -->
   atendimento** → click the petrol-blue segment of the header mini-bar to filter only "entrega". <!-- i18n-exempt: Portuguese sample input. -->
6. **42–52 s** — Index tab **C · Dev candidates** → suggestion **Fit para a vaga** → click the title to sort. <!-- i18n-exempt: Portuguese sample input. -->
7. **52–60 s** — **See what Jev sees** (the magnifier button on the green cover at the top): show the 21 questions of one batch and
   the probabilities; close on the decision and cost counter in the topbar.

Recording shortcut: `/?planilha=avaliacoes&coluna=Tema: preço, entrega, qualidade, atendimento` opens the tab and types the column. <!-- i18n-exempt: stable URL parameters and Portuguese sample input. -->

## Known limitations
- Jev decides but does not explain why (by design); the panel shows probabilities, not justifications.
- An AI column reads only the source columns (AI columns do not chain).
- Limits: 300 rows × 12 source columns, 8 AI columns per spreadsheet, 500 characters per cell, 80 in the title,
  12 categories of up to 40 characters. On large spreadsheets, each row's text is truncated to fit the budget
  (60 thousand characters per column; minimum of 240 per row).
- Typical cost of US$ 0.0005–0.0015 per column; the worst case (300 long rows × 7 categories) measures US$ 0.0036.
- Columns live only in the browser (reloading clears them). The server stores only aggregate counters (`/api/stats`).
- CSV: first row = header; UTF-8 or Windows-1252; file up to 3 MB. Bodies above 2.5 MB are cut by the
  shared kit with a connection reset (the app never sends that much).
- Per-IP limit: 30 columns/min (burst of 8), on top of the gateway limit.

## Running, testing and publishing
```bash
cd "."
PORT=4101 node apps/planilha/server.mjs            # Node 22, zero dependencies
node apps/planilha/test/bench_lotes.mjs            # batch size benchmark (~US$ 0.01)
node apps/planilha/test/bench_modelos.mjs          # 40 titles → model (~US$ 0.003)
```
- Variables: `PORT` (4101), `JEV_GATEWAY_URL` (`http://127.0.0.1:8787`), `DATA_DIR` (default `apps/planilha/data-runtime/`,
  only `stats.json`; it is in the app's `.gitignore`).
- Reverse proxy: `/api/coluna` responds with **streaming NDJSON** (no Content-Length) with `Cache-Control: no-store,
  no-transform` and `X-Accel-Buffering: no`: the `encode` of the `deploy/` Caddy respects `no-transform` (does not compress)
  and `reverse_proxy` flushes responses without Content-Length immediately; in nginx, `proxy_buffering off`. (There was no
  Caddy on this machine: check in the smoke test that the batches arrive gradually.) The request body
  reaches ~1.8 MB on large imports (Caddy does not limit by default; in nginx, `client_max_body_size 3m`). Forward
  `X-Forwarded-For`, because the per-IP limit depends on it (Caddy already forwards it).
- Docker (`deploy/Dockerfile.app`): nothing to add — the image carries `lib/` and `data/`, uses `PORT=3000` and `DATA_DIR=/data`.

## Files
`server.mjs` (routes, batches, stream) · `lib/colunas.mjs` (title rules, 23 models, questions) · `data/*.json`
(hand-written data), `test/bench_*.mjs`, `test/shots/`.

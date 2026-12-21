# Adversarial QA

> **In Kit Jev:** this app runs on your Hostinger VPS, at `https://jev-qa.<your domain>`, behind the kit login. To change anything, edit the files in this folder and run `node kit/jev-kit.mjs publish`. To take the app to another project: `node kit/jev-kit.mjs export qa`.


A tireless QA tester. Jev drives a **real browser** (Chromium via Playwright), decides where to click and what to
type to **break** a small store full of planted bugs, runs oracles that detect symptoms and **triages** each
defect — finding all **9 planted bugs in ~40 s for under US$ 0.005**. You watch everything live:
the browser screen, every Jev decision with its probabilities, and the bug scoreboard going up.

It is the exact demonstration of the video's argument: adversarial tests nobody put in CI because an LLM was too slow and
too expensive — with Jev they become a few cents per pass.

## Components

1. **Target: "Buggy Store"** (`/alvo/`) — a real mini e-commerce site (showcase, product, cart, coupon, shipping, checkout,
   search, newsletter) served by the app itself, with **9 deliberately planted bugs** documented in `data/bugs.json`
   (the agent does **not** read that file — it exists only to measure the scoreboard). Each bug is marked with `PLANTED BUG` in the code.
2. **Agent** (`agent.mjs`) — drives Chromium, assembles the screen state (up to ~40 visible interactive elements), asks
   Jev **in a single call** which action and which values are most likely to reveal a new bug, executes it in the browser, and
   runs automatic oracles. Every detected symptom goes to Jev for triage.
3. **Panel** (`public/index.html`, `public/app.js`, `public/qa.css` and `public/fonts/`, with the Spectrum and Azeret
   Mono fonts in `.woff2`) — an entomology collection in a laboratory. The "Test the Buggy Store" button (the play triangle is
   drawn on the head of a red pin). Live over SSE: the **microscope** shows screenshots of Jev's browser; the **lab
   notebook** records each decision with its probability; the **specimen drawer** has one tray per
   planted bug, and the specimen is pinned into it when Jev confirms the bug; the **specimen register** holds the record of
   each bug, with severity and evidence; the **catalog card** shows the "X/9" scoreboard, steps, time and cost; and the
   **collection report** closes the test.

## Why this is a smart use of Jev

- **Jev is the pilot, not decoration.** It generates no text: it receives the page state and **chooses** the next action among
  the real ones on that screen, **chooses** the attack value for each field and **scores/classifies** each bug — always a valid
  option, with a calibrated probability. A text LLM could invent a selector that does not exist or a category outside the
  list; Jev cannot.
- **One call decides the whole step.** In a step with 3 visible fields, the decision call bundles ~15 questions
  (1 action + 1 strategy + 1 value per field) and Jev answers all of them in parallel, at the latency of one. Same in triage
  (3 questions together).
- **Cheap enough to run in CI.** A full run (~55 calls, ~185 questions) costs **~US$ 0.005**. Running
  it on every commit is trivial — which is exactly the video's point.
- **Full transparency:** the "See what Jev sees" button (with the drawn magnifier, in the top bar) shows the real calls
  (state + questions + answers).

## The exact questions sent to Jev

### 1) Decision — one call per step (`agent.mjs`)

| id | type | what it decides | criteria |
|---|---|---|---|
| `proxima_acao` | `choice` | which action to execute now | built live: every visible element (`e1`, `e2`, …) with label/type/state (`[NEW, never visited]`, `[already tested: …]`, `[already clicked N×]`), plus `voltar`, `ir_para_inicio` and an `<id>_x2` for **double click** on every button |
| `estrategia` | `choice` | attack posture | `explorar_novas_telas`, `atacar_formulario`, `testar_limites`, `repetir_acao_rapido` |
| `valor_<id>` | `choice` | which value to type into each visible field | `vazio`, `zero`, `negativo`, `numero_enorme`, `texto_muito_longo`, `caracteres_especiais`, `emoji`, `sql_injection`, `script_xss`, `email_invalido`, `valor_normal` (each with a concrete description of what it exposes) |

`proxima_acao` instruction (summary): *"You are an adversarial QA tester: your goal is to BREAK this store and find the
next bug. Prefer fields/buttons not yet tested, `[NEW]` links and double clicks on confirm/send buttons."*
`valor_*` instruction: *"Which value is most likely to expose a defect — either breaking the site OR revealing weak validation
(accepting something it should refuse)? Choose a NEW value."*

The state sent includes: URL and visible page text, the element dictionary, the last actions, the bugs already found
and the pages already visited — so Jev does not repeat what led nowhere.

### 2) Triage — one call per symptom detected by an oracle

| id | type | what it decides | criteria |
|---|---|---|---|
| `bug_real` | `noul` | is it a real bug? (threshold 0.5) | `true`: real defect / `false`: noise or expected |
| `severidade` | `score` | severity (0–3) | cosmetic · moderate · serious · critical |
| `categoria` | `choice` | bug type | `crash_js`, `erro_servidor`, `calculo_errado`, `validacao_fraca`, `layout_quebrado`, `link_quebrado`, `duplicidade`, `outro_problema` |

**The oracles (code, not Jev)** detect the symptoms: unhandled JS error (`pageerror`/console), HTTP response ≥ 400,
`NaN`/`undefined`/`R$ -` text on screen, layout overflow (the shipping label), invalid input accepted (email `a@`), and
duplicate order after a double click. Jev decides whether each symptom is a real bug, its severity and its category.

## The 9 bugs planted in the target

`negative quantity accepted` (negative total) · `empty quantity → R$ NaN` · `coupon with special characters crashes the JS`
(regex without escaping) · `empty search → HTTP 500` · `long name overflows the label` · `newsletter accepts "a@"` ·
`showcase link → 404` · `"calculate shipping" throws` (match without null-check) · `double click on checkout creates 2 orders`.

## Measured (2026-09-23, local server; from Boston it should be lower)

- **Full run:** finds **9/9 bugs** (the acceptance minimum is 5), in **~40 s**, **~48 steps**, **~55 Jev calls**
  (~185 questions). Reproducible: 5 consecutive runs gave 9/9.
- **Per Jev call:** latency **p50 354 ms / p90 452 ms**, ~2,200 input tokens.
- **Cost per run: ~US$ 0.0050** (decision ~US$ 0.0001/step; triage ~US$ 0.00004/bug). 1,000 runs ≈ US$ 5.
- **Screenshots:** JPEG q55, ~48 KB per step, streamed over SSE.

## 60 s video script

1. Open the page: the laboratory bench. The topbar shows Jev's latency and cost live. On the right, the catalog card with the
   **0/9** scoreboard and the specimen drawer with the 9 empty trays, "awaiting collection".
2. Click **"Test the Buggy Store"**. On the microscope slide the **"live"** seal and the step counter appear, and
   Jev's browser screen starts moving on its own.
3. Narrate the lab notebook below: each line is a Jev decision (action + strategy + the probability of the
   choice + latency). When it **double clicks "Place order"**, the screen shows **two orders** in a row (e.g.
   #1001 and #1002): a duplicate-order bug, and that step number gets a red circle.
4. Watch the scoreboard rise and the drawer trays receive specimens: the pin is driven in and the label appears with the
   scientific name, the step, the time and Jev's certainty (**Empty search → 500**, **Coupon crashes the JS**, **R$ NaN**, **Long name
   overflows**…). Each bug also gets a record in the specimen register, with the evidence (the error stack, the HTTP 500, the
   "R$ NaN") and the severity given by Jev.
5. When it finishes (~40 s), the **collection report** is pinned over the microscope: **"Test complete — 9/9 bugs
   found"**, with time, steps, cost and Jev calls. Open **"See what Jev sees"** (the magnifier in the top bar) to
   show the raw questions and answers — the proof that Jev is deciding every step.

## Known limitations

- **It only tests the internal target** (`/alvo/`). It never accepts an external URL — that avoids abuse.
- **1 run at a time.** Anyone arriving mid-run watches the current one; we queue at most a few following runs (one per
  IP). Cap of 70 steps or 120 s per run; it stops if nobody is watching (SSE with no clients) via the gateway budget.
- The 9/9 scoreboard measures the **planted** bugs; the agent may also report legitimate "extra" findings (marked as such).
- The agent is deliberately adversarial and deterministic enough for the demo, but Jev is stochastic: the order of
  steps changes on every run (9/9 coverage holds).

## Running and testing

```bash
cd apps/qa && npm install           # installs playwright@1.57.0 (Chromium 1200 already cached)
cd ../.. && PORT=4108 node apps/qa/server.mjs
```

Test captures in `apps/qa/test/shots/` (`01-inicio`, `02-testando`, `03-final`, `04-inspetor`, `mobile`).

## Deploy (for the integrator)

- **The only exception to the zero-npm rule:** this app depends on `playwright@1.57.0` (`apps/qa/package.json`), installed inside
  `apps/qa/`.
- **Base image:** `mcr.microsoft.com/playwright:v1.57.0-noble` (it already brings Chromium 1200 and all system libs).
  The container needs: `npm ci` in `apps/qa/`, Node 22, access to the Jev gateway (`JEV_GATEWAY_URL`), and to run as an
  unprivileged user — the agent already launches Chromium with `--no-sandbox` and `--disable-dev-shm-usage`.
- **Environment variables:** `PORT` (4108), `JEV_GATEWAY_URL` (default `http://127.0.0.1:8787`), `SELF_URL` (public URL of
  the app itself, so the agent can open `/alvo/`; default `http://127.0.0.1:$PORT`), `QA_MAX_STEPS` (70), `QA_MAX_MS` (120000).
- **Resources:** ~1 vCPU and ~512 MB–1 GB of RAM per run (one headless Chromium at a time). No state on disk: the target's
  orders live in memory (cleared hourly). It does not write to `data/`.

## Intentions on any site (live layer of the Site That Reads Intentions)
The panel and the Buggy Store load `<script src="/_jev/intencoes.js" defer data-contexto="…">`: the **generic** version of the
`jev-ux` layer. The script is the same for any page and configures itself:
- **What it reads from the page:** title, sections (`h1`–`h3`) and the main button. The main button is the biggest and most prominent, with
  an action verb and outside the header and footer. `data-cta="#selector"` or `data-jev-cta` on the element force the choice.
- **What it measures from the visitor:** counts only. Scroll (including too fast), going up and down, idle time,
  passes and clicks on the main button, rage clicks, clicks outside buttons, **clicks on buttons that do
  nothing** (no page change within 0.9 s), focuses, submits and form errors **without values**, copies and exit through the top.
- **What Jev decides:** 3 questions in one call (`shared/server/intencoes.mjs`, route `POST /_jev/intencoes/decidir`,
  60/min per IP). They are `estado`, `reacao` and `prob_acao`:
  - **states:** exploring, reading with interest, hesitating, searching, in a hurry, frustrated, ready to act,
    about to leave;
  - **reactions:** none, welcome, summarize the page, highlight the main action, invite to scroll, offer help,
    apologize and help, hold the exit, draw attention, acknowledge the interest.
- **What appears:** a border colored by state (red and pulsing when frustrated, with speed lines on
  fast scroll), the pixel crowd at the bottom edge, **Bit** with ready-made lines and buttons (shortcuts to sections, "take
  me there") and an outline on the right element. The outline is purple on the main button and dashed red on the button that did not
  respond, with a jetpack agent carrying the rescue case.
- **Code rules:** a reaction needs 50% or more and must match the state. It waits 7 s between lines (2.5 s if the new
  line is more urgent) and does not repeat. It does not interrupt someone who is acting, and nothing replaces a Bit question still
  unanswered. Memory stays in the tab (`sessionStorage`), no cookies. Clicking Bit silences it.
- **Robots do not see the layer:** automation browsers (`navigator.webdriver`, like QA's own Chromium) do not
  load it, so QA's tests stay identical. The 09/23 run found 9/9 bugs in 33.8 s, and the robot screens
  came out without Bit. `?intencoes=1` forces the layer and `?intencoes=0` disables it.

Video scene: in the Buggy Store cart, type an invalid ZIP code and click "Calculate shipping" (planted bug: the
button does nothing). In ~1 s the border turns red, the button gets a dashed outline, the rescue agent flies to it and
Bit apologizes: *"That click on "Calcular frete" didn't do anything, did it? 😅"*. Jev chose "apologize and
help" with 90–92%. On another of our sites, the same line of script and `registrarIntencoes(app)` on the server are enough. Outside
the showcase, the site needs an equivalent route with the Jev key.

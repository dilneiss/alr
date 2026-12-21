# Live Sales Copilot

> **In Kit Jev:** this app runs on your Hostinger VPS, at `https://jev-vendas.<your domain>`, behind the kit login. To change anything, edit the files in this folder and run `node kit/jev-kit.mjs publish`. To take the app to another project: `node kit/jev-kit.mjs export vendas`.


A copilot that **listens to the sales call** and, at every customer line, detects the objection and the buying signal and shows
the **right order for the salesperson** on the spot (a card with a function key: F1 Overcome, F2 Close, F3 Rescue or F4
Steer), with the exact sentence to say ("F1 Overcome · Objection · Price → Offer the annual plan — Say: 'On the annual plan
the price drops to R$ 1,190…'"). As in real speech recognition, partial speech goes to Jev at natural
pauses — so the order usually appears **before the customer finishes the sentence**. Inputs: microphone (Web Speech API,
pt-BR), 3 simulated calls with live captions (1×/2×) and a box to type the customer's line.

## Why this is a smart use of Jev
- **It only works because Jev is fast**: ~350 ms per decision, 7 questions in one call. The order arrives while the objection
  is still in the air — in script (a), the price objection is detected with **6 of 25 words** ("Wow, fifteen hundred
  per month?"), seconds before the customer finishes speaking.
- **State = conversation**: the last 6 lines + the current customer line. Jev understands the context (what stage the
  conversation is in, whether the price has been said, whether the customer is accepting the pilot) with no training at all.
- **Jev chooses, it does not write**: the 14 battlecards (title, sentence to say, tip) are ours; Jev chooses which one to
  use **at that moment** (`next_step`), with probability. No invented advice in the middle of a sale.
- **Cheap to run on every call**: US$ 0.00009 per line; a whole simulated call (10 customer lines,
  18 calls counting partials) costs ~US$ 0.0016.

## Questions sent to Jev (see `copiloto.mjs`)
API request: `POST /api/analyze` with `{ line, history: [{ speaker, line }], partial?, script? }`.
The server maps to and from the internal Portuguese policy schema in `copiloto.mjs`; the API and events are English.
Internal state: `{ ligacao: "B2B sales call. Product: Atendix — …prices, pilot, guarantee", historico_recente: [last 6 lines {quem, fala}], fala_atual_do_cliente, observacao?: "the customer is still speaking" (partials) }`.

| id | type | criteria |
|---|---|---|
| `objection` | choice | `none` (includes merely asking the price), `price`, `time_priority`, `trust_in_result`, `needs_partner`, `already_uses_competitor`, `does_not_see_value`, `bad_timing` — **in the current line** |
| `buying_signal` | noul | asking how to start, timeline, contract, accepting the proposal? |
| `sentiment` | score 0–4 | very negative → very positive |
| `stage` | choice | `opening`, `discovery`, `presentation`, `negotiation`, `closing` |
| `next_step` | choice (14) | ROI in 30 days · annual plan/installments · similar case · who else decides · 14-day pilot · compare with competitor · 30-day guarantee · open question · connect pain to solution · summarize the value · cost of waiting · validate and listen · direct close · book the next step |
| `risk_of_losing` | noul | is there a real risk of losing the sale right now? |
| `chance_to_close` | noul | considering the whole conversation, will they close (or start the pilot) on this call? → quote (panel 2) |

Rules in code: **F1 Overcome** order (objection) when `objection ≠ none` with p ≥ 0.5; **F2 Close** (buying
signal) when `buying_signal ≥ 0.6`; **F3 Rescue** (risk) when `risk_of_losing ≥ 0.7`; otherwise **F4
Steer**: the suggestion in a compact line. Partials: in the simulation, at the first punctuation signal after ≥ 6 words (up to 2 per line, leaving ≥ 4
words for the end); on the microphone, after a 550 ms pause in the interim results (≥ 4 words). The final line
always generates the definitive analysis; late partial responses are discarded (sequence number per line).

## Measured (2026-09-23, Mac in Brazil → local gateway → OpenRouter; gateway shared with the other apps)
| action | calls | questions | Jev latency | cost |
|---|---|---|---|---|
| analyze 1 customer line (final or partial) | 1 | 7 | p50 **~350 ms** (gateway: p50 363 ms, p90 500 ms over 188 calls) | **US$ 0.000087** (~2,080 tokens) |
| whole simulated call (a) | 18 (10 finals + 8 partials) | 126 | order on screen ~0.35 s after the line | **US$ 0.0016** |
| typed line | 1 | 7 | ~350 ms | US$ 0.00009 |

Quality (historical diagnostics; the evaluation runner is not included in this checkout): **correct objection in 30/30 script lines** and in **8/8 typed lines** (including
English and emojis only); **zero false alarms** on lines without an objection; `buying_signal` from 0.88 to 0.98 on the closing lines;
the stage evolves opening → discovery → presentation → negotiation → closing across the 3 scripts. Chance of closing at the end:
(a) 20% → 95% (closes), (b) ~20% (only books a meeting with the partner), (c) 11% → 76% (accepts the pilot). Brief acceptance: script
(a) at 2× → F1 price order on the price line (before the end of the sentence), buying signal 0.11 → 0.97 at the end, stage
"closing"; "too expensive for me right now" → `price` (99–100%).

## 60 s video script
1. (0 s) Open the page: the black and amber terminal powers up panel by panel — the key bar with the 3 calls
   (**ODNT** Clinics · price, **FTMS** Gyms · partner, **HRZN** Real estate · competitor), lamps **F1–F4** dark,
   the 5 empty panels and the scrolling **ticker tape** at the footer.
2. (2 s) Click **2×** and then the key **ODNT Clinics · price**. The caption runs word by word along the
   call tape; every line from Roberto gets tags ("no objection", "buying signal", ⚡ latency); the **stage** moves
   Opening → Discovery → Presentation; the **quote** of the chance to close is drawn like a stock chart (rising in
   green, falling in red), with sentiment in volume bars; lines without an objection become blue **F4 Steer** orders.
3. (~39 s) Roberto: "Wow, fifteen hundred per month?…" — with the line still being written ("mid-sentence…", PARTIAL
   quote), lamp **F1** blinks and **the red order "F1 Overcome · Objection · Price" enters with the "⚡ before the
   end of the sentence" seal** and the ready-made annual plan sentence. In the **speech ledger**, the objection turns red and the risk of losing
   rises; the PRC flag marks the chart. Point at the caption still being written.
4. (~50 s) "What if it doesn't deliver?" → new F1 order · Confidence in the result → "Propose the 14-day pilot". Then
   (~63 s), "How do we get started?" → lamp **F2** lights up: green order **F2 Close · Buying signal
   97% → Go for the close**; the quote rises to ~95% and the stage reaches Closing.
5. (~72 s, or cut it in editing) Open the **summary**: objections by type, the highest-risk moment (the price line, 76%),
   evolution 20% → 95% with the chart of the whole call, 18 calls, US$ 0.0016.
6. Short alternative: type "too expensive for me right now" + Enter on the "CUSTOMER ›" line → F1 price order in ~0.4 s.
   Or turn on the **Microphone** (Chrome) and read the customer's lines.
7. **See what Jev sees** (the magnifier in the topbar): the state with the last lines and the 7 questions.

Shortcuts: `?script=b&auto=1` opens already simulating script (b); `?line=too%20expensive%20for%20me%20right%20now` analyzes a line straight from the link.

## Files
- `server.mjs` — English `/api/config`, `/api/stats`, `POST /api/analyze` (`{ line, history }`; 120/min per IP; validates lines ≤ 600 characters and normalizes the history to the last 6 lines). It maps internal Portuguese policy keys from `copiloto.mjs` to English responses.
- `copiloto.mjs` — the policy: objections, stages, sentiment, the 14 battlecards (sentence + tip), questions and interpretation.
- `data/roteiros.json` — 3 calls (~20 lines each) with the objection answer key per customer line. Dialogue and fixture keys are Portuguese language input; the server exposes them in English.
- `public/` — `index.html`, `style.css`, `app.js` (simulation engine, microphone, quote with SVG chart, speech ledger,
  stage, F1–F4 orders, ticker tape, summary).
- `public/fonts/` — IBM Plex Mono (400, 500, 600) and IBM Plex Sans Condensed (400, 500, 600, 700) in `.woff2`,
  Latin subset, served by the app itself (no external fonts).

## Deploy
- Node 22, zero npm dependencies. `PORT=4110 node apps/vendas/server.mjs`.
- Variables: `JEV_GATEWAY_URL` (default `http://127.0.0.1:8787`), `DATA_DIR` (default `apps/vendas/data-runtime/`, only the
  global counter `stats.json`), `SIM_LIVE_PER_IP_HOUR` (default 150: lines from simulated calls go live up to that
  limit per IP/hour; after that the gateway reuses the identical cached response — the scripts are deterministic).
  Microphone and typed lines are always live.
- The **microphone requires HTTPS** (secure context) and a browser with the Web Speech API (Chrome/Edge on desktop, Chrome on
  Android; recent Safari). Without support or with permission denied, the button shows a clear message and suggests the simulation.
- Cap per tab: 300 analyses (~US$ 0.03); the simulation pauses when the tab is hidden and the microphone turns off.

## Limitations
- Company, product (Atendix), prices, cases and people are fictional.
- In Chrome, speech recognition is done by Google's servers (the audio does not pass through our server; only the transcribed
  text goes to Jev). Transcription quality depends on the microphone and the browser.
- On the microphone, the speaker is marked by hand ("Customer" / "Salesperson" selector, next to the Microphone button); the default
  "Customer" is the "customer only" mode.
- Lines from 2 to 600 characters. The orders are suggestions from a fixed policy (14 battlecards); Jev does not invent arguments.

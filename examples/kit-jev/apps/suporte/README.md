# Support Desk with Triage

> **In Kit Jev:** this app runs on your Hostinger VPS, at `https://jev-suporte.<your domain>`, behind the kit login. To change anything, edit the files in this folder and run `node kit/jev-kit.mjs publish`. To take the app to another project: `node kit/jev-kit.mjs export suporte`.


A helpdesk for an online AI school (the fictional **Sinapse**) where **every incoming ticket is triaged by Jev in a
single ~350 ms call**: department, priority (P1…P4), frustration, sentiment, four risk signals (asks for a
refund, risk of canceling, needs a human, threatens Procon/social media) and **the right ready-made reply (macro), already filled
with the customer's name**. The screen is an **airport departures board**: a new ticket arrives every 2–3 s on the
split-flap board, Jev decides and the flaps turn to the destination (the department), the gate (A1…A7) and the
flight status (BOARDING, PRIORITY or LAST CALL). Then the ticket **boards at the department's gate**,
ordered by priority. Opening a ticket shows the **boarding pass**, with the probabilities and the ready reply. A
button throws **48 tickets at once** (the backlog) and Jev triages all of them in ~0.6 s.

## Why this is a smart use of Jev
- **It is exactly the problem Jev exists for**: "which department? how frustrated? what is the chance of asking for
  a refund?". These are closed decisions over free text — Jev always returns a valid option, with a calibrated
  probability, without inventing a category or writing a reply.
- **9 questions in a single call** (choice + score + noul), for the price and latency of one: US$ 0.0001 and ~330 ms per
  ticket. A human agent takes minutes to read, classify, prioritize and pick the macro.
- **Criteria = company policy**: priority P1 is defined in words ("improper charge with a Procon threat,
  Reclame Aqui…"); the retention macro is only chosen for someone politely asking to leave — someone demanding to cancel
  angrily gets "immediate cancellation, no offer". Changing the policy = editing a text, no training at all.
- **Everything the customer reads was written by us** (20 macros with `{nome}` and `{plano}`); Jev only **chooses** which one.
  Zero hallucination, production ready.
- **Batching**: 12 tickets in the same state × 3 questions = 36 questions per call, 4 calls in parallel → 48 tickets in
  ~0.6 s for US$ 0.0017. Measured: department identical to individual triage on 60/60 tickets.
- **Detail on demand**: a batched ticket reaches the gate with only the quick triage; opening the boarding pass makes the
  app run the full triage (9 questions) for that ticket. It only spends where someone looks.

## Questions sent to Jev (see `triagem.mjs`)
State: `{ empresa: "Sinapse — … Policy: full refund within 7 days…", ticket: { canal, cliente, plano, cliente_ha, assunto?, mensagem } }`.

| id | type | criteria |
|---|---|---|
| `departamento` | choice | `financeiro`, `acesso_tecnico`, `conteudo_pedagogico`, `comercial_upgrade`, `retencao_cancelamento`, `parcerias_imprensa`, `outro` (each with a concrete description) |
| `prioridade` | score 0–3 | P4 low (question, praise, spam) · P3 normal (administrative request) · P2 high (money at stake, no access to what was paid for, deadline near) · P1 urgent (improper charge + Procon/Reclame Aqui/social media threat, furious repeat customer, locked out of something happening today) |
| `frustracao` | score 0–4 | calm · slightly annoyed · frustrated · very angry (CAPS, irony, "I already asked") · furious (threat) |
| `sentimento` | score 0–4 | very negative → very positive |
| `pede_reembolso` | noul | asking for a refund/chargeback? |
| `risco_cancelamento` | noul | risk of canceling/leaving? |
| `precisa_humano` | noul | needs a senior agent (furious, policy exception)? |
| `ameaca_publica` | noul | threatening Procon, Reclame Aqui, social media, a lawsuit, chargeback? |
| `macro` | choice (20) | charge reversal · refund within warranty · refund past the deadline (review) · refund status · new payment link · invoice · resending access · email change · bug → technical team · certificate · lesson question → tutor · retention (pause/discount) · cancellation without offer · upgrade · proposal for companies · partnerships/press · thank for praise · request details · archive spam · escalate to specialist |

Derived in code: priority level = `round(score)` (P = 4 − level), deadline (SLA: P1 1 h, P2 4 h, P3 24 h, P4
48 h), signal tags when `noul ≥ 0.5`, gate by department (A1 Finance … A7 Other) and flight status
(LAST CALL if cancellation risk is ≥ 0.5; PRIORITY if P1 or P2; otherwise BOARDING). Inside each gate,
tickets are ordered by the continuous priority `score`.

Batch (`/api/triage-batch`): state `{ empresa, tickets: { t01: {...}, … } }` and, per ticket, `tXX_departamento` (choice),
`tXX_prioridade` (score) and `tXX_pede_reembolso` (noul), with the same criteria.

## Measured (2026-09-23, Mac in Brazil → local gateway → OpenRouter)
| action | calls | questions | Jev latency | cost |
|---|---|---|---|---|
| triage 1 ticket (live box or typed) | 1 | 9 | p50 **332 ms**, p90 390 ms (60 tickets) | **US$ 0.000102** (~2,430 tokens) |
| backlog of 48 tickets | 4 in parallel | 144 (36/call) | **560–700 ms** total | **US$ 0.00165** (US$ 0.000034/ticket) |
| open the boarding pass of a batched ticket | 1 | 9 | ~330 ms | US$ 0.0001 |

Quality on the 60 seed tickets (human answer key in `data/tickets.json`, field `esperado`; 15 ambiguous tickets accept 2
departments): **60/60 on department** (45/45 on the single-label ones; 60/60 equal to the 1st label), median confidence
100%, minimum 67%. All 20 macros appear at least once. Brief acceptance: "I was charged twice, I want my money
back today or I'm going to Procon" → finance, **P1 (score 2.99)**, refund **0.99**, macro **charge reversal** (98%).
A thousand tickets cost ~US$ 0.10 and the premise stated on screen is 3 min of human triage per ticket.

Reproduce: `node apps/suporte/test/avaliar.mjs` (60 real calls, ~US$ 0.006).

## 60 s video script
1. (0 s) Open the page: the DEPARTURES sign flips its flaps, the KPIs read zero, the departures board is idle
   with the next 2 flights "QUEUED" and the 7 gates free (A1 Finance … A7 Other).
2. (3 s) Click **Start live desk**. Flight 1 (JV 001, Rafaela, "DOUBLE CHARGE!!!" + Procon) arrives on the
   board; the flaps flip while the timer runs and, in ~350 ms, stop at FINANCE · A1 with the flight
   status (PRIORITY or LAST CALL). The chips show A1 Finance 100%, **P1 · Urgent**, frustration Furious,
   refund 99%, Procon/social media 99% and the reply "Reversal of a duplicate or improper charge". The ticket flies to gate A1.
3. (5–22 s) Let 6–7 more flights arrive (RAG question → Content, P4; PIX without access → Access, P1; polite cancellation
   → Retention; HR from clinics → Sales; platform down, in CAPS → Access; journalist → Partnerships;
   spam → Other). The KPIs flip like flaps: average latency, cost per thousand (~US$ 0.10), human time saved.
4. (22 s) Click **Pause desk** and open Rafaela's ticket at gate A1: the **boarding pass** shows destination,
   gate, priority, deadline (1 h) and status, the ready reply already opening with "Hi, Rafaela!" and, on the stub, the
   probabilities of the 7 departments, the priority, frustration and sentiment gauges and the 4 signals. Click **Send reply**
   (simulation): the ticket gets the ANSWERED stamp.
5. (35 s) **Write a ticket** → example "Charged 2× + Procon" (or type one) → **Triage ticket**. Flight JV 901 arrives
   on the board, the flaps stop at FINANCE · A1, it boards at gate A1 as P1 and the boarding pass opens by itself.
6. (48 s) **Backlog: 48 at once** → a mini board with 48 flaps, which turn to each ticket's gate, and
   "48 tickets in ~0.6 s · 4 parallel calls × 36 questions"; the gates fill up and "human time saved" passes
   2 h 30 min.
7. (55 s) **See what Jev sees** (the magnifier in the top bar) to show the questions and the raw probabilities.

Shortcuts: `?auto=1` opens with the desk already running; `?ticket=texto` triages a ticket straight from the link.

## Files
- `server.mjs` — routes `/api/config`, `/api/tickets`, `/api/stats`, `POST /api/triage` (90/min per IP) and
  `POST /api/triage-batch` (8/min per IP).
- `triagem.mjs` — the policy: departments, priorities, signals, the 20 macros, questions and interpretation (single and batch).
- `data/tickets.json` — 60 realistic tickets (email/WhatsApp/Instagram; polite, annoyed, CAPS, irony, English) + answer key.
- `public/` — `index.html`, `style.css`, `app.js` (no build, no dependencies).
- `public/fonts/` — the 3 fonts, served by the app itself (variable `.woff2`, Latin subset, ~93 KB):
  `sofia-sans-extra-condensed-latin-wght.woff2` (board), `red-hat-text-latin-wght.woff2` (interface) and
  `red-hat-mono-latin-wght.woff2` (codes and numbers).
- `test/shots/` — `01-inicio`, `02-caixa-ao-vivo`, `03-quadro`, `04-detalhe`, `05-ticket-escrito`, `06-inspetor`,
  `07-backlog`, `mobile`, `mobile-detalhe`.

## Deploy
- Node 22, zero npm dependencies. `PORT=4106 node apps/suporte/server.mjs`.
- Variables: `JEV_GATEWAY_URL` (default `http://127.0.0.1:8787`), `DATA_DIR` (default `apps/suporte/data-runtime/`,
  holds only the global counter `stats.json`), `SEED_LIVE_PER_IP_HOUR` (default 80), `SEED_LIVE_GLOBAL_HOUR` (default 3000),
  `LOTE_LIVE_PER_IP_HOUR` (default 8).
- Automatic savings: seed tickets are triaged live up to 80 per IP/hour (3,000/hour in total); above that the
  gateway reuses the cached Jev response (the ticket gets the "cache" tag and the board shows cost US$ 0).
  User-written tickets are always live. The desk pauses by itself when the tab is hidden or when the boarding pass
  (or the "Write a ticket" form) is open, and stops when the queue (60) empties.

## Limitations
- Fictional scenario and customers; "Send reply" is a simulation (nothing leaves the browser).
- Written ticket: 2 to 3,000 characters. Jev judges the text and the simulated record (plan, customer tenure) only — it does not
  query real payments, so the macro may state something a real agent would have to check first.
- A vague message ("help", emojis only) is still triaged, with lower confidence and the "request more details" macro among the
  options.
- In the batch, priority matched individual triage on 55/60 (the 5 differences are one level, near the boundary).

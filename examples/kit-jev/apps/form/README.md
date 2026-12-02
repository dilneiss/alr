# Form That Qualifies

> **In Kit Jev:** this app runs on your Hostinger VPS, at `https://jev-form.<your domain>`, behind the kit login. To change anything, edit the files in this folder and run `node kit/jev-kit.mjs publicar`. To take the app to another project: `node kit/jev-kit.mjs exportar form`.


A Typeform-style form (one question at a time, keyboard shortcuts, transitions) for lead capture by an **AI implementation**
consultancy for companies. While the lead types, the **salesperson's clipboard** ("Salesperson view", on the right)
shows Jev re-evaluating the lead at every pause: qualification, BANT, chance of buying within 30 days, whether they are
a curious onlooker/student, the process area and the **next commercial step**. The **end of the form changes** according
to the chosen next step, and the **Leads** tab is the salesperson's panel with all submissions **ordered by Jev**.

It recreates (and surpasses) the example from the "Build Anything with Jev" video (minute 17): instead of a single score,
there are 9 typed decisions per call, a chart of the lead's evolution question by question and 5 different endings.

## Why this is a smart use of Jev
- **Real real-time**: at every typing pause (350 ms debounce, at most 1 s between evaluations while typing without
  stopping) the whole state — answers so far + the answer being typed — goes to Jev and the 9 questions
  come back together in ~360 ms. You can watch "Need" jump from 0 to 2.9 in the middle of the sentence "…18 support
  agents just for that". A generative LLM would take seconds per evaluation and cost dozens of times more.
- **The criteria are the commercial policy**: BANT, "what a hot lead is" and "when to offer a course instead of a meeting"
  are written in plain language in the criteria (see `server.mjs`). Changing the policy = editing a text, no training at all.
- **Decisions, not text**: Jev only chooses/scores. All the ending texts (proposal, calendar, course, material) are
  our templates filled with the lead's answers and the area Jev classified → zero hallucination.
- **Robustness**: the final submission is re-evaluated on the server (the client cannot forge the score) and includes an
  `improprio` question — offensive/spam/"asdf" submissions stay hidden from other visitors in the shared leads panel.
- **Cost**: ~US$ 0.00008 per evaluation; qualifying a whole lead (≈ 20 live evaluations) costs ~US$ 0.002.

## Questions sent to Jev (one call; `server.mjs → perguntas()`)
State: `{ contexto, respostas_do_lead: { "nome e empresa": …, "cargo": …, …, "quem participa da decisão": … } }`
(unanswered questions come as `"(still unanswered)"`).

| id | type | criteria (summary) |
|---|---|---|
| `qualificacao` | choice | `altamente_qualificado` (real company, expensive pain, budget > R$ 20k, decision maker, ≤ 3 months) · `qualificado` (good lead with one weak point) · `morno` (immature interest) · `desqualificado` (student, curious, out of scope, test) |
| `orcamento` | score 0–3 | no budget · small/uncertain (≤ R$ 5k) · reasonable (R$ 5–50k) · high and available (> R$ 50k) |
| `autoridade` | score 0–3 | none · influencer · decides together · final decision maker |
| `necessidade` | score 0–3 | none · vague · clear · critical (high volume, relevant cost) |
| `urgencia_prazo` | score 0–3 | no deadline · long (> 6 months) · medium (2–6 months) · urgent (≤ 60 days / defined date) |
| `compra_30_dias` | noul | will they buy within 30 days? |
| `curioso_ou_estudante` | noul | student/curious/no company? |
| `proximo_passo` | choice | `agendar_reuniao_especialista` · `enviar_proposta_expressa` · `oferecer_curso_online` · `nutrir_com_conteudo` · `descartar_com_educacao` |
| `area` | choice | support · sales · marketing · finance · operations · HR · data/IT · undefined |
| `improprio` (submission only) | noul | offense, sexual content, hate, spam or a meaningless test |

Derived in code (transparent): **lead score** = 100 × (60% × expected qualification value [1; 0.7; 0.35; 0] +
40% × BANT average/3). The chart shows P(`altamente_qualificado`) and the lead score after each question, with a
live point (dashed) while typing.

## Measured (2026-09-23, local gateway → OpenRouter, from Brazil)
| action | calls | latency | cost |
|---|---|---|---|
| live evaluation (1 typing pause) | 1 × 9 questions | p50 361 ms · p90 448 ms (280–700 ms) | US$ 0.000082 (~1,960 tokens) |
| button answer (segment/budget) | 1 × 9 | same | US$ 0.000083 |
| final submission (re-evaluation + `improprio`) | 1 × 10 | ~350 ms | US$ 0.000089 |
| full "Decided CEO" preset (animated typing) | 24 calls / 217 decisions | — | US$ 0.0020 |
| full "Curious student" preset | 17 calls | — | US$ 0.0014 |
| preset with "Skip animation" | 8 calls | — | US$ 0.00067 |

Preset results (reproducible): CEO → highly qualified 100%, BANT 3/3/3/3, **schedule meeting** (curve
0% → 2% → 7% → 33% → 76% → 100%); Student → disqualified 100% on the 1st answer already, **dismiss politely**;
Manager without budget → qualified 92–94%, **nurture with content** (includes a template to convince the board, because
authority < 2); Store owner → **offer the online course**. English ("COO, 20k invoices…") → highly qualified;
garbage ("asdf") → disqualified with `improprio` 0.99 (hidden in the public panel).

## 60 s video script (1440×900)
1. (0–5 s) Open the page: the form on the left and the empty salesperson clipboard on the right ("Waiting…");
   on load, the gauge needles run a self-test.
2. (5–35 s) Under "Fill as:", click **Decided CEO**. The letters appear one by one and the LIVE lamp on the clip
   blinks at every reading; point at the clipboard: when the process is typed, the Need needle turns to ~2.9 and the
   next-step note becomes "Schedule a meeting with a specialist"; on the budget the graph-paper curve rises; on
   "before Black Friday" the Urgency needle goes to 3.0 and the curve reaches 100%. (To shorten: "Skip
   animation".)
3. (35–42 s) At the end, show the personalized calendar ("24h WhatsApp support agent for Transportadora
   Rota Sul…"), click a time slot → **Confirm time** → "Meeting confirmed".
4. (42–52 s) Click **Curious student** and let 2–3 answers be typed: the clipboard already drops to the "cold" badge and
   "Disqualified" (100% at the cold end of the gauge) on the first answer; click "Skip animation" → ending "Thank you,
   Lucas!" (dismiss politely).
5. (52–60 s) Open the **Leads** tab: CEO at the top with score 100 and "Meeting booked", the student at the bottom; open
   "See what Jev sees" (the magnifier in the top bar) to show the 9 questions and the raw probabilities.

## Routes
`GET /api/config` (fields, presets, labels) · `POST /api/avaliar` (live, 150/min per IP) · `POST /api/enviar`
(12/min) · `POST /api/reservar` and `POST /api/acao-final` (20/min; only the browser that submitted the lead) · `GET /api/leads`.
Leads in `DATA_DIR/leads.json` (max 500, deletes > 7 days, atomic write).

## Deploy
- `PORT` (default 4102), `DATA_DIR` (default `apps/form/data-runtime/`, created automatically), `JEV_GATEWAY_URL`
  (default `http://127.0.0.1:8787`). Node 22, zero npm dependencies. No in-memory state that needs disk beyond
  `leads.json` (the accumulated cost per filling stays in memory, capped at 5,000 entries / 3 h).
- The leads panel is **shared between visitors** (that is the point of the "salesperson panel"); the notice "demo — do not use
  real data" appears on the form and in the panel. The owner of a submission is identified by a random id in the
  browser's `localStorage`.

## Known limitations
- Answers from 2 to 120/240/1,200 characters (depending on the field). Jev judges the text only — it does not verify the
  company, CNPJ or values.
- The calendar is simulated (the following business days, some slots deterministically marked as taken) and no
  email/invite is sent. The "course" and the "material" are fictional offers.
- The per-IP limit (150 evaluations/min) is loose for human typing; networks with many users behind the same IP
  may see the message "Easy! Too many requests in a row".

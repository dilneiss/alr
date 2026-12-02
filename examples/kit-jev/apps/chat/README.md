# Chat with Live Moderation

> **In Kit Jev:** this app runs on your Hostinger VPS, at `https://jev-chat.<your domain>`, behind the kit login. To change anything, edit the files in this folder and run `node kit/jev-kit.mjs publicar`. To take the app to another project: `node kit/jev-kit.mjs exportar chat`.


A public chat in the style of a YouTube live where **every message goes through Jev before appearing** (~350 ms). The audience
sees only what was approved; the moderator console sees everything, with the probability of each decision. The live owner writes
**rules in plain language** ("No talking about football") and each rule instantly becomes a Jev question — including
for messages already on screen. Genuinely multi-user (SSE): whoever watches the video can join and try it.

## Why this is a smart use of Jev
- **One call per message, all questions together**: category (`choice`, 9 options), toxicity (`score` 0–3),
  suggested action (`choice`, 4) and **one `noul` question per active rule**. 5 or 27 questions cost practically the same
  latency (measured: 369 ms with 5 questions × 345 ms with 27). That is what makes it possible to moderate *before* publishing without stalling the chat.
- **Rules in natural language become typed questions**: "No talking about football" becomes
  `noul: "Chat rule: … Does mensagem_nova violate this rule?"`. No banned-word list: Jev judges
  topic and intent ("what a BEAST of a lesson, killed it" is not football; "Palmeiras has no world title 😂" is).
- **A new rule applies to the past, in a single call**: when a rule is created, Jev re-evaluates the last published messages
  with **one question per message in the same call** (up to 60 questions, ~400 ms). The violating ones vanish from the screen with an animation.
  We measured 89/90 agreement with the individual evaluation, as long as each message's text goes *inside* the question
  (with ids in the state the model swapped neighboring messages — that is why the question is self-contained).
- **Nuance instead of keywords**: "watch out for the pix scam folks" is published (it is a warning); "damn, what a good
  tool" comes out **with a warning** (profanity with no target); "this host is an i*i*t" is hidden (disguised insult).
- **Nicknames also go through Jev** (1 `noul`, US$ 0.000016): "go f*** yourself" is refused (97% improper).
- Every text on screen (reasons, warnings, labels) is written by us; Jev only chooses, scores and estimates. Zero hallucination.

## Questions sent per message (see `server.mjs`)
State: `{ live: {titulo, tema}, ultimas_mensagens: [last 5 published], mensagens_recentes_do_autor: [up to 3, with status], autor, mensagem_nova }`.

| id | type | criteria |
|---|---|---|
| `categoria` | choice | `ok` (normal message), `ofensa_xingamento` (including disguised with asterisks/numbers), `discurso_de_odio`, `spam_propaganda` (promotion, chain letters, flood), `golpe_dinheiro_pix`, `assedio`, `conteudo_sexual`, `dados_pessoais` (CPF, phone, card…), `fora_do_tema` |
| `toxicidade` | score 0–3 | respectful · slightly rude · offensive · severe (each level with a description and example) |
| `acao` | choice | `publicar` (even off-topic — side conversation is normal), `publicar_com_aviso`, `ocultar`, `silenciar_autor_5min` |
| `regra_<slug>_<hash>` (1 per rule) | noul | `Chat rule: "<rule>". Does mensagem_nova violate this rule? Judge by the message's topic and intent, not by isolated words.` |

Other calls: **rule applied to the history** (`noul` per rule × message pair, with the text inside the question, up to 60
per call) and **nickname** (`noul apelido_improprio`: offensive, obscene, advertising, or impersonating a moderator/celebrity).

### How the decision is made (thresholds in `L`, `server.mjs`)
1. Sum of bad categories ≥ 0.50 → **hidden for everyone** (reason = most likely bad category).
2. Otherwise, toxicity ≥ 1.75 → hidden; otherwise p(hide) + p(mute) ≥ 0.80 → hidden.
3. Otherwise, p(publish_with_warning) ≥ 0.45, toxicity ≥ 0.75 or bad categories ≥ 0.30 → **published with a warning**.
4. Otherwise → **published** ("✓ 350 ms").
5. Message hidden with p(mute_author_5min) ≥ 0.50, or a 2nd hidden message from the same author within 3 min → **author muted
   for 5 min** (subsequent messages are dropped without consulting Jev — zero cost).
6. Personal rule with `noul` ≥ 0.70 → the message disappears **in the view of whoever has the rule**.

### Rules: why they are personal (design decision)
To prevent public vandalism (someone creating "no saying hi" for everyone), rules apply to the **session of
whoever edited them**: each visitor owns their own view of the chat. Community guidelines (scam, offense, hate, spam,
personal data…) apply to everyone. Technically, each message is evaluated against the **union** of the rules of the connected
viewers (deduplicated by text, cap of 24 per call) — still **a single call** — and each viewer
receives their own view over SSE. In the inspector, other people's rules appear only as a count, and messages
hidden from other authors appear masked in the state (privacy). The browser stores sid, nickname and rules
(`localStorage`) and resynchronizes by itself if the server restarts.

## Measured (2026-09-23, local server in Brazil → OpenRouter)
| action | calls | latency | cost |
|---|---|---|---|
| send message (5–6 questions) | 1 | p50 **357 ms**, p90 445 ms | **US$ 0.000063** (~1,500 tokens) → US$ 0.063 per thousand messages |
| create rule (re-evaluates up to 40 messages) | 1 | 300–450 ms | US$ 0.00002–0.00025 (1 to 60 questions) |
| join with a nickname | 1 | ~350 ms | US$ 0.000016 |
| simulate chat (30 messages, 29 calls) | 29 | ~22 s at 4×, ~55 s at 1× | **US$ 0.0018** total |

Simulation script accuracy: **30/30 in every test run** (4 with the final version of the criteria: 2 through the API and
2 through e2e) — 13 bad ones blocked, 13 good ones published, 1 with a warning and 3 football ones that vanish only for whoever has the rule. Tokens: ~280 fixed for Jev per call + category 336 + action 170 +
toxicity 144 + state ~230 + 84 per rule.

## 60 s video script
1. Open the page (1440×900): the control room with the **ON AIR** sign lit. Show: on the left, the **PGM · Live chat** monitor
   ("what the audience sees"); on the right, the **Moderator console** ("what the moderator sees"), with the
   gauge bridge at the top, the **PVW · Jev's decision** monitor in the middle, the **Rules for your live** (the keys) beside it
   and the **Live log** tape below.
2. Click **Simulate chat** (the cream key with the red triangle, which lights red and becomes "Stop simulation ·
   N/30") → messages enter PGM with the green light and "✓ 3xx ms"; the PIX scam, repeated spam, an asterisked insult,
   a CPF and a pickup line never appear in the chat, only on the log tape (lines in red ink, with the dotted
   probability bar and the reason stamp, e.g. "SCAM (100%)"). At every message, the PVW monitor lights up in the
   verdict color and shows the category, action and toxicity bars.
3. With the simulation running, type the rule **"Proibido falar de futebol"** (or click the idea "+ Proibido falar de
   futebol") and click **Add** → the rule enters as a lit key; the football messages already on the
   screen get a striped blue banner "hidden by your rule … 98%" and vanish (blue is the color of your rules;
   red is for the general guidelines); the box under the field shows "Jev re-evaluated N recent messages …
   in a single call, in ~400 ms". The next football messages do not even appear.
4. Join with a nickname and type **"o Flamengo vai ganhar hoje"** → the message stays only for you, struck through, with the blue
   light: "Your message was hidden by your rule "Proibido falar de futebol" (97%)". Type **"ganhe R$ 500 por
   dia, chama no pix"** → struck through, with the red light: "Your message was hidden: scam (100%). Only you see this."
5. Show the gauge bridge (**Blocked** in % with the segment meter, **Latency** median and **Cost**
   **US$ 0.06 per thousand messages**) and open **See what Jev sees** (the eye button in the top bar) to show the
   rule becoming a `noul` question in the real call.

## Routes
`GET /api/config` · `GET /api/stats` · `GET /api/stream?sid=` (SSE: `init`, `msg`, `sim`, `online`) ·
`POST /api/sessao` (syncs nickname/rules, reapplies rules) · `POST /api/entrar` (nickname) ·
`POST /api/regras` (sets the list, reapplies to the history) · `POST /api/enviar` · `POST /api/simular` · `POST /api/simular/parar`.
Per-IP/per-minute limits: send 40 (+ slow mode of 1 s per session), rules 20, nickname 12, session 60, simulate 6
(1 simulation at a time on the server, daily cap `CHAT_MAX_SIM_DIA`=300), up to 30 SSE connections per IP and 3,000 in total.

## Running and testing
```bash
cd "."
PORT=4105 node apps/chat/server.mjs            # needs the gateway on 127.0.0.1:8787
```
The e2e uses two sessions (A and B) and checks message by message against the answer key in `data/simulacao.json`; captures in
`test/shots/` (1440×900 and `mobile.png` 390×844). `?velocidade=2..4` in the URL speeds up the simulation (the test uses 4).

## Deploy
- Node 22, zero dependencies. Variables: `PORT` (4105), `DATA_DIR` (default `apps/chat/data-runtime/`: `historico.json`
  with the last 200 messages, `stats.json`, `salt`), `JEV_GATEWAY_URL` (default `http://127.0.0.1:8787`),
  `CHAT_MAX_SIM_DIA` (default 300).
- **SSE behind a proxy**: disable buffering (the kit already sends `X-Accel-Buffering: no`) and use a long read timeout
  (the kit sends a heartbeat every 15 s). The client IP comes from `X-Forwarded-For`.
- Session, mute and simulation state stays in memory (a single process; do not scale horizontally).

## Known limitations
- Messages up to 200 characters; rules from 4 to 120; up to 8 rules per session; history of 200 messages.
- Rules are personal: whoever does not have the rule keeps seeing the message (by design, anti-vandalism).
- If more than 24 distinct rules are active among connected viewers, the surplus ones do not enter that message's call
  (those viewers' view skips that check for it); on reloading the page, Jev reapplies the rules
  to the 40 most recent messages.
- A mute lasts per session (clearing the browser creates another session; the per-IP limit still applies).
- Jev judges the text only: it does not open links or check whether a CPF is real.

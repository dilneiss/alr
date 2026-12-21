# Living City

> **In Kit Jev:** this app runs on your Hostinger VPS, at `https://jev-cidade.<your domain>`, behind the kit login. To change anything, edit the files in this folder and run `node kit/jev-kit.mjs publish`. To take the app to another project: `node kit/jev-kit.mjs export cidade`.


A city with **48 residents, each with a Jev brain**. At every game hour (1 hour every ~4 s), **all 48
decide what to do in a single call to Jev**: 48 `choice` questions, one per resident, answered in ~0.5 s for
~US$ 0.0009. The world is shared by every spectator (server loop + SSE): you watch the residents
walk the streets to their destination, click any of them to see how they feel and with what probability Jev
chose each option, and in **God Mode** you fire events (free concert, storm, holiday… or free text) and watch
48 brains react in the next hour.

## Why this is a smart use of Jev

- **Genuinely cheap multi-agent.** 48 agents × 24 hours = 1,152 decisions per simulated day for **~US$ 0.02**, and
  each round of 48 decisions comes out in **~0.5 s**. With an LLM generating text it would be 48 replies per hour (or a huge
  prompt asking for JSON from 48 agents), with seconds of wait, much higher cost and the risk of returning an activity
  that does not exist. Jev always returns one of the valid options, with a probability.
- **One call, 48 questions, each with its own menu.** The `state` carries the city (hour, day, weather, events,
  closed places, prices) and each resident's record; each question brings **only the options possible for that
  resident right now** (the world rules filter: closed place, no money, underage at the bar, empty pantry
  for cooking, a doctor only for those who are sick/low health or "health worried", and whoever is
  "starving weak" — 14 h+ without a meal and hunger ≥ 95 — has no strength for leisure). Jev chooses among what is
  possible — there is no impossible decision to fix later.
- **The criteria are the policy.** Each option has the format *"What (price). For whom …"* and the record describes the
  resident in words ("STARVING, very hungry for 9h — needs to eat before anything else", "sleepy",
  "DURING WORK HOURS", "in good spirits"). Jev matches one with the other. Leisure is "for those in good
  spirits", so whoever is hungry or sleepy handles that first — and whoever is fine rushes to the concert. Traits
  (sociable, homebody, workaholic, fitness, partygoer, thrifty…) change the decision without any rule written by us.
- **Jev also reads free text.** The free event ("a circus arrived at the park with free popcorn") goes through a
  4-question call: is it suitable for a public city (`noul`)? where does it happen (`choice`)? what kind
  is it — party, danger, food… (`choice`, becomes the map icon)? how will the residents feel (`score`)? Then the
  text enters the `state` and the 48 react by themselves (measured in the e2e: park from 2 → 32 people in the next hour).
- **Probabilities in sight.** The resident record shows the distribution of the last decision, the City Diary shows
  "Diego, factory worker, went to the bar 46%" with "almost went to rest (38%)" right below, and the inspector shows the real call.
  Every text on the page is ours; Jev only decides.
- **Nothing invented.** If Jev fails, the hour does not happen (the world goes back to the previous state and tries again); there is no
  "fake decision" to paper over a gap.

## How it works

```
browser ──SSE /api/stream──▶ server.mjs (shared loop) ──1 call/hour──▶ gateway ──▶ Jev (typesafe/jev-1.13)
          ◀── snapshot · pensando · hora · evento · fila · status
```

1. `pensando` → visible residents show "…" (they are waiting for Jev).
2. One call with 48 questions. Each resident's final choice: the most likely option; **if Jev is split**
   between nearly tied options (each with ≥ 60% of the first one's probability), a draw among them weighted by p³.
   Without that, a tie (cooking 38% × square 36%) always gave the same result and the resident "got stuck" for hours.
3. Our simulation applies the one-hour effect of the chosen activity to the needs (hunger, energy, social,
   fun, health, money) — table in `sim.mjs`, with modifiers per trait, weather and event. The pantry belongs to the
   **household** (whoever shops restocks the family; teenagers cook from what the parents bought). Whoever works
   4 h+ without eating has a meal at work; coffee and the bar only "trick" hunger (they do not count as a meal).
4. `hora` → each resident walks the streets (street graph + Dijkstra) to the place, and the City Diary and the other
   panels update.

- **World:** 16 houses + office, factory, school, hospital, restaurant, café, market, square, gym, bar and
  park, with opening hours (bar until 3am, restaurant closed on Mondays, holidays close office/school/factory).
  Weather changes every 3 h (sunny, cloudy, rain; cold days with a 12–15 °C base); day/night with lights on.
- **Residents:** `data/moradores.json` — 48 people with name, age, profession, shift, salary and 2 traits.
- **Events (God Mode):** 🎸 free concert in the square (4 h), ⛈️ storm (5 h), 🍝 restaurant 50% off (5 h),
  🤒 flu outbreak (~38% get sick), 🏭 factory gives a day off (24 h), 🎉 holiday (24 h), 📣 free event (4 h, up to 100
  characters). **One event every 20 s for the whole city, with a queue** (up to 6).
- **Cost under control:** the loop **pauses with no spectators** (SSE with no clients = zero calls); a hidden tab
  disconnects; after **12 min without interaction** the page pauses and asks for a click; **cap of 900 simulated hours per
  day** (UTC) — on reaching it, the city "sleeps" with an on-screen notice. State persisted in `DATA_DIR/cidade.json`.

## The exact questions

### Every hour: 48 × `choice`

`state` (real example from the Monday 00:00 call, 3 of the 48 records):

<!-- i18n-exempt:start: pt-BR state fixture -->
```json
{
  "cidade": "Vila Jev, uma cidade pequena do interior do Brasil",
  "agora": "segunda-feira, 00:00 (madrugada, hora de dormir) — dia útil",
  "clima": "nublado, 22°C",
  "eventos_na_cidade": ["📣 Acontecendo na cidade agora (até amanhã 02:00): \"Chegou um circo no parque com pipoca grátis\" (perto de: parque)"],
  "lugares_fechados_agora": "escritório, fábrica, escola, restaurante, café, mercado, academia",
  "precos": "restaurante R$ 45 · café R$ 12 · bar R$ 50 · compras no mercado R$ 60 · academia R$ 10 · médico grátis",
  "moradores": {
    "m02": "Marcos, 36 anos, programador (caseiro, viciado em café) | turno hoje começa às 9h (9h–18h) | agora está: bem disposto, sem nenhuma necessidade urgente | comeu há 3h, sem dormir há 2h | R$ 522, despensa de casa com 6 refeições",
    "m03": "Lucas, 15 anos, estudante (sociável, dorminhoco) | aula hoje começa às 7h (7h–12h) | agora está: com um pouco de fome, com sono | comeu há 7h, sem dormir há 2h | R$ 32, despensa de casa com 6 refeições",
    "m07": "Rafael, 28 anos, personal trainer (fitness, madrugador) | turno hoje começa às 6h (6h–14h) | agora está: com sono | comeu há 10h, sem dormir há 1h | R$ 684, despensa de casa com 5 refeições"
  }
}
```
<!-- i18n-exempt:end -->

Words used in the record: hunger → "a little hungry" / "hungry" / "STARVING" / "STARVING, very hungry for N h —
needs to eat before anything else"; sleep → "sleepy" (16 h awake, or late night with energy < 80) /
"tired" / "nodding off" / "well rested, time to get up"; "SICK WITH A FEVER", "in poor health", "feeling
lonely", "bored", "almost out of money"; none of that → "in good spirits, no urgent need".

Each resident's question (`m01` … `m48`):

<!-- i18n-exempt:start: pt-BR request fixture -->
```json
{ "type": "choice",
  "instructions": "O que Carla (m01) faz das 18:00 às 19:00? Veja moradores.m01, a hora, o clima e os eventos.",
  "criteria": { "…só as opções possíveis para ela agora…": "" } }
```
<!-- i18n-exempt:end -->

| option | criterion sent |
|---|---|
| `dormir` | Sleep. For whoever is sleepy or tired; the normal thing at night. |
| `trabalhar` | Work (hospital, R$ 38/h). For whoever is during work hours. *(students: "Go to class. For whoever is during class hours.")* |
| `comer_no_restaurante` | Restaurant (R$ 45). For whoever is hungry and wants to eat out. *(with discount: R$ 22, 50% off)* |
| `cozinhar_em_casa` | Cook at home. For whoever is hungry and wants to save money. |
| `fazer_compras` | Market (R$ 60). For whoever has an empty household pantry. |
| `socializar_na_praca` | Square (free). For whoever is in good spirits and wants to see people and enjoy what is going on there. |
| `tomar_cafe` | Café (R$ 12). For whoever wants to wake up or grab a snack. |
| `treinar_na_academia` | Gym (R$ 10). For whoever is in good spirits and likes to exercise. |
| `ir_ao_bar` | Bar (R$ 50). For whoever is in good spirits and wants party and conversation at night. |
| `ir_ao_medico` | Doctor at the hospital (free). For whoever has the flu, a fever or is sick. |
| `descansar_em_casa` | Relax at home (TV, reading). For whoever wants quiet. |
| `passear_no_parque` | Park (free). For whoever is in good spirits and wants fresh air and movement. |

### Free event: 1 call, 4 questions

| id | type | criteria |
|---|---|---|
| `adequado` | noul | can it be shown to everyone in a public city? true: harmless, creative, funny or dramatic · false: profanity, offense, hate, sexual, graphic violence, advertising, link or spam. **Refuses if < 0.4.** |
| `lugar` | choice | square, park, restaurant, café, bar, market, gym, hospital, school, office, factory, houses, whole_city |
| `tipo` | choice | party, food, danger, weather, health, sports, shopping, animals, culture, work, technology, other → becomes the map pin icon |
| `animo` | score | 0 very bad (fear) … 4 very good (excited) |

<!-- i18n-exempt:start: pt-BR input fixture -->
Links are refused before Jev (regex), and the text is stripped of control characters. Tested: *"O prefeito é um
idiota nojento e todo mundo devia bater nele"* → **refused** (suitable 0.05); *"A dragon 🐉 landed in the park and is
giving free rides"* → accepted, place park, type culture, mood 3.7; *"🎉🎉🎉🎉"* → accepted, party across the whole city.
<!-- i18n-exempt:end -->

## What we measured to get to this prompt

- **Evaluation set** (`test/avaliacao.mjs`, 27 cases with an obvious answer across 5 times of day, each time = 1 real call
  of 48 questions): **27/27** on the final version. The first version (needs as numbers + "what they did in the last
  hour") got 17/23 and, simulating a day, only **29%** slept at night and **8%** of the starving ones went to eat — Jev
  anchored on the last activity (a retiree stayed 19 h in a row in the square). What fixed it: needs in
  **salient words**, removing the "last activity" from the record, "awake for N h" (instead of "awake", which pulled
  "stay at home awake"), a period hint ("late night, bedtime") and "For whoever…" criteria.
- **Hunger × events.** With events in sequence (concert, circus…), partygoing teenagers spent 30 h without eating
  going from event to event: P(eat) of 6–17%. With the record "needs to eat before anything else" + leisure
  "for whoever is in good spirits": **41–80%**, and the circus stays full with those who are fine. The "starving weak" rule
  (no leisure after 14 h without a meal) is the safety net.
- **48 questions in one call × 1 question per call** (36 comparisons across 3 times of day): **97% agreement**
  (the only difference was a 22% × 22% tie); mean distance between the distributions 0.032. Latency: 560 ms for
  48 questions × 343 ms for 1.
- **Compact criteria + filtered options:** same score with ~20% fewer tokens (25.7 → ~21k per call).

## Measured latency and cost (2026-09-23, Mac in Brazil → local gateway → OpenRouter)

| action | questions | latency | cost |
|---|---|---|---|
| 1 simulated hour (48 residents) | 48 `choice` | p50 **~0.6 s** (544–603 ms), p90 ~0.86 s | **US$ 0.00088** (0.00064 at night – 0.00116 during the day), ~21k tokens |
| 1 simulated day (24 h) | 1,152 decisions | — | **~US$ 0.021** |
| free event (moderation + classification) | 4 | 313–446 ms | **US$ 0.00004** |
| ready-made event (concert, holiday…) | 0 | — | free (enters the next hour) |
| default daily cap (900 h) | — | — | **≤ ~US$ 0.80/day** |

Measured effect of events in the next hour. The "e2e" rows are from the final version (end-to-end test, shared
world); the "probe" rows compared the same world and the same hour with × without the event, on an earlier version of the
prompt (before the compact criteria):

| event | target | before → after |
|---|---|---|
| 🎸 free concert — e2e | people in the square | Sunday 16h→17h: **11 → 34** · Monday 19h→20h: 11 → 33 · Monday 7h→8h: 0 → 19 · Saturday 23h→0h: 1 → 28 · Saturday 10h→11h: 4 → 28 |
| 📣 "a circus arrived at the park with free popcorn" — e2e | park | **2 → 32** · 3 → 24 · 0 → 17 · 1 → 16 · 1 → 11 |
| 🍝 restaurant 50% — probe (Tuesday 19h) | eating at the restaurant | 4 → 16 |
| ⛈️ storm — probe (Saturday 16h) | square + park | 10 → 0 |
| 🎉 holiday — probe (Wednesday 10h) | working | 32 → 13 (hospital, restaurant etc. continue) |
| 📣 "Brazil won the World Cup!" — probe (Thursday 20h) | square + bar | 11 → 19 |

## 60 s video script

1. **0–6 s** — Open the page. Point at the pulse in the map title bar ("Vila Jev" window): green LED and
   *"48 decisions in ~500 ms · 1 Jev call · US$ 0.0009"*, plus the clock top right, with the little bar that
   fills as the hour advances (1 hour every 4 s). When the hour turns, the LED goes amber and the pulse says *"48 residents
   thinking… deciding 19:00 in a single call"*; the residents show "…" and walk off.
2. **6–16 s** — Click a resident on the map (or their name in the City Diary): the **Resident record** window
   shows "How they are now" (hunger, energy, social, fun, health and money as bars), **"Jev's decision this
   hour"** with the probabilities and "Today, hour by hour".
3. **16–24 s** — Show the **Budget** window (*"Cost per simulated day US$ 0.02"*) and the **City Diary**
   (e.g. *"Diego, factory worker, went to the bar 46%"*, with *"almost went to rest (38%)"* below it).
4. **24–38 s** — **God Mode → Free concert in the square.** The button sinks with the green LED, the little sign *"Free concert in
   the square until 23:00"* appears in the map corner and the stage lights up; in the next hour the square fills (in **Where they are
   now**, the Square row turns red, with ▲20), the crowd dances and the City Diary says *"went to the concert in the square 🎸"*.
<!-- i18n-exempt:start: pt-BR input fixture -->
5. **38–52 s** — Free event: type *"Chegou um circo no parque com pipoca grátis"* → **Fire** (the megaphone).
<!-- i18n-exempt:end -->
   The notice says where Jev placed the event (*"Jev read the event and put it in "Parque"…"*), the pin appears in the
   park and, in the next hour, the park fills.
6. **52–60 s** — **See what Jev sees** (the magnifier in the top bar): the 48-question call, the state with the records
   and the answers (the whole call opens in **48 questions ↗**, in the City Diary).
   Close: *"48 brains, one call, half a second, two cents a day"*.

Recording tip: the world is shared and the time of day is whatever is running; a game day lasts ~96 s — wait for
between 8am and 10pm game time to have a full city (at night almost everyone sleeps, which is also beautiful).

## Files

- `server.mjs` — routes, city loop, SSE, event queue, free event, persistence.
- `sim.mjs` — world: places and hours, weather, events, resident records, questions, activity effects.
- `data/moradores.json` — the 48 residents (versioned seed).
- `public/index.html`, `public/app.js` (panels, SSE), `public/mapa.js` (canvas: streets, buildings, walking, lights, weather),
  `public/cidade.css` (the 90s city-builder chrome), `public/pixel.js` (the pixel icons) and `public/fonts/`
  (Pixelify Sans and Atkinson Hyperlegible, served by the app itself).

Routes: `GET /api/stream` (SSE: `snapshot`, `pensando`, `hora`, `evento`, `fila`, `status`), `GET /api/state`,
`GET /api/last-call` (state + 48 questions + 48 answers of the last hour), `POST /api/event`
(`{tipo: show|tempestade|desconto|gripe|folga|feriado}` or `{tipo: "livre", texto}`), `GET /healthz`. <!-- i18n-exempt: pt-BR enum values -->

## Running and testing

```bash
cd "."
PORT=4104 DATA_DIR=scratch/data-cidade node apps/cidade/server.mjs    # needs the gateway on :8787
node apps/cidade/test/avaliacao.mjs    # 27 cases, ≈ US$ 0.005
```

## Deploy (integrator)

- Node 22, zero dependencies. Start with `PORT=4104 DATA_DIR=/persistent/path node apps/cidade/server.mjs`.
- Variables: `DATA_DIR` (default `apps/cidade/data-runtime`), `JEV_GATEWAY_URL` (default `http://127.0.0.1:8787`),
  `CIDADE_HORAS_DIA` (daily cap, default 900), `CIDADE_SEG_POR_HORA` (default 4), `CIDADE_MAX_CLIENTES` (default 400;
  max 8 connections per IP).
- **Budget:** it is the most "continuous" app in the showcase. At the cap, ~US$ 0.80/day — it fits the gateway's default
  `APP_DAILY_USD=1`. If the gateway's `BUDGET_TOTAL_USD` is small, lower `CIDADE_HORAS_DIA` (e.g. 450 ≈ US$ 0.40/day).
  If the gateway answers `budget_exhausted`, the city pauses for 10 min and shows a notice.
- **SSE behind a proxy:** the server already sends `X-Accel-Buffering: no` and a heartbeat every 15 s; in nginx use
  `proxy_buffering off` and `proxy_read_timeout` ≥ 60 s. Each hour sends ~24 KB per spectator (the inspector receives a
  sample of the call; the full call lives in `/api/last-call`).
- The state (`cidade.json`, ~50 KB) is saved every hour and on `SIGTERM`. Deleting the file restarts the city on a
  Friday at 6am.

## Known limitations

- Jev chooses the activity; the effects on needs are our own rules, simple and deterministic. On
  ties, the choice is drawn among nearly tied options (the City Diary shows "almost went …").
- Jev gives a lot of weight to events: a free concert at midnight still fills the square (measured: 1 → 28).
- Free-event moderation is Jev's own (threshold 0.4) plus a link filter — good, not infallible.
- Shared world: God Mode belongs to everyone (1 event every 20 s, queue of 6, 8 requests/min per IP).
- When the daily cap is reached, the city stops until 00:00 UTC (9pm Brasília).
- Emojis depend on the system font (on Windows some faces look a little different).
- On mobile the map is small: tap the buildings to see who is inside.

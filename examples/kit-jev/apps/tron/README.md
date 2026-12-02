# Tron: You vs Jev

> **In Kit Jev:** this app runs on your Hostinger VPS, at `https://jev-tron.<your domain>`, behind the kit login. To change anything, edit the files in this folder and run `node kit/jev-kit.mjs publicar`. To take the app to another project: `node kit/jev-kit.mjs exportar tron`.


Light cycles in a neon 48×32 arena against an AI that decides **every turn**. At every step, Jev receives the arena
sensors and chooses `seguir_reto`, `virar_esquerda` or `virar_direita` — and the bike obeys. It is the "game character
controlled by Jev" case: typed decisions, in milliseconds, with the probabilities visible next to the bike.

The screen is a 1982 arcade cabinet: neon marquee, the arena on a CRT screen and, on the control panel, the three
modes as arcade buttons: **You vs Jev** (orange; arrows/WASD; on mobile, swipe or D-pad), **Jev vs Classic bot**
(yellow; free-space heuristic) and **Jev vs Jev** (cyan; a single call decides both bikes). On the
sides, the **Jev's brain**, **Real time** and **Records of the day** screens (You × Jev, Jev × Classic bot and
Jev × Jev wins, with 3-letter initials: JEV, HUM, ROB, AZU, ROS).

## Why this is a smart use of Jev
- **Real-time control with a typed decision**: Jev generates no text and invents no moves — it returns one of the 3 valid
  options, with a probability, in ~350 ms. The HUD next to the bike shows ↑/↰/↱ with the percentages at every step.
- **Sensors computed by code, decision by Jev**: for each option the server measures whether it CRASHES, the **reachable space**
  (flood fill), the **territory** (cells you reach before the opponent, BFS on both sides), the territory advantage,
  the head-on collision risk and how many free cells remain in a straight line. Jev weighs the trade-off: the classic bot only
  maximizes space and goes straight; Jev cuts off the opponent when the territory pays off (`modo: atacar`).
- **Real-time honesty**: the tick adjusts to the measured latency; if the decision arrives after the tick, the bike uses the
  autopilot (the option with the most space) and that shows up as a red bar and in "% on time".
- **Jev vs Jev in one call**: 4 questions (movement + mode for each bike) evaluated in parallel, same latency as 1.
- **Cheap**: US$ 0.00004 per decision (~920 tokens). A whole match against the bot (≈130 steps) ≈ US$ 0.005.

## Questions sent (see `engine.mjs → perguntasMoto` and `visaoMoto`)
One call per step. `state` = rules + `voce` (color, column/row, direction) + `oponente` (relative position: "7 cells
ahead and 3 to the right", distance, where it is heading) + `situacao` (fighting over the same region / separate regions) + `opcoes`
with, for each movement: `CRASHES into the wall/own trail/opponent's trail (defeat)` **or**
`{ casa, espaco, beco, territorio, territorio_oponente, vantagem, livre_em_frente }`.

| id | type | criteria |
|---|---|---|
| `movimento` | choice | `seguir_reto`, `virar_esquerda`, `virar_direita` — instruction: never an option that CRASHES; avoid head-on risk and dead ends; prefer more space; with similar spaces, more territory advantage |
| `modo` | choice | `sobreviver` (separate/tight), `atacar` (you can cut off the opponent), `fugir` (opponent close / head-on risk) |

In Jev vs Jev: `movimento_azul`, `modo_azul`, `movimento_rosa`, `modo_rosa` in the same call, with `moto_azul` and `moto_rosa`
in the `state`.

## Real time (authoritative server)
- One match process per game: tick → apply movements → send the state over **SSE** → **request the next tick's decision right away**
  (pipeline) → schedule the next tick. Human keys arrive via `POST` with a 2-command buffer (U-turns ignored).
- **Adaptive period**: `T = max(p90 + 90 ms, p95 + 40 ms)` over the last 40 decisions; it rises 25 ms when a decision is late
  and falls slowly when there is slack (bounds 240–700 ms). During the countdown, the first response already calibrates the period.
- Arena rule: from step 30 on, if the bikes end up in **isolated regions**, whoever has more free space wins
  (avoids long "fill the space" endgames). Starts are randomized and never mirrored (otherwise two Jevs would play symmetrically).
- Savings: a match pauses by itself when the tab is hidden or there is no spectator (SSE closed) and is discarded after 30 s; cap of
  700 steps per match, 2 simultaneous matches per IP, 16 on the server; 12 new matches/min per IP. If the gateway
  budget runs out, new matches get a notice and those in progress continue on autopilot (counted as out of time).

## Measured (2026-09-23, local gateway → OpenRouter, from Brazil)
| mode | latency per call (p50 / p90 / p95) | tokens | cost |
|---|---|---|---|
| 1 Jev (vs you / vs bot) | 354 / 425 / 444 ms | ~920 | US$ 0.000039 per decision |
| Jev vs Jev (2 bikes, 1 call) | 376 / 467 / 516 ms | ~1,520 | US$ 0.000064 per step |

- Final e2e (37 checks, 0 failures, 0 console errors): Jev vs Bot with **83 decisions, 98.8% on time, Jev wins**
  (US$ 0.0032); Jev vs Jev **100% on time**; You vs Jev: the ↑, A, ↓ keys turn the bike and the U-turn is ignored.
  Earlier runs: 138 decisions/100% and 134 decisions/98.5% — Jev beat the classic bot in all 5 matches of the day.
- Tick period measured from Brazil: ~510–570 ms (the game moves ~2 cells/s). On a server in Boston the latency should drop and the
  tick follows by itself (the brief's target is ~250 ms; the floor is 240 ms).

## 60 s video script
1. (0–5 s) Landing page: the cabinet powers on (the TRON marquee lights in neon, the CRT screen opens from the middle) and the screen blinks
   "INSERT COIN". Press the yellow **Jev vs Classic bot** button on the control panel.
2. (5–25 s) Countdown 3-2-1-GO!. Show the **panel next to the blue bike** (JEV, the mode, "295 ms" and the arrows ↑ ↰ ↱ with
   bars and %) and the **Jev's brain · blue bike** screen: the decision in neon ("GO STRAIGHT", "96% certainty · 295 ms · arrived
   on time ✓"), the LED bars, the space/territory/situation table (with `CRASH` in red when an option crashes) and the
   **MODE: ATTACK** plaque on the top edge when it cuts off the bot.
3. (25–35 s) Point at the green **Real time** screen: each bar is a decision, green = arrived before the deadline (the dashed amber
   line "518 ms deadline"), red = late; "on time 100%", "match cost US$ 0.0006".
4. (35–45 s) End screen: "JEV WINS" in neon, the reason ("Isolated regions: Jev kept 816 free cells and Classic bot
   kept 522. Whoever has more space wins.") and the 6 numbers (duration, steps, decisions, on time, average latency,
   cost); the "Jev" in the marquee blinks.
5. (45–60 s) **Switch mode** → orange **You vs Jev** button: play with the arrows until you crash (or win!) and show the
   **Records of the day** on the left ("1st JEV … 10 · 2nd HUM … 00"). Optional: the cyan **Jev vs Jev** button to show two
   brains deciding in the same call.

## Running and testing
```bash
cd "."
PORT=4114 node apps/tron/server.mjs      # Jev gateway at http://127.0.0.1:8787
```
Captures: `test/shots/01-inicio.png`, `02-jev-vs-robo.png`, `03-fim-robo.png`, `04-voce-vs-jev.png`, `05-fim-humano.png`,
`06-jev-vs-jev.png`, `mobile.png`.

## Files
- `engine.mjs` — arena, simultaneous collisions, BFS/flood fill, territory, isolated regions, classic bot (and fallback),
  `visaoMoto` (Jev's `state`) and `perguntasMoto`.
- `server.mjs` — matches (adaptive tick, decision pipeline, pause, abandonment, scoreboard), routes:
  `POST /api/partida {modo}`, `GET /api/partida/:id/sse`, `POST /api/partida/:id/tecla {dir 0-3}`,
  `POST /api/partida/:id/pausa {pausar}`, `POST /api/partida/:id/sair`, `GET /api/info`.
- `public/` — `index.html` (the cabinet: marquee, CRT screen, control panel and the side screens), `tron.css`
  (1982 arcade identity), `app.js` (layered canvas: grid, glow, core, interpolated bikes, particles;
  probability HUD; panels; keyboard, swipe and D-pad).
- `public/fonts/` — `tilt-neon-latin-400.woff2` (marquee and titles) and `share-tech-mono-latin-400.woff2` (texts and
  readouts), served by the app itself.

## Deploy
- Node 22, zero dependencies. `PORT=4114`, `JEV_GATEWAY_URL` (default `http://127.0.0.1:8787`), `DATA_DIR` (default
  `apps/tron/data-runtime/`, gitignored) with `placar.json` (scoreboard of the day, São Paulo timezone).
- SSE: the proxy must keep the connection open and unbuffered (the kit already sends `X-Accel-Buffering: no`; in nginx use
  `proxy_buffering off` and `proxy_read_timeout` ≥ 5 min).
- Matches live in memory: restarting the process ends matches in progress.

## Known limitations
- The game's pace depends on Jev's latency (≈2 cells/s measuring from Brazil). With high latency the tick rises to 700 ms.
- Jev decides with the previous step's state (like any player with reaction time): a sudden human turn on the same
  step can cause a head-on crash.
- The scoreboard of the day and matches are per server; there is no player ranking.

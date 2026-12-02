# Autonomous Car

> **In Kit Jev:** this app runs on your Hostinger VPS, at `https://jev-carro.<your domain>`, behind the kit login. To change anything, edit the files in this folder and run `node kit/jev-kit.mjs publicar`. To take the app to another project: `node kit/jev-kit.mjs exportar carro`.


Jev is the brain of an autonomous car. A top-down 2D simulator (canvas, 60 fps) shows a one-way avenue with 2 lanes
at night: 2 traffic lights with a crossing and cross traffic, crosswalks, roadworks in one lane, a school
zone at 30 km/h and slower cars. Every ~0.35 s the car sends its sensors to Jev, which decides **what to do
now** — accelerate, hold, brake gently, brake hard, change left or change right — and **why**. The
audience can drop cones on the road with one click, call a pedestrian or place a slow car ahead and watch Jev
react live.

## Why this is a smart use of Jev
- **Real real-time**: typed decision in ~350 ms (p50, measured from Brazil) and 3 questions in a single call. A
  text-generating LLM would take seconds per decision — here it is ~150 decisions per minute, and the car moves while it decides.
- **Jev really drives**: the low-level controller only executes the command (smooth acceleration/braking curve and smooth
  lane change). Without a Jev decision, the car does not move; if decisions stop arriving for 1.6 s, it brakes for
  safety. The deterministic emergency brake (time to collision < 0.7 s) is a safety net **counted on
  screen** ("Emergency brake · target 0") — in the tests it stayed at 0.
- **Probabilities in sight**: on the dashboard, the 6 actions are indicator lights with Jev's % (the chosen one lights up),
  the danger meter shows the continuous 0–3 score with a needle and the trip computer lists the 3 most likely reasons.
  The "Jev's decisions · last 12 s" tape at the bottom of the center screen shows each decision colored by action and with height =
  certainty.
- **Toy cost**: US$ 0.000052 per decision (~1,200 input tokens) → ~US$ 0.008 per minute of driving;
  1 million decisions ≈ US$ 52.
- Every text that appears (the "thought" bubble next to the car, the trip log) is written by our code from
  Jev's choice. Jev chooses, scores and estimates — it writes nothing.

## How it works
```
browser (sim.js 120 Hz + render.js 60 fps)          server (server.mjs + politica.mjs)        gateway → Jev
  sensors (numbers/enums only) ── POST /api/decidir ──▶ validates, builds the state in plain language and ──▶ 1 call,
  applies action ◀──────────── action, reason, danger, probs ◀── the 3 questions (dynamic criteria) ◀─ 3 answers
```
- **Pipeline**: requests the next decision as soon as the previous one arrives (minimum 0.33 s between requests). Physics does not wait.
- **Sensors** (compensated for latency: the speed sent is the one predicted for when the decision arrives): speed
  and limit (and the next limit, in the school zone), current lane and maneuver in progress with its purpose (overtake,
  dodge, return), vehicle ahead in the lane (distance, speed, whether it is slow for the road, seconds until touching),
  pedestrian crossing or waiting (distance), obstacle in the lane (distance, seconds until reaching it), next
  traffic light (distance to the stop line, color, how long it has been, and whether it is possible to stop before it with comfortable braking),
  neighboring lanes (exists? car beside? free to enter and continue? car ahead/behind, obstacle).
- **The browser never sends text to Jev**: only numbers and enumerations, validated and bounded in `politica.mjs`; the
  plain-language state is built on the server (the route cannot be used as a generic Jev proxy).
- **Action mask** (as in a real system): lane-change options only enter the question when the lane exists,
  there is no car beside, there is no change in progress, the car is moving (or stopped behind an obstacle) and the change has a
  purpose (the destination lane is free or mine is blocked) — this avoids the zig-zag of returning behind
  a slow car. Among the valid options, Jev is the one choosing; unavailable ones appear struck through in the panel.
- **Controller**: `acelerar` = +2.5 m/s²; `manter` = 0; `frear_suave` = eases off (−0.4 m/s²) while the target is far
  and follows the exact deceleration to stop at the right point (stop line, crosswalk, 8 m before the cone) or
  match the speed of the car ahead, up to 3.6 m/s²; `frear_forte` = 4 to 8 m/s²; lane changes over
  14–32 m (cubic smoothing) with a safety check (if the lane becomes occupied between request and execution, the change is
  vetoed and counted in the trip computer).

## Questions sent (one call per decision — see `politica.mjs`)
| id | type | options / levels |
|---|---|---|
| `acao` | choice | `acelerar` · `manter` · `frear_suave` · `frear_forte` · `mudar_para_esquerda` · `mudar_para_direita` (the last two only when possible). Instruction with the rules: obey lights and limits, stop for pedestrians (they cross all lanes), keep right and use the left only to overtake/dodge. Each option has a descriptive criterion (e.g. `manter` includes "the light turned yellow so close that there is no longer time to stop safely"). |
| `motivo` | choice | `pista_livre` · `carro_lento_a_frente` · `semaforo_vermelho` · `semaforo_amarelo` · `pedestre` · `obstaculo` · `limite_de_velocidade` → becomes the "thought" in the bubble next to the car ("Red light → brake gently") |
| `perigo` | score | 0 safe · 1 attention · 2 risk · 3 imminent danger (continuous) |

## Measured (2026-09-23, from Brazil, via the gateway)
- **Latency per decision**: p50 346 ms, p90 447 ms (3,156 calls, 0 errors). Round trip in the browser ≈ +15 ms.
- **Pace**: 140–165 decisions per minute (≈ 2.6/s).
- **Cost**: US$ 0.000052 per decision; **≈ US$ 0.0082 per minute of simulation**; a 3-min session ≈ US$ 0.025.
- **Policy quality** (`node apps/carro/test/cenarios.mjs`): 47/47 canonical situations with the expected action and reason
  (red/yellow light, point of no return on yellow, queue at the light, pedestrian crossing/waiting,
  cones, roadworks, slow car with and without a free lane, overtaking, returning to the right, school zone…).
- **E2E, 40 s of driving** (5 runs): 322–347 m, 0 collisions, 1 stop at red, cone dodged, 0 emergency brake
  interventions, 0 red-light runs; on the full route (~630 m, ~185 decisions) also 0 near misses.
- **Performance**: `draw()` costs ~1.3 ms of JS per frame; with a GPU, ~120 fps at 1996×1628 px (DPR 2).

## 60 s video script
1. **0–5 s** — Page open: the "Jev is the driver" card on the windshield. Press the round **Start** button
   (the topbar shows the latency of each decision).
2. **5–22 s** — The car pulls away ("Clear road → accelerate" in the bubble next to the car). The light turns yellow at ~60 m:
   "Yellow light → brake gently"; the planned path turns amber until the "STOP POINT". It stops at red, pedestrians
   cross, the cross-street traffic passes. The light opens: "Light opened → accelerate". Show the center screen of the
   dashboard: *BRAKE GENTLY · reason: red light · 98% certainty*, with the "Brake gently" indicator lit.
3. **22–32 s** — **Click on the road** about 40 m ahead of the car (or the **Cone** key in the console, key C): "Obstacle
   in the lane → dodge to the left", the "Left" indicator blinks, "Dodged the cone" appears in the trip log and it
   returns to the right.
4. **32–42 s** — **Slow car** (key L): Jev overtakes on the left ("Overtook the slow car").
5. **42–50 s** — **Pedestrian** (key P): Jev brakes and waits ("Pedestrian crossing → wait"). The "Jev's decisions" tape at
   the bottom of the center screen turns amber.
6. **50–60 s** — Open **See what Jev sees** (the magnifier in the topbar): the car freezes and you can show, in the *State* tab,
   the sensors Jev read and, in *Questions*/*Answers*, the 3 questions and the probabilities. Close it (Esc) and Jev goes back
   to driving. End on the trip computer: 0 collisions and emergency brake 0 under "01 Route", ~150 decisions/min for
   ~US$ 0.008/min under "02 Jev consumption".

Shortcuts: **Space** pause/resume · **C** cone · **P** pedestrian · **L** slow car · **1/2** speed.

## Controls and cost protections
- Console start button (the same round button starts, pauses and resumes), 1×/2× (at 2× physics doubles; decisions
  continue every ~0.35 s of real time) and the route restart button (circular arrow).
- Automatic pause when the tab is hidden (resumes by itself when it reappears), while the inspector is open and after 3 min running
  (continue button). `?maxrun=N` can only shorten that time (used in the test).
- Limits: 240 decisions/min per IP on the route, 2,400 decisions/hour per IP (`CARRO_DECISOES_POR_HORA`), max 6 cones,
  3 pedestrians called and 3 slow cars at the same time; a cone cannot land too close to the car (no driver would
  react) nor in the middle of the crossing. Budget exhausted (`budget_exhausted`) and rate limit (`rate_limited`) become
  on-screen messages; without a Jev answer, the car brakes for safety.

## Files
- `server.mjs` — routes `POST /api/decidir` (one Jev call), `GET /api/stats` (km and demo decisions),
  `GET /api/politica` (criteria, read-only). Writes statistics to `DATA_DIR` (default `data-runtime/`).
- `politica.mjs` — sensor validation, plain-language state, questions and action mask.
- `public/sim.js` — world, physics, IDM of ordinary cars, pedestrians, traffic lights, sensors, emergency brake, scoreboard.
- `public/render.js` — city at night in 2.5D, camera following the car, perception boxes, minimap.
- `public/app.js` — decision pipeline, dashboard, controls, pauses; `window.__carro` exposes read hooks for the test.
- `public/index.html` + `public/carro.css` — the cockpit (windshield, cluster with speedometer, center screen and danger meter,
  trip computer and console); `public/fonts/` — Saira Condensed and Chivo Mono, served by the app itself.

## Deploy
- Node 22, zero dependencies. `PORT` (default 4103), `JEV_GATEWAY_URL` (default `http://127.0.0.1:8787`),
  `DATA_DIR` (default `apps/carro/data-runtime`, must be writable), `CARRO_DECISOES_POR_HORA` (default 2400).
- The per-IP limit uses `X-Forwarded-For`: the reverse proxy must forward the visitor's real IP.
- Spending is continuous while someone drives (~US$ 0.008/min per visitor): the per-app daily cap in the gateway is the
  final protection (screen "the demo budget for today is over").

## Known limitations
- Physics is kinematic (no skidding) and the city is a fixed closed circuit; ordinary cars follow the intelligent driver
  model (IDM) and only change lanes to dodge obstacles.
- The first traffic light was calibrated to close as the car approaches at the start (the video always shows a
  stop at red); after that the cycles are fixed.
- With ~0.35–0.7 s between sensor and action, Jev sometimes decides with low certainty in the middle of a lane change (oscillating
  between accelerating and holding); this shows up honestly in the bars.
- At 2×, Jev decides half as often per second of simulation — you can see more abrupt braking.
- Pedestrians and cones are drawn larger than life so they stay visible in the aerial camera.

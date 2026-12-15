# Escape Room — Dr. Maestro's Laboratory

> **In Kit Jev:** this app runs on your Hostinger VPS, at `https://jev-escape.<your domain>`, behind the kit login. To change anything, edit the files in this folder and run `node kit/jev-kit.mjs publicar`. To take the app to another project: `node kit/jev-kit.mjs exportar escape`.


A text adventure that understands **anything you type** — slang, typos, emoji, English — and
**never breaks the game's rules**. You wake up locked inside the laboratory of an absent-minded scientist who went out to buy bread:
3 rooms (office → laboratory → exit), inventory, an assistant robot (**Bip**) that reacts to your tone, hints,
a timer and the ranking of the day.

At every command, Jev receives the scene and the **list of actions valid at that moment** and picks one of them in ~350 ms.
The whole story (texts, Bip's lines, jokes) was written by hand in the game; the model only decides.

## Why this is a smart use of Jev
- **NLU without hallucination**: a text game's parser is exactly a *typed choice* problem. "pull that drawer there",
  "open the drawer please" and "let's see that drawer lol" all become `abrir_gaveta`. The player **never** gets something the
  game does not allow — Jev can only return one of the labels in the list.
- **Dynamic list**: the action list changes with the state (items appear, doors open, `pedir_desculpas_bip` exists only while
  Bip is sulking). Jev's X-Ray shows the list on a punched card and underlines newly released actions in red.
- **4 questions in one call, same latency as 1**: action (`choice`), tone (`choice`), absurd type (`choice`) and target
  object (`choice`). Tone has real consequences (rudeness makes Bip sulk and he hides the password); absurd + object choose
  specific funny responses ("You kick the safe. The safe doesn't even move. Your big toe, on the other hand, sends its regards.").
- **It knows when it doesn't know**: if the action's confidence falls below 55%, the game asks "Did you mean: A or B?" with the two
  most likely options (clickable, no new call). E.g. "wiggle it" → open the drawer (35%) × look at the desk (12%).
- **Honest context**: the `state` carries the scene, the inventory, the last 3 moves (to understand "take it") and the clues the
  player *has already discovered* — which is why typing just "popcorn" after Bip reveals the password becomes `usar_terminal` (100%).
- **Negligible cost**: ~1,770 tokens per command ≈ **US$ 0.000074**; a whole run (~20 commands) ≈ **US$ 0.0015**.

## Questions sent (one call per command — see `game.mjs → montarChamada`)
| id | type | criteria |
|---|---|---|
| `acao` | choice | the valid actions **now** (9 to 15), each with a description of the intent. E.g. at the start: `examinar_mesa`, `abrir_gaveta`, `examinar_caneca`, `ler_quadro`, `examinar_retrato`, `examinar_relogio`, `usar_cofre`, `usar_porta_lab`, `olhar_ao_redor`, `ver_inventario`, `pedir_dica`, `acao_impossivel`. They appear with the state: `pegar_chavinha`, `pegar_cartao`, `ir_laboratorio`, `falar_com_bip`, `pedir_desculpas_bip`, `dar_chip_bip`, `abrir_caixinha`, `pegar_chip`, `usar_terminal`, `ler_terminal`, `ir_saida`, `usar_teclado_saida`, `examinar_item`… |
| `tom` | choice | `educado`, `neutro`, `rude`, `engracado` <!-- i18n-exempt: public API field and enum values retained for compatibility --> |
| `absurdo` | choice | `violencia`, `magia`, `comer_beber`, `fora_do_jogo`, `trapaca`, `festa`, `desistir`, `sem_sentido`, `nada_disso` |
| `objeto` | choice | objects visible in the room + inventory items + `nenhum` |

One more call, only at the end: the ranking nickname goes through a `noul` ("does it contain profanity, offense, hate, sexual content or
advertising?"); ≥ 0.6 becomes "Anonymous fugitive".

Engine rules (code, not model): `acao` with confidence < 0.55 → "Did you mean…?" with the 2 best options (≥ 8%);
tone only counts with probability ≥ 0.5 (extra narrator/Bip reactions with ≥ 0.75). Codes (3-1-4, 4-2-7, "four two
seven", "π") and the password are read from the text by ordinary code after Jev chose the action — Jev does not extract text.

## Solution (spoiler)
Office: drawer → key; painting ("SAFE = the hour when time stopped") + clock (3:14) → safe `314` → card →
door. Laboratory: shelf → little box (key) → chip → put it in Bip → password `pipoca` → terminal (shows `4-2-7`) →
exit. Exit: keypad `427`.

## Measured (2026-09-23, local gateway → OpenRouter, from Brazil)
- Latency per command (gateway): **p50 358 ms, p90 451 ms** (188 app calls); e2e run: average 381 ms, p50 349 ms.
- Cost per command: **US$ 0.000074** (≈1,770 input tokens, 4 questions). Full e2e run (23 calls): **US$ 0.0017**.
- Final e2e: **94 checks, 0 failures, 0 console errors** (~63 s).
- Accuracy in the e2e: 22/22 informal phrases became the expected action ("take a look at the desk", "pull that drawer
  there", "grab the key", "bip, help me please", "shove this chip into the robot", "popcorn", "look around", "type 4-2-7 on the keypad"…);
  "asdfgh qwerty zxcv" → `acao_impossivel` + `sem_sentido`; "bip, hurry up, you tin can!" → tone `rude` 98%.

## 60 s video script
1. (0–5 s) Page open on the diary's leather cover: "Dr. Maestro's Laboratory", "Escape before he comes back", the three
   steps and the brass button **Start the escape**. Click it: the office engraving lands on the open diary and the first
   page writes itself.
2. (5–15 s) In the typewriter's brass bar, type **"take a look at the desk"**: in the **Jev X-Ray** (the
   brass decoder on the right), the needle rises, the tape prints `examinar_mesa` and the display shows the certainty. Type
   **"wiggle it"** (before opening the drawer): the needle sits in the red doubt zone and the diary asks "Did you
   mean:" with **open the drawer** and **look at the desk** (Jev knows when it doesn't know). Click **open the drawer** → the drawer
   opens in the engraving, with no new Jev call.
3. (15–22 s) Click the note **"keep this key in your pocket 🔑"** → the key appears under "In your pockets". Type
   **"kick the safe 🦶"** → funny response; the tape shows `acao_impossivel` and the tags "absurd: violence" and
   "target: safe".
4. (22–32 s) Move fast: "read the painting", "what time does the clock show?", "type 3-1-4 into the safe", "take the card",
   "swipe the card on the door" → the engraving becomes Plate II (laboratory) and the map marks "Laboratory · you".
5. (32–42 s) Type **"bip, hurry up, you tin can!"** → on the tone annunciator, the flag drops to "rude" (~99%) and Bip
   turns his back ("HMPF!"). Type **"my bad, Bip, sorry 🙏"** → he forgives you; on the punched card,
   `pedir_desculpas_bip` existed only at that moment.
6. (42–55 s) "look at the shelf", "open the little box with the key", "take the chip", "put the chip in bip" → Bip remembers the password;
   type just **"popcorn"** → terminal unlocked; "let's go to the exit!", **"type 4-2-7 on the keypad"** → the door opens with sunlight,
   a flash and confetti of paper and gold leaf.
7. (55–60 s) The escape certificate (the last two pages of the diary): wax seal, "You escaped!", your title based on your
   tone, time, commands, "understood first time", average latency and **run cost (~US$ 0.0015)**; click
   **See what Jev saw** to show the action list and the raw probabilities.

## Running and testing
```bash
cd "."
PORT=4109 node apps/escape/server.mjs          # Jev gateway at http://127.0.0.1:8787
node apps/escape/test/engine.test.mjs          # engine without Jev (rules, texts, code parsing)
```
Captures: `test/shots/01-inicio.png`, `02-escritorio.png`, `03-duvida.png`, `04-laboratorio.png`, `05-saida.png`, <!-- i18n-exempt: existing screenshot filenames -->
`06-fuga.png`, `07-final.png`, `mobile.png`.

## Files
- `game.mjs` — engine: rooms, items, dynamic action list, texts, hints, Bip's lines per tone, absurd responses.
- `server.mjs` — routes (`/api/novo`, `/api/estado`, `/api/comando`, `/api/escolher`, `/api/ranking`, `/api/info`), sessions in <!-- i18n-exempt: existing API route names -->
  memory (TTL 2 h, max 5,000, 1 command at a time per run, max 300 commands), ranking/statistics in `DATA_DIR`.
- `public/` — `index.html` (the Victorian cabinet: bound diary with the room engraving, "In your pockets", "Map",
  notes "Phrases to try", "Escape diary", typewriter brass bar, the "Jev X-Ray" as a
  brass decoder, cover and escape certificate), `escape.css` (walnut, brass and parchment; textures in inline SVG),
  `scene.js` (SVG illustrations of the 3 rooms with states; the page overlays a brass-toned engraving filter),
  `app.js` (typewriter diary, X-Ray, pockets, map, notes, "Did you mean", certificate and ranking).
- `public/fonts/` — IM Fell English 400 and italic (titles), EB Garamond variable and italic (text) and Special Elite
  (typewriter and decoder tape): 5 `.woff2` files, Latin subset from Fontsource, served by the
  app itself.

## Deploy
- Node 22, zero dependencies. `PORT=4109`, `JEV_GATEWAY_URL` (default `http://127.0.0.1:8787`),
  `DATA_DIR` (default `apps/escape/data-runtime/`, gitignored) for `ranking.json` and `stats.json`.
- Sessions stay in memory: restarting the process wipes runs in progress (the browser gets "run expired" and starts over).
- Per-IP limits: 45 commands/min, 20 new runs/min, 10 ranking submissions/min.

## Known limitations
- A short adventure (3 rooms, ~15 steps); no saves across servers (process memory).
- Commands up to 200 characters. Compound sentences ("open the drawer and take the key") execute only the main action.
- Very vague phrases ("open") may land in "Did you mean…?" or a reasonable choice, depending on context.
- The ranking is for the day (São Paulo timezone), top 50, and lives on the server disk. <!-- i18n-exempt: São Paulo is a proper place name -->

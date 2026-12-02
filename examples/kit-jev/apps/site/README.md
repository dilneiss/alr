# Site That Reads Intentions (generic version)

> **In Kit Jev:** this app runs on your Hostinger VPS, at `https://jev-site.<your domain>`, behind the kit login. To change anything, edit the files in this folder and run `node kit/jev-kit.mjs publicar`. To take the app to another project: `node kit/jev-kit.mjs exportar site`.


A long sales page shows everything to everyone, in the same order. This one starts with **almost everything closed**: every
section of the business is a **door** with a button to open it, and the items inside also open (path → step →
subitems; card → description; question → answer). Every opening is a strong signal of what the person wants, and the page
assembles itself for them, in front of them, saying why:

- the next door gets the cyan→violet light and the badge «For you · because you opened X and Y · 48%»;
- the closed doors below the fold reorder, and the matching items rise in the open list («✦ For you»);
- «Your path» appears, the fixed button changes its text and the question of the moment gets the official FAQ answer;
- anyone leaving sees a summary of what they opened, with the real price and terms.

All content comes from `public/dados/site.json`. In this package it describes a **fictional example business**:
**Casa Grão** (a specialty coffee shop with a subscription club), with 10 sections, 39 list items and 5 visitor simulations.
The description of where it came from is in `dev/descricao.txt`.

## Why this is a good use of Jev

At every signal that matters, the server makes **one** call to Jev with 7 to 9 questions. Jev only chooses among real
items of `site.json`; every text on screen comes from the JSON or from the code's sentence templates, so the page never invents a
price, a promise or a testimonial. This is only viable with a fast, cheap decision model: the page reacts to every click,
several times a minute. A text LLM would take seconds, cost dozens of times more and could invent a sales promise.

## The questions (1 call per signal, `POST /api/decidir`)

| id | type | what it decides | options |
|---|---|---|---|
| `perfil` | choice | who the visitor is | `jev.perfis` from `site.json` + «undefined» |
| `interesse` | choice | what they want most right now | `jev.interesses` |
| `proxima` | choice | the next **closed** section worth opening | only sections still closed + «none» (disappears once everything is open) |
| `destaque` | choice | the item to show first in the open list | the items of the list on screen (only when there is one) |
| `objecao` | choice | the question of the moment | `jev.objecoes` (each tied to a real FAQ question) + «none» |
| `acao` | choice | what the page does now | nenhuma, guiar, destacar_item, responder_objecao, montar_trilha, mostrar_prova (only with testimonials), convidar, segurar_saida |
| `trilha` | choice | where to start | the paths of the `trilhas`-type section |
| `depoimento` | choice | the testimonial closest to the visitor | the testimonials (only if the section exists) |
| `prob_entrar` | noul | chance of converting on this visit | yes / no |

The browser sends only a behavior summary (what was opened, for how long, searches, FAQ, price, scroll, exit);
the server validates every field (`limpar`) before assembling the state. The criteria of each option are the
personalization policy and live in `site.json`.

**Measured on 2026-09-24** (generic version, two test businesses, 103 real calls): 7.9 questions per call,
p50 of 362 ms and p90 of 545 ms, ~3,300 input tokens and **US$ 0.00014 per call**; a whole simulation costs
~US$ 0.002.

## How to run

```bash
# Jev gateway up on :8787 (see the root README)
JEV_GATEWAY_URL=http://127.0.0.1:8787 PORT=4115 node apps/site/server.mjs
# open http://127.0.0.1:4115/  ·  ▶ «Simular visitante» (or ?sim=<id>) runs a ghost visitor against the real Jev
```

Simulations of this example (`?sim=<id>`): `iniciante` (🌱 Starting in specialty coffee), `metodos` (⚗️ Pour-over fan), `preco` (💸 Watching the price), `saindo` (🚪 Leaving), `rotina` (☕ Coffee every day at home).

## Changing the business

- `public/dados/site.json`: all the page text, the Jev policy (profiles, interests, objections, criteria) and the
  simulations. The server reads the file at startup: restart the app after changing it.
- `public/tema.css`: the palette and the fonts (color tokens, `--f-tit` and `--f-txt`); the font files live in
  `public/fonts/titulos.woff2` and `public/fonts/texto.woff2`. `app.css` has no colors or fonts of its own.
- `dev/descricao.txt`: the business description. `python3 apps/site/dev/validar_site.py` checks `site.json` against the
  schema, the minimums and the description (numbers, names, prices and links must be in it) and exits with 1 on error.
- `dev/exemplo/`: the reference pair (`descricao.txt` + `site.json`) of the example business.
- The **"Prompts (for people who do not code)"** folder, next to this package, holds the prompt that builds this same site for
  another business from a free-text description: Claude Code writes the `site.json`, picks the palette and the
  fonts and publishes it.

## Files

```
server.mjs              reads site.json, validates the signals (limpar), assembles the state and the questions; /api/config, /api/decidir, /api/stats
public/index.html       page skeleton (topbar, doors, Jev rail, dialogs, X-Ray, simulations)
public/app.js           entry point: loads site.json and /api/config and builds the page, the Jev layer and the simulations
public/core.js          visit state, utilities, escaped HTML, events, icons
public/sinais.js        the tracker: events and measurements that become the summary sent to the server
public/pagina.js        the doors and content per section type, lists with search and filters, demo form
public/jev.js           decision loop and the adaptations (recommended door, «For you», Your path, question, exit, X-Ray)
public/sims.js          simulations: ghost cursor with real events, following the steps in site.json
public/app.css          styles (no color or font: the tokens come from tema.css)
public/tema.css, public/fonts/, public/dados/site.json    the example business
dev/validar_site.py, dev/descricao.txt, dev/exemplo/      content checking
```

## Known limitations

- Payment (or contact) is a **demonstration**: nothing is charged or sent.
- Jev is probabilistic: two identical visits may get slightly different adaptations; the X-Ray shows the
  probability of each decision.
- Without real testimonials in the description, the section becomes «Testimonial examples», with a badge on every card.

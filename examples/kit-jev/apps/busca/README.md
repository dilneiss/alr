# Search That Understands

> **In Kit Jev:** this app runs on your Hostinger VPS, at `https://jev-busca.<your domain>`, behind the kit login. To change anything, edit the files in this folder and run `node kit/jev-kit.mjs publicar`. To take the app to another project: `node kit/jev-kit.mjs exportar busca`.


Store search that understands what you mean. At every typing pause, Jev gives a relevance score to
**each of the 120 products** in the catalog and reorders everything — side by side with the traditional keyword search, which
fails on phrases like "gift for my mom who loves gardening under 150 reais".

On screen, styled like a 1970s department store catalog: on the cover, the search bar, 8 example searches
(1 click) and the **"Jev understood"** coupon (Intent: Gift · Department: Garden · Recipient: For mom ·
Budget: Up to R$ 150), with the **Jev Receipt** underneath; the **index page** of the catalog (120 little squares per
department that take on the color of the level Jev gave, with the top 5 circled in pen and numbered); and the two
counters: "Counter 1 · Keyword search" × "Counter 2 · Search with Jev". Each Jev result carries a price
tag with the level and shows where it would appear in the ordinary search ("not shown" is the most common); each result
of the ordinary search gets a tag with Jev's verdict ("✕ Jev: irrelevant"). On mobile, the counters and the index become
the tabs "With Jev", "Keyword" and "Catalog".

## Why this is a smart use of Jev
- **The whole catalog, not the first 10**: 120 `score` questions in one round, in 5 parallel calls of 24
  products. There is no keyword pre-filter: the ultra-tough chew toy (15th in the ordinary search) becomes the 1st for
  "my dog destroys every toy", and the plush toy with a squeaker (3rd in the ordinary search) drops to "maybe".
- **Typed understanding**: a separate call with 5 `choice` questions (intent, department, for whom, occasion, budget range)
  fills the lines of the "Jev understood" coupon. It works with slang ("without spending much" → cheap), English
  and emoji. The exact budget value is read by code (`orcamento.mjs`: "about a hundred bucks" becomes "About R$ 100", capped
  at R$ 110); Jev chooses the range only when the text does not carry a value.
- **It can say "we don't have it"**: if no score goes above "maybe", the page says nothing in the catalog fits, instead of
  pushing anything ("plane ticket to Paris", "🔥🔥🔥").
- **Honest division of labor**: Jev does not do arithmetic, so the **exact value** of the budget is read from the text by code
  (`orcamento.mjs`: "up to 150 reais", "at most R$ 80", "one hundred and fifty", "between 100 and 200", "2k") and products
  above it drop to the end (notice "They also fit, but cost more than R$ 150.00: …" at the foot of Counter 2). When the text
  falls outside those patterns, the range chosen by Jev applies. Every text on screen is ours; Jev only scores and chooses.
- **Cheap and fast**: ~US$ 0.0009 and ~0.6 s for a full catalog search → 1 million searches ≈ US$ 900.

## Questions sent (see `server.mjs`)
**Relevance — 120 `score` questions, one per product** (5 batches of 24; the `state` carries the customer's phrase and the 24
product lines in the format `name — description | R$ price | department | for: audience`):

| id | type | instruction | criteria (0 → 3) |
|---|---|---|---|
| `p001`…`p120` | score | "How well does product pXXX serve the customer's request?" | Irrelevant: unrelated to what the person asked for · Maybe: somewhat related, but does not truly solve the request · Good option: serves the request well · Perfect: exactly what the person is looking for, for the right person and situation |

Level shown on the price tag = rounded score; the percentage under it is the probability of that level.

**Understanding — 1 call, 5 `choice` questions:**

| id | options |
|---|---|
| `intencao` | presente, uso_proprio, reposicao, pesquisa |
| `categoria` | casa, jardim, cozinha, eletronicos, esporte, camping, moda, beleza, pet, brinquedos, livros, papelaria, bem_estar, varias |
| `para_quem` | mae, pai, avos, parceiro, crianca, bebe, adolescente, amigo, pet, eu_mesmo, familia, nao_informado |
| `ocasiao` | aniversario, dia_das_maes, dia_dos_pais, natal, amigo_secreto, dia_dos_namorados, dia_das_criancas, viagem, nenhuma |
| `orcamento` | sem_limite, barato, ate_50, ate_100, ate_150, ate_200, ate_300, ate_500, ate_1000, premium |

Intent and department always appear on the coupon; recipient and occasion only with probability ≥ 0.5; the budget range
chosen by Jev only with ≥ 0.6 (and only when the code has not read a value from the text).

## How the format was chosen (measured on 2026-09-23)
- **Batch size**: 20, 30, 40 and 60 products per call give the same top-5 on the 4 test searches; mean score error
  against 1 product per call = 0.09–0.20 (scale 0–3). It settled on 24 because each call fits entirely in the inspector.
- **`score` × `noul`**: `noul` costs half (~US$ 0.00043), but it compresses the top (0.55–0.96) and loses the 4 levels that the
  screen shows. It stayed `score`.
- The keyword search (`public/keyword.js`) is honest: accent-insensitive, stop words removed, plurals reduced, prefix
  matching while typing, field weights (name > department > audience/description) with IDF and real synonyms
  (dog = hound, camp = camping, cell phone = smartphone…). It does not know that someone who loves gardening buys garden things.

## Measured latency and cost
| action | calls | questions | input tokens | cost | latency |
|---|---|---|---|---|---|
| one search (whole catalog + understanding) | 6 in parallel | 125 | ~21,500 | **US$ 0.00091** | **540–1,070 ms** on the server (typically ~600 ms); click → screen 570–1,110 ms |
| understanding only | 1 | 5 | ~1,480 | US$ 0.000062 | 470–640 ms |
| repeated search (30 min cache) | 0 | — | — | US$ 0 | 5–50 ms (the screen shows the original measurement) |

Per call at the gateway: p50 505 ms, p90 640 ms (514 calls, 0 errors). Total spend on development and tests for this
app: ~US$ 0.09. Two-layer cache: 30 min in the application (keeps the original measurement, which the screen shows) + gateway
cache (`cache: true`, 30 min); `?fresh=1` disables both.

E2E result (precision@5 against a hand-written answer key over `data/catalogo.json`):

| search | Jev | keyword |
|---|---|---|
| gift for my mom who loves gardening under 150 reais | 1.0 (all ≤ R$ 150) | 0.6 (4 results, one is "soaps") |
| camping with a child in the cold | 1.0 | 1.0 |
| my dog destroys every toy | 1.0 | 0.4 (plush toy in 3rd) |
| I have insomnia and wake up at any noise | 1.0 | 0.2 (1 result) |
| gift for a coffee lover | 3/3 coffee items on top | 0 results |

## 60 s video script
1. **0–5 s** — Landing screen: the catalog cover ("Search That Understands"), the search bar, the blank "Jev understood" coupon,
   the index page with the 120 products greyed out and the two empty counters.
2. **5–20 s** — Click **"🌱 Gardening mom, up to R$ 150"**. The index page blinks in mustard and lights the Garden row in
   tomato and mustard, with the top 5 circled in pen. The coupon fills in: "Intent … Gift ·
   Department … Garden · Recipient … For mom · Budget … Up to R$ 150". On Counter 1, the ordinary search finds 4 items
   (one of them the "Kit of 4 handmade soaps", with the tag "✕ Jev: irrelevant"); on Counter 2, the bell rings and the
   sticker says "11 good options", all up to R$ 150, with "Perfect" tags and several with "ordinary search: not shown".
   Show the Jev Receipt: "120 products evaluated in ~600 ms · 6 parallel calls · 125 questions · cost
   US$ 0.0009".
3. **20–32 s** — Click **"🐶 Destructive dog"**: on Counter 1, the ordinary search puts the plush toy with a squeaker in 3rd; on
   Counter 2, Jev puts the nylon chew toy in 1st ("ordinary search: 15th").
4. **32–44 s** — Erase and type slowly **"I have insomnia and wake up at any noise"**: Counter 1 changes at every letter
   and finds 1 product; Counter 2 updates at the pauses (white noise, earplugs, the book "Deep Sleep", noise-cancelling
   headphones…).
5. **44–52 s** — Click **"☕ In English"**: Counter 1 shows "0 results"; Counter 2 finds coffee beans, a moka pot and
   a grinder.
6. **52–60 s** — Click **"See what Jev sees"** (the button with the eye icon in the top bar): the 6 real calls,
   the 125 questions and the probabilities.

## Known limitations
- Fixed demonstration catalog (120 products in `data/catalogo.json`), with emoji instead of photos.
- Jev judges each product by its line of text (name, description, price, department, audience); it does not know stock,
  reviews or shipping.
- Budget: the code understands values in reais ("up to", "at most", "less than", "between X and Y", numbers spelled out,
  "2k"); "under $30" is read as R$ 30; a minimum price ("above 500") does not become a filter — only Jev's score remains.
- Automatic search after a 550 ms pause and with 3+ letters (Enter searches with 2+); maximum 300 characters.
- In-memory cache for 30 min per normalized phrase (reset on restart). Limit of 60 searches/min per IP
  (each search = 6 gateway calls). If one of the 6 calls fails, the search shows the evaluated products and warns
  how many were left unscored (a partial result does not enter the cache).

## Running and testing
```bash
cd "."
PORT=4111 node apps/busca/server.mjs        # Node 22, no npm dependencies
```
Environment variables: `PORT` (default 4111), `JEV_GATEWAY_URL` (default `http://127.0.0.1:8787`), `DATA_DIR`
(default `apps/busca/data-runtime/`; holds only the `stats.json` counter). The reverse proxy must forward
`X-Forwarded-For` (per-IP limit). Files: `server.mjs` (routes and questions),
`orcamento.mjs` (budget parsing), `public/keyword.js` (ordinary search), `public/app.js` (interface),
`data/catalogo.json` (seed catalog).

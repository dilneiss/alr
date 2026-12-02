# Studio by Voice

> **In Kit Jev:** this app runs on your Hostinger VPS, at `https://jev-estudio.<your domain>`, behind the kit login. To change anything, edit the files in this folder and run `node kit/jev-kit.mjs publicar`. To take the app to another project: `node kit/jev-kit.mjs exportar estudio`. Here, the text is written by a cloud model (Gemini 2.5 Flash-Lite through OpenRouter, via the gateway) instead of the local model mentioned below; the server-side Whisper transcription is turned off.


**"Talk about your business and watch everything come to life."** The person speaks (or simulates speech, or types) and **5 assets assemble at the
same time, changing while they speak**:

1. **Website** — a real landing page (hero, sections, CTA, footer), scrollable and responsive, which can be **enlarged** and **downloaded** as a single HTML file;
2. **Visual identity** — logo in 10 styles, a 5-color palette and a font pair;
3. **3 Instagram carousels, 6 slides each** — different roles and formats (presentation, sales, relationship) in a series
   visual style (editorial, impact, minimalist, collage, luxury or data), with caption and hashtags;
4. **Email marketing** — master template (type, subject, header, highlight and blocks chosen by Jev) and the
   **email signature** with the brand for personal emails; the email downloads as table HTML and the signature copies to Gmail;
5. **Display ads** — banner kit in the standard sizes (300×250, 728×90, 160×600, 320×50, 300×600, 970×250),
   animated, also shown applied on an example site and downloadable as a single HTML file.

At every speech pause (speech recognition partial), the transcript goes to the server, which fires **6 parallel
calls to Jev** — one per group, **89 typed questions** in total — and returns each group over SSE as soon as it
arrives. Each panel lights up when it receives its part; the tape at the top shows the 6 calls flying and arriving.

## Why this is a smart use of Jev

- **Jev is the art director, not decoration.** *Every* creative choice is a question with descriptive criteria and the speech
  in the `state`: 26 palettes described in words ("black, red and white with a rock attitude"), 13 described font pairs,
  **80 icons** described, 30 titles, 37 post hooks with gaps, 9 hero layouts, 16 sections, 13 CTAs, 26 slogans,
  6 tones of voice, 8 message templates… **There is no "word → choice" rule in the code.** The code only extracts *literals*
  (the name after "it's called / named / the name is" and the city from a list) and looks up the text of the option Jev chose.
- **It decides while the person speaks.** 89 decisions in ~0.5 s fit between two speech pauses. In the sentence "…rock and roll vibe…
  **but thinking about it, I want something more sophisticated, for couples**", palette, fonts, title, icon, CTA ("Book a table"),
  price range and email type change mid-sentence (the `state` says: "if the person changes their mind, the last thing they said wins").
- **Joint decisions through probabilities, not rules.** Format × hook of each post are combined by the product
  of probabilities across compatible pairs (no repeated format between carousels; the same for email type × subject and
  concept × title of the ads); the variants of the offer section
  (menu × services × plans) go to the most likely; density (score) defines how many approved sections are included.
- **Another version without a new call** (yellow key with the die): draws (temperature 1.25) only among options Jev considered good (≥ 5% and ≥ 8% of the
  1st), keeps segment/goal, and the notice shows "Jev's 2nd option, 47%". The X-Ray marks the drawn ones with the die icon.
- **Transparency:** the **X-Ray** drawer (green key) with the 89 decisions (question, choice, probability, runner-up, latency per group) and the
  kit inspector with the 6 real calls.
- **Division of labor with the local LLM:** Jev decides *structure, style and tone* in half a second and for fractions of a
  cent; the local model (blue key "Write texts with local AI") only rewrites 11 free texts **using Jev's decisions** as a briefing, streaming.
- **Cost:** ~US$ 0.001 per update (6 calls, 89 questions) → a ~10 s spoken sentence ≈ US$ 0.005 →
  a thousand studios ≈ US$ 5.

## Voice commands, locks and versions (2026-09-23, evening)
Once something has been created, the person can keep speaking **or ask to change one asset**. This works by voice,
simulated or typed into the "Adjust" field ("Apply" key):
- **Jev's router:** every finished sentence goes to `POST /api/rota`, which asks 2 questions: `tipo` and `alvo`.
  - `tipo`: descrever_negocio · comando_de_edicao · desfazer · fixar · outra.
  - `alvo`: logo · cores · fontes · slogan · site · posts · email · anuncios · tudo · nenhum.
  - Partials are also routed inside `/api/decidir`, in parallel with the 6 calls. If the speech is a command, that
    round's decisions are discarded, and the tape shows "command".
  - Command sentences **do not enter** the business description and appear highlighted in the transcript, on masking tape,
    with a target icon (command), undo icon or padlock (lock).
  - Test of 12 sentences: 30 of 30 fields right.
- **Command:** `POST /api/comando` asks again only the decisions of the requested asset, with the **keep** option in each
  one. So "change the logo to look like a brewery stamp" changes the style, the frame and the assembly, and keeps the
  icon. The result stays **🔒 locked**: describing the business further does not undo the request. A click on the lock's tape
  (the masking tape "🔒 logo ✕" stuck on the monitor) unlocks it. "Another version" respects the locks.
- **Undo and lock:** "go back to the previous colors" looks, among the saved versions, for the last palette different from the current one and
  applies it locked. "I liked it, keep it" locks the asset as it is.
- **Versions:** every finished speech, command, undo, another version, AI text and restore becomes a **version saved on
  the server**. The recipe has Jev's decisions, the swaps, the locks, the description and the texts. It lives in
  `DATA_DIR/projetos/<id>/vNNNN.json`, with the logo as SVG beside it.
  - Routes: `POST /api/projetos`, `GET /api/projetos[/:id]` and `POST|GET /api/projetos/:id/versoes[/:vid][/logo]`.
  - The **Versions** drawer (cream key, with the version count) shows the timeline with each version's logo and colors. You can go back to **Everything**,
    bring **only one asset** (logo, colors, fonts, site, carousels, email, ads), which comes back locked, and **download the site or the logo as SVG**
    from any version.
  - The `?projeto=<id>` link reopens the project. "New business" (next to "Simulate speech") starts another one. With something created, the microphone **continues**
    the project instead of wiping it.
  - The logo thumbnail is the only HTML that comes back from the server. The server refuses SVG with script, `foreignObject`,
    events (`on…=`) or external links, and serves the file with the `sandbox` and `nosniff` CSP. In the browser, the thumbnail
    still goes through a closed list of elements and attributes (`svgSeguro` in `app.mjs`) before entering the page.
  - With 3 or more locks in the same panel (only identity gets there), the tapes become a group on a single line, so as
    not to cover the logo.
- **Simulated speech "🎯 Ajustes por voz":**
  1. describes the burger place;
  2. "Now change the logo to something minimalist, just the name huge": the style becomes "name only", 🔒;
  3. "I liked this logo, keep it": 🔒;
  4. "Change the colors to something darker and more elegant": the palette becomes luxury, 🔒;
  5. "Actually, go back to the previous colors": ↩ goes back to the previous palette.

## v3 assets (2026-09-24): carousels, email marketing, ads and agency site
The business card and WhatsApp are gone. The request was "any template has to look like the work of a lot of effort".
- **Carousels** (`js/carrossel.mjs`, `js/carrossel-lam.mjs`, `css/carrossel.css`):
  - 3 carousels of 6 slides (1:1) in 13 formats, each with its own script, and 6 series styles that change the whole language: magazine
    editorial, impact poster, Swiss, collage, luxury and data.
  - Navigation by arrows, dots, keyboard and drag; automatic advance is in CSS.
  - Enlarged view: one kit per brand, with a phone, the 18 slides and Jev's decisions.
- **Email marketing** (`js/email.mjs`, `css/email.css`):
  - The master template shows 5 types, 4 headers, 5 highlights and 6 blocks in an email client, with notes on what Jev chose.
  - The signature has 5 layouts × 5 banners.
  - The green download key (in the monitor header) exports the email as table HTML (Mailchimp, RD Station, Brevo), without SVG or `data:`.
  - The yellow copy key copies the signature for pasting into Gmail.
- **Display ads** (`js/anuncios.mjs`, `css/anuncios.css`):
  - 6 IAB formats (300×250, 728×90, 160×600, 320×50, 300×600, 970×250), each with its own composition.
  - 6 styles × 6 color schemes × 6 badges × 4 CSS animations that respect "reduce motion".
  - Enlarged view with the banners on a news portal and the technical sheet at 100%.
  - The green download key exports the HTML5 kit as a single file.
- **Website** (`js/site.mjs`, `js/site-arte.mjs`):
  - The 9 heroes got their own compositions.
  - The gallery became an illustrated essay with 6 scenes.
  - The before and after shows the same scene greyed out and alive, with a curtain.
  - Numbered sections, dividers in the illustration style, a full footer and the brand name as text (no longer cropped).
- **Data coherence:**
  - the tenure years in the package numbers follow the time in business Jev decided;
  - the secondary hero button never repeats the main one;
  - the page declares the 20 font families (before, only 4 existed; on Windows the others fell back to the system font).

## Design v2 (2026-09-23, evening)
- **10 logo styles** (new `estilo` question, the 83rd decision): classic, name only, solid block, handcrafted stamp
  (worn ink made with SVG filters), luxury monogram, Bauhaus geometric, stacked poster, manuscript, app
  icon and organic (`public/js/logos.mjs`). Each one also draws the symbol used in avatar, menu, email and banners.
  - With the 9 examples, Jev chose: stamp for the burger place and the pizzeria, 95% monogram for the premium
    clinic, block for the B2B consultancy and the pet shop, manuscript for the kids' English school.
  - Commands: "Chanel-like" becomes a monogram and "bank app-like" becomes an app icon.
- **17 own font pairs** (OFL, `public/fonts/`, 644 KB, Latin subset only). The system fonts that
  only exist on the Mac are gone: Bodoni Moda, Jost, Archivo, Figtree, Nunito, Fraunces, Dancing Script, Zilla Slab, Cinzel,
  Courier Prime, Crimson Pro, Marcellus, Space Mono, Syne, Caveat, Righteous, plus the 4 that already existed. There are 4 new
  pairs: brutalist mono, 70s retro, expressive artistic and handwriting.
- **Supporting icons in the illustration:** the 2nd and 3rd place of the icon decision itself enter the hero scene of the site and
  of the posts, only with 2% or more. Examples: burger + flame + guitar in the rock burger place; drop + sparkle +
  stethoscope in the clinic. It is not a new question nor extra cost.
- Art direction inspired by the "taste" templates of [OpenDesign](https://github.com/nexu-io/open-design) (Apache-2.0).
  OpenDesign is made for agents that write code. Here Jev only chooses, so the rules became options and
  our own drawings, without copying real brands.

## Questions sent (89 per update, 6 parallel calls)

`state` of every call: `{ fala_da_pessoa, contexto }` — the context says it is a live voice transcript (may be
incomplete), what the decisions are for, and that the last thing the person said wins. Full criteria:
`public/lib/biblioteca.mjs`, `public/lib/icones.mjs` and `public/lib/perguntas.mjs`.

**🧠 Understanding** — 10 questions in one call

| id | type | decides | options (the full criterion of each is in the code) |
|---|---|---|---|
| `seg` | choice | Segment | Burger place, Pizzeria, Restaurant, Café, Bakery, Healthy food, Bar and brewery, Events and parties, Inn, Photography, Fashion, Aesthetics clinic… (33 options) |
| `pers` | choice | Brand personality | Rebellious, Sophisticated, Welcoming, Fun, Natural, Expert, Modern, Traditional, Energetic, Delicate, Playful |
| `pub` | choice | Main audience | Young people, Families, Couples, Women, Men, Companies (B2B), Children, Pet owners, High income, 50+, General audience |
| `obj` | choice | Main goal | Sell online, Delivery, Appointments, Quotes, Capture contacts, Store visits, Followers |
| `canal` | choice | Main channel | WhatsApp, Instagram, Website / online store, Delivery apps, Phone, In person, LinkedIn / email |
| `preco` | score | Price range | popular, affordable, mid, premium, luxury |
| `mat` | score | Time in business | starting out, new, a few years, established, traditional |
| `dif` | choice | Featured differentiator | Quality, Speed, Price, Experience, Exclusivity, Convenience, Trust, Results, Community |
| `oferta` | choice | Welcome offer | 10% coupon, Free delivery, Free assessment, Free class, Free diagnosis, Free gift, Package discount, Free dessert, No offer |
| `emoji` | score | Emojis | none, few, moderate, many |

**🌐 Website** — 28 questions in one call

| id | type | decides | options (the full criterion of each is in the code) |
|---|---|---|---|
| `hero` | choice | Hero layout | Text + illustration, Impact center, Cinematic, Editorial, Floating cards, Minimalist, Playful, With form, Showcase mosaic |
| `titulo` | choice | Site title | No frills. Full attitude., Turn it up: what was missing has arrived., Breaking rules since day one., The details make all the difference., An experience made to be remembered., For those who appreciate what is rare., Made with care, like at home., The neighborhood's favorite spot., Real care, the way you deserve., Shall we make your day happier?, You smile just by looking at it., The way nature made it.… (30 options) |
| `cta` | choice | Main button | Order on WhatsApp, Order delivery, Buy now, Book a time, Book a free assessment, Request a quote, Talk to a specialist, Book a table, Book a trial class, Get directions, Follow on Instagram, Download the free guide… (13 options) |
| `img` | choice | Illustration style | Colorful flat, Thin line, Glass and glow, Geometric, Retro, Organic, Stickers |
| `dens` | score | Density | minimal, airy, balanced, complete, dense |
| `btn` | choice | Button style | Pill, Soft corners, Square, Outline, Block with shadow, Gradient |
| `cantos` | choice | Block corners | Square, Soft, Very round |
| `textura` | choice | Background texture | Smooth, Grain, Dots, Fine lines |
| `sec_*` (16) | noul | Section… | Menu / catalog, Services, Plans and packages, How it works, Online booking, Delivery, Testimonials, Before and after, Team, Our story, Gallery, Numbers, Client logos, FAQ, Address and map, Contact capture |
| `selo_*` (4) | noul | Hero badge… | ⭐ Rating, Deadline, Tenure, Guarantee |

**🎨 Visual identity** — 8 questions in one call

| id | type | decides | options (the full criterion of each is in the code) |
|---|---|---|---|
| `paleta` | choice | Color palette | Night rock, Terracotta and mustard, Italian tavern, Nude and gold, Black and gold, Wine and cream, Sage and wood, Fresh mint, Tropical, Coffee and caramel, Sweet pastel, Toy colors… (26 options) |
| `fonte` | choice | Font pair | Magazine Didone, Editorial serif, Condensed poster, Modern geometric, Technical grotesque, Welcoming humanist, Cute rounded, Handcrafted script, Signage slab, Vintage signage, Classic serif, Light sensory… (17 options) |
| `icone` | choice | Logo icon | Burger, Pizza, Coffee cup, Cupcake, Fork and knife, Plated dish, Chef hat, Bowl, Wine glass, Beer mug, Ice cream, Wheat… (80 options) |
| `forma` | choice | Symbol frame | Circle, Rounded square, Hexagon, Shield, Circular stamp, Organic shape, No frame |
| `disp` | choice | Logo assembly | Horizontal, Stacked, Emblem, Monogram, Signature |
| `caixa` | choice | Name case | UPPERCASE, Title Case, lowercase |
| `estilo` | choice | Logo style | Classic, Name only, Solid block, Handcrafted stamp, Luxury monogram, Bauhaus geometric, Stacked poster, Manuscript, App icon, Organic |
| `slogan` | choice | Slogan | Flavor that becomes memory., Made with soul., Our way, for your day., Quality you can feel., Care that transforms., Simple as that., Passion in every detail., Trust that delivers results., Intelligence that grows., Real well-being., Tradition and flavor since forever., High volume, high flavor.… (26 options) |

**📸 Carousels** — 22 questions in one call

| id | type | decides | options (the full criterion of each is in the code) |
|---|---|---|---|
| `car_estilo` | choice | Carousel style | Magazine editorial, Impact poster, Swiss minimalist, Fun collage, Discreet luxury, Data and precision |
| `pN_fmt` (3) | choice | format | Manifesto, Reasons, Presentation, Our story |
| `pN_hook` (3) | choice | cover | {nome} has arrived{em_cidade}!, Nice to meet you: {nome}., Meet {nome} in 6 slides, It's not just {produto}. It's experience., Our commitment: {ang}., What we believe in, The secret? {Ang}., 3 reasons to choose {nome}, Why do so many people come back?, How it all began, Behind every detail, Made {para_publico}.… (13 options) |
| `pN_ang` (3) | choice | differentiator | Quality, Speed, Price, Experience, Exclusivity, Convenience, Trust, Results, Community |
| `pN_bg` (3) | choice | colors | Solid color, Gradient, Dark, Light paper, Icon pattern, Illustration |
| `pN_item` (3) | choice | featured item | Signature, Premium, Most affordable, New |
| `pN_leg` (3) | choice | caption | Short and direct, Story, List with emojis, Question, Urgency, Educational |
| `pN_cta` (3) | choice | call to action | Link in bio, DM us, Order on WhatsApp, Comment here, Save so you don't forget, Tag someone who needs to see this, Book through the link in bio |

**✉️ Email marketing** — 14 questions in one call

| id | type | decides | options (the full criterion of each is in the code) |
|---|---|---|---|
| `em_tipo` | choice | Email · type | Welcome, Monthly newsletter, Promotion, Launch, Re-engagement |
| `em_assunto` | choice | Email · subject | {nome}: your welcome gift {e1:🎁}, Get {oferta_curta} on your first order, Great to have you here {e1:💛}, What happened in {mes} around here {e1:✨}, Behind the scenes, a tip and {mes} news, {dica_t} (and more news), Today only: {oferta_curta} {e1:⏰}, Last hours to secure {oferta_curta}, {item0} for {preco0}. This week only., It's here: {item3} {e1:🚀}, First hand for you: {item3}, It's been a while {e1:🥺}… (13 options) |
| `em_cabecalho` | choice | Email · header | Color strip, Logo and menu, Large logo, Thin bar |
| `em_hero` | choice | Email · highlight | Illustration + title, Giant title, Featured coupon, Product in a card, Personal letter |
| `em_cta` | choice | Email · button | Place my order, Book my time, I want my discount, See {itens_lower}, Talk to the team, Discover the news |
| `em_b_*` (6) | noul | Email · block… | Product grid, Testimonial, How it works, Useful tip, Numbers, Offer deadline |
| `ass_layout` | choice | Signature · layout | Classic, Stacked, With banner, Minimalist, Card |
| `ass_banner` | choice | Signature · banner | Offer, Slogan, Review, Open schedule, No banner |
| `ass_pessoa` | choice | Signature · signer | The leadership, Support, The team |

**📣 Ads** — 7 questions in one call

| id | type | decides | options (the full criterion of each is in the code) |
|---|---|---|---|
| `ad_conceito` | choice | Ad · concept | Offer, Featured product, Brand, Social proof, Urgency, Near you, New |
| `ad_titulo` | choice | Ad · title | {oferta_curta} on your first order, Get {oferta_curta} today, {item0} for {preco0}, Craving {produto}?, {Ang}., {slogan}, It's not just {produto}. It's experience., {num_v} {num_r}, Those who try it come back., Last spots of the week, Today only: {oferta_curta}, {Cat} right near you{em_cidade}… (13 options) |
| `ad_estilo` | choice | Ad · style | Featured product, Typographic, Split, Coupon, Premium dark, Testimonial |
| `ad_cta` | choice | Ad · button | Order now, Book now, Buy now, I want the discount, Learn more, Talk to us, See {itens_lower} |
| `ad_selo` | choice | Ad · badge | Free delivery, High rating, New, Today only, Guarantee, No badge |
| `ad_fundo` | choice | Ad · colors | Solid color, Gradient, Dark, Light paper, Icon pattern, Illustration |
| `ad_anim` | choice | Ad · animation | 3-frame sequence, Reveal, Pulsing button, Static |

The texts that appear in the assets come from libraries written for the app: `public/lib/biblioteca.mjs` (titles,
carousel covers, slogans, email subjects, ad titles) and **33 segment packages** in `public/lib/seg-*.mjs` (menu/services with prices,
9 differentiators per segment, testimonials, FAQ, steps, numbers, team, tip, behind the scenes, before/after…). Prices
follow Jev's price range `score`; the founding year follows the time in business `score`.

## Measured (2026-09-23, Mac in Brazil → gateway :8787 → OpenRouter)

| metric | value |
|---|---|
| Latency per update (6 parallel calls since v3; measured with 5 in v2) | p50 **503 ms**, max 1,375 ms (35 e2e updates); each group 330–620 ms |
| Cost per update | **~US$ 0.00098** in v3 (6 calls, ~23k input tokens); it was US$ 0.000789 with 5 calls |
| Updates during the burger place speech (~10 s, fake microphone word by word) | 4 during + 1 final; 4 different versions of the assets |
| Paraphrases (pizzeria "way 1" × "way 2") | 18/18 identical decisions (segment, goal, palette, fonts, icon, layout, CTA, tone…) |
| ✍️ Local AI — Qwen3-30B-A3B (llama.cpp on the VPS, via tunnel) | 8/8 fields in 27–33 s · 18–19 tok/s · 370–415 tokens · 1st token 5–11 s · R$ 0 per use |
| ✍️ Local AI — Ollama qwen2.5:3b (dev) | 8/8 fields in 7.8 s · 40 tok/s (weaker text; same flow) |

## 60 s video script (1440×900)

1. **0–5 s** — Open the page. First frame: the masking tape "Studio by Voice", the red **MIC** key, the VU meter
   needle sweeping the scale, the 5 "no signal" monitors and the tape "89 decisions per pause".
2. **5–20 s** — Press the **MIC** key and speak (or the cartridge **🍔 Rock burger place**): the VU needle dances, the
   transcript runs in cream and grey, colored cables leave the speech toward the monitors, the 6 channels on the tape light up with each
   call's latency, the knobs spin, the counter rolls to 89 and site, logo, carousels, email and banners
   assemble **and change during the sentence**. The carousels advance slide by slide and the banners animate.
3. **20–30 s** — Cartridge **🔄 I changed my mind**: on "…but thinking about it, I want something more sophisticated, for couples" everything changes
   live — palette, fonts, carousel style, email type and ad concept.
4. **30–40 s** — **Enlarge** the carousels (the 18 large slides), the email (master template in an email client +
   signature in use) and the banners (applied on a news portal).
5. **40–46 s** — Say "change the email to a promotion" or "make the ads more premium" (or type in the **Adjust** field
   and press **Apply**): Jev redoes only that asset and sticks the "🔒 email" tape on the monitor.
6. **46–52 s** — Green **X-Ray** key: scroll the 89 decisions with probability and runner-up. Close it.
7. **52–60 s** — On the email monitor, the green download key (table HTML) and the yellow key to copy the signature to
   Gmail; on the ads monitor, the green key to download the banner kit.

## How to run

```bash
cd "."
pkill -f "apps/estudio/server.mjs"
LOCAL_LLM_URL=http://127.0.0.1:8088/v1 LOCAL_LLM_MODEL=qwen3-30b-a3b PORT=4116 \
  node apps/estudio/server.mjs > scratch/logs/estudio.log 2>&1 &
```

The e2e creates real projects. After running it in production, remove them from the "Previous projects" list by moving the
files created during the test window into an archive folder (the list only reads `projetos/<10 letters>.json`):
`/var/lib/docker/volumes/jev_estudio_data/_data/projetos/_testes-e2e-AAAA-MM-DD/`.

Shortcuts: `/?exemplo=burger` (or `virada`, `clinica`, `pet`, `b2b`, `ingles`, `pizzaA`, `pizzaB`) starts the simulated speech;
`/?texto=...` generates straight from a text.

## Deploy (for the integrator)

- **Node 22, zero npm dependencies.** The default `Dockerfile.app` works (`CMD node server.mjs`). ~60 MB of RAM.
- **Environment variables:** `PORT` (4116 locally / 3000 in the container), `JEV_GATEWAY_URL` (http://gateway:8787),
  `DATA_DIR` (/data — `stats.json` with counters and `projetos/` with the versions), `LOCAL_LLM_URL` (production: http://llm:8080/v1),
  `LOCAL_LLM_MODEL` (qwen3-30b-a3b), optional `LOCAL_LLM_LABEL`, `LOCAL_LLM_MAX_QUEUE` (8), `SIM_LIVE_PER_IP_HOUR` (120 —
  after that, *simulated* speeches use the gateway's 30 min cache), `MAX_UPDATES_PER_SESSION` (260).
- Registered in `apps.json`, `deploy/ready.json` and DNS (`jev-estudio`). Publish: `deploy/deploy.sh app-estudio`.
- **Streaming:** `POST /api/decidir` and `POST /api/escrever` respond with `text/event-stream`; the generated Caddyfile already does not
  compress `/api/*` or `text/event-stream` — nothing to change.
- **The microphone requires HTTPS** (the domain already has it). In Chrome, the browser's speech recognition sends the audio to Google;
  only the text reaches the server.
- **Embedded fonts** (OFL, in `public/fonts/`, 25 .woff2 files, 654 KB: the 20 brand families and the
  Instrument Sans of the interface; see "Design v2"). In the downloaded HTML and logo
  only the chosen pair goes in base64.
- **Expected spend:** ~US$ 0.0008 per update; limit of 70 updates/min per IP on the route and 260 per page session.

## Known limitations

- **Voice:** the Web Speech API works in Chrome, Edge and Safari; in Firefox the button explains and leaves the simulation and the text
  box. Permission denied / no microphone / no internet → clear message and the button returns to the off state.
- **Name and city** are literals: the name only comes from speech with "it's called / named / the name is / baptized"; otherwise a
  **provisional** name of the segment appears (in italics, "suggestion") that can be edited. Cities: ~100 Brazilian cities.
- **It is a draft:** phone "(DDD) 99999-0000", address "Rua das Palmeiras, 240", 4.9 rating, numbers and client logos are
  model *placeholders*, not real data; the suggested domain, emails and @ are fictitious.
- **Downloaded email:** table HTML with inline styles, no SVG or images (Gmail strips SVG and `data:`), which is why the
  panel illustrations become color blocks and typography in the file. Real images need to be hosted.
- **Segments:** 32 types + "other" (generic content). With short or ambiguous speech Jev oscillates between close options
  (e.g. pet shop — "sage" 28% × "toy colors" 23%); the X-Ray shows that.
- **Fonts:** the studio uses 20 own families (OFL, in `public/fonts/`), identical on any computer. In the downloaded email
  and signature, email clients fall back to the reserve font (Arial/Georgia), because they do not load custom fonts.
- **Local AI:** one generation at a time on the server (queue shared with the other apps); the 1st token takes 5–11 s on the
  VPS CPU; limit of 8 requests/min per IP and 1 simultaneous write per person. If the model is loading, the button explains and
  the library texts remain. If the segment changes later, the AI texts are discarded.
- **A real microphone in the automated test:** the e2e proves the microphone path with an injected recognizer (partials
  word by word). I also tried the system Chrome in headless with fake audio (`--use-file-for-fake-audio-capture`
  + a WAV of the Luciana voice): `webkitSpeechRecognition` exists and the button enters "Listening…", but Google's voice service
  does not return a transcript in headless mode — that stays for the manual test during recording.
- Latency measured from Brazil; from the Boston server it should be lower.

## Files

```
server.mjs                 13 routes: /api/config, /api/stats, /api/local, /api/decidir (SSE, 6 parallel calls), /api/escrever
                           (SSE, local model), /api/rota, /api/comando, /api/projetos (create/list/open) and the versions
                           (/api/projetos/:id/versoes, one version, the version's SVG logo)
data/exemplos.json         the 9 speeches of the "Simulate speech" cartridges (includes the paraphrase pair)
public/index.html, style.css
public/lib/biblioteca.mjs  options + criteria (palettes, fonts, titles, hooks, CTAs, tones…)  ← Jev's "policy"
public/lib/icones.mjs      80 SVG icons drawn for the app, each with a criterion
public/lib/perguntas.mjs   the 89 questions in 6 groups (server and X-Ray use the same file)
public/lib/seg-*.mjs       33 text packages per segment
public/lib/escritor.mjs    local model prompt + tolerant "FIELD: value" reader
public/js/app.mjs          controller (speech → update → SSE → panels, X-Ray, another version, local AI, download)
public/js/contexto.mjs     Jev's answers → context (literal name/city extraction, joint decisions, draw)
public/js/site.mjs, marca.mjs, logos.mjs, arte.mjs   site, identity and illustrations
public/js/carrossel.mjs, email.mjs, anuncios.mjs + public/css/   carousels, email marketing and banners
public/dev/galeria.html, public/dev/fixtures/   review gallery with real Jev decisions (12 businesses); dev/ has the brief and the capture
public/js/voz.mjs          microphone (Web Speech) + simulated speech through the same path
```

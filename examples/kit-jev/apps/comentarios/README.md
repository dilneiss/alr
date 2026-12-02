# Comments → Opportunities

> **In Kit Jev:** this app runs on your Hostinger VPS, at `https://jev-comentarios.<your domain>`, behind the kit login. To change anything, edit the files in this folder and run `node kit/jev-kit.mjs publicar`. To take the app to another project: `node kit/jev-kit.mjs exportar comentarios`.


Paste a YouTube video link: the app downloads up to 300 comments through the official API and Jev reads all of them in seconds,
separating **leads**, **questions the channel has not answered**, **video requests**, criticism and **spam**. The result arrives
live, batch by batch, like the front page of a newspaper: the mosaic (one little square per comment) lights up with the
sentiment color and the blue pencil mark of opportunity, while the headline, "In numbers", the distribution by type and
the columns fill in.

On screen (a newsroom: newsprint, black ink and the editor's blue pencil, which only appears where Jev decided something):
4 **ready assignments** (the recent videos of the configured channel (YOUTUBE_CANAL_ID) with the most comments + the David Ondrej video that introduced
Jev), the **assignment** (video header) with a progress bar, the **headline** (the biggest opportunity of the edition, with the
number circled in pencil), **In numbers** (comments, % positive, leads, unanswered, video requests, criticism,
spam), the mosaic, the **Audience mood** (sentiment bar), the **Distribution by type** (click filters), the **Edition
summary**, written from templates based on the numbers, the 5 columns (**Hot leads**, **Unanswered questions**,
**Video requests**, **Criticism** and **Spam to remove**; each item with author, likes, replies, "channel replied"
and a direct link to the comment on YouTube) and the **Classifieds** (all comments, with tabs by
type/opportunity, sorting and **Export CSV**).

## Why this is a smart use of Jev
- **Hundreds of decisions per second**: 4 questions per comment, 20 comments per call, 6 calls in parallel.
  155 comments = 620 decisions in ~0.9 s, for ~US$ 0.003. Every answer is always one of the valid options, with a
  probability — no invented category and no text to interpret.
- **Probability comes out, not opinion**: every list is a rule over calibrated numbers — "deserves a reply" ≥ 0.6 **and** the
  channel has not replied yet (API data), lead = purchase interest ≥ 0.55. 0.5 is "I don't know" and stays out.
  On the Jev video, it flags as spam 6 of the 8 bot comments pushing the book "The Erased Book of Wealth by
  Leon Price" (up to 93%) and separates rhetorical questions ("What exactly is revolutionary here?", deserves a reply 0.49 — it stays
  out) from real questions ("how does this compare to other classification models", 0.78).
- **Works in Portuguese and English** with the same criteria written in plain language.
- Every text on screen (labels, summary, messages) is ours; Jev only chooses, scores and estimates.

## Questions sent (see `server.mjs`, function `perguntasPara`)
Per comment `cNNN` (the `state` carries `{ video: {titulo, canal}, comentarios: { c001: "text (up to 500 characters)", … } }`):

| id | type | instruction | criteria |
|---|---|---|---|
| `cNNN_tipo` | choice | "Type of comment cNNN" | pergunta: question or request for help · elogio: praise or thanks · critica_construtiva: respectful criticism or improvement suggestion · reclamacao: complaint or anger, without a suggestion · pedido_de_conteudo: asks for a new video or topic · intencao_de_compra: wants to buy, subscribe or hire; asks for price or link · compartilha_experiencia: shares an experience or gives an opinion · piada_meme: joke, meme or irony · spam_golpe: spam, scam, self-promotion or bot · outro: other |
| `cNNN_resp` | noul | "Does cNNN deserve a reply from the creator (real question, request for help, problem or purchase interest)?" | — |
| `cNNN_compra` | noul | "Does the author of cNNN want to buy, subscribe, hire or join a course/community, or ask for a price/link?" | — |
| `cNNN_sent` | score | "Sentiment of cNNN" | very negative · negative · neutral · positive · very positive |

Screen rules: **lead** = `compra` ≥ 0.55 (or type intencao_de_compra; calibrated on the test videos: the real lead
came out at 0.59–0.62 across runs and the ambiguous comment "i got approved from the waitlist" at 0.50); **unanswered** = `resp` ≥ 0.6 and no channel
reply among the replies the API returns; **video request** = type pedido_de_conteudo (or ≥ 0.4 among the 3 most
likely); **criticism** = most likely type critica_construtiva or reclamacao (Criticism column); **spam** = type spam_golpe;
**positive** = rounded sentiment ≥ 3. Comments from the channel itself are
ignored.

## How the format was chosen (measured on 2026-09-23 with real comments)
- **Cost per question type** (20 comments per call): `choice` with 10 options ≈ 247 tokens per comment (each
  option costs ~20 tokens, with a long or short description), `score` with 5 levels ≈ 56, `noul` 12–30.
- **Long × short criteria**: 578 → 416 tokens per comment, with 85–92% agreement on type and 95–97% on
  "deserves a reply" (80 comments, PT and EN). The short ones stayed.
- **Batch of 20 × 1 comment per call** (40 comments, final format): "deserves a reply" identical in 40/40, lead in
  39/40, sentiment level in 37/40, type in 32/40 (the disagreements are ambiguous cases: "other" × "opinion",
  "joke" × "praise"). The batch costs 40% less than 20 separate calls. A batch of 40 gives the same agreement; 20 generates
  more live progress steps.

## Measured latency and cost
| action | calls | decisions | cost | time |
|---|---|---|---|---|
| analyze f6We53TnkbU (155 comments) | 8 (6 in parallel) | 620 | **US$ 0.0028** | Jev **0.85–1.9 s** (typically ~0.9 s); click → end 1.7–3.0 s (includes ~0.8 s of YouTube the first time) |
| analyze lhaPanvj2Vg — Maestros (144) | 8 | 576 | **US$ 0.0027** | Jev 0.83–1.3 s; click → end 1.6–2.4 s |
| repeat a video within the hour (cache) | 0 | — | US$ 0 | instant (the screen shows the original measurement) |

Per call: p50 490 ms, p90 753 ms (186 calls, 0 errors; latency varies with gateway load, which is
shared by the 15 apps). ~416 tokens per comment → US$ 0.0000175 per comment (300 comments ≈ US$ 0.005;
1 million ≈ US$ 17.50). Total development and test spend: ~US$ 0.05.

**Watch out for the US$ 0.002 per action cap in the common brief**: a fresh analysis exceeds it when the video has more than ~115
comments. Classifying into 10 types costs at least ~370 tokens per comment (measured above), so no format with the 10 types fits the cap for 300 comments —
the app's brief already expected ~US$ 0.003. Mitigations: 1 h cache
per video (examples only cost on the first analysis of the hour), shared analysis (two people on the same video at the same time
pay once), at most 4 simultaneous fresh analyses on the server (the rest join a queue of up to 40) and 6 fresh
analyses per minute per IP.

YouTube quota (10,000 units/day): 4 units per new video (1 `videos.list` + up to 3 `commentThreads.list`); the
example list spends ~13 units every 12 h.

## 60 s video script
1. **0–6 s** — Landing screen, the newspaper front page: the title "Comments → Opportunities" with the arrow struck through in
   blue pencil, the "Today's assignment" ("Paste a video link…") and the 4 "Ready assignments" with thumbnails.
2. **6–20 s** — Click the assignment **"Build Anything with Jev, Here's How" (David Ondrej)**. The page scrolls by itself to the
   edition: the mosaic of ~150 little squares lights up in blocks of 20, the pencil tip runs along the bar and the clock reads ~1 s.
   Show the credits next to the assignment: "153 comments in ~0.9 s", "for US$ 0.0027" and "8 batches · 6 in parallel · 612
   decisions".
3. **20–35 s** — Read the headline ("~20 questions awaiting a channel reply", with the number circled in pencil) and "In
   numbers". Scroll to the columns: "Unanswered questions" (each with the circled % of "deserves a reply") and "Spam to
   remove" (the book bots "The Erased Book of Wealth", struck through in pencil). Click "open on YouTube ↗" on one of them.
4. **35–50 s** — Scroll up and click the assignment **"Por que estão abandonando o Claude?"** (or paste a link from a Maestros
   da IA video): 144 comments in Portuguese, the headline becomes "1 hot lead" ("espero em breve ter condições de consumir os
   seus produtos", ~60%) and the "Unanswered questions" column stays as reserved space — the channel answers everything.
5. **50–60 s** — Click **"Export CSV"** (in the Classifieds strip) and the magnifier **"See what Jev sees"** (the 8
   real calls, with the questions).

## Known limitations
- Up to 300 threads (3 API pages, relevance order); replies to comments are not classified.
- "Channel replied" uses the up to 5 replies the API returns with each thread: on threads with more than 5
  replies, a channel reply may not show up.
- Private, removed or comments-disabled videos show a friendly error. A channel, playlist or other
  site link is rejected on the page itself.
- Each comment goes to Jev with up to 500 characters (the screen shows up to 1,200).
- Disk cache (1 h) in `DATA_DIR`; files older than 6 h are deleted automatically.

## Running and testing
```bash
cd "."
PORT=4113 node apps/comentarios/server.mjs     # Node 22, no npm dependencies
```
Environment variables: **`YOUTUBE_API_KEY`** (required in production; in development, if absent, it reads
`DATA_DIR` (default `apps/comentarios/data-runtime/`; holds cached comments, analyses and thumbnails and the
`stats.json` — must be writable). The server makes outbound requests to `www.googleapis.com` (API) and
`i.ytimg.com` (thumbnails, served by the app itself at `/api/thumb/:id`). The page does not call any external domain.
**Reverse proxy**: `/api/analisar` is streaming (NDJSON, one event per line, lasts ~1–3 s) — the proxy must not
buffer or compress that route (the app already sends `X-Accel-Buffering: no`; in Caddy/Traefik, no `encode` on it) and
must forward `X-Forwarded-For` (per-IP limit).
Files: `server.mjs` (routes, questions, NDJSON streaming, queue, cache), `youtube.mjs` (API and link ID
extraction), `public/app.js` (interface), `public/jornal.css` (the newspaper identity: paper, ink and the blue pencil),
`public/fonts/` (Newsreader and Libre Franklin in `.woff2`, served by the app itself; OFL license in `OFL.txt`),
`data/exemplos.json` (seed list used if the API fails while building the examples).

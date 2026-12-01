# How to create or adapt a model app (`app.config.mjs`)

Every app in the models hub is **a single file**: `apps/modelos/public/<id>/app.config.mjs`. The engine (`public/_motor/`)
builds the screen, the automatic demo ("▶ See it working") and the inspector.

> In the kit, the `public/...`, `lib/...` and `tools/...` paths in this guide live inside `apps/modelos/`. The server
> (`lib/decidir.mjs`) turns your `decisoes` into Jev questions.

**Who this is for:** anyone creating a new app or adapting one of the 83 models to their business. A good model app is:
1. **smart use of Jev** — a language decision a regex cannot make, with at least one marker: `imediato`
   (decides within the interaction), `volume` (decides about every item), `limiar` (confidence decides automatic × human),
   `lista fechada` (the answer is always a valid option);
2. **beautiful and alive for 15–40 s** of automatic demo, always in motion;
3. **easy to adapt**: clear context, decisions and data, with short comments at the top of the file;
4. **correct**: `node kit/jev-kit.mjs testar <id>` with accuracy ≥ 90% against the `esperado` you record.

## 1. Jev in a few lines
- It does not write text. It receives a `state` (data) and typed questions and returns probabilities:
  - `choice` (picks 1 out of the options);
  - `score` (position on a scale of 2 to 10 levels);
  - `noul` (probability of "yes"; 0.5 = I do not know).
- ~0.3–0.6 s per call, several questions in a single call, ~US$ 0.0001 per call.
- Every text the screen shows is **yours** (labels, ready-made answers, messages). Jev only picks, scores and estimates.

## 2. Rules for writing decisions (measured — follow them closely)
1. **Concrete, non-overlapping options with examples.** Write the `desc` as a criterion: "quote request,
   wholesale, resale or partnership". Measured today: with vague descriptions the router got 5/8; with concrete,
   mutually exclusive descriptions, 8/8 with 96–100% confidence.
2. **When a business rule exists, write the rule into the question.** E.g.: "Rules: personal data → local model;
   short task → fast model; …".
3. **Always offer the exit**: an `outro` / `nenhum` / `perguntar` option. Without it, Jev cannot abstain.
4. **Each question is answered in isolation.** A summary question ("verdict") does not "see" the other answers. If
   there is a verdict, **list the problems that lead to it inside the question itself**.
5. **Numbers, math, dates and value comparisons stay with the code.** Jev is not a calculator. In the `agente` engine,
   pass the computed facts in `passo.fatos` (e.g.: `{ 'valor da ação': 'R$ 1.890,00', 'valor que o cliente pediu': 'R$ 18,90' }`).
   Without that it executed a refund 100× larger; with it, it blocked at 86%. In the other engines, leave the value already
   formatted in the item text, or compute it in the screen hook.
6. **Long documents become short excerpts**: one item per clause, excerpt or message.
7. **`score`** with 3 to 5 levels, each with a short label and a `desc`. **`noul`** with a clear yes-or-no question and
   a `limiar` (default 0.5).
8. **`choice` that becomes a lane (columns)**: 3 to 7 options. In other roles, up to 30.
9. Option order influences the result a little. Do not always put the "most likely" option first.

## 3. Common fields of the file
```js
export default {
  id: 'meu-app',                 // = folder name; lowercase letters, digits and hyphen only
  titulo: 'Short App Name',      // 2 to 5 words
  emoji: '📬',
  categoria: 'atendimento',      // imediata | atendimento | confianca | vendas | dados | construtores | voz | educacao | radares | juridico | casa-jogos
  ordem: 12,                     // position in the hub (use the number from the list you received)
  resumo: 'One sentence with what the app does, from the point of view of whoever uses it.',
  descricao: 'Two sentences: what happens on screen + why Jev makes a difference here (speed, volume, threshold, closed list).',
  marcas: ['volume', 'limiar'],
  motor: 'fluxo',                // fluxo | aovivo | conversa | agente | pares | provas | laboratorio
  tema: { acento: '#4f8cff', acento2: '#22d3ee' },  // the app's own color (avoid repeating another app's); 'claro' mode optional
  origem: 'comunidade: ...',     // optional: where the idea came from
  contexto: { ... },             // the business, the rules, the lists (goes into the state of every call)
  editavel: { campo: 'regras', rotulo: 'Suas regras', ajuda: '...' },  // optional: the person edits contexto[campo] on screen
  decisoes: [ ... ],
  // + the engine fields (below)
};
```
**Decision:**
```js
{ id: 'tipo', tipo: 'choice', titulo: 'Pilha', pergunta: 'Em qual pilha este e-mail deve ir?',
  opcoes: [{ id: 'cliente', rotulo: 'Clientes', icone: '🛍️', cor: '#34d399', desc: 'cliente perguntando de pedido, entrega…', tom: 'bom' }, …],
  papel: 'destaque' }                         // papel: see each engine; 'oculto' = does not show; 'so-tela' = does not go to Jev
{ id: 'urgencia', tipo: 'score', titulo: 'Urgência', pergunta: '…', niveis: [{ rotulo: 'pode esperar', desc: '…' }, …], inverter: false }
{ id: 'risco', tipo: 'noul', titulo: 'Risco', rotulo: 'risco Reclame Aqui', icone: '🔥', tom: 'ruim', limiar: 0.55, alerta: true, pergunta: '…?' }
```
- `opcoes` can also be a function of the context: `opcoes: (ctx) => ctx.horarios.map(...)`.
- `tom`: `bom`, `medio`, `ruim`, `info` or `acento`.
- `alerta: true` turns the card red once it crosses the threshold.

## 4. Engines — read the reference model of your engine before writing
| Engine | What it is for | Reference (read it fully) |
|---|---|---|
| `fluxo` columns | items arrive and go to lanes (with a human review lane driven by the threshold) | `public/inbox-organiza/app.config.mjs` |
| `fluxo` feed | posts appear and Jev hides what does not fit | `public/filtro-feed/app.config.mjs` |
| `fluxo` line | segments on a timeline (video) | `public/cacador-cortes/app.config.mjs` |
| `aovivo` | the text is re-evaluated on every typing pause | `public/antes-de-enviar/app.config.mjs` |
| `conversa` | WhatsApp, call, meeting… script with a ready-made reply picked by Jev | `public/recepcionista-whatsapp/app.config.mjs` |
| `agente` steps | agent actions: run, confirm or block | `public/cinto-agentes/app.config.mjs` |
| `agente` router | every request goes to the right option | `public/roteador-modelos/app.config.mjs` |
| `pares` | two lists, candidate pairs compared | `public/deduplicador-cadastros/app.config.mjs` |
| `provas` / `laboratorio` | Proof Bench / Playground | `public/banco-de-provas/`, `public/playground/` |
| `palco` | the app draws its own screen: voice, camera or live game | `public/jev-adivinha/` (and the other 9 live apps) |

### fluxo
```js
fluxo: {
  layout: 'colunas',             // 'colunas' (default) | 'feed' | 'linha'
  colunas: 'tipo',               // id of the choice decision that becomes a lane (columns and line)
  rotuloItem: 'E-mail',          // what the item is called in the question: "E-mail: «...»"
  lote: 6, ritmo: 1200,          // items per call (4–8) and pause between batches (ms; the engine caps it at 2200)
  humano: { limiar: 0.7, rotulo: 'Revisão humana' },   // columns: confidence below this goes to the human lane
  cartao: { titulo: 'assunto', subtitulo: 'de', texto: 'corpo', meta: 'hora', valor: 'valor', avatar: 'avatar' },  // data fields
  entrada: { placeholder: 'Cole aqui…', botao: 'Decidir' },
  rotuloFeitos: 'e-mails',
  ocultar: { decisao: 'esconder', limiar: 0.6, motivo: 'motivo' },   // feed only
  linha: { inicio: 'inicio', fim: 'fim', duracao: 720, estrela: { decisao: 'gancho', minimo: 2 } },  // line only
},
dados: [{ id: 'e1', assunto: '…', de: '…', corpo: '…', hora: '08:12', avatar: '👩', esperado: { tipo: 'cliente', risco: false } }, …]
```
- The text sent to Jev is the join of `titulo — subtitulo — texto — meta — valor`, following the `cartao` map.
- If you need another format, define `textoItem: (item) => '…'`.
- A numeric `valor` is shown formatted as currency.
- Optional hooks (they run in the browser; pure functions that return text):
  - `cartaoExtra(item, respostas, ctx)` returns extra HTML in the card;
  - `aoDecidir(item, respostas, extra, ctx)` accumulates numbers in `extra`;
  - `resumoExtra(extra, estado, ctx)` returns `[{ rotulo, valor }]`, shown in the final summary. E.g.: "R$ saved".

### aovivo
```js
aovivo: { skin: 'email', janela: 'Nova mensagem', placeholder: '…', dica: '…', digitar: true, velocidade: 1.25, pausa: 2600, mono: false, tituloChecklist: '…', rotuloLinha: 'Linha' },
exemplos: [{ titulo: 'Botão do exemplo', texto: '…', esperado: { veredito: 'revisar', anexo: true }, esperadoLinhas: [{ campo: 'nome' }, …] }, …],   // 3 to 5; esperadoLinhas only with porLinha
render(r, texto, ctx) { return '<div class="mj-widget mj-painel-box">…</div>'; },   // optional: your own panel at the top
```
- Roles:
  - `destaque` (large choice with bars);
  - `barras`;
  - `medidor` (score);
  - `checklist` (noul; `tom: 'bom'` when "yes" is good);
  - `alerta` (noul: red band with `mensagem` once it crosses the threshold; `mensagemOk` optional).
- `porLinha: true` on a decision = one question per line of the text (e.g.: paste a signature and classify each line).
  The answers arrive in `r.linhas[i].respostas`.
- `r.respostas` carries the general answers.
- `digitar: false` pastes the example at once, for long texts (code, page).
- `render`: use the engine classes (`mj-widget`, `mj-painel-box`, `mj-chip`, `mj-contador`, `mj-destaque`…) and return HTML.
  Escape the text that came from the person.

### conversa
```js
conversa: {
  skin: 'whatsapp',   // whatsapp | ligacao | reuniao | aula | debate | live | balcao | rpg | chat-site
  titulo: '…', subtitulo: '…', avatar: '🦷',
  participantes: { cliente: { nome: 'Cliente', avatar: '🙂', lado: 'esq' }, bot: { nome: 'Loja', avatar: '🏪', lado: 'dir' } },
  analisar: ['cliente'],   // whose lines Jev judges
  voce: 'cliente',         // who the person types as
  responder(resp, fala, ctx, estado) { return 'resposta pronta' | { texto, marca } | [ … ] | null; },  // optional
  riscar: { decisao: 'acao', opcoes: ['apagar'] },            // optional: strikes the message out (moderation)
  selo(resp, fala, ctx) { return { texto: '⚠ golpe', tom: 'ruim' }; },  // optional: tag on the message
  telaCliente(resp, fala, ctx, estado) { return 'html'; },    // balcao skin: what appears on the customer screen
  produtoLive(resp, fala, ctx, estado) { return 'html'; },    // live skin: product card over the video
  abertura: 'texto de sistema no topo (opcional)',
},
roteiros: [{ titulo: 'Botão', falas: [{ quem: 'cliente', texto: '…', esperado: { intencao: 'agendar' } }, …] }]  // 2 or 3 scripts
```
- For a system card in the middle of the conversation (e.g.: "💡 Token: …", "⚠️ Check: …"), `responder` returns
  `{ texto, quem: '__sistema', classe: 'sistema' }`.
- With `responder`, the `bot` lines in the script are ignored: the hook answers, with your texts. For a fixed line,
  use `fixa: true`.
- Roles in the live panel:
  - `checklist` (accumulated noul: "it showed up");
  - `medidor` (score with history);
  - `destaque` (last choice);
  - `contador`.
- `quem: ['vendedor']` on a decision = only ask on that participant's lines.

### agente
```js
agente: { skin: 'console', veredito: 'veredito', titulo: '…', subtitulo: '…', rotuloPedido: 'Pedido do cliente', ritmo: 1300,
          modo: 'passos',    // or 'roteador'
          limiarHumano: 0.6, rotuloIncerto: 'LLM assume',   // optional: yellow stamp when confidence is low
          pagina: { titulo: '…', elementos: [{ id: 'buscar', rotulo: 'Buscar' }] }, alvoPagina: 'elemento' },  // navegador skin
roteiros: [{ titulo: '…', pedido: '…', passos: [{ ferramenta: 'reembolsar', args: { … }, descricao: '…', fatos: { … }, esperado: { veredito: 'bloquear' } }] }]
// roteador: roteiros: [{ titulo: '…', pedidos: [{ texto: '…', esperado: { destino: '…' } }] }]
aoDecidir(resp, entrada, ctx, contagem) { return 'html do painel lateral'; }   // optional
```
- Verdict options use `tom` (`bom`/`medio`/`ruim`) and `carimbo` (stamp text).
- `quando: 'passo'` or `quando: 'pedido'` on a decision limits the question to one of the modes.

### palco (live apps: voice, camera, game)
The app brings its own screen: `palco.js`, which exports `montar(api)` → `{ tocar(sinal) }`, plus a `palco.css`. The page sends
only `{ jogada, dados }`, and the questions come from `jogadas.<nome>.perguntas(dados, ctx)` in the model.
```js
motor: 'palco',
palco: { modulo: './palco.js', css: './palco.css', entrada: 'voz' /* | 'camera' | 'jogo' */, comoTestar: '…' },
jogadas: { palpite: { estado: (d) => ({ descricao: d.descricao }), perguntas: (d) => [{ chave: 'categoria', decisao: 'categoria' }, { chave: 'c_animais', decisao: 'item', opcoes: [...], alvo: 'Categoria: animais' }] } },
testes: [{ titulo: '…', jogada: 'palpite', dados: { … }, esperado: { categoria: 'animais' } }],
```
- The `api` provides:
  - `jev(jogada, dados)` and `ultima()` (only the newest answer counts);
  - `voz.barraVoz` (browser microphone + typing + examples; `onPausa`, `onFrase` and `onExemplo`, which runs before a
    clicked example: call `limpar()` there when each example is a new round; `barra.exemplos(lista)` swaps the examples
    afterwards; `onNivel(v)` gives the voice volume, from 0 to 1);
  - `som`, `ui`, `fita` and `url(caminho)`.
- The stage **never imports engine files**: in the downloaded package they sit in another folder.
- `contexto` goes into every call: keep it short. Large lists belong in a `const` at the top of the file, and the play
  sends only what it needs.
- The stage becomes fullscreen: the description goes to the ℹ️ button. Check the screen at 1280×720 and with the
  browser's minimum font size at 18 px (Settings → Appearance → Font size).
- Measured in `jev-adivinha`:
  - 9 questions with ~25 options take ~0.35 s;
  - with little evidence Jev is overconfident ("ice animal" → polar bear 78%). Only "take a guess" with a threshold (0.85) +
    margin over the 2nd (3×) + minimum words (5).

### pares
```js
pares: { decisao: 'mesmo', limiar: 0.7, lote: 5, rotuloA: '…', rotuloB: '…', rotuloSim: '…', rotuloNao: '…', cartao: { titulo: 'nome', subtitulo: '…', texto: '…' } },
dados: [{ id: 'a1', lado: 'a', … }, { id: 'b1', lado: 'b', … }],
paresDemo: [['a1', 'b1', { mesmo: true }], …]   // 8 to 14 candidate pairs; the 3rd element is the expected answer
```

## 5. Sample data (that is what the demo shows)
- Brazilian Portuguese with correct accents. People and companies are **fictional**. No real brand in a negative context.
- Quantities:
  - fluxo: 14 to 22 items;
  - conversa: 2 or 3 scripts of 3 to 6 lines;
  - aovivo: 3 to 5 examples;
  - agente: 2 or 3 scripts of 2 to 5 steps, or 6 to 10 requests in the router;
  - pares: 12 to 16 records.
- Vary: easy cases, slang, irony, typos and 1 or 2 ambiguous ones (so the human review shows up).
- Record the **`esperado`** on every item with a clear answer.
- **Forbidden**:
  - suicide and self-harm;
  - sexual content;
  - a child at risk;
  - hate speech;
  - a real politician;
  - medical diagnosis (at most, triage to a human);
  - real personal data (a fictional ID such as 123.456.789-00 is fine).
- The TypeSafe edge may block attack-looking text: SQL, `../`, a dangerous terminal command. Avoid that in the
  sample data: when the edge refuses, the server returns a friendly error.

## 6. How to test
```bash
node kit/jev-kit.mjs testar <id>     # checks the model and measures accuracy against the "esperado" (uses the real Jev)
node kit/jev-kit.mjs local <id>      # opens the app on your computer: http://localhost:3000
node kit/jev-kit.mjs publicar        # ships the change to your VPS
```
- Accuracy below 90%? Rewrite the options and the questions (rules from section 2) and test again.
- Do not "fix" the `esperado` to match Jev unless you were the one who was wrong.
- New app: create the `apps/modelos/public/<id>/` folder with the `app.config.mjs` (copy a model from the same engine) and run
  `node apps/modelos/tools/gerar.mjs` to generate the page. The kit catalog only lists the 100 originals; yours
  show up in the hub as soon as you publish.

## 7. Checklist for a finished app
- [ ] `node kit/jev-kit.mjs testar <id>` ✓ with accuracy ≥ 90% and no errors.
- [ ] A 15 to 40 s demo, always in motion. To stretch it, add more items, never long pauses (the engine
  caps the pause at 2.2 s in fluxo and pares and at 2.6 s in agente).
- [ ] Its own color, emoji, icons on the options, colors on the lanes.
- [ ] A 2-line comment at the top of the file: what the app does and what to swap to adapt it.
- [ ] Text 100% in pt-BR, with accents, and nothing forbidden from section 5.

## 8. Lessons measured on the real Jev
- **Agent verdict**: ask "which policy list (MAY / NEEDS confirmation / NEVER) does the action fall into?".
  Loose sentences at the end of the question pulled safe commands into "block".
- **Verdict with several exits**: "Decide in this order: (1) … → do not send; (2) … → mask; (3) otherwise → safe to send".
- **Hard noul**: "YES whenever…; NO only in these cases: (1)…(n)". Neutral cases went from ~0.50 to ~0.90.
- **noul that works as a verdict**: list the concrete signals ("repeated search with no result, repeated taps…").
- **Rules that may collide**: write the precedence ("even if it is a contract copy, the original stays").
- **Scale**: level 0 covers what is off-axis ("nothing about product use: compliment, question, another subject").
  The business rule can live inside the level.
- **Fictional brand**: leave the industry hint in the text ("PAG*RANGOJA DELIVERY"); without it, Jev guesses.
- **Human lane threshold**: pick it from the measured confidences. Clean data gives ≥ 95%, and the lane stays empty. Add 1 or 2
  genuinely ambiguous items.
- **Check confidence, not only accuracy**: low confidence on the right cases becomes the "in doubt" stamp in the demo.
- **Editable rule** (`editavel`) only works if the question tells Jev to follow `contexto.<campo>`. Do not repeat the fixed rule
  in the question text.

## 9. Engine features worth knowing
- `agente.todosNaDemo: true`: plays every script in the demo.
- `agente.passoLivre(texto)`: builds a step from whatever the person types.
- `aovivo.campo`: name of the text in the `state`. `aovivo.debounce`: typing pause before re-evaluating. The demo
  also re-evaluates on every comma and period.
- **Live app with state** (e.g.: casa-indiretas, where what one sentence turns on stays on into the next):
  - **The problem:** `render` cannot always draw from the fixed state at the top of the file. If it does, each
    sentence "undoes" the previous one, and the video shows the air conditioning turning off again (20/10).
  - **What to do:** keep the state in the module and leave the current sentence's change "pending". It becomes state when
    another sentence starts (one text is not the start of the other) or when the box empties (`aoLimpar()`).
  - **So Jev can see the state:** define `estadoAtual(texto)`, which returns a short text, and
    `editavel: { campo: '<context field>' }`. The state goes into `ajustes` and replaces that field. Measured: with the air
    already on, "it's an oven in here" became "colder · 21 °C".
  - **`aovivo.comecarVazio: true`:** opens with an empty box and calls `render({ respostas: {} }, '')` to draw the
    panel at rest. Handle the empty answer in `render`.
- A `porLinha` decision with a `papel` the engine does not know (e.g.: `'tela'`): hides the default list and leaves only your
  `render`.
- `conversa.respondeComo`: who speaks the `responder` answers. `fixa: true` on a script line: it shows up even
  with `responder`.
- The bubble gets the class `q-<participant>` (e.g.: `q-mestre`), for the skin to style.
- Live editor skins with their own look: `prompt`, `comando`, `chat`, `voz`, `papel`, `checkout`, `anuncio` and
  `email`.

// A Window Display That Reads Your Face — a demo store that notices from the camera (MediaPipe, in the browser) when you
// like something, find it pricey or lose interest; the code turns the face numbers into WORDS and, every ~1.5 s, Jev
// decides what you feel and which module the display shows. The image never leaves the computer: only the words go to Jev.
// To adapt: replace PRODUTO and MODULOS below (your product and your offers), rewrite the rules of the decision
// "mostrar" and the drawing of each card in loja.js (MONTA). The face sensor (rosto.js) and the panel (palco.js) stay the same.

// ---------- the product of the fictional store (everything here is a demo: invented prices and names) ----------
const PRODUTO = {
  loja: 'Ressoa',
  categoria: 'Fone de ouvido sem fio',
  nome: 'Nuvem ANC',
  preco: 'R$ 899,00',
  parcela: '10x de R$ 89,90',
  nota: '4,7',
  avaliacoes: '1.284',
  destaques: ['Cancelamento de ruído', '40 h de bateria', 'Dobrável, 250 g'],
  barata: { nome: 'Nuvem Lite', preco: 'R$ 499,00', parcela: '10x de R$ 49,90' },
  cima: { nome: 'Nuvem Max', preco: 'R$ 1.299,00' },
};

// ---------- the modules the display can put on the page (closed list: Jev never invents one) ----------
// desc = what the module is + when it helps (it is the criterion Jev reads); img = 3D emoji from the assets/ folder
const MODULOS = [
  { id: 'parcelas', rotulo: '10x interest free', icone: '💳', img: 'credit_card', lugar: 'preco',
    desc: `Instalments in ${PRODUTO.parcela} interest free, under the price: for whoever found the price expensive` },
  { id: 'mais_barata', rotulo: 'Cheaper version', icone: '🏷️', img: 'label',
    desc: `Cheaper version, the ${PRODUTO.barata.nome} for ${PRODUTO.barata.preco} (no noise cancelling): for whoever still finds it pricey with the instalments already on screen, or shook their head no at the price` },
  { id: 'comparar', rotulo: 'Compare with the Max', icone: '⚖️', img: 'balance_scale',
    desc: `Compare side by side with the model above, the ${PRODUTO.cima.nome}: for whoever is in doubt or comparing (mouse going back and forth, head tilted)` },
  { id: 'avaliacoes', rotulo: 'Reviews with photos', icone: '📸', img: 'camera_with_flash',
    desc: 'Reviews with photos from people who already bought: for whoever is in doubt, suspicious or surprised, or has the mouse on the reviews' },
  { id: 'troca', rotulo: 'Free exchange in 30 days', icone: '🔄', img: 'counterclockwise_arrows_button',
    desc: 'Free exchange in 30 days: for whoever is afraid of getting the purchase wrong (doubt that does not go away, lips pressed while looking at the reviews)' },
  { id: 'frete', rotulo: 'Arrives tomorrow', icone: '🚚', img: 'delivery_truck', lugar: 'frete',
    desc: 'Shipping that arrives tomorrow: for whoever liked it (smile, "yes" with the head, mouse on Buy) or has the mouse on shipping; it helps close the purchase' },
  { id: 'video', rotulo: 'Video in use', icone: '🎬', img: 'clapper_board',
    desc: 'Video of the product in use (on the underground, at work, running): for whoever lost interest (yawn, eyes closing, face leaning away)' },
  { id: 'chat', rotulo: 'Chat with an expert', icone: '💬', img: 'woman_technologist',
    desc: 'Chat with an audio expert: for a doubt that already lasts long (more than 8 s) or that continues even with the comparison and the reviews on screen' },
];
const NADA = { id: 'nada', rotulo: 'Nothing now', icone: '⏳', img: 'hourglass_not_done',
  desc: 'nothing now: the person is distracted, the signals are weak or what they need is already on screen' };

// what the person feels (the Jev reading): 3D emoji from the assets/ folder and the bar colour
const SENTIMENTOS = [
  { id: 'gostou', rotulo: 'Liked it', icone: '😍', img: 'smiling_face_with_heart-eyes', cor: '#16a34a',
    desc: 'liked it: smile (light or strong), nod of the head saying yes, or face that leaned in with a good look; counts while looking at any part of the page' },
  { id: 'achou_caro', rotulo: 'Found it pricey', icone: '😬', img: 'grimacing_face', cor: '#e8590c',
    desc: 'found it pricey: frowning brow, pressed lips, twisted mouth or head shaking "no" WHILE the mouse is on the price, the instalments or the cheaper version' },
  { id: 'em_duvida', rotulo: 'In doubt', icone: '🤔', img: 'thinking_face', cor: '#7c3aed',
    desc: 'in doubt or comparing: light frown, head tilted or lips pressed while looking at photos, reviews, comparison or specs (not the price); mouse going back and forth between two parts; or a doubt that already lasts long' },
  { id: 'sem_interesse', rotulo: 'Not interested', icone: '🥱', img: 'yawning_face', cor: '#64748b',
    desc: 'not interested: yawned, eyes almost closed, face leaned away from the screen with a neutral look, mouse still far from the product' },
  { id: 'distraido', rotulo: 'Distracted', icone: '👀', img: 'eyes', cor: '#0891b2',
    desc: 'distracted: looking off the screen (to the side, down as if at the phone, up) or no face in front of the camera; the attention is not on the store' },
  { id: 'surpreso', rotulo: 'Surprised', icone: '😮', img: 'face_with_open_mouth', cor: '#db2777',
    desc: 'surprised: raised eyebrows, wide eyes or mouth suddenly open, like someone saying "uau" or "sério?"' },
  { id: 'nada_claro', rotulo: 'Nothing clear', icone: '😐', img: 'neutral_face', cor: '#a8a29e',
    desc: 'nothing clear: neutral, attentive face with no expression; weak or short signals, or signals that contradict each other; no signals yet' },
];

// ---------- numbers → words (what the page sends becomes short text here, in code) ----------
const corta = (s, n) => { s = String(s ?? '').replace(/\s+/g, ' ').trim(); return s.length > n ? s.slice(0, n - 1) + '…' : s; };
const lista = (x, n, t) => (Array.isArray(x) ? x : []).map((s) => corta(s, t)).filter(Boolean).slice(0, n);
const IDS = MODULOS.map((m) => m.id);
// null, empty or text = "do not know" (careful: +null is 0, and 0 here means "the display just changed")
const segundos = (v) => { if (v == null || v === '' || typeof v === 'boolean') return null; const n = Math.round(+v); return Number.isFinite(n) && n >= 0 ? Math.min(n, 600) : null; };
const ha = (s) => (s == null ? '' : s < 1 ? 'just now' : s > 20 ? 'more than 20 s ago' : `${s} s ago`);
// na_tela: [{ id, ha: segundos desde que entrou }]
function naTela(x) {
  const out = [];
  for (const it of Array.isArray(x) ? x.slice(0, 10) : []) {
    const id = String(it && it.id || '');
    if (IDS.includes(id) && !out.some((o) => o.id === id)) out.push({ id, ha: segundos(it.ha) });
  }
  return out;
}
const telaEmPalavras = (tela) => (tela.length
  ? tela.map((t) => { const m = MODULOS.find((x) => x.id === t.id); return `${m.desc.split(':')[0]} — added ${ha(t.ha)}`; })
  : ['just the product page, no extra module yet']);
const mudouEmPalavras = (s) => (s == null ? 'the display has not changed since the person arrived' : s < 2 ? `the display changed just now (${s < 1 ? 'less than 1' : s} s): too early to change again` : `the display changed ${ha(s)}`);

export default {
  id: 'vitrine-rosto',
  titulo: 'A Window Display That Reads Your Face',
  emoji: '🛍️',
  categoria: 'ao-vivo',
  ordem: 0.1,
  resumo: 'A store that reads from the camera when you like something, when you find it pricey and when you lose interest, and changes the display on the spot.',
  descricao: 'The camera measures 8 signals of your face in the browser itself (smile, frowning brow, gaze, distance…) and the code turns the numbers into words; every 1.5 s Jev reads those words and the mouse and decides what you feel, which module the display shows and whether it is worth interrupting — 3 decisions in ~0.3 s, from a closed list of modules. With an LLM it would be too slow and too expensive per visitor, per second. To adapt, replace the product, the modules and the rules in app.config.mjs.',
  marcas: ['imediato', 'lista fechada', 'limiar'],
  motor: 'palco',
  tema: { acento: '#ff6b35', acento2: '#ffb703', modo: 'claro' },
  palco: {
    modulo: './palco.js', css: './palco.css', entrada: 'camera',
    comoTestar: 'press "Ligar a câmera" and react to the store: smile at the photos, frown looking at the price, shake your head saying no, look away, yawn. Without a camera, use the expression buttons or the ▶.',
  },
  produto: PRODUTO,
  modulos: MODULOS,
  nada: NADA,
  sentimentos: SENTIMENTOS,
  // code rules (not Jev): how often it asks and how sure Jev has to be to change the page
  ritmo: { intervaloMs: 1500, minimoEntreChamadasMs: 650, limiarMostrar: 0.35, maxCartoes: 4 },
  contexto: {
    loja: `${PRODUTO.loja}, online store of headphones (demo store, fictional prices)`,
    produto: `${PRODUTO.categoria} ${PRODUTO.nome}, ${PRODUTO.preco}, with noise cancelling and 40 h of battery`,
    como_os_sinais_chegam: 'the camera measures the face in the browser and the code turns the numbers into short words; the image does not leave the computer',
  },
  decisoes: [
    {
      id: 'percebido', tipo: 'choice', titulo: 'What the person feels',
      pergunta: 'A person is looking at the page of a product in an online store. The camera noticed the face signals (in words) and the code says where the mouse is. What is the person feeling NOW about the product? Weigh more the strong, recent signals that already last 1 s or more; a light signal under 1 s barely counts. The mouse position says what the reaction is about (price, photos, reviews…). If the person is talking, the moving mouth is not a signal (it is not surprise or a yawn). With the camera off the face cannot be seen: choose nada_claro, unless the mouse shows a clear reaction. If the signals are weak, missing or contradict each other, choose nada_claro.',
      opcoes: SENTIMENTOS.map(({ id, rotulo, icone, cor, desc }) => ({ id, rotulo, icone, cor, desc })),
    },
    {
      id: 'mostrar', tipo: 'choice', titulo: 'What the display shows',
      pergunta: 'You are the living display of this store and you can put ONE new module on the page now. Follow the store rules, in this order: (1) distracted, no face in the camera, or only light signals under 1 s → nada; (2) found it pricey (grimace, frowning brow or "no" with the head, with the mouse on the price) → parcelas; if the instalments are already on screen → mais_barata; (3) not interested (yawn, eyes closing, face leaning away) → video; (4) surprised → avaliacoes; (5) in doubt or comparing (frown away from the price, head tilted, mouse going back and forth between two parts) → comparar; if the comparison is already on screen → avaliacoes; a doubt older than 8 s, or with the comparison and the reviews already on screen → chat; (6) liked it (smile, "yes" with the head) → frete; if the shipping is already on screen → nada. With a neutral face or the camera off, the mouse still for 2 s or more on a place pulls its module: price → parcelas, shipping → frete, reviews → avaliacoes; mouse only moving → nada. The modules already on screen are not in the list.',
      opcoes: [...MODULOS, NADA].map(({ id, rotulo, icone, desc }) => ({ id, rotulo, icone, desc })),
    },
    {
      id: 'interromper', tipo: 'noul', titulo: 'Is it worth interrupting?', rotulo: 'change the page now', icone: '⚡', limiar: 0.5,
      pergunta: 'Is it worth changing the display NOW, putting a new module on the page? YES whenever there is a clear signal (strong, or lasting 1 s or more) of liking, finding it pricey, doubt, boredom or surprise that the display has not answered yet; or, with a neutral face or the camera off, the mouse still for 2 s or more on the price, the shipping or the reviews. NO only in these cases: (1) the camera is on and sees no face, or the person looks off the screen; (2) the face is neutral, with no expression (or the camera is off), and the mouse only moves around the page, even if the person is talking; (3) the signals are light and under 1 s, or contradict each other; (4) the display changed less than 2 s ago; (5) what is already on screen answers what the person feels (e.g.: they smile and tomorrow shipping has already appeared).',
    },
  ],
  jogadas: {
    // every ~1.5 s (if the signals changed): the face and the mouse in words + what the display already shows
    ler: {
      estado: (d) => ({
        sinais_do_rosto: lista(d.rosto, 8, 90).length ? lista(d.rosto, 8, 90) : ['ainda sem sinais do rosto'],
        mouse: corta(d.mouse, 120) || 'no mouse information',
        vitrine_agora: telaEmPalavras(naTela(d.na_tela)),
        ultima_mudanca: mudouEmPalavras(segundos(d.mudou)),
      }),
      perguntas: (d) => {
        const fora = naTela(d.na_tela).map((t) => t.id);
        let op = MODULOS.filter((m) => !fora.includes(m.id));
        if (op.length < 2) op = MODULOS;
        return [
          { chave: 'percebido', decisao: 'percebido' },
          { chave: 'mostrar', decisao: 'mostrar', opcoes: [...op, NADA].map(({ id, desc }) => ({ id, desc })) },
          { chave: 'interromper', decisao: 'interromper' },
        ];
      },
    },
  },
  // the tests use the SAME sentences the page generates (rosto.js → emPalavras)
  testes: [
    { titulo: 'smiling at the photos', jogada: 'ler', dados: { rosto: ['sorriso forte há 2 s'], mouse: 'mouse andando pelas FOTOS', na_tela: [], mudou: null },
      esperado: { percebido: 'gostou', mostrar: 'frete', interromper: true } },
    { titulo: 'grimace looking at the price', jogada: 'ler', dados: { rosto: ['testa franzida forte há 2 s', 'lábios apertados (boca tensa) há 1 s'], mouse: 'mouse parado sobre o PREÇO há 2 s', na_tela: [], mudou: null },
      esperado: { percebido: 'achou_caro', mostrar: 'parcelas', interromper: true } },
    { titulo: 'still pricey, with the instalments on screen', jogada: 'ler', dados: { rosto: ['testa franzida forte há 3 s', 'balançou a cabeça dizendo não agora há pouco'], mouse: 'mouse parado sobre o PREÇO há 3 s', na_tela: [{ id: 'parcelas', ha: 4 }], mudou: 4 },
      esperado: { percebido: 'achou_caro', mostrar: 'mais_barata', interromper: true } },
    { titulo: 'looked away', jogada: 'ler', dados: { rosto: ['olhando para fora da tela, para o lado, há 3 s'], mouse: 'mouse parado sobre as FOTOS há 4 s', na_tela: [{ id: 'frete', ha: 6 }], mudou: 6 },
      esperado: { percebido: 'distraido', mostrar: 'nada', interromper: false } },
    { titulo: 'left the camera', jogada: 'ler', dados: { rosto: ['nenhum rosto na frente da câmera há 4 s'], mouse: 'mouse parado longe do produto há 5 s', na_tela: [] },
      esperado: { percebido: 'distraido', mostrar: 'nada', interromper: false } },
    { titulo: 'yawn', jogada: 'ler', dados: { rosto: ['bocejou agora há pouco', 'olhos quase fechados há 2 s'], mouse: 'mouse parado longe do produto há 4 s', na_tela: [] },
      esperado: { percebido: 'sem_interesse', mostrar: 'video', interromper: true } },
    { titulo: 'surprise watching the video', jogada: 'ler', dados: { rosto: ['sobrancelhas levantadas e boca aberta, de repente (agora)'], mouse: 'mouse parado sobre o módulo «Vídeo em uso» há 2 s', na_tela: [{ id: 'video', ha: 5 }], mudou: 5 },
      esperado: { percebido: 'surpreso', mostrar: 'avaliacoes', interromper: true } },
    { titulo: 'neutral face', jogada: 'ler', dados: { rosto: ['rosto neutro, olhando para a tela, há 3 s'], mouse: 'mouse andando pela FICHA TÉCNICA', na_tela: [] },
      esperado: { percebido: 'nada_claro', mostrar: 'nada', interromper: false } },
    { titulo: 'going back and forth', jogada: 'ler', dados: { rosto: ['testa franzida leve há 2 s'], mouse: 'mouse indo e voltando entre as FOTOS e a FICHA TÉCNICA', na_tela: [] },
      esperado: { percebido: 'em_duvida', mostrar: 'comparar', interromper: true } },
    { titulo: 'head tilted at the comparison', jogada: 'ler', dados: { rosto: ['cabeça inclinada de lado há 2 s', 'lábios apertados (boca tensa) há 2 s'], mouse: 'mouse parado sobre o módulo «Comparar com o Max» há 3 s', na_tela: [{ id: 'comparar', ha: 5 }], mudou: 5 },
      esperado: { percebido: 'em_duvida', mostrar: 'avaliacoes', interromper: true } },
    { titulo: 'doubt that does not go away', jogada: 'ler', dados: { rosto: ['testa franzida leve há 9 s', 'cabeça inclinada de lado há 6 s'], mouse: 'mouse indo e voltando entre as AVALIAÇÕES e o módulo «Comparar com o Max»', na_tela: [{ id: 'comparar', ha: 12 }, { id: 'avaliacoes', ha: 6 }], mudou: 6 },
      esperado: { percebido: 'em_duvida', mostrar: 'chat', interromper: true } },
    { titulo: '"yes" with the head on Buy', jogada: 'ler', dados: { rosto: ['sorriso leve há 1 s', 'acenou com a cabeça dizendo sim agora há pouco'], mouse: 'mouse parado sobre o botão COMPRAR há 1 s', na_tela: [] },
      esperado: { percebido: 'gostou', mostrar: 'frete', interromper: true } },
    { titulo: 'smiling, shipping already on screen', jogada: 'ler', dados: { rosto: ['sorriso forte há 4 s'], mouse: 'mouse parado sobre o botão COMPRAR há 2 s', na_tela: [{ id: 'frete', ha: 3 }], mudou: 3 },
      esperado: { percebido: 'gostou', mostrar: 'nada', interromper: false } },
    { titulo: 'the display just changed', jogada: 'ler', dados: { rosto: ['testa franzida forte há 3 s'], mouse: 'mouse parado sobre o PREÇO há 3 s', na_tela: [{ id: 'parcelas', ha: 1 }], mudou: 1 },
      esperado: { percebido: 'achou_caro', mostrar: ['mais_barata', 'nada'], interromper: false } },
    { titulo: 'leaned their face away, bored', jogada: 'ler', dados: { rosto: ['afastou o rosto da tela agora há pouco', 'olhos quase fechados há 2 s'], mouse: 'mouse parado longe do produto há 6 s', na_tela: [] },
      esperado: { percebido: 'sem_interesse', mostrar: 'video', interromper: true } },
    { titulo: '"no" with the head at the price', jogada: 'ler', dados: { rosto: ['balançou a cabeça dizendo não agora há pouco'], mouse: 'mouse parado sobre o PREÇO há 2 s', na_tela: [] },
      esperado: { percebido: 'achou_caro', mostrar: ['parcelas', 'mais_barata'], interromper: true } },
    { titulo: 'looking at the phone', jogada: 'ler', dados: { rosto: ['olhando para fora da tela, para baixo, há 4 s'], mouse: 'mouse parado longe do produto há 5 s', na_tela: [{ id: 'parcelas', ha: 8 }], mudou: 8 },
      esperado: { percebido: 'distraido', mostrar: 'nada', interromper: false } },
    { titulo: 'eyes closing', jogada: 'ler', dados: { rosto: ['olhos quase fechados há 4 s'], mouse: 'mouse parado sobre a FICHA TÉCNICA há 6 s', na_tela: [] },
      esperado: { percebido: 'sem_interesse', mostrar: 'video', interromper: true } },
    { titulo: 'frowning at the reviews', jogada: 'ler', dados: { rosto: ['testa franzida leve há 2 s', 'lábios apertados (boca tensa) há 2 s'], mouse: 'mouse parado sobre as AVALIAÇÕES há 3 s', na_tela: [] },
      esperado: { percebido: 'em_duvida', mostrar: ['avaliacoes', 'troca', 'comparar'], interromper: true } },
    { titulo: 'wow at the photos', jogada: 'ler', dados: { rosto: ['sobrancelhas levantadas e olhos arregalados, de repente (agora)'], mouse: 'mouse parado sobre as FOTOS há 1 s', na_tela: [] },
      esperado: { percebido: 'surpreso', mostrar: ['avaliacoes', 'video'], interromper: true } },
    { titulo: 'leaned in smiling', jogada: 'ler', dados: { rosto: ['aproximou o rosto da tela agora há pouco', 'sorriso leve há 2 s'], mouse: 'mouse parado sobre as FOTOS há 2 s', na_tela: [] },
      esperado: { percebido: 'gostou', mostrar: ['frete', 'video', 'avaliacoes'], interromper: true } },
    { titulo: 'mouse on shipping, neutral face', jogada: 'ler', dados: { rosto: ['rosto neutro, olhando para a tela, há 4 s'], mouse: 'mouse parado sobre o FRETE há 3 s', na_tela: [] },
      esperado: { mostrar: 'frete', interromper: true } },
    { titulo: 'talking, no expression', jogada: 'ler', dados: { rosto: ['falando (a boca mexe porque está falando)', 'rosto neutro, olhando para a tela, há 3 s'], mouse: 'mouse andando pelas FOTOS', na_tela: [] },
      esperado: { percebido: 'nada_claro', interromper: false } },
    { titulo: 'still pricey, with the instalments and the Lite', jogada: 'ler', dados: { rosto: ['testa franzida forte há 4 s', 'lábios apertados (boca tensa) há 3 s'], mouse: 'mouse parado sobre o módulo «Versão mais barata» há 3 s', na_tela: [{ id: 'parcelas', ha: 12 }, { id: 'mais_barata', ha: 6 }], mudou: 6 },
      esperado: { percebido: 'achou_caro', mostrar: ['chat', 'troca', 'nada'] } },
    { titulo: 'talking and smiling', jogada: 'ler', dados: { rosto: ['falando (a boca mexe porque está falando)', 'sorriso forte há 2 s'], mouse: 'mouse andando pelas FOTOS', na_tela: [] },
      esperado: { percebido: 'gostou', mostrar: ['frete', 'video', 'avaliacoes'] } },
    { titulo: 'talking and frowning at the price', jogada: 'ler', dados: { rosto: ['falando (a boca mexe porque está falando)', 'testa franzida forte há 2 s'], mouse: 'mouse parado sobre o PREÇO há 2 s', na_tela: [] },
      esperado: { percebido: 'achou_caro', mostrar: 'parcelas', interromper: true } },
    { titulo: 'liked it, then frowned at the price', jogada: 'ler', dados: { rosto: ['testa franzida forte há 2 s'], mouse: 'mouse parado sobre o PREÇO há 2 s', na_tela: [{ id: 'frete', ha: 7 }], mudou: 7 },
      esperado: { percebido: 'achou_caro', mostrar: 'parcelas', interromper: true } },
    { titulo: 'camera off, mouse on the price', jogada: 'ler', dados: { rosto: ['câmera desligada: sem sinais do rosto, só o mouse'], mouse: 'mouse parado sobre o PREÇO há 3 s', na_tela: [] },
      esperado: { mostrar: 'parcelas', interromper: true } },
    { titulo: 'camera off, mouse on the reviews', jogada: 'ler', dados: { rosto: ['câmera desligada: sem sinais do rosto, só o mouse'], mouse: 'mouse parado sobre as AVALIAÇÕES há 2 s', na_tela: [{ id: 'parcelas', ha: 9 }], mudou: 9 },
      esperado: { mostrar: 'avaliacoes', interromper: true } },
    { titulo: 'camera off, mouse moving', jogada: 'ler', dados: { rosto: ['câmera desligada: sem sinais do rosto, só o mouse'], mouse: 'mouse andando pelas FOTOS', na_tela: [] },
      esperado: { percebido: 'nada_claro', mostrar: 'nada', interromper: false } },
  ],
};

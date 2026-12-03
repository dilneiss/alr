// Free-style look adjustments in the Voice Studio: "now I want to change the background to green", "now make all the fonts
// switch to caps lock", "now add a green and white gradient to the background". Contract: dev/CONTRATO-AJUSTES.md.
//
// The Jev still writes nothing. It CHOOSES values from a closed scheme of "style buttons" (the aj_* questions
// below, which go in the SAME call as the piece questions at POST /api/comando). The code turns every choice into a
// resolved `ajuste` (colors as #hex, factors as numbers); each piece's CSS applies the adjustments on top of it.
//
// Shared module: the server and the browser import this file. No Node dependency.
//
//   ajuste = { id, prop, pecas, elemento, valor, rotulo, comando, p }
//   id     = `${prop}|${pecas.join('+')}|${elemento}`   (pieces in the order site, posts, email, anuncios)
//            e.g. 'fundo|site|pagina', 'caixa|site+posts+email+anuncios|tudo'. A new adjustment with the same id REPLACES the previous one.
//   p      = probability that the command asks for this adjustment in its main question (1 − p("not requested")).
//   fundo  = { tipo, cores, direcao }: 'solida' → 1 color; 'degrade' → 2 colors (with a single color, the 2nd is a shade of it);
//            'escurecer'/'clarear' → cores = [the shade already resolved from the current palette background] or [] without the palette
//            (then the CSS darkens/lightens on top). Default direcao 'vertical'.
//   Pieces with no piece named in the sentence: the background belongs to the site (to all of them, with the "tudo" target); letters apply to all pieces,
//   except when the same sentence changes the background (then they go with it). With "in the carousels", "in the email"… the named piece applies.
//   At /api/comando, `modo` says what to apply: 'ajuste' → only the adjustments; 'biblioteca' → only `answers` (as before);
//   'ambos' → both; 'nenhum' → no visual command (description, undo, pin, conversation).

export const PECAS = ['site', 'posts', 'email', 'anuncios'];
export const ELEMENTOS = ['pagina', 'topo', 'secoes', 'cartoes', 'botoes', 'titulos', 'textos', 'menu', 'rodape', 'tudo'];
export const PROPS = ['fundo', 'caixa', 'tamanho', 'peso', 'espaco', 'cor_texto', 'sombra', 'italico', 'alinhamento'];

// thresholds calibrated with dev/avaliar-ajustes.mjs
export const LIMIAR = 0.5;        // an adjustment only exists if the Jev gives ≥ 50% that the command asks for it
export const LIMIAR_MODO = 0.6;   // and if the command is a visual adjustment (aj_modo: ajuste + ambos ≥ 60%) — an explicit color is exempt
                                  // (measured: with an adjustment requested the minimum was 0.90; library commands reached 0.50)
export const LIMIAR_ONDE = 0.4;   // below that, the "where" falls back to the default (page background; all letters)

// ------------------------------------------------------------------ named colors (English, with synonyms and shades)
// [id, name (singular, as in "green background"), #hex, synonyms the Jev reads and the code recognizes in the sentence]
const LISTA_CORES = [
  // neutrals
  ['white', 'white', '#ffffff', 'snow, pure white'],
  ['cream', 'cream', '#f5ecd7', 'ivory, off-white, pearl, vanilla'],
  ['beige', 'beige', '#e6d5b8', 'sand, straw, kraft'],
  ['light_gray', 'light-gray', '#e4e6ea', 'ice, gray-ice, very light gray'],
  ['gray', 'gray', '#9aa0a8', 'grey, mid-gray, medium gray'],
  ['graphite', 'graphite', '#363b44', 'dark gray, charcoal, anthracite'],
  ['black', 'black', '#111111', 'matte black, total dark'],
  ['silver', 'silver', '#c3c7ce', 'metallic, silver tone'],
  // reds and pinks
  ['red', 'red', '#d62828', 'bright red, scarlet'],
  ['wine', 'wine', '#6e1c2e', 'bordeaux, burgundy, marsala'],
  ['coral', 'coral', '#ff7a59', 'salmon'],
  ['rose', 'rose', '#ec6fa6', 'pinkish, mid pink, bubblegum'],
  ['light_pink', 'light-pink', '#f8d3e0', 'baby pink, rosé, blush'],
  ['pink', 'pink', '#ff2e88', 'shocking pink, magenta, fuchsia'],
  // oranges, yellows and golds
  ['orange', 'orange', '#f97316', 'tangerine, orange tone'],
  ['terracotta', 'terracotta', '#c4552b', 'burnt orange, brick, rust'],
  ['peach', 'peach', '#ffcba4', 'apricot, damask'],
  ['yellow', 'yellow', '#facc15', 'bright yellow, canary'],
  ['light_yellow', 'light-yellow', '#fbeea0', 'baby yellow, pastel yellow'],
  ['mustard', 'mustard', '#d4a017', 'ochre, burnt yellow'],
  ['gold', 'gold', '#c9a55c', 'golden, champagne'],
  // greens
  ['green', 'green', '#1f9d55', 'leaf green, flag green, grass green'],
  ['light_green', 'light-green', '#8fdca8', 'pastel green'],
  ['dark_green', 'dark-green', '#14532d', 'forest green, bottle green'],
  ['lime_green', 'lime-green', '#a3e635', 'lime, neon green, fluorescent green'],
  ['mint_green', 'mint-green', '#a7e8cf', 'mint'],
  ['olive_green', 'olive-green', '#6b7a2f', 'olive, military green, moss green, khaki'],
  ['sage', 'sage-green', '#8fa382', 'sage, grayish green, eucalyptus'],
  ['turquoise', 'turquoise', '#2ec4b6', 'water green, tiffany, aquamarine'],
  // blues and purples
  ['blue', 'blue', '#2563eb', 'royal blue, cobalt blue'],
  ['light_blue', 'light-blue', '#9cc9f5', 'baby blue, sky blue, pastel blue'],
  ['navy', 'navy', '#1b2a4e', 'navy blue, dark blue, night blue'],
  ['petrol', 'petrol-blue', '#0f5f68', 'petrol'],
  ['cyan', 'cyan', '#22c3e6', 'pool blue, blue turquoise'],
  ['purple', 'purple', '#6d28d9', 'violet, grape'],
  ['lilac', 'lilac', '#c4b5fd', 'lavender, light purple'],
  // browns
  ['brown', 'brown', '#7b4a2d', 'chestnut'],
  ['coffee', 'coffee', '#4a2c20', 'chocolate, dark brown, cocoa'],
  ['caramel', 'caramel', '#c58940', 'honey, copper, bronze, amber'],
  ['nude', 'nude', '#e3c1ad', 'skin tone, rosy beige'],
];
export const CORES = LISTA_CORES.map(([id, nome, hex, sin]) => ({ id, nome, hex, sinonimos: sin.split(',').map((s) => s.trim()).filter(Boolean) }));
export const COR = Object.fromEntries(CORES.map((c) => [c.id, c]));

// brand colors: resolved with the current palette the client sends in `marca.cores` (pri, sec, acc…)
export const CORES_MARCA = {
  brand_color: { chave: 'pri', nome: 'brand color', jev: 'The existing main brand color ("brand color", "our color", "logo color", "main color")' },
  brand_secondary: { chave: 'sec', nome: 'brand secondary color', jev: 'The second brand color ("brand secondary color")' },
  brand_accent: { chave: 'acc', nome: 'brand accent color', jev: 'The brand accent or highlight color ("accent color", "highlight color")' },
};

// ------------------------------------------------------------------ color: small utilities (no dependency on js/util.mjs)
const hex2 = (n) => Math.max(0, Math.min(255, Math.round(n))).toString(16).padStart(2, '0');
export function normalizarHex(h) {
  let s = String(h || '').trim().replace(/^#/, '').toLowerCase();
  if (!/^([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/.test(s)) return null;
  if (s.length === 3) s = s.split('').map((c) => c + c).join('');
  return '#' + s.slice(0, 6); // the alpha channel (#rrggbbaa) is discarded: the adjustment is always opaque
}
const rgb = (h) => { const n = parseInt(h.slice(1), 16); return [(n >> 16) & 255, (n >> 8) & 255, n & 255]; };
const doRgb = (r, g, b) => '#' + hex2(r) + hex2(g) + hex2(b);
export function misturar(a, b, t) { const A = rgb(a), B = rgb(b); return doRgb(A[0] + (B[0] - A[0]) * t, A[1] + (B[1] - A[1]) * t, A[2] + (B[2] - A[2]) * t); }
export function luminancia(h) {
  const [r, g, b] = rgb(h).map((v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}
function hslParaHex(h, s, l) {
  h = ((h % 360) + 360) % 360; s = Math.max(0, Math.min(1, s)); l = Math.max(0, Math.min(1, l));
  const c = (1 - Math.abs(2 * l - 1)) * s, x = c * (1 - Math.abs(((h / 60) % 2) - 1)), m = l - c / 2;
  const [r, g, b] = h < 60 ? [c, x, 0] : h < 120 ? [x, c, 0] : h < 180 ? [0, c, x] : h < 240 ? [0, x, c] : h < 300 ? [x, 0, c] : [c, 0, x];
  return doRgb((r + m) * 255, (g + m) * 255, (b + m) * 255);
}
// second color of a gradient requested with a single color ("green gradient"): a much lighter shade (or a darker one, if the color is already light)
const tomDoDegrade = (h) => (luminancia(h) > 0.6 ? misturar(h, '#000000', 0.22) : misturar(h, '#ffffff', 0.72));

// ------------------------------------------------------------------ text: normalization to find keywords
const semAcento = (s) => String(s || '').normalize('NFD').replace(/[\u0300-\u036f]/g, '');
const norm = (s) => semAcento(s).toLowerCase();

// ------------------------------------------------------------------ deterministic color reader (#hex, rgb(), hsl())
// It takes precedence over the Jev: the color written in code in the sentence is the color used. Each color's role (background × letters) comes from
// the nearest strong keyword BEFORE it ("background", "bg", "gradient" × "letters", "text", "font", "titles");
// with none before, the first one after applies; an element with both background and text ("buttons", "top", "cards") with no strong keyword = background.
const RE_COR = /#([0-9a-f]{8}|[0-9a-f]{6}|[0-9a-f]{3})(?![0-9a-z])|\brgba?\(\s*(\d{1,3}(?:\.\d+)?)\s*[,\s]\s*(\d{1,3}(?:\.\d+)?)\s*[,\s]\s*(\d{1,3}(?:\.\d+)?)\s*(?:[,/]\s*[\d.]+%?\s*)?\)|\bhsla?\(\s*(-?\d{1,3}(?:\.\d+)?)(?:deg)?\s*[,\s]\s*(\d{1,3}(?:\.\d+)?)%\s*[,\s]\s*(\d{1,3}(?:\.\d+)?)%\s*(?:[,/]\s*[\d.]+%?\s*)?\)/gi;
const RE_FORTE_FUNDO = /\b(backgrounds?|background|bg|gradients?|gradient|plane of background)\b/g;
const RE_FORTE_TEXTO = /\b(letters?|texts?|fonts?|titles?|subtitles?|writing|words?|typography|characters)\b/g;
const RE_CONTEINER = /\b(button|buttons|card|cards|top|menu|header|footer|section|sections|band|bands|page|site|banner)\b/g;

function ultimaForte(trecho) {
  let melhor = null;
  for (const [re, papel] of [[RE_FORTE_FUNDO, 'fundo'], [RE_FORTE_TEXTO, 'texto']]) {
    re.lastIndex = 0;
    let m;
    while ((m = re.exec(trecho))) if (!melhor || m.index > melhor.i) melhor = { i: m.index, papel };
  }
  return melhor && melhor.papel;
}
function primeiraForte(trecho) {
  let melhor = null;
  for (const [re, papel] of [[RE_FORTE_FUNDO, 'fundo'], [RE_FORTE_TEXTO, 'texto']]) {
    re.lastIndex = 0;
    const m = re.exec(trecho);
    if (m && (!melhor || m.index < melhor.i)) melhor = { i: m.index, papel };
  }
  return melhor && melhor.papel;
}

// → [{ hex, ini, fim, bruto, papel: 'fundo' | 'texto' | null }] in sentence order (indices of the accent-free, lowercase text)
export function lerCores(frase) {
  const baixo = norm(frase);
  const achadas = [];
  RE_COR.lastIndex = 0;
  let m;
  while ((m = RE_COR.exec(baixo))) {
    let hex = null;
    if (m[1]) hex = normalizarHex(m[1]);
    else if (m[2] != null) { const v = [m[2], m[3], m[4]].map(Number); if (v.every((x) => x >= 0 && x <= 255)) hex = doRgb(...v); }
    else if (m[5] != null) { const s = +m[6], l = +m[7]; if (s <= 100 && l <= 100) hex = hslParaHex(+m[5], s / 100, l / 100); }
    if (hex) achadas.push({ hex, ini: m.index, fim: m.index + m[0].length, bruto: m[0] });
  }
  achadas.forEach((c, i) => {
    const antes = baixo.slice(i ? achadas[i - 1].fim : 0, c.ini);
    const depois = baixo.slice(c.fim, i + 1 < achadas.length ? achadas[i + 1].ini : baixo.length);
    c.papel = ultimaForte(antes) || null;
    if (!c.papel && i && /^\s*(and|to|for|with|,|-|→|->)?\s*$/.test(antes)) c.papel = achadas[i - 1].papel; // "gradient from #111 to #222"
    if (!c.papel) c.papel = primeiraForte(depois) || null;
    if (!c.papel) { RE_CONTEINER.lastIndex = 0; if (RE_CONTEINER.test(antes) || (RE_CONTEINER.lastIndex = 0, RE_CONTEINER.test(depois))) c.papel = 'fundo'; }
  });
  return achadas;
}

// does the named color appear written in the sentence? ("green", "white", "navy") — used only to fit a code color
// next to a named color in the same gradient
function posicaoDaCor(id, baixo) {
  const c = COR[id];
  if (!c) return -1;
  let pos = -1;
  for (const t of [c.nome, ...c.sinonimos]) {
    const base = norm(t).replace(/[-\s]+/g, '[-\\s]?');
    const m = new RegExp(`(^|[^a-z])(${base})(s|es)?(?![a-z])`).exec(baixo);
    if (m && (pos < 0 || m.index < pos)) pos = m.index + m[1].length;
  }
  return pos;
}

// ------------------------------------------------------------------ brand: current palette sent by the client
// Accepts { cores: { pri, sec, acc, bg, ink, ... } } and keeps only valid #hex values.
export function lerMarca(m) {
  const c = m && typeof m === 'object' && m.cores && typeof m.cores === 'object' ? m.cores : null;
  if (!c) return null;
  const cores = {};
  for (const k of ['bg', 'surf', 'ink', 'muted', 'pri', 'sec', 'acc']) { const h = normalizarHex(c[k]); if (h) cores[k] = h; }
  return Object.keys(cores).length ? { cores } : null;
}

// color id chosen by the Jev → { hex, nome } (null if it cannot be resolved, e.g. "brand color" without the palette)
export function resolverCor(id, marca) {
  if (COR[id]) return { hex: COR[id].hex, nome: COR[id].nome };
  const cm = CORES_MARCA[id];
  if (cm) { const hex = marca && marca.cores && normalizarHex(marca.cores[cm.chave]); return hex ? { hex, nome: cm.nome } : null; }
  return null;
}

// ------------------------------------------------------------------ the adjustment questions (typed, closed)
// All of them are `choice` with a "not requested"/"none"/"does not say" option. They go in the SAME call as the piece questions.
const escolha = (instructions, criteria) => ({ type: 'choice', instructions, criteria });
function criteriosCor(extra) {
  const out = { ...extra };
  for (const c of CORES) out[c.id] = c.sinonimos.length ? `${c.nome.charAt(0).toUpperCase() + c.nome.slice(1)} (${c.sinonimos.join(', ')})` : c.nome;
  for (const [id, c] of Object.entries(CORES_MARCA)) out[id] = c.jev;
  return out;
}

export const PERGUNTAS_AJUSTE = {
  aj_modo: escolha('Does the person COMMAND ask to switch to another ready-made option, ask for an exact visual adjustment, both, or no visual change?', {
    biblioteca: 'Switch to another ready-made option or change the style without giving an exact value: another logo, another palette ("change the colors", "darker, more elegant colors"), another font, another layout, another title, "more modern", "more elegant", "badge style", "more fun", "more eye-catching"',
    ajuste: 'An exact, one-off visual adjustment: BACKGROUND color or gradient, button color, caps or lowercase (caps lock, uppercase, lowercase), larger or smaller letters, bold, italic, letter spacing, letter color or shadow, alignment',
    ambos: 'Both things in the same sentence: switch to another ready-made option AND an exact visual adjustment (e.g. "change the font to a more modern one and put everything in caps")',
    nenhum: 'Does not ask for a visual change: describes the business, asks to undo or revert, compliments, or is conversation',
  }),
  aj_pecas: escolha('Which piece does the command want the adjustment in?', {
    nao_diz: 'The command does not say the piece',
    site: 'On the site, on the page, on the landing page',
    posts: 'In the Instagram carousels or posts',
    email: 'In the marketing email',
    anuncios: 'In the ads, in the banners',
    todas: 'In all pieces at the same time ("in everything", "in all pieces", "everywhere")',
  }),
  aj_fundo: escolha('Does the command ask to change the BACKGROUND color of the page or of an element (top, sections, cards, buttons, menu, footer)? "Green buttons" is also a background color, the buttons\' background. Changing the brand color palette is not a background color.', {
    nao_pedido: 'The command does not ask to change the background color',
    solida: 'Single-color background (e.g. "green background", "black background", "blue buttons", "background #1a7f3c")',
    degrade: 'Two-color gradient background (e.g. "green and white gradient", "gradient from blue to purple")',
    escurecer: 'Darker background, without naming the color (e.g. "darken the background", "darker background")',
    clarear: 'Lighter background, without naming the color (e.g. "lighten the background", "lighter background")',
  }),
  aj_fundo_onde: escolha('If the command changes a background color, where is that background?', {
    pagina: 'The whole background of the piece: the site page, the carousel slide, the email or the banner (it is the default when it only says "background" or "bg")',
    topo: 'Only the top, the first part, the main banner',
    secoes: 'The bands and middle sections of the page',
    cartoes: 'The cards and boxes inside the piece',
    botoes: 'The buttons',
    menu: 'The menu, the top bar, the header',
    rodape: 'The footer, the bottom part of the page',
  }),
  aj_cor1: escolha('What is the FIRST color the command asks for a BACKGROUND: the page\'s or an element\'s, such as buttons, top, cards, menu or footer ("green buttons" → green)? In a gradient, it is the color mentioned first. Do not confuse it with the letters\' color. If the command does not ask for a background color, choose none.', criteriosCor({ nenhuma: 'None: the command does not ask for a background color' })),
  aj_cor2: escolha('In a BACKGROUND gradient (page or element), what is the SECOND color the command asks for (the color mentioned later)? If the requested background is a single color, or there is no gradient, choose none.', criteriosCor({ nenhuma: 'None: there is no second background color' })),
  aj_direcao: escolha('If the command asks for a gradient, in which direction?', {
    nao_diz: 'Does not say the direction, or it is not a gradient',
    vertical: 'From top to bottom',
    horizontal: 'From left to right, from one side to the other',
    diagonal: 'Diagonally, from one corner to the other',
    radial: 'From the center outward, circular, radial',
  }),
  aj_caixa: escolha('Does the command ask to change uppercase and lowercase letters?', {
    nao_pedido: 'Does not mention uppercase or lowercase',
    maiusculas: 'Everything in UPPERCASE: caps, caps lock, big letters',
    minusculas: 'Everything in lowercase: no uppercase at all',
    capitalizada: 'First Letter Of Each Word Capitalized',
    normal: 'Back to normal: remove the uppercase, remove caps lock, undo the capitals',
  }),
  aj_tamanho: escolha('Does the command ask to change the SIZE of the letters?', {
    nao_pedido: 'Does not mention the letter size',
    bem_menor: 'Much smaller letters',
    menor: 'Slightly smaller letters, shrink the type',
    maior: 'Slightly larger letters, enlarge the type',
    bem_maior: 'Much larger letters, huge',
  }),
  aj_peso: escolha('Does the command ask for thicker or thinner letters?', {
    nao_pedido: 'Does not mention the letter weight',
    negrito: 'Bold, thicker letters, stronger, heavier',
    fino: 'Thinner, lighter letters, not bold',
  }),
  aj_espaco: escolha('Does the command ask to change the spacing BETWEEN LETTERS (not between sections or lines)?', {
    nao_pedido: 'Does not mention letter spacing',
    amplo: 'More spaced letters, further apart from each other',
    junto: 'Tighter letters, closer together',
  }),
  aj_cor_texto: escolha('What color does the command ask for the LETTERS (texts, titles, fonts)? Do not confuse it with the background color.', criteriosCor({
    nenhuma: 'None: the command does not ask for a letter color',
    claras: 'Lighter letters, without naming the color',
    escuras: 'Darker letters, without naming the color',
  })),
  aj_sombra: escolha('Does the command ask for a shadow?', {
    nao_pedido: 'Does not mention a shadow',
    com: 'With a shadow, shadowed, shadow effect',
    sem: 'No shadow, remove the shadow',
  }),
  aj_italico: escolha('Does the command ask for italic letters?', {
    nao_pedido: 'Does not mention italics',
    sim: 'In italics, slanted letters',
    nao: 'Remove the italics, straight letters',
  }),
  aj_alinhamento: escolha('Does the command ask to change the text alignment?', {
    nao_pedido: 'Does not mention alignment',
    centro: 'Centered, in the middle',
    esquerda: 'Left aligned',
  }),
  aj_onde: escolha('On which letters does the command want the letter change (case, size, bold, italic, spacing, color, shadow or alignment)?', {
    tudo: 'On all letters and texts ("all fonts", "everything", "the letters") — it is the default',
    titulos: 'Only on the titles',
    textos: 'Only on body texts, paragraphs and descriptions',
    botoes: 'Only on the buttons',
    cartoes: 'Only on the cards and boxes',
    topo: 'Only on the top, the main banner',
    menu: 'Only on the menu, the top bar',
    rodape: 'Only on the footer',
  }),
};
export const IDS_AJUSTE = Object.keys(PERGUNTAS_AJUSTE);
export function perguntasAjuste() { return PERGUNTAS_AJUSTE; }

// ------------------------------------------------------------------ reading the Jev answers
const probs = (a) => (a && a.probabilities) || {};
// probability that the command asks for SOMETHING in this question = 1 − p("null" options)
function pPedido(a, nulas) { const p = probs(a); return a ? Math.max(0, 1 - nulas.reduce((s, k) => s + (p[k] || 0), 0)) : 0; }
// most likely option outside the "null" ones
function melhor(a, nulas = []) {
  let k = null, v = -1;
  for (const [o, p] of Object.entries(probs(a))) if (!nulas.includes(o) && p > v) { k = o; v = p; }
  return [k, Math.max(0, v)];
}
const arred = (p) => Math.round(p * 100) / 100;

export function idAjuste(prop, pecas, elemento) { return `${prop}|${pecas.join('+')}|${elemento}`; }
const ordenarPecas = (lista) => PECAS.filter((p) => lista.includes(p));

// pieces of the adjustment: the piece the command names ("in the carousels", "in all pieces"); otherwise the target piece of the router.
// No piece: the BACKGROUND belongs to the site (or to everything, if the target is "tudo"); the LETTERS apply to all pieces (typography belongs to the
// brand: "remove caps lock" must hit the same id as "all fonts in caps lock"), except when the same sentence changes
// the background: then the letters go with the background ("black background with white letters" does not leave white letters on a light piece).
function pecasDoComando(A, alvo) {
  const [k, p] = melhor(A.aj_pecas, ['nao_diz']);
  const dita = k && p >= LIMIAR ? (k === 'todas' ? PECAS.slice() : [k]) : PECAS.includes(alvo) ? [alvo] : null;
  return {
    fundo: dita || (alvo === 'tudo' ? PECAS.slice() : ['site']),
    letras: (comFundo) => dita || (comFundo ? null : PECAS.slice()),
  };
}

const FATOR = { bem_menor: 0.85, menor: 0.93, maior: 1.1, bem_maior: 1.22 };

// answers: the Jev answers to the aj_* questions (may come together with the piece ones; other keys are ignored)
// comando: the person's sentence; alvo: the router target; marca: { cores: { pri, sec, acc, bg, ... } } (current palette)
export function interpretarAjustes(answers, comando, alvo, marca) {
  const A = answers || {};
  const texto = String(comando || '').trim();
  if (alvo === 'logo' || alvo === 'slogan') return []; // the logo and the slogan have their own options in the library
  const explicitas = lerCores(texto);
  const pm = probs(A.aj_modo);
  const pModo = (pm.ajuste || 0) + (pm.ambos || 0);
  if (!A.aj_modo && !explicitas.length) return [];
  if (pModo < LIMIAR_MODO && !explicitas.some((c) => c.papel)) return [];

  const mk = lerMarca(marca);
  const baixo = norm(texto);
  const P = pecasDoComando(A, alvo);
  const pecasFundo = ordenarPecas(P.fundo);
  const out = [];
  const add = (prop, elemento, valor, p, nomes, pecas) => {
    const aj = { id: idAjuste(prop, pecas, elemento), prop, pecas: pecas.slice(), elemento, valor, rotulo: '', comando: texto, p: arred(p) };
    aj.rotulo = rotuloAjuste(aj, nomes);
    out.push(aj);
  };

  // ----- colors written in code (#hex, rgb(), hsl()): they beat the named color the Jev chose for the same place
  const expFundo = explicitas.filter((c) => c.papel === 'fundo');
  const expTexto = explicitas.filter((c) => c.papel === 'texto');
  const expSolta = explicitas.filter((c) => !c.papel);
  const falaDegrade = /degrad|gradien/.test(baixo);

  // ----- background
  const pFundo = pPedido(A.aj_fundo, ['nao_pedido']);
  let [tipoFundo] = melhor(A.aj_fundo, ['nao_pedido']);
  const pTexto = pPedido(A.aj_cor_texto, ['nenhuma']);
  const querTextoCor = pTexto >= LIMIAR;
  let fundoPedido = pFundo >= LIMIAR && !!tipoFundo;
  // code color with no clear role: it goes to the background, unless the command only asks for a letter color
  const codFundo = expFundo.length ? expFundo : fundoPedido || !querTextoCor ? expSolta : [];
  if (codFundo.length) {
    if (!fundoPedido) { fundoPedido = true; tipoFundo = 'solida'; } // "an explicit color in the sentence always wins"
    if (tipoFundo === 'escurecer' || tipoFundo === 'clarear') tipoFundo = 'solida';
    if (tipoFundo === 'solida' && codFundo.length >= 2 && falaDegrade) tipoFundo = 'degrade';
  }
  if (fundoPedido) {
    const [ondeF, pOndeF] = melhor(A.aj_fundo_onde);
    const elemento = ondeF && pOndeF >= LIMIAR_ONDE ? ondeF : 'pagina';
    const [dir, pDir] = melhor(A.aj_direcao, ['nao_diz']);
    const direcao = dir && pDir >= LIMIAR ? dir : 'vertical';
    // Jev colors (named), in the requested order
    const jev = [];
    for (const q of ['aj_cor1', 'aj_cor2']) {
      const [id] = melhor(A[q], ['nenhuma']);
      if (id && pPedido(A[q], ['nenhuma']) >= LIMIAR) { const r = resolverCor(id, mk); if (r && !jev.some((x) => x.hex === r.hex)) jev.push({ ...r, id, pos: posicaoDaCor(id, baixo) }); }
    }
    let cores = [], nomes = [];
    if (tipoFundo === 'solida') {
      const c = codFundo[0] ? { hex: codFundo[0].hex, nome: codFundo[0].hex.toUpperCase() } : jev[0];
      if (c) { cores = [c.hex]; nomes = [c.nome]; }
    } else if (tipoFundo === 'degrade') {
      let lista;
      if (codFundo.length >= 2) lista = codFundo.slice(0, 2).map((c) => ({ hex: c.hex, nome: c.hex.toUpperCase(), pos: c.ini }));
      else if (codFundo.length === 1) {
        const cod = { hex: codFundo[0].hex, nome: codFundo[0].hex.toUpperCase(), pos: codFundo[0].ini };
        const comNome = jev.find((x) => x.pos >= 0); // a named color written in the sentence joins the code color
        lista = comNome ? [cod, comNome].sort((a, b) => a.pos - b.pos) : [cod];
      } else lista = jev.slice(0, 2);
      if (lista.length === 1) lista.push({ hex: tomDoDegrade(lista[0].hex), nome: luminancia(lista[0].hex) > 0.6 ? 'darker shade' : 'lighter shade' });
      if (lista.length) { cores = lista.map((x) => x.hex); nomes = lista.map((x) => x.nome); }
    } else if (tipoFundo === 'escurecer' || tipoFundo === 'clarear') {
      // relative to the current background: with the palette, it already goes resolved to a shade; without it, cores = [] and the CSS darkens/lightens on top
      const bg = mk && mk.cores && mk.cores.bg;
      if (bg) {
        const claro = luminancia(bg) > 0.4;
        cores = [tipoFundo === 'escurecer' ? misturar(bg, '#000000', claro ? 0.35 : 0.45) : misturar(bg, '#ffffff', claro ? 0.6 : 0.25)];
        nomes = [tipoFundo === 'escurecer' ? 'darker shade' : 'lighter shade'];
      }
    }
    // color requested but impossible to resolve (e.g. "brand color" without the palette): no background adjustment, instead of a wrong color
    if (cores.length || tipoFundo === 'escurecer' || tipoFundo === 'clarear') add('fundo', elemento, { tipo: tipoFundo, cores, direcao }, pFundo, nomes, pecasFundo);
  }
  const pecasLetras = ordenarPecas(P.letras(out.length > 0) || pecasFundo);

  // ----- letters: where
  const [ondeT, pOndeT] = melhor(A.aj_onde);
  const ondeLetras = ondeT && pOndeT >= LIMIAR_ONDE ? ondeT : 'tudo';

  const simples = [
    ['caixa', 'aj_caixa', ['maiusculas', 'minusculas', 'capitalizada', 'normal']],
    ['peso', 'aj_peso', ['negrito', 'fino']],
    ['espaco', 'aj_espaco', ['amplo', 'junto']],
    ['sombra', 'aj_sombra', ['com', 'sem']],
    ['italico', 'aj_italico', ['sim', 'nao']],
    ['alinhamento', 'aj_alinhamento', ['centro', 'esquerda']],
  ];
  const ordem = [];
  for (const [prop, q, validos] of simples) {
    const p = pPedido(A[q], ['nao_pedido']);
    const [v] = melhor(A[q], ['nao_pedido']);
    if (p >= LIMIAR && validos.includes(v)) ordem.push([prop, v, p]);
  }
  // size: first the direction (larger × smaller), then how much
  {
    const pr = probs(A.aj_tamanho);
    const p = pPedido(A.aj_tamanho, ['nao_pedido']);
    if (p >= LIMIAR) {
      const mais = (pr.maior || 0) + (pr.bem_maior || 0), menos = (pr.menor || 0) + (pr.bem_menor || 0);
      const k = mais >= menos ? ((pr.bem_maior || 0) > (pr.maior || 0) ? 'bem_maior' : 'maior') : ((pr.bem_menor || 0) > (pr.menor || 0) ? 'bem_menor' : 'menor');
      ordem.push(['tamanho', FATOR[k], p]);
    }
  }
  // letter color: code color > Jev named color; "lighter"/"darker" with no color
  {
    const cod = expTexto[0] || (querTextoCor ? expSolta.find((c) => !codFundo.includes(c)) : null);
    if (cod) ordem.push(['cor_texto', { cor: cod.hex }, pTexto, [cod.hex.toUpperCase()]]);
    else if (querTextoCor) {
      const [id] = melhor(A.aj_cor_texto, ['nenhuma']);
      if (id === 'claras') ordem.push(['cor_texto', 'claro', pTexto]);
      else if (id === 'escuras') ordem.push(['cor_texto', 'escuro', pTexto]);
      else { const r = resolverCor(id, mk); if (r) ordem.push(['cor_texto', { cor: r.hex }, pTexto, [r.nome]]); }
    }
  }
  const ORDEM_PROPS = ['caixa', 'tamanho', 'peso', 'espaco', 'cor_texto', 'sombra', 'italico', 'alinhamento'];
  ordem.sort((a, b) => ORDEM_PROPS.indexOf(a[0]) - ORDEM_PROPS.indexOf(b[0]));
  for (const [prop, valor, p, nomes] of ordem) add(prop, ondeLetras, valor, p, nomes, pecasLetras);
  return out;
}

// command mode: 'biblioteca' (switch to a ready-made option, as before) · 'ajuste' · 'ambos' · 'nenhum'
// temBiblioteca: the target has library questions (or is "tudo", which rebuilds everything from the speech).
export function modoDoComando({ tipo, answers, ajustes, temBiblioteca }) {
  if (tipo !== 'comando_de_edicao') return 'nenhum';
  const pm = probs(answers && answers.aj_modo);
  const pBib = (pm.biblioteca || 0) + (pm.ambos || 0);
  if (ajustes && ajustes.length) return temBiblioteca && pBib >= LIMIAR ? 'ambos' : 'ajuste';
  return temBiblioteca ? 'biblioteca' : 'nenhum';
}

// ------------------------------------------------------------------ short label generated from the value
const NOME_POR_HEX = Object.fromEntries(CORES.map((c) => [c.hex, c.nome]));
const nomeCor = (hex, nome) => nome || NOME_POR_HEX[normalizarHex(hex)] || String(hex || '').toUpperCase();
const FUNDO_DE = { pagina: 'Background', topo: 'Top background', secoes: 'Section background', cartoes: 'Card background', botoes: 'Buttons', menu: 'Menu background', rodape: 'Footer background', titulos: 'Title background', textos: 'Text background', tudo: 'All backgrounds' };
const EM_ONDE = { tudo: 'everywhere', titulos: 'on the titles', textos: 'on the texts', botoes: 'on the buttons', cartoes: 'on the cards', topo: 'on the top', menu: 'on the menu', rodape: 'on the footer', pagina: 'on the page', secoes: 'on the sections' };
const COR_DE = { tudo: 'Letter color', titulos: 'Title color', textos: 'Text color', botoes: 'Button letter color', cartoes: 'Card letter color', topo: 'Top letter color', menu: 'Menu letter color', rodape: 'Footer letter color', pagina: 'Letter color', secoes: 'Section letter color' };
const NOME_PECA = { site: 'site', posts: 'carousels', email: 'email', anuncios: 'ads' };

export function rotuloAjuste(aj, nomes) {
  if (!aj || !aj.prop) return '';
  const el = aj.elemento || 'tudo', v = aj.valor;
  const todas = Array.isArray(aj.pecas) && PECAS.every((p) => aj.pecas.includes(p));
  const pecasTxt = !Array.isArray(aj.pecas) || (aj.pecas.length === 1 && aj.pecas[0] === 'site') ? '' : todas ? 'all pieces' : aj.pecas.map((p) => NOME_PECA[p] || p).join(', ');
  let onde = EM_ONDE[el] || '';
  let sufixo = pecasTxt ? ` (${pecasTxt})` : '';
  if (el === 'tudo' && todas) { onde = 'on all pieces'; sufixo = ''; }
  let r;
  switch (aj.prop) {
    case 'fundo': {
      const base = FUNDO_DE[el] || 'Background', plural = el === 'botoes';
      const cs = (v && v.cores) || [], ns = cs.map((h, i) => nomeCor(h, nomes && nomes[i]));
      const liga = (n) => (/^[a-z-]+ color$/.test(n) ? `in ${n}` : plural ? `in ${n}` : n);
      if (v && v.tipo === 'degrade') r = `${base} in a gradient ${ns.join(' → ')}${v.direcao && v.direcao !== 'vertical' ? ` (${{ horizontal: 'horizontal', diagonal: 'diagonal', radial: 'from the center' }[v.direcao] || v.direcao})` : ''}`;
      else if (v && v.tipo === 'escurecer') r = `${base} darker${plural ? 's' : ''}`;
      else if (v && v.tipo === 'clarear') r = `${base} lighter${plural ? 's' : ''}`;
      else r = `${base} ${liga(ns[0] || '')}`.trim();
      break;
    }
    case 'caixa': r = `${{ maiusculas: 'Uppercase', minusculas: 'Lowercase', capitalizada: 'Title case', normal: 'Normal case' }[v] || 'Case'} ${onde}`; break;
    case 'tamanho': r = `Letters ${v >= 1.15 ? 'much larger' : v > 1 ? 'larger' : v <= 0.88 ? 'much smaller' : 'smaller'} ${onde}`; break;
    case 'peso': r = `${v === 'fino' ? 'Thin letters' : 'Bold'} ${onde}`; break;
    case 'espaco': r = `${v === 'junto' ? 'Tighter' : 'More spaced'} letters ${onde}`; break;
    case 'cor_texto':
      if (v === 'claro' || v === 'escuro') r = `${v === 'claro' ? 'Lighter' : 'Darker'} letters ${onde}`;
      else { r = `${COR_DE[el] || 'Letter color'}: ${nomeCor(v && v.cor, nomes && nomes[0])}`; if (el === 'tudo' && todas) sufixo = ' (all pieces)'; }
      break;
    case 'sombra': r = `${v === 'sem' ? 'No shadow' : 'Shadow'} ${el === 'tudo' && !todas ? 'on the letters' : onde}`; break;
    case 'italico': r = `${v === 'nao' ? 'No italics' : 'Italic'} ${onde}`; break;
    case 'alinhamento':
      r = el === 'tudo' ? `Text ${v === 'esquerda' ? 'left aligned' : 'centered'}${todas ? ' on all pieces' : ''}` : `${v === 'esquerda' ? 'Left aligned' : 'Centered'} ${onde}`;
      break;
    default: r = aj.prop;
  }
  return (r.trim() + sufixo).replace(/\s+/g, ' ');
}

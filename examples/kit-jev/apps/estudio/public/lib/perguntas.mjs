// Builds the typed questions sent to the Jev — 6 groups, one per artifact, triggered IN PARALLEL at every pause in the speech.
// Used by the server (to call the Jev) and by the page (X-Ray labels). Every creative choice comes from here.
import * as B from './biblioteca.mjs';
import { ICONES } from './icones.mjs';

const choice = (instructions, lista, rot = (o) => o.rotulo) => ({
  q: { type: 'choice', instructions, criteria: Object.fromEntries(lista.map((o) => [o.id, o.jev])) },
  opcoes: Object.fromEntries(lista.map((o) => [o.id, rot(o)])),
});
const score = (instructions, niveis, rotulos) => ({ q: { type: 'score', instructions, criteria: niveis }, opcoes: Object.fromEntries(rotulos.map((r, i) => [String(i), r])) });
const noul = (instructions, sim, nao) => ({ q: { type: 'noul', instructions, ...(sim ? { criteria: { true: sim, false: nao } } : {}) }, opcoes: null });

export const CONTEXTO = 'Live voice transcript (may be incomplete and without punctuation) of a person describing their own business. '
  + 'Based on it we will create a website, visual identity, Instagram carousels, marketing email (template and signature) and display ads. '
  + 'If the person changes their mind or corrects something mid-speech, whatever they said last wins.';

export function estado(texto) {
  return { fala_da_pessoa: texto, contexto: CONTEXTO };
}

export const GRUPOS = [
  { id: 'entender', rotulo: 'Understanding', icone: '🧠', painel: 'todos' },
  { id: 'site', rotulo: 'Website', icone: '🌐', painel: 'site' },
  { id: 'marca', rotulo: 'Visual identity', icone: '🎨', painel: 'marca' },
  { id: 'posts', rotulo: 'Carousels', icone: '📸', painel: 'posts' },
  { id: 'email', rotulo: 'Marketing email', icone: '✉️', painel: 'email' },
  { id: 'anuncios', rotulo: 'Ads', icone: '📣', painel: 'anuncios' },
];

// meta[qid] = { grupo, rotulo, tipo, opcoes, livre }  (livre = can be re-drawn in "Another version")
function montar() {
  const G = { entender: {}, site: {}, marca: {}, posts: {}, email: {}, anuncios: {} };
  const meta = {};
  const add = (grupo, id, rotulo, def, livre = false) => { G[grupo][id] = def.q; meta[id] = { grupo, rotulo, tipo: def.q.type, opcoes: def.opcoes, livre }; };

  // ---- understanding (applies to every artifact)
  add('entender', 'seg', 'Segment', choice('What is the segment of the business the person is describing?', B.SEGMENTOS));
  add('entender', 'pers', 'Brand personality', choice('Which brand personality matches the way the person described the business and the style they asked for?', B.PERSONALIDADES));
  add('entender', 'pub', 'Main audience', choice('Who is the main audience of this business?', B.PUBLICOS));
  add('entender', 'obj', 'Main goal', choice('What is the main goal of this business website and social media?', B.OBJETIVOS));
  add('entender', 'canal', 'Main channel', choice('Through which channel does this business sell or serve customers the most?', B.CANAIS));
  add('entender', 'preco', 'Price range', score('What is the perceived price range of this business?', B.PRECO, B.PRECO_ROT));
  add('entender', 'mat', 'Time in business', score('How long has this business existed?', B.MATURIDADE, B.MATURIDADE_ROT));
  add('entender', 'dif', 'Highlighted differentiator', choice('Which differentiator should this business highlight first, based on what the person said?', B.ANGULOS));
  add('entender', 'oferta', 'Welcome offer', choice('Which welcome offer makes sense for this business (applies to the website, carousels, email and ads)?', B.OFERTAS));
  add('entender', 'emoji', 'Emojis', score('How many emojis should this brand use in captions, emails and ads?', B.EMOJIS, B.EMOJIS_ROT));

  // ---- website
  add('site', 'hero', 'Top layout', choice('Which top (hero) layout of the landing page matches this business and the style the person asked for?', B.HEROS), true);
  add('site', 'titulo', 'Website title', choice('Which main website title matches the tone and personality of this business?', B.TITULOS), true);
  add('site', 'cta', 'Main button', choice('What should the main button (call to action) of this business website be?', B.CTAS), true);
  add('site', 'img', 'Illustration style', choice('Which illustration style matches the brand and the mood the person described?', B.ESTILOS_IMG), true);
  add('site', 'dens', 'Density', score('How much information should this business website show?', B.DENSIDADE, B.DENSIDADE_ROT));
  add('site', 'btn', 'Button style', choice('Which button style matches the brand?', B.BOTOES), true);
  add('site', 'cantos', 'Block corners', choice('How rounded should the cards and blocks of the website be?', B.CANTOS), true);
  add('site', 'textura', 'Background texture', choice('Which background texture matches the brand?', B.TEXTURAS), true);
  for (const s of B.SECOES) add('site', `sec_${s.id}`, `Section: ${s.rotulo}`, noul(`Should this business website have ${s.jev}?`));
  for (const s of B.SELOS) add('site', `selo_${s.id}`, `Top badge: ${s.rotulo}`, noul(`Should the top of this business website highlight ${s.jev}?`));

  // ---- brand
  add('marca', 'paleta', 'Color palette', choice('Which color palette matches this business and the mood the person described? If they changed their mind mid-speech, whatever they said last wins.', B.PALETAS), true);
  add('marca', 'fonte', 'Font pair', choice('Which font pair matches this business brand?', B.FONTES), true);
  add('marca', 'icone', 'Logo icon', choice('Which icon should be in this business logo?', ICONES), true);
  add('marca', 'forma', 'Symbol frame', choice('Which frame shape matches the logo symbol?', B.FORMAS), true);
  add('marca', 'disp', 'Logo assembly', choice('How should this business logo be assembled?', B.DISPOSICOES), true);
  add('marca', 'caixa', 'Name case', choice('How should the name be written in the logo?', B.CAIXAS), true);
  add('marca', 'estilo', 'Logo style', choice('Which logo style matches this business, the brand personality and what the person asked for?', B.ESTILOS_LOGO), true);
  add('marca', 'slogan', 'Slogan', choice('Which slogan matches this business?', B.SLOGANS), true);

  // ---- carousels (3 different roles, 6 slides each) + the visual style of the series
  add('posts', 'car_estilo', 'Carousel style', choice('Which visual style should the Instagram carousel series of this business have, matching the brand and what the person asked for?', B.ESTILOS_CAR), true);
  for (const P of B.PAPEIS_POST) {
    const n = P.n, pre = `Carousel ${n} of 3 on this business Instagram (${P.jev}), with 6 slides.`;
    const fmts = P.fmts.map((f) => B.FORMATOS[f]);
    const ganchos = B.GANCHOS.filter((g) => g.papel === n);
    add('posts', `p${n}_fmt`, `Carousel ${n} · format`, choice(`${pre} Which carousel format works best?`, fmts), true);
    add('posts', `p${n}_hook`, `Carousel ${n} · cover`, choice(`${pre} Which cover title (hook) makes this business audience stop and swipe?`, ganchos.map((g) => ({ ...g, jev: `“${g.texto}” — ${g.jev}` }))), true);
    add('posts', `p${n}_ang`, `Carousel ${n} · differentiator`, choice(`${pre} Which differentiator should this carousel highlight?`, B.ANGULOS), true);
    add('posts', `p${n}_bg`, `Carousel ${n} · colors`, choice(`${pre} Which background color scheme matches the brand?`, B.FUNDOS), true);
    add('posts', `p${n}_item`, `Carousel ${n} · featured item`, choice(`${pre} Which product or service should be highlighted?`, B.PAPEIS_ITEM), true);
    add('posts', `p${n}_leg`, `Carousel ${n} · caption`, choice(`${pre} Which caption style matches?`, B.LEGENDAS), true);
    add('posts', `p${n}_cta`, `Carousel ${n} · call`, choice(`${pre} Which call should be used on the last slide and at the end of the caption?`, B.CTAS_POST), true);
  }

  // ---- marketing email: master template + personal email signature
  add('email', 'em_tipo', 'Email · type', choice('Which marketing email should this business send first to the customer list?', B.TIPOS_EMAIL), true);
  add('email', 'em_assunto', 'Email · subject', choice('Which subject line makes this business customer open the email? Match the most suitable email type.', B.ASSUNTOS), true);
  add('email', 'em_cabecalho', 'Email · header', choice('Which email header matches this business brand?', B.CABECALHOS_EMAIL), true);
  add('email', 'em_hero', 'Email · highlight', choice('Which highlight block (top) should this business email have?', B.HEROS_EMAIL), true);
  add('email', 'em_cta', 'Email · button', choice('Which main button should this business email have?', B.CTAS_EMAIL), true);
  for (const b of B.BLOCOS_EMAIL) add('email', `em_b_${b.id}`, `Email · block: ${b.rotulo}`, noul(`Should this business email have ${b.jev}?`));
  add('email', 'ass_layout', 'Signature · layout', choice('Which email signature layout (for the owner and team personal emails) matches this business brand?', B.ASSINATURAS), true);
  add('email', 'ass_banner', 'Signature · banner', choice('What should the small banner of this business email signature show?', B.BANNERS_ASS), true);
  add('email', 'ass_pessoa', 'Signature · signer', choice('Who signs the personal emails of this business?', [
    { id: 'lider', rotulo: 'Who leads', jev: 'Whoever leads the business: owner, founder, technical lead or chef' },
    { id: 'atendimento', rotulo: 'Customer service', jev: 'The person in customer service or sales who talks to clients' },
    { id: 'equipe', rotulo: 'The team', jev: 'The team as a whole, without a person name' },
  ]), true);

  // ---- display ads (banner kit in standard sizes)
  add('anuncios', 'ad_conceito', 'Ad · concept', choice('Which display ad concept (banner on websites) works best for this business right now?', B.CONCEITOS_AD), true);
  add('anuncios', 'ad_titulo', 'Ad · headline', choice('Which ad headline draws the most attention from this business audience? Match the most suitable concept.', B.TITULOS_AD), true);
  add('anuncios', 'ad_estilo', 'Ad · style', choice('Which visual style should this business banners have?', B.ESTILOS_AD), true);
  add('anuncios', 'ad_cta', 'Ad · button', choice('Which button (call to action) should this business banners have?', B.CTAS_AD), true);
  add('anuncios', 'ad_selo', 'Ad · badge', choice('Which highlight badge should this business banners have?', B.SELOS_AD), true);
  add('anuncios', 'ad_fundo', 'Ad · colors', choice('Which background color scheme should this business banners have?', B.FUNDOS), true);
  add('anuncios', 'ad_anim', 'Ad · animation', choice('Which animation should this business banners have?', B.ANIMACOES_AD), true);

  return { G, meta };
}

const { G, meta } = montar();
export const PERGUNTAS = G;
export const META = meta;
export const TOTAL = Object.keys(meta).length;
export const POR_GRUPO = Object.fromEntries(Object.entries(G).map(([g, q]) => [g, Object.keys(q).length]));

// ---- voice commands -------------------------------------------------------------------------------------------------
// 1) ROUTE: at every new speech (with something already created), the Jev says whether it DESCRIBES the business or ASKS to change a piece.
// 2) If it is a command, the Jev re-chooses ONLY that piece's decisions, with a "keep" option in each one.
// What the command decided is LOCKED (a description that comes later does not undo the request).
export const CONTEXTO_ROTA = 'Voice Studio: the person speaks and the app creates a website, logo, Instagram carousels, marketing email (template and signature) and display ads. '
  + 'A version has already been created. The person can keep describing the business or ask to change a piece.';
export const ROTA = {
  tipo: { type: 'choice', instructions: 'What is the person LAST speech, in relation to what has already been created?', criteria: {
    descrever_negocio: 'Describes the business, the audience, the mood, the products or what they want to sell (new information to create everything)',
    comando_de_edicao: 'Asks to change something specific in what has already been created: logo, colors, fonts, slogan, website, carousels, email, signature or ads. A one-off visual adjustment also counts: background color or gradient, button color, uppercase or lowercase, size, bold, italic or letter color',
    desfazer: 'Asks to go back to a previous version or undo the last change',
    fixar: 'Says they liked something and want to keep it as it is',
    outra: 'Conversation unrelated to creating, noise or a meaningless sentence fragment',
  } },
  alvo: { type: 'choice', instructions: 'Which piece does the last speech want to change, undo or keep? If it is not about a piece, choose none.', criteria: {
    logo: 'The logo: symbol, icon, frame, assembly, style or the name written in the logo',
    cores: 'The brand color palette: switching the brand colors to another palette ("change the colors", "darker colors"). Asking for a single background or letter color is not switching the palette',
    fontes: 'The fonts, the typography, the letters of everything: change the font, uppercase or lowercase, size, bold, italic, letter spacing or the letter color',
    slogan: 'The slogan or the brand phrase',
    site: 'The website: top, title, buttons, sections, page background, including a one-color background with letters in another color, or the website visual style',
    posts: 'The Instagram carousels (posts)',
    email: 'The marketing email: the template, the subject or the email signature',
    anuncios: 'The display ads, the banners',
    tudo: 'Everything at the same time: redo the general style of the whole brand (e.g. "make everything more modern"); a letter adjustment is fontes, a background one is site',
    nenhum: 'It is not about a specific piece',
  } },
};
export const TIPOS_COMANDO = ['comando_de_edicao', 'desfazer', 'fixar'];
export const ALVOS = {
  logo: ['estilo', 'icone', 'forma', 'disp', 'caixa'],
  cores: ['paleta'],
  fontes: ['fonte'],
  slogan: ['slogan'],
  site: ['hero', 'titulo', 'cta', 'img', 'btn', 'cantos', 'textura'],
  posts: ['car_estilo', 'p1_fmt', 'p1_hook', 'p1_bg', 'p2_fmt', 'p2_hook', 'p2_bg', 'p3_fmt', 'p3_hook', 'p3_bg'],
  email: ['em_tipo', 'em_assunto', 'em_cabecalho', 'em_hero', 'em_cta', 'ass_layout', 'ass_banner'],
  anuncios: ['ad_conceito', 'ad_titulo', 'ad_estilo', 'ad_cta', 'ad_selo', 'ad_fundo', 'ad_anim'],
};
export const ROT_ALVO = { logo: 'logo', cores: 'colors', fontes: 'fonts', slogan: 'slogan', site: 'website', posts: 'carousels', email: 'email', anuncios: 'ads', tudo: 'everything', nenhum: '—' };
export const PAINEL_ALVO = { logo: 'marca', cores: 'marca', fontes: 'marca', slogan: 'marca', site: 'site', posts: 'posts', email: 'email', anuncios: 'ads' };

// command questions: the same as the piece, with "keep" (and today's choice) as the first option
export function perguntasComando(alvo, atuais = {}) {
  const out = {};
  for (const q of ALVOS[alvo] || []) {
    const m = meta[q], orig = m && G[m.grupo][q];
    if (!orig || orig.type !== 'choice') continue;
    out[q] = {
      type: 'choice',
      instructions: `${orig.instructions} Follow the person COMMAND. If the command does not ask for a change in this decision, choose keep.`,
      criteria: { manter: `Keep as it is (today: ${String(atuais[q] || '?').slice(0, 80)}): the command does not ask for a change here`, ...orig.criteria },
    };
  }
  return out;
}
export function estadoComando(descricao, comando, atuais = {}) {
  const rot = {};
  for (const [q, v] of Object.entries(atuais)) if (meta[q]) rot[meta[q].rotulo] = String(v).slice(0, 80);
  return {
    descricao_do_negocio: descricao || '(no description yet)',
    comando_da_pessoa: comando,
    escolhas_de_hoje: rot,
    contexto: 'The person already has a version of the website, logo, carousels, marketing email and ads and now asked for a change by voice. Change only what the command asks for.',
  };
}

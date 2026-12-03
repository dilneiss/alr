// LIVE NOTES (Mini Cluely v3): at every window of the conversation (x seconds or x words), short notes with what is worth
// knowing about the subject — acronym, term, name, fact, news — in plain language, a TITLE and labels in CAPS.
// No "who spoke", no "suggested answer": only the context that is missing to follow the class, the meeting or the interview.
//   1. transcript adjustment (AI/programming glossary + user terms)
//   2. the text AI proposes up to 3 topics from the window (short JSON)
//   3. source candidates: up to 5 Wikipedia articles per topic
//   4. Jev, in a single call, decides per topic: is it worth a note? (term, name, history, current affairs × common word, detail),
//      WHICH article talks about the subject of this conversation (an acronym is ambiguous: ATP in the cell × ATP in tennis,
//      CDI in investments × CDI in military service) and whether the acronym meaning is right
//   5. news (Google News) for what is current
//   6. the text AI writes the note in the fixed format
import { ajustar, textoFinal, textoMarcado, perguntasAjuste, escolhasAjuste, GLOSSARIO } from './public/lib/ajuste.mjs';

// Jev chooses one of these classes per topic; "comum" and "detalhe" do not become a note
export const CLASSES = {
  termo: 'acronym or technical term from some field worth explaining (e.g. ERP, B2B, evals, Selic, CRISPR)',
  nome: 'name of a person, company, product, book, work or place that gains context',
  historia: 'fact, period or historical figure',
  atualidade: 'news or current subject: election, new law, current rate or price, recent event or event of the year',
  comum: 'everyday word or expression, or something any adult already knows (no note needed)',
  detalhe: 'detail of the conversation itself: who, when, agreements, opinion or personal case (no note needed)',
};
export const LIMIAR_NOTA = 0.5;           // minimum P(term + name + history + current affairs) to become a note
export const TIPOS = { termo: 'concept: explain what it is and what it is for', nome: 'who or what it is and why it is known',
  historia: 'historical fact: when, where, why it matters', atualidade: 'current subject: the most recent data from the SOURCE' };
const UA = 'MiniCluelyNotas/0.1 (jev showcase; you@example.com)';
const semAcento = (s) => String(s || '').normalize('NFD').replace(/\p{Mn}/gu, '').toLowerCase();

// ---------------------------------------------------------------- text model (llama.cpp, OpenAI API)
export async function chat(base, messages, { max_tokens = 120, temperature = 0.3 } = {}) {
  const t0 = performance.now();
  const r = await fetch(`${base.replace(/\/$/, '')}/chat/completions`, {
    method: 'POST', headers: { 'Content-Type': 'application/json' }, signal: AbortSignal.timeout(45000),
    body: JSON.stringify({ model: 'x', messages, max_tokens, temperature, top_p: 0.8, top_k: 20, cache_prompt: true }),
  });
  if (!r.ok) throw new Error(`text model answered ${r.status}`);
  const j = await r.json();
  return { texto: (j.choices?.[0]?.message?.content || '').trim(), cortado: j.choices?.[0]?.finish_reason === 'length', ms: Math.round(performance.now() - t0), prompt_n: j.timings?.prompt_n, cache_n: j.timings?.cache_n };
}

// ---------------------------------------------------------------- 2. topics of the window
const SIS_TOPICOS = [
  'You read a snippet of a live conversation (automatic transcript, it may have errors) and choose what deserves a short NOTE on the screen of whoever is listening.',
  'Deserves a note: acronym, technical term or term from some field (business, technology, finance, health, law, science), name of a person, company, work, place or event, historical fact, news or current subject.',
  'Does not deserve it: everyday word, small talk, agreements and logistics, opinion, what any adult already knows, what was already noted.',
  'Each acronym or term is a separate topic: "erp for b2b" becomes two topics, "ERP" and "B2B". Write the topic with the right spelling (acronyms in caps, proper names capitalized).',
  'A current subject mentioned in passing also deserves it ("we heard about the election" → "Election in Brazil"); in the search, include the year when it is current.',
  'In "busca", write the term as in an encyclopedia, with the subject alongside when the term is ambiguous (e.g. "ATP adenosine triphosphate", "CDI interbank deposit certificate").',
  'Answer ONLY with JSON: {"topicos":[{"t":"the topic in a few words","busca":"term to search","sigla":"full meaning (only if the topic is an acronym)"}]} with at most 3 topics, the most useful first. If nothing deserves a note: {"topicos":[]}.',
  '',
  'EXAMPLES:',
  'SNIPPET: "and then we heard about the election in brazil" → {"topicos":[{"t":"Election in Brazil","busca":"Brazil presidential election 2026"}]}',
  'SNIPPET: "my business is focused on erp for b2b we serve industry" → {"topicos":[{"t":"ERP","busca":"ERP enterprise resource planning system","sigla":"Enterprise Resource Planning"},{"t":"B2B","busca":"B2B business to business","sigla":"Business to Business"}]}',
  'SNIPPET: "I am curious to know more about evals in ai" → {"topicos":[{"t":"Evals","busca":"AI model evaluation evals"}]}',
  'SNIPPET: "let us take a ten minute break and come back" → {"topicos":[]}',
  'SNIPPET: "we went to the beach over the weekend but it rained" → {"topicos":[]}',
].join('\n');

export async function propor({ base, janela, cena, jaAnotado = [] }) {
  const user = `SCENE: ${cena || 'conversation'}\nALREADY NOTED IN THIS CONVERSATION: ${jaAnotado.length ? jaAnotado.join(', ') : 'nothing'}\nSNIPPET: "${janela}"`;
  const r = await chat(base, [{ role: 'system', content: SIS_TOPICOS }, { role: 'user', content: user }], { max_tokens: 90, temperature: 0 });
  let topicos = [];
  try { topicos = JSON.parse(r.texto.slice(r.texto.indexOf('{'), r.texto.lastIndexOf('}') + 1)).topicos || []; } catch { topicos = []; }
  const ja = new Set(jaAnotado.map(semAcento));
  topicos = topicos.filter((x) => x && x.t && !ja.has(semAcento(x.t))).slice(0, 3).map((x) => ({ t: String(x.t).slice(0, 60), busca: String(x.busca || x.t).slice(0, 80),
    ...(x.sigla && /^[A-Z0-9/.-]{2,8}$/.test(String(x.t).trim()) ? { sigla: String(x.sigla).slice(0, 80) } : {}) }));
  return { topicos, ms: r.ms };
}

// ---------------------------------------------------------------- 3. Jev decides
export function perguntasJev(topicos) {
  const q = {};
  topicos.forEach((x, i) => {
    q[`nota_${i}`] = { type: 'choice', instructions: `For whoever is listening to this conversation, what is "${x.t}"?`, criteria: CLASSES };
    if (x.candidatos && x.candidatos.length) {
      q[`fonte_${i}`] = { type: 'choice', instructions: `Which of these Wikipedia articles is about the "${x.t}" the conversation is talking about? If it is a current subject, prefer this year’s article about the event over the general article.`,
        criteria: { ...Object.fromEntries(x.candidatos.map((c, k) => [`a${k}`, `${c.titulo}: ${c.resumo}`])), nenhum: 'None: they all talk about something else with the same name, or about something merely adjacent to the subject' } };
    }
    if (x.sigla) q[`sigla_${i}`] = { type: 'noul', instructions: `In this conversation, does the acronym "${x.t}" mean "${x.sigla}"?`,
      criteria: { true: 'Yes, that is the right meaning of the acronym in this subject', false: 'No: the meaning is wrong, made up, or belongs to something else' } };
  });
  return q;
}
export function estadoJev({ janela, cena, jaAnotado, topicos }) {
  return {
    cena: `Live notes for whoever is in a ${cena || 'conversation'}: only what helps follow the subject goes on screen.`,
    hoje: new Date().toLocaleDateString('en-US', { month: 'long', year: 'numeric', timeZone: 'America/Sao_Paulo' }),
    trecho_da_conversa: janela,
    ja_anotado: jaAnotado.length ? jaAnotado : 'nothing',
    topicos_propostos: topicos.map((x) => x.t),
  };
}
export function interpretarJev(answers, topicos) {
  return topicos.map((x, i) => {
    const probs = answers?.[`nota_${i}`]?.probabilities || {};
    const util = ['termo', 'nome', 'historia', 'atualidade'];
    const vale = util.reduce((s, k) => s + (+probs[k] || 0), 0);
    const [tipo] = util.map((k) => [k, +probs[k] || 0]).sort((a, b) => b[1] - a[1])[0];
    // the article Jev chose (only with ≥ 0.5 and different from "nenhum")
    const fp = answers?.[`fonte_${i}`]?.probabilities || {};
    const [fk, fprob] = Object.entries(fp).sort((a, b) => b[1] - a[1])[0] || ['nenhum', 0];
    const artigo = fk !== 'nenhum' && fprob >= 0.5 && x.candidatos ? x.candidatos[+fk.slice(1)] : null;
    const sp = answers?.[`sigla_${i}`];
    const siglaP = sp ? +(typeof sp.noul === 'number' ? sp.noul : sp.probability ?? 0) : null;
    const { candidatos, ...resto } = x;
    return { ...resto, vale: +vale.toFixed(2), tipo, probs: Object.fromEntries(Object.entries(probs).map(([k, v]) => [k, +(+v).toFixed(2)])),
      candidatos: (candidatos || []).map((c) => c.titulo), artigo, artigo_p: +(+fprob).toFixed(2), sigla_p: siglaP == null ? null : +siglaP.toFixed(2) };
  });
}

// ---------------------------------------------------------------- 4. source
function doGlossario(t) {
  const n = semAcento(t);
  const g = GLOSSARIO.find((x) => semAcento(x.t) === n);
  return g ? `${g.t}: ${g.d}.` : null;
}
// Wikipedia candidates: the topic’s contextual search first ("ATP adenosine triphosphate"), then the topic itself.
// Up to 5 articles, each with the WHOLE introduction (the short summary cut, for example, the candidate list of the election).
// There is no word-based relevance filter: Jev chooses, from the conversation context, which article is the right one (or none).
async function buscaWiki(q) {
  const s = await (await fetch(`https://en.wikipedia.org/w/api.php?action=query&list=search&srsearch=${encodeURIComponent(q)}&format=json&srlimit=3&utf8=1`, { headers: { 'User-Agent': UA }, signal: AbortSignal.timeout(4000) })).json();
  return (s.query?.search || []).map((h) => h.title);
}
export async function candidatosWiki({ t, busca }) {
  try {
    const [a, b] = await Promise.all([buscaWiki(busca), semAcento(busca) !== semAcento(t) ? buscaWiki(t) : Promise.resolve([])]);
    const titulos = [...new Set([...a, ...b])].slice(0, 5);
    if (!titulos.length) return [];
    const e = await (await fetch(`https://en.wikipedia.org/w/api.php?action=query&prop=extracts|info|pageprops&exintro=1&explaintext=1&inprop=url&redirects=1&titles=${encodeURIComponent(titulos.join('|'))}&format=json&utf8=1`, { headers: { 'User-Agent': UA }, signal: AbortSignal.timeout(4000) })).json();
    const paginas = Object.values(e.query?.pages || {});
    const redir = Object.fromEntries((e.query?.redirects || []).map((r) => [r.from, r.to]));
    const out = [];
    for (const titulo of titulos) {
      const pg = paginas.find((x) => x.title === (redir[titulo] || titulo));
      if (!pg || !pg.extract || (pg.pageprops && 'disambiguation' in pg.pageprops) || out.some((c) => c.titulo === pg.title)) continue;
      const texto = pg.extract.replace(/\s+/g, ' ').trim();
      out.push({ titulo: pg.title, url: pg.fullurl, texto, resumo: (texto.match(/^.{20,220}?[.!?](\s|$)/) || [texto.slice(0, 200)])[0].trim() });
    }
    return out;
  } catch { return []; }
}
async function noticias(busca) {
  const t0 = performance.now();
  try {
    const xml = await (await fetch(`https://news.google.com/rss/search?q=${encodeURIComponent(busca + ' when:60d')}&hl=en-US&gl=US&ceid=US:en`, { headers: { 'User-Agent': UA }, signal: AbortSignal.timeout(4000) })).text();
    const itens = [...xml.matchAll(/<item>([\s\S]*?)<\/item>/g)].map((m) => {
      const pega = (tag) => (m[1].match(new RegExp(`<${tag}[^>]*>([\\s\\S]*?)</${tag}>`)) || [])[1] || '';
      const dec = (s) => s.replace(/<!\[CDATA\[|\]\]>/g, '').replace(/&amp;/g, '&').replace(/&quot;/g, '"').replace(/&#39;/g, "'").replace(/&lt;/g, '<').replace(/&gt;/g, '>').trim();
      return { titulo: dec(pega('title')), data: new Date(pega('pubDate')), fonte: dec(pega('source')), url: dec(pega('link')) };
    }).filter((x) => x.titulo && !isNaN(x.data)).sort((a, b) => b.data - a.data).slice(0, 5);
    if (!itens.length) return null;
    const fmt = (d) => d.toISOString().slice(0, 10);
    return { fonte: 'Google News', titulo: `${itens.length} recent headlines`, url: itens[0].url, itens: itens.map((x) => ({ titulo: x.titulo, data: fmt(x.data), fonte: x.fonte, url: x.url })),
      texto: itens.map((x) => `(${fmt(x.data)}) ${x.titulo}`).join('\n'), ms: Math.round(performance.now() - t0) };
  } catch { return null; }
}
export async function fundamentar({ t, busca, tipo, artigo }) {
  const fontes = [];
  const g = doGlossario(t);
  if (g) fontes.push({ fonte: 'glossary', titulo: t, texto: g });
  if (artigo) fontes.push({ fonte: 'Wikipedia', titulo: artigo.titulo, url: artigo.url, texto: artigo.texto.slice(0, tipo === 'atualidade' ? 1100 : 650) });
  if (tipo === 'atualidade') { const n = await noticias(busca); if (n) fontes.push(n); }
  return fontes;
}

// ---------------------------------------------------------------- 5. the note
const SIS_NOTA = [
  'You write LIVE NOTES that appear on someone’s screen during a class, meeting or interview. The person glances at them for 3 seconds.',
  'Mandatory format:',
  '1st line: the TOPIC in CAPS, with the same spelling as the TOPIC. An acronym becomes "ACRONYM: FULL MEANING".',
  'Then 2 to 4 short lines starting with "- ". Use a CAPS label with a colon when it helps (WHAT IT IS:, WHAT IT IS FOR:, DATE:, WHO:, WHERE:, WHY IT MATTERS:, TODAY:).',
  'Simple, informal language, with an everyday comparison when it fits, like someone explaining to a friend, but in correct English and sentences that make sense. At most 35 words in total, at most 3 lines after the title.',
  'Facts, dates, numbers and names: only those from the SOURCE or those you are sure about. If the SOURCE does not bring a current fact, do not guess: leave the line out.',
  'The conversation snippet is NOT a source: do not repeat what the person said as if it were a confirmed fact.',
  'No introduction, no markdown (no **, no #), no emojis.',
  '',
  'EXAMPLES OF THE RIGHT WAY:',
  'B2B: BUSINESS TO BUSINESS',
  '- Sale from one business to ANOTHER BUSINESS (not to the end consumer)',
  '- EXAMPLE: a company that sells management software to manufacturers',
  '',
  'EVALS',
  '- WHAT IT IS: a kind of SCHOOL TEST that the AI takes before going public',
  '- WHAT IT IS FOR: measuring QUALITY, finding HALLUCINATIONS, comparing VERSIONS',
  '',
  'ELECTION IN BRAZIL',
  '- DATE: (the date in the source)',
  '- MAIN CANDIDATES: (the names in the source)',
].join('\n');

// Portuguese articles and prepositions (in English acronyms they count: ROAS = Return On Ad Spend)
const PARADAS = new Set(['de', 'do', 'da', 'dos', 'das', 'e', 'em', 'no', 'na', 'nos', 'nas', 'para', 'por', 'a', 'o', 'as', 'os', 'um', 'uma']);
// "EBITDA" × "Earnings Before Interest, Taxes, Depreciation and Amortization": the acronym letters appear, in order, in the initials of the words
export function expande(sigla, texto) {
  const letras = sigla.toUpperCase().replace(/[^A-Z]/g, '');
  if (letras.length < 2 || letras.length > 6 || sigla.trim().includes(' ')) return false;
  const ini = semAcento(texto).split(/[^\p{L}\p{N}]+/u).filter((w) => w && !PARADAS.has(w)).map((w) => w[0].toUpperCase()).join('');
  if (ini.length < letras.length || ini.length > letras.length + 2) return false;
  let i = 0; for (const c of ini) if (c === letras[i]) i++;
  return i === letras.length && ini[0] === letras[0];
}

export async function escrever({ base, janela, cena, topico, fontes }) {
  const fonteTxt = fontes.length ? fontes.map((f) => `SOURCE (${f.fonte}${f.titulo ? ': ' + f.titulo : ''}):\n${f.texto}`).join('\n\n') : 'SOURCE: none (use only what you are sure about)';
  const ano = new Date().getFullYear();
  const pedido = topico.tipo === 'atualidade'
    ? `The SOURCE is newer than your knowledge (we are in ${ano}): if it says something already happened, it happened. Write the note with the most important facts from the SOURCE (what is happening, the date that matters, the names or the main number), each with a label that fits it. DATE only if the date is written in the SOURCE and is the date of the fact (never the publication date of the headlines). Do not write a label without a fact and never write "not specified".`
    : 'Write the note.';
  const user = `SCENE: ${cena || 'conversation'}\nCONVERSATION SNIPPET: "${janela}"\nTOPIC: ${topico.t}\nTYPE: ${topico.tipo} (${TIPOS[topico.tipo] || ''})\n${fonteTxt}\n\n${pedido}`;
  const r = await chat(base, [{ role: 'system', content: SIS_NOTA }, { role: 'user', content: user }], { max_tokens: 100, temperature: 0.2 });
  const linhas = r.texto.replace(/\*\*/g, '').split('\n').map((l) => l.trim()).filter(Boolean);
  if (r.cortado && linhas.length > 2) linhas.pop();          // the last line came out half-finished (token cap)
  // the 4B model still writes "(names not listed in the source)": a line without a fact does not go on screen
  for (let i = linhas.length - 1; i >= 1; i--) if (/not (listed|specified|informed|mentioned|available)|no (data|information)|\bn\/a\b/i.test(linhas[i])) linhas.splice(i, 1);
  // the title is the topic with the right spelling (the model got it wrong: "BASTILIA", "REVOLUTION"). Acronym meaning is only confirmed:
  // from the Wikipedia title or from the model, and only if the initials match (the model made up "SLA: SERVICE CONTRACT…")
  const wiki = (fontes.find((f) => f.fonte === 'Wikipedia') || {}).titulo || '';
  const sig = (topico.sigla && topico.sigla_p >= 0.7 ? topico.sigla : '') || [wiki.replace(/\s*\(.*\)$/, '')].find((c) => c && semAcento(c) !== semAcento(topico.t) && expande(topico.t, c)) || '';
  const titulo = topico.t.toUpperCase() + (sig ? ': ' + sig.toUpperCase() : '');
  const corpo = linhas.slice(1).map((l) => (l.startsWith('- ') ? l : '- ' + l.replace(/^[-•*]\s*/, ''))).slice(0, 3);
  return { titulo, linhas: corpo, ms: r.ms, bruto: r.texto };
}

// ---------------------------------------------------------------- one window, end to end
export async function processarJanela({ base, jev, janela, cena, jaAnotado = [], termos = [] }) {
  const t0 = performance.now();
  const pedacos = ajustar(janela, termos);
  let ajustada = textoFinal(pedacos, {});
  let custo = 0, msAjuste = null;
  // a term that is also a common word ("cloud code", "tap"): Jev decides from the context before the AI reads the snippet
  const qAj = perguntasAjuste(pedacos);
  if (Object.keys(qAj).length) {
    const ta = performance.now();
    const r0 = await jev({ state: { cena: `automatic transcript of a ${cena || 'conversation'}; the marked terms may have been heard wrong`, trecho: textoMarcado(pedacos) }, questions: qAj });
    ajustada = textoFinal(pedacos, escolhasAjuste(r0.answers, pedacos).escolhas);
    custo += r0.cost || 0; msAjuste = Math.round(performance.now() - ta);
  }
  const p = await propor({ base, janela: ajustada, cena, jaAnotado });
  const out = { ajustada, propostos: p.topicos, ms: { ajuste: msAjuste, topicos: p.ms }, notas: [], decisoes: [], jev_custo: custo };
  if (!p.topicos.length) { out.ms.total = Math.round(performance.now() - t0); return out; }
  const tc = performance.now();
  const cands = await Promise.all(p.topicos.map((x) => candidatosWiki(x)));
  p.topicos.forEach((x, i) => { x.candidatos = cands[i]; });
  out.ms.candidatos = Math.round(performance.now() - tc);
  const tj = performance.now();
  const r = await jev({ state: estadoJev({ janela: ajustada, cena, jaAnotado, topicos: p.topicos }), questions: perguntasJev(p.topicos) });
  out.ms.jev = Math.round(performance.now() - tj);
  out.jev_n = Object.keys(r.answers || {}).length;
  out.jev_custo += r.cost || 0;
  out.decisoes = interpretarJev(r.answers, p.topicos);
  out.propostos = p.topicos.map(({ candidatos, ...x }) => x);
  const escolhidos = out.decisoes.filter((d) => d.vale >= LIMIAR_NOTA).slice(0, 2);
  // one note at a time, the most useful first (in parallel the two share the CPU and the 1st arrived later);
  // the next source is already being fetched while the AI writes the previous one
  const fontesP = escolhidos.map((topico) => { const tf = performance.now(); return fundamentar(topico).then((f) => ({ f, ms: Math.round(performance.now() - tf) })); });
  for (const [i, topico] of escolhidos.entries()) {
    const { f: fontes, ms: msFonte } = await fontesP[i];
    const nota = await escrever({ base, janela: ajustada, cena, topico, fontes });
    out.notas.push({ topico: topico.t, tipo: topico.tipo, vale: topico.vale, artigo_p: topico.artigo_p, sigla: topico.sigla || null, sigla_p: topico.sigla_p,
      fontes: fontes.map(({ texto, ...f }) => f), ms_fonte: msFonte, ms_desde_inicio: Math.round(performance.now() - t0), ...nota });
  }
  out.ms.total = Math.round(performance.now() - t0);
  return out;
}

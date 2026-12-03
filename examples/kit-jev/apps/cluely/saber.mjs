// Answer with a SOURCE for a general-knowledge question (history, science, culture…) that is not in Your context.
// Without this, the small text model made things up: in a class about Apollo, "Apoio… helps Odysseus… built the golden ark… god
// of arithmetic", and nothing about the question ("in which other books does he appear?") — and the Wikipedia article had the answer.
//   1. Wikipedia search with the words of the question and of the latest utterances ("he" = Apollo comes from the previous utterance)
//   2. JEV chooses which of the candidate articles answers it (or none)
//   3. the whole article becomes sentences; JEV marks, sentence by sentence (noul), what answers it — one call, up to 48 sentences
//   4. the marked sentences appear RIGHT AWAY (source text, no AI writing); the text AI summarizes afterwards
// Measured on the Apollo question: the text AI finding out the subject took ~4.5 s and got it wrong ("Apollo in the Odyssey" → the
// Odyssey article); the word search + Jev choice takes ~1 s.
const UA = 'MiniCluely/0.1 (jev showcase; you@example.com)';
const semAcento = (s) => String(s || '').normalize('NFD').replace(/\p{Mn}/gu, '').toLowerCase();
const PARADAS = new Set(('a o as os um uma uns umas de do da dos das em no na nos nas por para pra com sem que qual quais quem quando onde como e ou se '
  + 'ele ela eles elas isso esse essa este esta aquele aquela mesmo so outros outras outro outra existem existe foi era sao tem ter tinha ser estar esta estao '
  + 'professor professora voce voces gente eu nos meu minha seu sua sobre mais menos muito pouco tambem entao ai la aqui agora hoje ontem sim nao ne tipo coisa '
  + 'quero queria gostaria saber falar fala disse diz acho sei vai vamos pode posso livro livros aparece aparecem exatamente verdade').split(' '));
const palavras = (s) => semAcento(s).split(/[^\p{L}\p{N}]+/u).filter((w) => w.length >= 3 && !PARADAS.has(w));
const wiki = (params, ms = 5000) => fetch(`https://en.wikipedia.org/w/api.php?${new URLSearchParams({ format: 'json', utf8: '1', ...params })}`, { headers: { 'User-Agent': UA }, signal: AbortSignal.timeout(ms) }).then((r) => r.json());

// proper names (the transcriber writes them capitalized) weigh more in the search; words from the current question come first
function termosDeBusca(pergunta, conversa) {
  const nomes = [], comuns = [];
  for (const texto of [pergunta, ...conversa.slice().reverse()]) {
    for (const m of texto.matchAll(/(?<![.!?]\s|^)\b(\p{Lu}[\p{L}\p{N}-]+(?:\s+(?:de|da|do|dos|das)?\s*\p{Lu}[\p{L}\p{N}-]+)*)/gu)) nomes.push(m[1]);
    comuns.push(...palavras(texto));
  }
  const vistos = new Set();
  return [...nomes, ...comuns].filter((w) => { const k = semAcento(w); if (vistos.has(k) || PARADAS.has(k)) return false; vistos.add(k); return true; }).slice(0, 7);
}

// 1. candidates: search with the words (2 searches: with and without the common words) + the opening of each article
export async function candidatos(pergunta, conversa) {
  const termos = termosDeBusca(pergunta, conversa);
  if (!termos.length) return { termos, lista: [] };
  // 3 searches: only the proper names from the conversation ("Bastille" → "Storming of the Bastille"), the first 2 terms and all
  const nomes = termos.filter((t) => /^\p{Lu}/u.test(t));
  const buscas = [nomes.slice(0, 2).join(' '), termos.slice(0, 2).join(' '), termos.join(' ')].filter((q, i, arr) => q && arr.indexOf(q) === i);
  const rs = await Promise.all(buscas.map((q) => wiki({ action: 'query', list: 'search', srsearch: q, srlimit: '3' })));
  const titulos = [...new Set(rs.flatMap((r) => (r.query?.search || []).map((h) => h.title)))].slice(0, 6);
  if (!titulos.length) return { termos, lista: [] };
  const e = await wiki({ action: 'query', prop: 'extracts|info|pageprops', exintro: '1', explaintext: '1', inprop: 'url', redirects: '1', titles: titulos.join('|') });
  const pgs = Object.values(e.query?.pages || {}).filter((p) => p.extract && !(p.pageprops && 'disambiguation' in p.pageprops));
  return { termos, lista: pgs.slice(0, 6).map((p, i) => ({ k: 'a' + i, titulo: p.title, url: p.fullurl, resumo: (p.extract.replace(/\s+/g, ' ').match(/^.{20,200}?[.!?](\s|$)/) || [p.extract.slice(0, 180)])[0].trim() })) };
}

// 3. sentences of the chosen article (the ones most connected to the question first, up to 48)
export async function frases(titulo, pergunta, conversa) {
  const e = await wiki({ action: 'query', prop: 'extracts', explaintext: '1', redirects: '1', titles: titulo }, 7000);
  const pg = Object.values(e.query?.pages || {})[0];
  if (!pg || !pg.extract) return [];
  const chave = new Set([...palavras(pergunta), ...conversa.flatMap(palavras)]);
  const todas = pg.extract.split(/\n+/).filter((p) => p.length >= 60 && !/^=+/.test(p.trim()))
    .flatMap((p) => p.match(/[^.!?]+(?:[.!?]+|$)/g) || []).map((f) => f.trim()).filter((f) => f.length >= 40 && f.length <= 420)
    .map((t, i) => ({ i, t, n: palavras(t).filter((w) => chave.has(w)).length }));
  return [...todas].sort((a, b) => b.n - a.n || a.i - b.i).slice(0, 48).sort((a, b) => a.i - b.i).map(({ i, t }) => ({ id: 'f' + String(i).padStart(3, '0'), t }));
}

export async function responderComFonte({ base, jev, conversa, pergunta, onPrevia, escreverResumo }) {
  const t0 = performance.now();
  const ms = {};
  const c = await candidatos(pergunta, conversa);
  ms.busca = Math.round(performance.now() - t0);
  if (!c.lista.length) return { ok: false, motivo: 'Wikipedia brought nothing for: ' + c.termos.join(' '), ms };
  // 2. Jev chooses the article
  const r1 = await jev({ state: { cena: 'A question was asked in a live conversation. Which encyclopedia article answers it?', conversa: conversa.slice(-3), pergunta },
    questions: { artigo: { type: 'choice', instructions: 'Which of these Wikipedia articles answers the QUESTION (resolving "he", "she" from the conversation)?',
      criteria: { ...Object.fromEntries(c.lista.map((x) => [x.k, `${x.titulo}: ${x.resumo}`])), nenhum: 'None of these articles answers it' } } } });
  const probs = r1.answers?.artigo?.probabilities || {};
  const [k, p] = Object.entries(probs).sort((a, b) => b[1] - a[1])[0] || ['nenhum', 0];
  ms.jev_artigo = Math.round(performance.now() - t0) - ms.busca;
  const art = c.lista.find((x) => x.k === k);
  if (!art || p < 0.45) return { ok: false, motivo: 'no article answers it', candidatos: c.lista.map((x) => x.titulo), ms };
  // 3. Jev marks the sentences that answer it
  const fs = await frases(art.titulo, pergunta, conversa);
  const t2 = performance.now();
  const r2 = await jev({ state: { cena: 'Choose the sentences of the article that answer the question asked in the conversation.', conversa: conversa.slice(-3), pergunta, artigo: art.titulo },
    questions: Object.fromEntries(fs.map((f) => [f.id, { type: 'noul', instructions: `Does this sentence answer (even in part) the QUESTION? "${f.t}"`, criteria: { true: 'Yes, it brings a fact that answers it', false: 'It does not answer' } }])) });
  ms.jev_frases = Math.round(performance.now() - t2);
  const nota = (x) => (typeof x?.noul === 'number' ? x.noul : 0);
  const boas = fs.map((f) => ({ ...f, v: nota(r2.answers?.[f.id]) })).filter((f) => f.v >= 0.5).sort((a, b) => b.v - a.v).slice(0, 4).sort((a, b) => a.id.localeCompare(b.id));
  const custo = (r1.cost || 0) + (r2.cost || 0);
  if (!boas.length) return { ok: false, motivo: 'no sentence in the article answers it', artigo: art, ms, custo };
  const fonte = { titulo: art.titulo, url: art.url };
  ms.previa = Math.round(performance.now() - t0);
  // 4a. right away: the sentences from the source (they do not go through the AI)
  if (onPrevia) onPrevia({ fonte, frases: boas.map((f) => f.t), ms: ms.previa });
  // 4b. afterwards: the text AI summarizes in plain language, using only those sentences
  const t3 = performance.now();
  const sis = [
    'You write a LIVE NOTE that answers the QUESTION asked in a class or meeting, using ONLY the SENTENCES from the source.',
    'Format: 1st line = short title in CAPS that answers the question. Then 2 to 4 lines starting with "- ", each with the keyword in CAPS and the fact in a few words.',
    'English, plain language, names spelled as in the SENTENCES. Nothing that is not in the SENTENCES. No introduction, no markdown, no emojis. At most 45 words.',
  ].join('\n');
  const messages = [{ role: 'system', content: sis }, { role: 'user', content: `QUESTION: ${pergunta}\nSENTENCES (Wikipedia: ${art.titulo}):\n${boas.map((f) => '- ' + f.t).join('\n')}\n\nWrite the note.` }];
  let texto = '';
  try {
    if (escreverResumo) texto = String(await escreverResumo(messages) || '').trim();
    else {
      const rr = await fetch(`${base.replace(/\/$/, '')}/chat/completions`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, signal: AbortSignal.timeout(45000),
        body: JSON.stringify({ model: 'x', messages, max_tokens: 130, temperature: 0.2, top_p: 0.8, top_k: 20, cache_prompt: true }) });
      texto = rr.ok ? ((await rr.json()).choices?.[0]?.message?.content || '').trim() : '';
    }
  } catch { texto = ''; }                          // without a summary, the source sentences stay (already on screen)
  ms.resumo = Math.round(performance.now() - t3);
  ms.total = Math.round(performance.now() - t0);
  return { ok: true, fonte, frases: boas.map((f) => ({ id: f.id, v: +f.v.toFixed(2), t: f.t })), texto, termos: c.termos, candidatos: c.lista.map((x) => x.titulo), ms, custo };
}

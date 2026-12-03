// Transcript CONTEXT ADJUSTMENT layer.
// Browser speech recognition in pt-BR turns English technical terms into Portuguese words
// (measured: "tokens na API da OpenAI" → "toque Snap da o", "frontend" → "confronto", "inferência" → "referência";
// only 12% of AI/programming terms came out right). This layer:
//   1. swaps directly the variants that can only be the technical term ("git rabi" → "GitHub", "lama cpp" → "llama.cpp");
//   2. turns into a CANDIDATE what is also a common word ("toque" → tokens?, "versão" → Vercel?) — Jev decides,
//      from the context, with one choice question per candidate in the same call as the utterance;
//   3. looks, by pronunciation similarity, for the terms the user registered in the context.
// The adjusted text feeds Jev, the text model, the history and the screen (with the swaps highlighted).
// Note: the variant strings below are the PHONETIC DATA of what Portuguese recognition outputs; they are matched
// literally and are not prose, so they stay as they are.

const semAcento = (s) => String(s).normalize('NFD').replace(/\p{Mn}/gu, '').toLowerCase();

// t: canonical term · d: what it is (becomes a Jev criterion) · v: unambiguous variants · a: variants that are also common words
export const GLOSSARIO = [
  { t: 'evals', d: 'automatic tests that measure whether an AI answers correctly', v: ['ivals', 'i vals', 'evals'], a: ['evas', 'eva s', 'e vals'] },
  { t: 'COP30', d: 'the 2025 UN climate conference, in Belém', v: ['cop trinta', 'cop 30', 'cop-30', 'copa trinta'] },
  { t: 'LLM', d: 'large language model (AI)', v: ['l l m', 'ele ele eme', 'elelem', 'elem'], a: ['lm'] },
  { t: 'ChatGPT', d: 'the OpenAI chatbot', v: ['chat gpt', 'chat gepeto', 'chat g p t', 'chat ge pe te', 'chatgpt', 'chat gpte', 'chat jepeto'] },
  { t: 'GPT', d: 'OpenAI AI model', v: ['g p t', 'ge pe te', 'gepete'], a: ['gepeto'] },
  { t: 'OpenAI', d: 'the company behind ChatGPT', v: ['open ai', 'open e ai', 'open i a', 'opem ai', 'open a i', 'openai', 'open eai'] },
  { t: 'Claude Code', d: 'Anthropic’s programming agent', v: ['claude code', 'clode code', 'claud code', 'clod code'], a: ['cloud code', 'clube code'] },
  { t: 'Claude', d: 'Anthropic AI model', v: ['clode', 'claud'], a: ['cloud', 'clóvis', 'clube'] },
  { t: 'Anthropic', d: 'the company behind Claude', v: ['antropic', 'antrópic', 'antropik', 'anthropic'], a: ['antrópico'] },
  { t: 'Gemini', d: 'Google AI model', v: ['gemini', 'jemini', 'gêmini', 'djemini'] },
  { t: 'DeepSeek', d: 'Chinese AI model', v: ['deep seek', 'dip sik', 'dipsik', 'deepseek', 'dip seek', 'deep sik'] },
  { t: 'Qwen', d: 'Alibaba AI model', v: ['qwen', 'kwen', 'cuen'], a: ['quen'] },
  { t: 'Ollama', d: 'program to run AI models on your own computer', v: ['olhama', 'o lhama', 'ollama', 'olama'], a: ['o lama', 'lula maiô'] },
  { t: 'llama.cpp', d: 'program to run AI models on CPU', v: ['lama cpp', 'lhama cpp', 'llama cpp', 'lama c p p', 'lama cê pê pê'] },
  { t: 'prompt', d: 'written instruction for an AI', v: ['prompti', 'promp', 'prompit'], a: ['pronto', 'pronta'] },
  { t: 'prompts', d: 'written instructions for an AI', v: ['promptis', 'prompis'], a: ['prontos'] },
  { t: 'tokens', d: 'pieces of text an AI model reads and bills for', v: ['tokem', 'tokém', 'toquem', 'toquém', 'toquens', 'tóquens', 'tokens'], a: ['toque', 'toques', 'toquei', 'estou aqueles'] },
  { t: 'fine-tuning', d: 'extra training of an AI model with your own data', v: ['fine tuning', 'fai tuning', 'faine tuning', 'fain tuning', 'fine tunning', 'faz tuning'], a: ['faz um tuning', 'fiz um tuning'] },
  { t: 'embeddings', d: 'vectors that represent the meaning of texts', v: ['embedings', 'embeddings', 'em bedings', 'embedins', 'em beding', 'embedingues'], a: ['em bad', 'em bed', 'em bede'] },
  { t: 'RAG', d: 'searching documents before the AI answers', v: ['r a g', 'erre a ge'], a: ['rag', 'hag'] },
  { t: 'vector database', d: 'a database of embeddings', v: ['banco vetorial'] },
  { t: 'API', d: 'interface for one program to call another', v: ['a p i', 'a pi ai', 'ei pi ai'] },
  { t: 'SDK', d: 'software development kit', v: ['s d k', 'esse de ca', 'esse dê cá', 'es di ki'] },
  { t: 'REST', d: 'web API style', v: ['api rest', 'api resti'], a: ['resto'] },
  { t: 'JSON', d: 'data format', v: ['j s o n', 'jeison', 'jota esse o ene'], a: ['jason'] },
  { t: 'MCP', d: 'protocol for AI agents to access tools', v: ['m c p', 'eme ce pe', 'eme cê pê'] },
  { t: 'n8n', d: 'automation tool', v: ['n oito n', 'n 8 n', 'ene oito ene', 'n8 n', 'n 8n', 'eneitene', 'n eight n'] },
  { t: 'webhook', d: 'automatic notice from one system to another', v: ['web hook', 'uebi hook', 'webhuk', 'uebhook', 'web ruque'], a: ['ebook', 'e book', 'um ebook'] },
  { t: 'ManyChat', d: 'chatbot tool', v: ['many chat', 'meni chat', 'manichat', 'meny chat', 'mani chat'], a: ['maniche'] },
  { t: 'Zapier', d: 'automation tool', v: ['zapier', 'zapiê', 'zapiér'] },
  { t: 'Supabase', d: 'cloud database', v: ['supa base', 'super base', 'superbase', 'supabeise', 'supabase', 'supa beise', 'superbeise'] },
  { t: 'Postgres', d: 'database', v: ['post gres', 'postgree', 'póstgres', 'postgres', 'postgresql'] },
  { t: 'Next.js', d: 'web framework', v: ['next js', 'nextjs', 'next jota esse', 'néxt js', 'next jey es'] },
  { t: 'React', d: 'web interface library', v: ['riact', 'ri act', 'riéct'] },
  { t: 'Docker', d: 'software containers', v: ['doquer', 'dóquer', 'docker', 'doker'] },
  { t: 'Kubernetes', d: 'container orchestration', v: ['cubernetes', 'kubernetis', 'cubernetis', 'kubernetes'] },
  { t: 'deploy', d: 'publish a system', v: ['deplói', 'diplói', 'de ploy', 'deploi', 'diploi'] },
  { t: 'Vercel', d: 'site hosting', v: ['vercel', 'versel', 'vercél', 'verssel'], a: ['versão'] },
  { t: 'GitHub', d: 'site that stores code', v: ['git rabi', 'git habi', 'guit rabi', 'git hub', 'guit hub', 'gitrub', 'github', 'guitirabi', 'git rub'], a: ['jeitinho'] },
  { t: 'pull request', d: 'request to merge code on GitHub', v: ['pulo reconheci', 'pull request', 'pul request', 'pull requeste', 'pul requeste', 'pulo request'] },
  { t: 'commit', d: 'record of a code change', v: ['comitei', 'comitar'], a: ['convite', 'comite', 'comitê'] },
  { t: 'merge', d: 'join code branches', v: ['dei merge', 'deu merge', 'merji', 'mérgi'], a: ['imergi', 'imergina', 'imaginar'] },
  { t: 'branch', d: 'code branch', v: ['branx', 'branxe', 'brench', 'bréntchi', 'brenchi'] },
  { t: 'backend', d: 'part of the system that runs on the server', v: ['back end', 'barken', 'bequendi', 'bequend', 'béquend', 'bakend', 'back ende'] },
  { t: 'frontend', d: 'part of the system that appears on screen', v: ['front end', 'fronte end', 'frontendi', 'fronte ende', 'front ende'], a: ['confronto'] },
  { t: 'open source', d: 'open code', v: ['open sorce', 'open sors', 'opem source', 'open source', 'open sourse', 'oupen source'], a: ['ou pensou se'] },
  { t: 'inference', d: 'the AI model generating an answer (usage cost)', v: [], a: ['referência'] },
  { t: 'workflow', d: 'automated work flow', v: ['work flow', 'uorque flou', 'workflou', 'uork flow', 'workfow'] },
  { t: 'guardrails', d: 'safety rules for an AI', v: ['guard rails', 'gard reils', 'guardreils', 'guard reils', 'gardrails'] },
  { t: 'dashboard', d: 'indicators panel', v: ['dash board', 'déshbord', 'dashbord', 'dash bord', 'dexbord'] },
  { t: 'checkout', d: 'payment page', v: ['check out', 'chequiaute', 'checaute', 'chequeaute'] },
  { t: 'Google Sheets', d: 'Google spreadsheets', v: ['google chip', 'google chips', 'google shits', 'google xits', 'google shit', 'google sheet'] },
  { t: 'Notion', d: 'notes app', v: ['nochon', 'nóchion', 'notion', 'nouchon'] },
  { t: 'Copilot', d: 'programming assistant', v: ['co pilot', 'copilote', 'com pai note', 'copailote', 'copailot', 'copilot'] },
  { t: 'Cursor', d: 'code editor with AI', v: [], a: ['curso'] },
  { t: 'Stripe', d: 'payments platform', v: ['estraipe', 'straipe', 'stráipe'], a: ['strip'] },
  { t: 'SaaS', d: 'software sold by subscription', v: ['saas', 'sás', 'sass'], a: ['s a', 'sas'] },
  { t: 'GPU', d: 'graphics card used by AI', v: ['g p u', 'ge pe u', 'gê pê u', 'gepeu'] },
  { t: 'Python', d: 'programming language', v: ['paiton', 'páiton', 'paitom', 'pyton'] },
  { t: 'JavaScript', d: 'programming language', v: ['java script', 'java escript', 'javascript', 'jâva script'] },
  { t: 'TypeScript', d: 'programming language', v: ['type script', 'taipe script', 'taipiscript', 'taip script', 'typescript'] },
  { t: 'CRM', d: 'customer management system', v: ['c r m', 'ce erre eme', 'cê erre eme'] },
  { t: 'ROI', d: 'return on investment', v: ['r o i', 'erre o i'] },
  { t: 'KPI', d: 'performance indicator', v: ['k p i', 'ca pe i', 'cá pê i'] },
  { t: 'Jev', d: 'TypeSafe decision model', v: ['jév', 'jeve', 'j e v', 'jota e ve'], a: ['jeff', 'jéu'] },
  { t: 'TypeSafe', d: 'the company behind Jev', v: ['type safe', 'taipe seife', 'taip seif', 'taipe safe', 'typesafe'] },
];

// ---------------------------------------------------------------- tokenization with positions
function palavras(texto) {
  const out = [];
  const re = /[\p{L}\p{N}]+/gu;
  let m;
  while ((m = re.exec(texto))) out.push({ n: semAcento(m[0]), ini: m.index, fim: m.index + m[0].length });
  return out;
}

// pre-processed variants: [{ ws: ['git','rabi'], termo, ambigua }], from the longest to the shortest
const VARIANTES = [];
for (const g of GLOSSARIO) {
  for (const v of g.v || []) VARIANTES.push({ ws: semAcento(v).split(/[^\p{L}\p{N}]+/u).filter(Boolean), g, ambigua: false });
  for (const v of g.a || []) VARIANTES.push({ ws: semAcento(v).split(/[^\p{L}\p{N}]+/u).filter(Boolean), g, ambigua: true });
}
VARIANTES.sort((x, y) => y.ws.length - x.ws.length);

// approximate pronunciation key (pt/en) for the user terms
function chaveFon(s) {
  return semAcento(s).replace(/[^a-z0-9]/g, '')
    .replace(/ph/g, 'f').replace(/th/g, 't').replace(/sh|ch/g, 'x').replace(/ck|qu|q|k/g, 'c').replace(/w/g, 'u').replace(/y/g, 'i')
    .replace(/ç|ss|z/g, 's').replace(/h/g, '').replace(/(.)\1+/g, '$1').replace(/([bcdfgjlmnprstvx])[ei]$/, '$1');
}
function semelhanca(a, b) {
  if (!a || !b) return 0;
  const m = a.length, n = b.length;
  const d = Array.from({ length: m + 1 }, (_, i) => [i, ...Array(n).fill(0)]);
  for (let j = 1; j <= n; j++) d[0][j] = j;
  for (let i = 1; i <= m; i++) for (let j = 1; j <= n; j++) d[i][j] = Math.min(d[i - 1][j] + 1, d[i][j - 1] + 1, d[i - 1][j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
  return 1 - d[m][n] / Math.max(m, n);
}

// Terms the user registered in the context (one per line or comma-separated), at most 40
export function termosDoUsuario(texto) {
  return String(texto || '').split(/[\n,;]+/).map((t) => t.trim()).filter((t) => t.length >= 2 && t.length <= 40).slice(0, 40);
}

// Result: pieces [{ txt } | { orig, para, id?, d, tipo: 'troca'|'candidato' }] in the order of the text
export function ajustar(texto, termosUsuario = []) {
  const ws = palavras(texto);
  const usado = new Array(ws.length).fill(false);
  const achados = [];
  for (const v of VARIANTES) {
    const k = v.ws.length;
    for (let i = 0; i + k <= ws.length; i++) {
      if (usado[i]) continue;
      let ok = true;
      for (let j = 0; j < k; j++) if (usado[i + j] || ws[i + j].n !== v.ws[j]) { ok = false; break; }
      if (!ok) continue;
      const orig = texto.slice(ws[i].ini, ws[i + k - 1].fim);
      if (orig === v.g.t) { for (let j = 0; j < k; j++) usado[i + j] = true; continue; }   // already correct
      achados.push({ i, k, orig, para: v.g.t, d: v.g.d, tipo: v.ambigua ? 'candidato' : 'troca' });
      for (let j = 0; j < k; j++) usado[i + j] = true;
    }
  }
  // user terms: windows of 1 to 3 words similar in pronunciation
  for (const termo of termosUsuario) {
    const alvo = chaveFon(termo);
    if (alvo.length < 3) continue;
    const nPal = Math.min(3, Math.max(1, termo.trim().split(/\s+/).length + 1));
    let melhor = null;
    for (let k = 1; k <= nPal; k++) for (let i = 0; i + k <= ws.length; i++) {
      if (usado.slice(i, i + k).some(Boolean)) continue;
      const trecho = texto.slice(ws[i].ini, ws[i + k - 1].fim);
      const nt = semAcento(trecho), nm = semAcento(termo);
      if (nt === nm) { melhor = null; i = ws.length; k = nPal + 1; break; }
      if (nt.includes(nm) || nm.includes(nt) && nm.length - nt.length <= 2) continue;   // plural, inflection or a piece of the term itself
      const s = semelhanca(chaveFon(trecho), alvo);
      if (s >= 0.8 && (!melhor || s > melhor.s)) melhor = { i, k, s, orig: trecho };
    }
    if (melhor) {
      achados.push({ i: melhor.i, k: melhor.k, orig: melhor.orig, para: termo, d: 'term the user registered in the context', tipo: melhor.s >= 0.93 ? 'troca' : 'candidato' });
      for (let j = 0; j < melhor.k; j++) usado[melhor.i + j] = true;
    }
  }
  achados.sort((a, b) => a.i - b.i);
  const pedacos = [];
  let pos = 0, nCand = 0;
  for (const a of achados) {
    const ini = ws[a.i].ini, fim = ws[a.i + a.k - 1].fim;
    if (ini > pos) pedacos.push({ txt: texto.slice(pos, ini) });
    const p = { orig: a.orig, para: a.para, d: a.d, tipo: a.tipo };
    if (a.tipo === 'candidato' && nCand < 4) p.id = 'aj' + ++nCand;
    else if (a.tipo === 'candidato') p.tipo = 'ignorado';   // at most 4 adjustment questions per utterance
    pedacos.push(p);
    pos = fim;
  }
  if (pos < texto.length) pedacos.push({ txt: texto.slice(pos) });
  return pedacos;
}

// text for Jev to read: applied swaps and candidates marked as "word⟨term?⟩"
export function textoMarcado(pedacos) {
  return pedacos.map((p) => (p.txt != null ? p.txt : p.tipo === 'troca' ? p.para : p.id ? `${p.orig}⟨${p.para}?⟩` : p.orig)).join('');
}
// final text: swaps + candidates Jev told us to swap
export function textoFinal(pedacos, escolhas = {}) {
  return pedacos.map((p) => (p.txt != null ? p.txt : p.tipo === 'troca' || (p.id && escolhas[p.id]) ? p.para : p.orig)).join('');
}
export function trocasAplicadas(pedacos, escolhas = {}) {
  return pedacos.filter((p) => p.txt == null && (p.tipo === 'troca' || (p.id && escolhas[p.id]))).map((p) => ({ de: p.orig, para: p.para, jev: !!p.id }));
}
export function perguntasAjuste(pedacos) {
  const q = {};
  for (const p of pedacos) {
    if (!p.id) continue;
    q[p.id] = { type: 'choice', instructions: `In the CURRENT UTTERANCE, was the word "${p.orig}" marked as ${p.orig}⟨${p.para}?⟩ really said, or is speech recognition getting the technical term "${p.para}" wrong?`,
      criteria: { manter: `"${p.orig}" really was said, in the common sense of the word`, trocar: `It is the term "${p.para}" (${p.d}), which speech recognition wrote wrong` } };
  }
  return q;
}
export function escolhasAjuste(answers, pedacos) {
  const e = {}, probs = {};
  for (const p of pedacos) {
    if (!p.id || !answers || !answers[p.id]) continue;
    const pt = (answers[p.id].probabilities || {}).trocar ?? (answers[p.id].choice === 'trocar' ? 1 : 0);
    probs[p.id] = +pt.toFixed(2);
    e[p.id] = pt >= 0.5;
  }
  return { escolhas: e, probs };
}

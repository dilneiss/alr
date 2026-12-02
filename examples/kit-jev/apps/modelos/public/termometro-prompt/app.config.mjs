// Prompt Thermometer — while you write a prompt, it lights up what is already there and gives a ready tip for what is missing.
// To adapt: replace the ingredients (the yes-or-no decisions) with your team criteria and the tips in DICAS.

const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

// ready tip for each missing ingredient, in order of importance
const DICAS = [
  { id: 'tarefa', titulo: 'Say exactly what you want to receive', exemplo: 'Write 5 Instagram captions promoting [product].' },
  { id: 'contexto_negocio', titulo: 'Tell about your business, in detail', exemplo: 'I have a [type of business] in [city], I sell [product] for $[price] through [channel].' },
  { id: 'formato', titulo: 'Define the answer format', exemplo: 'As short bullets, up to 2 lines each.' },
  { id: 'publico', titulo: 'Say who it is for', exemplo: 'The audience is [who], who [what they look for].' },
  { id: 'papel', titulo: 'Give the AI a role', exemplo: 'You are a copywriter specialized in small businesses.' },
  { id: 'restricoes', titulo: 'Say what to avoid', exemplo: 'Do not promise [something risky] and do not use the word "[word]".' },
  { id: 'exemplos', titulo: 'Show an example of what you like', exemplo: 'Example of the tone I like: "[reference sentence]".' },
];
const NIVEIS = ['weak', 'basic', 'good', 'excellent'];

function termometro(frac) {
  const x0 = 34, x1 = 292, w = x0 + (x1 - x0) * Math.max(0.03, Math.min(1, frac));
  const corBulbo = frac < 0.34 ? '#60a5fa' : frac < 0.67 ? '#fbbf24' : '#fb7185';
  const marcas = NIVEIS.map((n, i) => { const x = x0 + ((x1 - x0) * i) / (NIVEIS.length - 1); return `<line x1="${x}" x2="${x}" y1="36" y2="41" style="stroke:var(--mj-borda2)"/><text x="${x}" y="54" text-anchor="${i === 0 ? 'start' : i === NIVEIS.length - 1 ? 'end' : 'middle'}" style="font:500 10.5px var(--mj-f);fill:var(--mj-dim)">${n}</text>`; }).join('');
  return `<svg viewBox="0 0 300 58" width="100%" role="img" aria-label="Prompt thermometer" style="display:block">
    <defs><linearGradient id="tp-grad" gradientUnits="userSpaceOnUse" x1="${x0}" y1="0" x2="${x1}" y2="0"><stop offset="0" stop-color="#60a5fa"/><stop offset=".5" stop-color="#fbbf24"/><stop offset="1" stop-color="#fb7185"/></linearGradient></defs>
    <rect x="${x0 - 6}" y="12" width="${x1 - x0 + 12}" height="20" rx="10" style="fill:var(--mj-card2);stroke:var(--mj-borda2)"/>
    <rect x="${x0 - 6}" y="15" width="${(w - x0 + 9).toFixed(1)}" height="14" rx="7" fill="url(#tp-grad)"/>
    <circle cx="20" cy="22" r="17" style="fill:${corBulbo};stroke:var(--mj-bg2);stroke-width:3"/>
    <text x="20" y="27" text-anchor="middle" style="font:15px var(--mj-f)">🌡️</text>${marcas}</svg>`;
}

export default {
  id: 'termometro-prompt',
  titulo: 'Prompt Thermometer',
  emoji: '🌡️',
  categoria: 'imediata',
  ordem: 6,
  resumo: 'While you write a prompt, it lights up what is already there (role, context, format, example...) and gives a ready tip for what is missing.',
  descricao: 'On every typing pause Jev answers 8 questions in a single call: 7 yes-or-no about the ingredients of a good prompt and one quality score. It rewrites nothing: it only points out what is missing, and the tips are ready-made texts from the app.',
  marcas: ['imediato'],
  motor: 'aovivo',
  tema: { acento: '#fb7185', acento2: '#fbbf24' },

  contexto: {
    publico: 'entrepreneurs and small business owners learning to use AI every day',
    objetivo: 'evaluate the prompt the person is writing for an AI assistant, without rewriting it for them',
  },

  aovivo: {
    skin: 'prompt',
    janela: 'New prompt',
    rotulo: 'Prompt',
    placeholder: 'Write your prompt here, the way you would send it to the AI…',
    dica: 'The thermometer rises with every ingredient that appears.',
    tituloChecklist: 'Prompt ingredients',
    debounce: 200,
    velocidade: 1.25,
    pausa: 2800,
  },

  decisoes: [
    {
      id: 'qualidade', tipo: 'score', papel: 'medidor', titulo: 'Quality',
      pergunta: 'How ready is this prompt for the AI to get it right first time, without guessing? Use this scale: weak = only a vague request; basic = the task is clear, but there is no role, no business context and no audience; good = it has role, business context, task and format, but lacks an example, a restriction or the audience; excellent = it also has example, restrictions and audience.',
      niveis: [
        { rotulo: 'weak', desc: 'only a vague request; the AI will guess almost everything' },
        { rotulo: 'basic', desc: 'clear task, but no role, no business context and no audience' },
        { rotulo: 'good', desc: 'role, business context, task and format; lacking an example, a restriction or the audience' },
        { rotulo: 'excellent', desc: 'it also has example, restrictions and audience: ready to use first time' },
      ],
    },
    { id: 'papel', tipo: 'noul', papel: 'checklist', tom: 'bom', rotulo: 'Role defined', pergunta: 'Does the prompt define a role or a specialty for the AI (e.g. "You are a copywriter…", "Act as a consultant…")?' },
    { id: 'contexto_negocio', tipo: 'noul', papel: 'checklist', tom: 'bom', rotulo: 'Business context', pergunta: 'Does the prompt explain the business or the situation with concrete details (what it sells, where, for how much, through which channel)? Saying only "my store" or "my bakery" does not count.' },
    { id: 'tarefa', tipo: 'noul', papel: 'checklist', tom: 'bom', rotulo: 'Clear task', pergunta: 'Does the prompt say exactly what the AI must deliver (which text, how many, about what), leaving no doubt about the request?' },
    { id: 'formato', tipo: 'noul', papel: 'checklist', tom: 'bom', rotulo: 'Answer format', pergunta: 'Does the prompt say HOW the answer must come: number of items, list, bullets, table, length or structure?' },
    { id: 'exemplos', tipo: 'noul', papel: 'checklist', tom: 'bom', rotulo: 'Example', pergunta: 'Does the prompt bring at least one example or model of the expected result (a reference sentence, a sample text)?' },
    { id: 'restricoes', tipo: 'noul', papel: 'checklist', tom: 'bom', rotulo: 'Restrictions or done criteria', pergunta: 'Does the prompt say what the answer must NOT have or must avoid (words, promises, topics) or how to know it came out well?' },
    { id: 'publico', tipo: 'noul', papel: 'checklist', tom: 'bom', rotulo: 'Audience', pergunta: 'Does the prompt say who the final result is for (who will read it: type of customer, age, level of knowledge)?' },
  ],

  render(r) {
    const R = r.respostas || {};
    const q = R.qualidade;
    if (!q) return '';
    const tem = (id) => R[id] && R[id].noul >= 0.5;
    const presentes = DICAS.filter((d) => tem(d.id)).length;
    const faltam = DICAS.filter((d) => R[d.id] && !tem(d.id));
    const nivel = +Object.entries(q.probabilities || { 0: 1 }).sort((a, b) => b[1] - a[1])[0][0];
    const frac = presentes / DICAS.length;   // the math is in the code: how many ingredients Jev saw
    const cor = ['#60a5fa', '#93c5fd', '#fbbf24', '#fb7185'][nivel] || '#fbbf24';
    const dicas = faltam.slice(0, 4).map((d) => `<div style="padding:10px 12px;border-radius:11px;background:var(--mj-card);border:1px solid var(--mj-borda);border-left:3px solid var(--mj-acento);animation:mj-entra .35s var(--mj-ease)">
        <div style="font-weight:700;font-size:13.5px">➕ ${d.titulo}</div>
        <div style="font:12.5px/1.45 var(--mj-mono);color:var(--mj-mudo);margin-top:4px">${esc(d.exemplo)}</div></div>`).join('');
    const mais = faltam.length > 4 ? `<div style="font-size:12.5px;color:var(--mj-dim)">and ${faltam.length - 4} more: ${faltam.slice(4).map((d) => d.titulo.charAt(0).toLowerCase() + d.titulo.slice(1)).join('; ')}.</div>` : '';
    const pronto = `<div style="display:flex;gap:12px;align-items:center;padding:12px 14px;border-radius:12px;background:color-mix(in srgb,var(--mj-bom) 10%,transparent);border:1px solid color-mix(in srgb,var(--mj-bom) 40%,transparent)"><span style="font-size:24px">🔥</span><div><b>Prompt is ready.</b><div style="font-size:13px;color:var(--mj-mudo)">It has every ingredient: you can send it to the AI.</div></div></div>`;
    return `<div class="mj-widget mj-painel-box" style="padding:16px">
      <div style="display:flex;align-items:baseline;gap:10px;flex-wrap:wrap;margin-bottom:6px">
        <span style="font:800 26px/1.1 var(--mj-f);color:${cor}">${NIVEIS[nivel] || ''}</span>
        <span style="font-size:13px;color:var(--mj-mudo)">${presentes} de ${DICAS.length} ingredientes</span>
      </div>
      ${termometro(frac)}
      <div style="font:650 10.5px/1 var(--mj-mono);letter-spacing:.08em;text-transform:uppercase;color:var(--mj-dim);margin:14px 0 8px">${faltam.length ? 'To heat it up, add' : 'Ready'}</div>
      <div style="display:grid;gap:8px">${faltam.length ? dicas + mais : pronto}</div>
    </div>`;
  },

  exemplos: [
    {
      titulo: 'Weak',
      texto: 'faz um post pro instagram da minha loja',
      esperado: { qualidade: 0, papel: false, contexto_negocio: false, formato: false, exemplos: false, restricoes: false, publico: false },
    },
    {
      titulo: 'Basic',
      texto: 'Escreva 5 legendas para o Instagram da minha doceria divulgando os bolos de pote de Páscoa.',
      esperado: { qualidade: 1, papel: false, tarefa: true, formato: true, exemplos: false, restricoes: false, publico: false },
    },
    {
      titulo: 'Good',
      texto: 'Você é um redator especialista em pequenos negócios. Tenho uma doceria em Campinas que vende bolos de pote pelo WhatsApp, a R$ 18 cada. Escreva 5 legendas para o Instagram divulgando os bolos de pote de Páscoa, em tópicos curtos de até 2 linhas.',
      esperado: { qualidade: 2, papel: true, contexto_negocio: true, tarefa: true, formato: true, exemplos: false, restricoes: false, publico: false },
    },
    {
      titulo: 'Excellent',
      texto: 'Você é um redator especialista em pequenos negócios. Tenho uma doceria em Campinas que vende bolos de pote pelo WhatsApp, a R$ 18 cada. Escreva 5 legendas para o Instagram divulgando os bolos de pote de Páscoa, em tópicos curtos de até 2 linhas. O público são mães de 25 a 40 anos da região que compram para presentear. Exemplo do tom que eu gosto: “Páscoa sem bolo de pote? Aqui não! 🐰”. Não prometa entrega no mesmo dia e não use a palavra “barato”.',
      esperado: { qualidade: 3, papel: true, contexto_negocio: true, tarefa: true, formato: true, exemplos: true, restricoes: true, publico: true },
    },
  ],
};

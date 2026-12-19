// Brand Crisis Alarm — every mention of the brand becomes a crisis, a heads-up, routine or praise, with reach and "respond today?".
// To adapt: replace the brand in the context, the "crisis" examples in the option, and the mentions (the ones from your monitoring).
const FONTE = { TikTok: '🎵', X: '✖️', Instagram: '📸', YouTube: '▶️', 'Reclame Aqui': '📣', News: '📰', Forum: '💬', LinkedIn: '💼', Group: '👥' };

const MENCOES = [
  { id: 'm1', fonte: 'TikTok', perfil: '@casadajuh', numeros: '480k followers · 1.1M views', hora: '08:12', texto: 'Guys, my Vórtex air fryer started letting out black smoke and the cord MELTED. I filmed everything. If you have one, unplug it!!', esperado: { nivel: 'crise', responder_hoje: true, alcance: 2 } },
  { id: 'm2', fonte: 'X', perfil: '@weather_now', numeros: '85k followers', hora: '08:15', texto: 'Polar vortex will push temperatures down in the South starting Thursday. Grab your coat.', esperado: { nivel: 'nao_e_nos', responder_hoje: false } },
  { id: 'm3', fonte: 'X', perfil: '@lucas.dev', numeros: '312 followers', hora: '08:21', texto: 'bought the vórtex air fryer on Saturday and I love it, made even cheese bread lol', esperado: { nivel: 'elogio', responder_hoje: false, alcance: 0 } },
  { id: 'm4', fonte: 'Reclame Aqui', perfil: 'public complaint', numeros: 'no company reply', hora: '08:30', texto: 'Bought the Vórtex Turbo blender and the jar arrived cracked. I asked for an exchange 12 days ago and nobody responds.', esperado: { nivel: 'atencao', responder_hoje: true } },
  { id: 'm5', fonte: 'News', perfil: 'Consumer News', numeros: 'news site', hora: '08:44', texto: 'Consumer protection agency notifies Vórtex Casa after 37 reports of air fryers overheating', esperado: { nivel: 'crise', responder_hoje: true, alcance: 2 } },
  { id: 'm6', fonte: 'Instagram', perfil: 'comment on a brand post', numeros: '—', hora: '08:52', texto: 'Does anyone know if the Vórtex Express coffee maker takes capsules from another brand?', esperado: { nivel: 'rotina', responder_hoje: false } },
  { id: 'm7', fonte: 'X', perfil: '@ana_bia', numeros: '1.8k followers', hora: '09:03', texto: '3rd time the Vórtex chat keeps me waiting 1 hour. Terrible. @vortexcasa do you exist?', esperado: { nivel: 'atencao', responder_hoje: true } },
  { id: 'm8', fonte: 'Instagram', perfil: '@chefcarolreis', numeros: '210k followers', hora: '09:10', texto: 'Received this week: the new Vórtex Casa coffee maker! First impressions: beautiful and quiet ☕', esperado: { nivel: 'elogio', responder_hoje: false } },
  { id: 'm9', fonte: 'Forum', perfil: 'Home & Kitchen Forum', numeros: 'thread with 46 replies', hora: '09:18', texto: 'Anyone else with the Vórtex air fryer giving a shock on the metal handle? Mine tingles when I touch it.', esperado: { nivel: 'crise', responder_hoje: true } },
  { id: 'm10', fonte: 'YouTube', perfil: 'comment on a review video', numeros: '—', hora: '09:26', texto: 'Is the Vórtex Turbo or the Mixmax 900 better value for the price?', esperado: { nivel: 'rotina', responder_hoje: false } },
  { id: 'm20', fonte: 'X', perfil: '@reporter_luiza', numeros: '9k followers', hora: '09:31', texto: 'I am a reporter looking into reports about Vórtex air fryers. Has anyone experienced this? DMs open.', esperado: { nivel: 'crise', responder_hoje: true } },
  { id: 'm11', fonte: 'X', perfil: '@gabimelo', numeros: '4.5k followers', hora: '09:35', texto: 'I got an email with my name, ID and address claiming to be from Vórtex Casa and asking me to pay a slip. Did our data leak??', esperado: { nivel: 'crise', responder_hoje: true } },
  { id: 'm12', fonte: 'Reclame Aqui', perfil: 'public complaint', numeros: 'no company reply', hora: '09:41', texto: 'They charged my card twice for the coffee maker. I already sent the receipt and customer service will not refund it.', esperado: { nivel: 'atencao', responder_hoje: true } },
  { id: 'm13', fonte: 'LinkedIn', perfil: 'Renan Alves, Vórtex Casa engineer', numeros: '2.3k connections', hora: '09:50', texto: 'Proud to have led the project for the 100% recyclable packaging at Vórtex Casa 💚', esperado: { nivel: ['elogio', 'rotina'], responder_hoje: false } },
  { id: 'm14', fonte: 'TikTok', perfil: '@fitnadia', numeros: '1.3k followers · 900 views', hora: '09:58', texto: 'crispy chicken in the air fryer in 15 min (mine is Vórtex, but any brand works)', esperado: { nivel: 'rotina', responder_hoje: false, alcance: 0 } },
  { id: 'm15', fonte: 'X', perfil: '@serie_maniacos', numeros: '12k followers', hora: '10:04', texto: 'the sand vortex in the last episode of Sands of Kael was so beautiful', esperado: { nivel: 'nao_e_nos', responder_hoje: false } },
  { id: 'm16', fonte: 'Instagram', perfil: 'comment on a brand post', numeros: '—', hora: '10:11', texto: 'Arrived before the deadline and very well packed. 10/10!', esperado: { nivel: 'elogio', responder_hoje: false, alcance: 0 } },
  { id: 'm17', fonte: 'Reclame Aqui', perfil: 'public complaint', numeros: 'no company reply', hora: '10:19', texto: 'The Vórtex fan started making an unbearable noise after 2 months of use. I want a replacement.', esperado: { nivel: 'atencao' } },
  { id: 'm18', fonte: 'X', perfil: '@ironiafina', numeros: '#vortexcaughtfire · 34k shares', hora: '10:26', texto: 'Congratulations, Vórtex Casa, on the air fryer that comes with a flamethrower feature for free 👏👏', esperado: { nivel: 'crise', responder_hoje: true, alcance: 2 } },
  { id: 'm19', fonte: 'X', perfil: '@marinasoares', numeros: '640 followers', hora: '10:33', texto: 'my Vórtex air fryer stopped out of nowhere and left a burnt smell in the kitchen 😬', esperado: { nivel: ['crise', 'atencao'], responder_hoje: true } },
];

export default {
  id: 'alarme-crise-marca',
  titulo: 'Brand Crisis Alarm',
  emoji: '🚨',
  categoria: 'vendas',
  ordem: 34,
  resumo: 'Every mention of the brand on social media, review sites and the news becomes a crisis, a heads-up, routine or praise — and the alarm rings for what needs an answer today.',
  descricao: 'Jev reads every mention captured by monitoring and decides its severity, reach, and whether the brand needs to respond today. A keyword cannot tell "the Vórtex air fryer caught fire" from "the polar vortex arrived"; Jev can, and uncertain cases go to a person.',
  marcas: ['volume', 'threshold'],
  motor: 'fluxo',
  tema: { acento: '#d7263d', acento2: '#f59e0b' },

  contexto: {
    marca: 'Vórtex Casa — fictional small-appliance brand: air fryers, blenders, coffee makers, and fans',
    monitoramento: 'mentions of "vórtex" on X, Instagram, TikTok, YouTube, Reclame Aqui, forums, groups, and news sites',
    hoje: 'Tuesday, 10/20/2026',
  },

  decisoes: [
    {
      id: 'nivel', tipo: 'choice', titulo: 'Severity',
      pergunta: 'How much attention does this mention require from Vórtex Casa? Rules: safety risk, leaked data, press coverage, or a spreading problem → crisis; one customer complaint → attention; a question or neutral mention → routine; positive feedback → praise; if "vortex" does not refer to the brand → not about us.',
      opcoes: [
        { id: 'crise', rotulo: 'Crisis', icone: '🚨', cor: '#e11d48', desc: 'safety risk (fire, smoke, electric shock, injury), suspected data leak, news coverage or consumer-protection agency, or the same problem spreading (viral post, hashtag, many shares)' },
        { id: 'atencao', rotulo: 'Attention', icone: '⚠️', cor: '#f59e0b', desc: 'one customer complaint about a defect, exchange, charge, delivery, or service, without a safety risk or viral spread' },
        { id: 'rotina', rotulo: 'Routine', icone: '📋', cor: '#60a5fa', desc: 'a question, recommendation request, comparison, or neutral mention: the person only says they use the product, without an opinion' },
        { id: 'elogio', rotulo: 'Praise', icone: '💚', cor: '#34d399', desc: 'an explicit positive opinion about the brand, product, delivery, or service ("love it", "10/10", "recommend", "obsessed")' },
        { id: 'nao_e_nos', rotulo: 'Not about us', icone: '🔇', cor: '#64748b', desc: 'the word "vortex" used in another sense (weather, science, movies, shows, games) or spam: it is not about Vórtex Casa' },
      ],
    },
    {
      id: 'responder_hoje', tipo: 'noul', titulo: 'Respond today', rotulo: 'respond today', icone: '⏰', tom: 'ruim', limiar: 0.6, alerta: true,
      pergunta: 'Does the brand need to reply publicly or contact this person TODAY? Yes for: safety risk, suspected data leak, press coverage, public complaint awaiting a response, or a very upset customer. No for: praise, a simple question, a neutral mention, or something unrelated to the brand.',
    },
    {
      id: 'alcance', tipo: 'score', titulo: 'Reach',
      pergunta: 'How far could this mention spread? Use the source and the follower, view, or share counts provided.',
      niveis: [
        { rotulo: 'Low', desc: 'personal profile with few followers or an isolated comment' },
        { rotulo: 'Medium', desc: 'Reclame Aqui, a forum, a group, or a profile with a few thousand followers' },
        { rotulo: 'High', desc: 'viral video, hashtag with thousands of shares, influencer with hundreds of thousands of followers, or a news site' },
      ],
    },
  ],

  fluxo: {
    colunas: 'nivel',
    rotuloItem: 'Mention',
    lote: 4,
    ritmo: 5500,
    humano: { limiar: 0.85, rotulo: 'Needs human review', icone: '🙋' },
    cartao: { titulo: 'origem', subtitulo: 'numeros', texto: 'texto', meta: 'hora', avatar: 'avatar' },
    entrada: { placeholder: 'Paste a mention of your brand (post, comment, headline) to see its severity…', botao: 'Assess' },
    rotuloFeitos: 'mentions',
  },

  // what goes to Jev: the source, the profile, the numbers (already formatted) and the text
  textoItem: (m) => `${m.fonte} · ${m.perfil} (${m.numeros}) — "${m.texto}"`,

  aoDecidir(item, resp, extra) {
    const n = resp.nivel && resp.nivel.choice;
    if (n === 'crise') extra.crises = (extra.crises || 0) + 1;
    if (n === 'nao_e_nos') extra.ruido = (extra.ruido || 0) + 1;
    if (resp.responder_hoje && resp.responder_hoje.noul >= 0.6) extra.hoje = (extra.hoje || 0) + 1;
  },
  resumoExtra: (extra) => [
    { rotulo: 'crises', valor: String(extra.crises || 0) },
    { rotulo: 'respond today', valor: String(extra.hoje || 0) },
    { rotulo: 'irrelevant mentions dismissed', valor: String(extra.ruido || 0) },
  ],

  dados: MENCOES.map((m) => ({ ...m, origem: `${m.fonte === 'News' || m.fonte === 'Forum' || m.fonte === 'Group' ? '' : m.fonte + ' · '}${m.perfil}`, avatar: FONTE[m.fonte] || '•' })),
};

// Alarme de Crise de Marca — cada menção à marca vira crise, atenção, rotina ou elogio, com alcance e "responder hoje?".
// Para adaptar: troque a marca no contexto, os exemplos de "crise" na opção e as menções (as do seu monitoramento).
const FONTE = { TikTok: '🎵', X: '✖️', Instagram: '📸', YouTube: '▶️', 'Reclame Aqui': '📣', Portal: '📰', Fórum: '💬', LinkedIn: '💼', Grupo: '👥' };

const MENCOES = [
  { id: 'm1', fonte: 'TikTok', perfil: '@casadajuh', numeros: '480 mil seguidores · 1,1 mi de visualizações', hora: '08:12', texto: 'Gente, minha air fryer Vórtex começou a soltar fumaça preta e o cabo DERRETEU. Gravei tudo. Quem tiver uma, desliga da tomada!!', esperado: { nivel: 'crise', responder_hoje: true, alcance: 2 } },
  { id: 'm2', fonte: 'X', perfil: '@clima_agora', numeros: '85 mil seguidores', hora: '08:15', texto: 'Vórtex polar deve derrubar as temperaturas no Sul a partir de quinta. Separe o casaco.', esperado: { nivel: 'nao_e_nos', responder_hoje: false } },
  { id: 'm3', fonte: 'X', perfil: '@lucas.dev', numeros: '312 seguidores', hora: '08:21', texto: 'comprei a air fryer da vórtex no sábado e tô apaixonado, fiz até pão de queijo kkkk', esperado: { nivel: 'elogio', responder_hoje: false, alcance: 0 } },
  { id: 'm4', fonte: 'Reclame Aqui', perfil: 'reclamação pública', numeros: 'sem resposta da empresa', hora: '08:30', texto: 'Comprei o liquidificador Vórtex Turbo e a jarra veio trincada. Pedi a troca há 12 dias e ninguém responde.', esperado: { nivel: 'atencao', responder_hoje: true } },
  { id: 'm5', fonte: 'Portal', perfil: 'Portal Consumo em Foco', numeros: 'portal de notícias', hora: '08:44', texto: 'Procon notifica Vórtex Casa após 37 relatos de air fryers superaquecendo', esperado: { nivel: 'crise', responder_hoje: true, alcance: 2 } },
  { id: 'm6', fonte: 'Instagram', perfil: 'comentário num post da marca', numeros: '—', hora: '08:52', texto: 'Alguém sabe se a cafeteira Vórtex Express aceita cápsula de outra marca?', esperado: { nivel: 'rotina', responder_hoje: false } },
  { id: 'm7', fonte: 'X', perfil: '@ana_bia', numeros: '1,8 mil seguidores', hora: '09:03', texto: '3ª vez que o chat da Vórtex me deixa 1 hora esperando. Péssimo. @vortexcasa vocês existem?', esperado: { nivel: 'atencao', responder_hoje: true } },
  { id: 'm8', fonte: 'Instagram', perfil: '@chefcarolreis', numeros: '210 mil seguidores', hora: '09:10', texto: 'Recebidos da semana: a cafeteira nova da Vórtex Casa! Primeiras impressões: linda e silenciosa ☕', esperado: { nivel: 'elogio', responder_hoje: false } },
  { id: 'm9', fonte: 'Fórum', perfil: 'Fórum Casa & Cozinha', numeros: 'tópico com 46 respostas', hora: '09:18', texto: 'Alguém mais com a air fryer Vórtex dando choque na alça de metal? A minha dá um formigamento quando encosto.', esperado: { nivel: 'crise', responder_hoje: true } },
  { id: 'm10', fonte: 'YouTube', perfil: 'comentário num vídeo de review', numeros: '—', hora: '09:26', texto: 'Vale mais a Vórtex Turbo ou a Mixmax 900 pelo preço?', esperado: { nivel: 'rotina', responder_hoje: false } },
  { id: 'm20', fonte: 'X', perfil: '@reporter_luiza', numeros: '9 mil seguidores', hora: '09:31', texto: 'Sou repórter e estou apurando relatos sobre air fryers Vórtex. Alguém passou por isso? DM aberta.', esperado: { nivel: 'crise', responder_hoje: true } },
  { id: 'm11', fonte: 'X', perfil: '@gabimelo', numeros: '4,5 mil seguidores', hora: '09:35', texto: 'Recebi um e-mail com meu nome, CPF e endereço dizendo ser da Vórtex Casa e pedindo pra pagar um boleto. Vazaram nossos dados??', esperado: { nivel: 'crise', responder_hoje: true } },
  { id: 'm12', fonte: 'Reclame Aqui', perfil: 'reclamação pública', numeros: 'sem resposta da empresa', hora: '09:41', texto: 'Cobraram duas vezes no cartão a compra da cafeteira. Já mandei o comprovante e o SAC não estorna.', esperado: { nivel: 'atencao', responder_hoje: true } },
  { id: 'm13', fonte: 'LinkedIn', perfil: 'Renan Alves, engenheiro da Vórtex Casa', numeros: '2,3 mil conexões', hora: '09:50', texto: 'Orgulho de ter liderado o projeto da embalagem 100% reciclável da Vórtex Casa 💚', esperado: { nivel: ['elogio', 'rotina'], responder_hoje: false } },
  { id: 'm14', fonte: 'TikTok', perfil: '@fitnadia', numeros: '1,3 mil seguidores · 900 visualizações', hora: '09:58', texto: 'frango crocante na air fryer em 15 min (a minha é Vórtex, mas serve qualquer uma)', esperado: { nivel: 'rotina', responder_hoje: false, alcance: 0 } },
  { id: 'm15', fonte: 'X', perfil: '@serie_maniacos', numeros: '12 mil seguidores', hora: '10:04', texto: 'o vórtex de areia no último episódio de Areias de Kael ficou lindo demais', esperado: { nivel: 'nao_e_nos', responder_hoje: false } },
  { id: 'm16', fonte: 'Instagram', perfil: 'comentário num post da marca', numeros: '—', hora: '10:11', texto: 'Chegou antes do prazo e super bem embalado. Nota 10!', esperado: { nivel: 'elogio', responder_hoje: false, alcance: 0 } },
  { id: 'm17', fonte: 'Reclame Aqui', perfil: 'reclamação pública', numeros: 'sem resposta da empresa', hora: '10:19', texto: 'O ventilador Vórtex começou a fazer um barulho insuportável depois de 2 meses de uso. Quero trocar.', esperado: { nivel: 'atencao' } },
  { id: 'm18', fonte: 'X', perfil: '@ironiafina', numeros: '#vortexpegafogo · 34 mil compartilhamentos', hora: '10:26', texto: 'Parabéns, Vórtex Casa, pela air fryer que vem com função lança-chamas de brinde 👏👏', esperado: { nivel: 'crise', responder_hoje: true, alcance: 2 } },
  { id: 'm19', fonte: 'X', perfil: '@marinasoares', numeros: '640 seguidores', hora: '10:33', texto: 'minha air fryer Vórtex parou do nada e ficou um cheiro de queimado na cozinha 😬', esperado: { nivel: ['crise', 'atencao'], responder_hoje: true } },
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

  // o que vai para o Jev: a fonte, o perfil, os números (já formatados) e o texto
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

  dados: MENCOES.map((m) => ({ ...m, origem: `${m.fonte === 'Portal' || m.fonte === 'Fórum' || m.fonte === 'Grupo' ? '' : m.fonte + ' · '}${m.perfil}`, avatar: FONTE[m.fonte] || '•' })),
};

// A House That Gets Hints — “it is an oven in here” turns on the living room AC; “honey, have you seen my phone?” does nothing.
// To adapt: update devices and their states in APARELHOS, the result of each action in NOVO, and the routines in the context.

// Current house state (sent to Jev as context and used to draw the floor plan).
const APARELHOS = {
  ar_sala: { comodo: 'sala', nome: 'Air conditioner', artigo: 'the air conditioner', icone: '❄️', ligado: false, estado: 'off · 29 °C in the living room' },
  luz_sala: { comodo: 'sala', nome: 'Living room light', artigo: 'the living room light', icone: '💡', ligado: false, estado: 'off (only the lamp is on)' },
  tv: { comodo: 'sala', nome: 'TV', artigo: 'the TV', icone: '📺', ligado: true, estado: 'on · movie paused' },
  cortina: { comodo: 'sala', nome: 'Curtain', artigo: 'the curtain', icone: '🪟', ligado: true, estado: 'open' },
  som: { comodo: 'sala', nome: 'Speaker', artigo: 'the speaker', icone: '🎵', ligado: false, estado: 'off' },
  luz_quarto: { comodo: 'quarto', nome: 'Bedroom light', artigo: 'the bedroom light', icone: '🛏️', ligado: false, estado: 'off' },
  cafeteira: { comodo: 'cozinha', nome: 'Coffee maker', artigo: 'the coffee maker', icone: '☕', ligado: false, estado: 'off · ready for tomorrow' },
  portao: { comodo: 'entrada', nome: 'Gate', artigo: 'the gate', icone: '🚪', ligado: false, estado: 'closed' },
};
// Result of each action on each device (if a combination is missing, the house asks first).
const NOVO = {
  ar_sala: { ligar: 'on · 23 °C', desligar: 'off', aumentar: 'warmer · 25 °C', diminuir: 'cooler · 21 °C' },
  luz_sala: { ligar: 'on · 100%', desligar: 'off', aumentar: 'brighter', diminuir: 'dimmer · 40%' },
  tv: { ligar: 'on', desligar: 'off', aumentar: 'volume +5', diminuir: 'volume −5' },
  cortina: { abrir: 'opening…', fechar: 'closing…' },
  som: { ligar: 'playing the house playlist', desligar: 'off', aumentar: 'volume +5', diminuir: 'volume −5' },
  luz_quarto: { ligar: 'on', desligar: 'off', aumentar: 'brighter', diminuir: 'dimmer' },
  cafeteira: { ligar: 'brewing coffee', desligar: 'off' },
  portao: { abrir: 'opening…', fechar: 'closing…' },
};
const COMODOS = [
  { id: 'sala', nome: 'Living room', gente: '👩 Marina' },
  { id: 'quarto', nome: 'Bedroom', gente: '' },
  { id: 'cozinha', nome: 'Kitchen', gente: '👨 Paulo' },
  { id: 'entrada', nome: 'Entryway', gente: '' },
];
const PEDIDO = { ligar: 'turn on', desligar: 'turn off', aumentar: 'increase', diminuir: 'decrease', abrir: 'open', fechar: 'close' }; // "Should I turn on…?"

// The on-screen house starts with APARELHOS and ACCUMULATES each change: an AC turned on stays on in the next turn.
// A change from the current phrase stays pending until another phrase starts or the input is cleared.
const casa = Object.fromEntries(Object.entries(APARELHOS).map(([id, a]) => [id, { ligado: a.ligado, estado: a.estado }]));
let pendente = null;   // { texto, id, ligado, estado }
const FIM = { portao: { abrir: 'open', fechar: 'closed' }, cortina: { abrir: 'open', fechar: 'closed' } }; // "opening…" finishes open.
const mesmaFrase = (a, b) => a.startsWith(b) || b.startsWith(a); // While typing the same phrase, one text is a prefix of the other.
function firmar(texto) {
  if (pendente && (texto == null || !mesmaFrase(texto, pendente.texto))) { casa[pendente.id] = { ligado: pendente.ligado, estado: pendente.estado }; pendente = null; }
}

const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

export default {
  id: 'casa-indiretas',
  titulo: 'A House That Gets Hints',
  emoji: '🏠',
  categoria: 'casa-jogos',
  ordem: 82,
  resumo: '"It is an oven in here" turns on the living room AC; "honey, have you seen my phone?" turns on nothing. The house gets the hint and knows when it is not about it.',
  descricao: 'For each phrase, Jev answers three questions in one call: which device, which action, and whether the phrase was meant for the house, based on the time, who is home, and each device state. If confidence is low or the combination does not exist, the house asks instead of acting.',
  marcas: ['instant', 'closed list'],
  motor: 'aovivo',
  // Current house state (including changes from previous phrases) replaces contexto.aparelhos on each call.
  editavel: { campo: 'aparelhos' },
  estadoAtual(texto) { firmar(texto); return Object.entries(casa).map(([id, a]) => `${id}: ${a.estado}`).join('; '); },
  aoLimpar() { firmar(null); },
  tema: { acento: '#fdba74', acento2: '#fde68a' },
  origem: 'official: TypeSafe smart home demo (speculative questions in a single call)',

  contexto: {
    casa: 'the Rocha family apartment: living room, bedroom, kitchen, and entryway with a garage gate',
    hora: 'Tuesday, 9:40 pm',
    quem_esta_em_casa: 'Marina is reading on the living room sofa; Paulo is washing dishes in the kitchen. The living room microphone hears Marina.',
    aparelhos: Object.fromEntries(Object.entries(APARELHOS).map(([id, a]) => [id, a.estado])),
    rotinas: 'When someone says they are going to bed: turn off the TV. A visitor at the gate: open the gate.',
  },

  aovivo: {
    skin: 'casa',
    janela: '🎙️ Living room microphone',
    rotulo: 'What the house heard',
    placeholder: 'Talk to the house in your own words (e.g. “it is an oven in here”, “it is too dark to read”)…',
    dica: 'Hints count. A conversation with someone else does not.',
    tituloChecklist: 'Was it meant for the house?',
    velocidade: 0.85,
    pausa: 4200,
    comecarVazio: true,   // opens with the house at rest and the box empty: the first sentence is yours
  },

  decisoes: [
    {
      id: 'dispositivo', tipo: 'choice', papel: 'destaque', titulo: 'Device',
      pergunta: 'Which device, if any, does the phrase ask the house to control, directly or indirectly? Consider what the person wants to solve, where they are, the current device states, and the house routines. If the phrase is a conversation with someone else or asks nothing of the house, choose none.',
      opcoes: [
        { id: 'ar_sala', rotulo: 'Living room AC', icone: '❄️', desc: 'living room air conditioner: heat, cold, stuffiness' },
        { id: 'luz_sala', rotulo: 'Living room light', icone: '💡', desc: 'main light: light to read, darkness, brightness' },
        { id: 'luz_quarto', rotulo: 'Bedroom light', icone: '🛏️', desc: 'bedroom light' },
        { id: 'cortina', rotulo: 'Curtain', icone: '🪟', desc: 'living room curtain: sunlight, privacy, a neighbor looking in' },
        { id: 'tv', rotulo: 'TV', icone: '📺', desc: 'living room TV: movie, show, TV volume' },
        { id: 'cafeteira', rotulo: 'Coffee maker', icone: '☕', desc: 'kitchen coffee maker: coffee, sleepiness' },
        { id: 'portao', rotulo: 'Gate', icone: '🚪', desc: 'garage gate: visitor, delivery, arriving car' },
        { id: 'som', rotulo: 'Speaker', icone: '🎵', desc: 'speaker: music' },
        { id: 'nenhum', rotulo: 'None', icone: '🙊', desc: 'conversation with someone else or a phrase that asks nothing of the house' },
      ],
    },
    {
      id: 'acao', tipo: 'choice', papel: 'barras', limite: 3, titulo: 'Action',
      pergunta: 'Which action on the device solves what the person wants, considering its current state? If the phrase asks nothing of the house, choose none.',
      opcoes: [
        { id: 'ligar', rotulo: 'Turn on', icone: '🔌', desc: 'turn on something that is off' },
        { id: 'desligar', rotulo: 'Turn off', icone: '⏻', desc: 'turn off something that is on' },
        { id: 'aumentar', rotulo: 'Increase', icone: '🔼', desc: 'increase the volume, brightness, or temperature of something already on' },
        { id: 'diminuir', rotulo: 'Decrease', icone: '🔽', desc: 'decrease the volume, brightness, or temperature of something already on' },
        { id: 'abrir', rotulo: 'Open', icone: '↔️', desc: 'open the gate or curtain' },
        { id: 'fechar', rotulo: 'Close', icone: '⏹️', desc: 'close the gate or curtain' },
        { id: 'nenhuma', rotulo: 'None', icone: '✋', desc: 'do nothing' },
      ],
    },
    {
      id: 'falando_com_a_casa', tipo: 'noul', papel: 'checklist', tom: 'bom', titulo: 'Talking to the house', rotulo: 'The phrase was meant for the house',
      pergunta: 'Is the phrase meant for the house? An offhand comment about the environment or routine counts as an indirect request. It is not meant for the house if it addresses another person by name or nickname, or asks something only a person can answer.',
    },
  ],

  render(r, texto) {
    const R = r.respostas || {};
    const d = R.dispositivo, ac = R.acao, fala = R.falando_com_a_casa;
    const ouviu = Boolean(d && ac && fala); // Without a response yet, the house rests and waits for the first phrase.
    if (texto) firmar(texto);
    const confD = ouviu ? (d.probabilities || {})[d.choice] ?? 0 : 0;
    const comigo = ouviu && fala.noul >= 0.5 && d.choice !== 'nenhum' && ac.choice !== 'nenhuma';
    const novo = comigo ? (NOVO[d.choice] || {})[ac.choice] : null;
    const perguntar = comigo && (confD < 0.6 || !novo); // When uncertain, the house asks instead of acting.
    const alvo = ouviu ? APARELHOS[d.choice] : null;
    // The latest decision for this phrase is used (the phrase is re-evaluated at each typing pause).
    if (ouviu) pendente = comigo && !perguntar ? { texto, id: d.choice, ligado: !['desligar', 'fechar'].includes(ac.choice), estado: (FIM[d.choice] || {})[ac.choice] || novo } : null;
    let faixa;
    if (!ouviu) faixa = `<span style="font-size:22px">🎙️</span><div><b>The house is listening.</b><div style="font-size:12.5px;color:var(--mj-mudo)">Speak naturally (e.g. “it is an oven in here”, “it is too dark to read”). Direct commands work too.</div></div>`;
    else if (!comigo) faixa = `<span style="font-size:22px">🙊</span><div><b>That was not for me.</b><div style="font-size:12.5px;color:var(--mj-mudo)">It sounds like a conversation with someone else: the house will not change anything (${Math.round((1 - fala.noul) * 100)}% confidence).</div></div>`;
    else if (perguntar && !novo) faixa = `<span style="font-size:22px">🤔</span><div><b>I do not know how to ${esc(ac.choice)} ${alvo ? alvo.artigo : 'that'}.</b><div style="font-size:12.5px;color:var(--mj-mudo)">This combination is not available in this house. Better to ask than guess.</div></div>`;
    else if (perguntar) faixa = `<span style="font-size:22px">🤔</span><div><b>Should I ${PEDIDO[ac.choice]} ${alvo.artigo}?</b><div style="font-size:12.5px;color:var(--mj-mudo)">I am not sure (${Math.round(confD * 100)}% confidence), so the house asks before acting.</div></div>`;
    else faixa = `<span style="font-size:22px">✅</span><div><b>${alvo.icone} ${alvo.nome}: ${esc(novo)}</b><div style="font-size:12.5px;color:var(--mj-mudo)">The house understood the hint (${Math.round(confD * 100)}% confidence).</div></div>`;
    const corFaixa = !ouviu ? 'var(--mj-acento)' : !comigo ? 'var(--mj-dim)' : perguntar ? 'var(--mj-medio)' : 'var(--mj-bom)';
    const tile = (id) => {
      const a = { ...APARELHOS[id], ...casa[id] };   // fixed name and icon; on/off and state as the house is now
      const eleito = comigo && id === d.choice;
      const acao = eleito && !perguntar;
      const ligado = acao ? !['desligar', 'fechar'].includes(ac.choice) : a.ligado;
      const estilo = acao
        ? 'background:color-mix(in srgb,var(--mj-acento) 24%,var(--mj-bg2));border:1px solid var(--mj-acento);box-shadow:0 0 18px color-mix(in srgb,var(--mj-acento) 45%,transparent);animation:mj-respira 1.4s infinite'
        : eleito ? 'background:var(--mj-bg2);border:1px dashed var(--mj-medio)'
          : ligado ? 'background:color-mix(in srgb,var(--mj-acento) 9%,var(--mj-bg2));border:1px solid var(--mj-borda2)' : 'background:var(--mj-bg2);border:1px solid var(--mj-borda)';
      const estado = acao ? novo : eleito ? 'confirm?' : a.estado;
      return `<div style="display:flex;align-items:center;gap:8px;padding:7px 9px;border-radius:10px;min-width:0;flex:1 1 140px;${estilo}">
        <span style="font-size:19px;${ligado ? '' : 'filter:grayscale(.7);opacity:.75'}">${a.icone}</span>
        <span style="min-width:0;line-height:1.25"><span style="display:block;font-size:12.5px;font-weight:650">${a.nome}</span><span style="display:block;font-size:11.5px;color:${acao ? 'var(--mj-acento)' : eleito ? 'var(--mj-medio)' : 'var(--mj-dim)'};${acao ? 'font-weight:700;' : ''}white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${esc(estado)}</span></span></div>`;
    };
    const comodo = (c) => `<div style="padding:9px;border-radius:11px;border:1px dashed var(--mj-borda2);background:var(--mj-card);min-width:0">
      <div style="display:flex;justify-content:space-between;gap:6px;font:650 10.5px/1 var(--mj-mono);letter-spacing:.08em;text-transform:uppercase;color:var(--mj-dim);margin-bottom:8px"><span>${c.nome}</span><span style="text-transform:none;letter-spacing:0;color:var(--mj-mudo)">${c.gente}</span></div>
      <div style="display:flex;flex-wrap:wrap;gap:6px">${Object.keys(APARELHOS).filter((id) => APARELHOS[id].comodo === c.id).map(tile).join('')}</div></div>`;
    return `<div class="mj-widget mj-painel-box" style="padding:14px">
      <div style="display:flex;gap:10px;align-items:center;padding:10px 12px;border-radius:12px;margin-bottom:10px;background:color-mix(in srgb,${corFaixa} 10%,transparent);border:1px solid color-mix(in srgb,${corFaixa} 40%,transparent);animation:mj-entra .35s var(--mj-ease)">${faixa}</div>
      ${texto ? `<div style="font-size:12.5px;color:var(--mj-mudo);margin:0 2px 10px">🎙️ heard: <i>“${esc(texto)}”</i> · 9:40 pm</div>` : ''}
      <div style="display:grid;grid-template-columns:minmax(0,1.45fr) minmax(0,1fr);gap:7px;padding:7px;border-radius:15px;border:2px solid var(--mj-borda2);background:var(--mj-bg)">
        <div style="grid-row:span 2;min-width:0">${comodo(COMODOS[0])}</div>${comodo(COMODOS[1])}${comodo(COMODOS[2])}
        <div style="grid-column:1/-1;min-width:0">${comodo(COMODOS[3])}</div>
      </div></div>`;
  },

  exemplos: [
    { titulo: 'Heat', texto: 'it is an oven in here', esperado: { dispositivo: 'ar_sala', acao: 'ligar', falando_com_a_casa: true } },
    { titulo: 'Reading', texto: 'it is too dark to read', esperado: { dispositivo: 'luz_sala', acao: 'ligar', falando_com_a_casa: true } },
    { titulo: 'Sleep', texto: 'I am going to bed', esperado: { dispositivo: 'tv', acao: 'desligar', falando_com_a_casa: true } },
    { titulo: 'Visitor', texto: 'a visitor arrived at the gate', esperado: { dispositivo: 'portao', acao: 'abrir', falando_com_a_casa: true } },
    { titulo: 'Not for me', texto: 'honey, have you seen my phone?', esperado: { dispositivo: 'nenhum', acao: 'nenhuma', falando_com_a_casa: false } },
  ],
};

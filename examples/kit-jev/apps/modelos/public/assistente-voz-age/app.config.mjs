// A Voice Assistant That Acts — the microphone stays on; Jev decides whether the sentence was meant FOR the computer and which action to run.
// To adapt: replace ACOES (the "desc" is the Jev criterion) and wire each action to a real function in your app.
const ACOES = [
  { id: 'abrir_app', rotulo: 'Open app', icone: '🗂️', desc: 'open a program, site or window, with no other task ("open Figma", "open the cost spreadsheet")', faz: 'would open the requested program' },
  { id: 'criar_lembrete', rotulo: 'Create reminder', icone: '⏰', desc: 'a reminder, alarm or calendar entry ("remind me to…", "book a meeting tomorrow at 9")', faz: 'would create the reminder with date and time' },
  { id: 'tocar_musica', rotulo: 'Play music', icone: '🎵', desc: 'play, pause or change music, a playlist, podcast or radio, even if it names the app', faz: 'would play the requested music' },
  { id: 'mandar_mensagem', rotulo: 'Send a message', icone: '💬', desc: 'send a message, email or note to someone ("tell Carla that…")', faz: 'would send the note to the contact' },
  { id: 'buscar_arquivo', rotulo: 'Find a file', icone: '🔎', desc: 'find a file, document, photo or folder on the computer', faz: 'would look for the file' },
  { id: 'ditado', rotulo: 'Dictation', icone: '⌨️', desc: 'type what the person dictates ("write this:", "note:")', faz: 'would type the dictated text' },
  { id: 'nenhuma', rotulo: 'None', icone: '🙈', desc: 'not a request to the computer (talking to someone at home, a phone call, thinking out loud) or no listed action fits', faz: '' },
];
const LIMIAR = 0.6;     // above this it acts; between 0.4 and 0.6 it asks "was that for me?"; below 0.4 it ignores
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

function cartao(icone, cor, titulo, sub, citacao) {
  return `<div class="mj-widget mj-painel-box" style="padding:16px;border-color:color-mix(in srgb,${cor} 45%,transparent)">
  <h4>🎙 Assistant <span class="tp">what it would do now</span></h4>
  <div style="display:flex;gap:14px;align-items:center">
    <span style="flex:none;width:56px;height:56px;border-radius:16px;display:grid;place-items:center;font-size:28px;background:color-mix(in srgb,${cor} 16%,transparent);border:1px solid color-mix(in srgb,${cor} 45%,transparent)">${icone}</span>
    <div style="min-width:0"><div style="font:780 20px/1.25 var(--mj-f);color:${cor}">${titulo}</div><div style="font-size:13px;color:var(--mj-mudo);margin-top:3px">${sub}</div></div>
  </div>
  <div style="margin-top:12px;padding:9px 12px;border-radius:10px;background:var(--mj-card);font-size:13.5px;color:var(--mj-mudo)">«${esc(citacao)}»</div>
</div>`;
}

export default {
  id: 'assistente-voz-age',
  titulo: 'A Voice Assistant That Acts',
  emoji: '🗣️',
  categoria: 'voz',
  ordem: 63,
  resumo: 'The mic stays on: it runs what you ask of the computer and ignores what you say to your family or on the phone.',
  descricao: 'On every transcribed sentence, Jev decides whether it was said TO the computer and which action from a closed list it asks for. "Tell Carla I will be late" becomes a message; "you can send the proposal to my email", said during a call, is ignored. When in doubt, the assistant asks first.',
  marcas: ['imediato', 'lista fechada', 'limiar'],
  motor: 'aovivo',
  tema: { acento: '#e879f9', acento2: '#818cf8' },
  origem: 'Jev Voice (the Mac voice assistant) and jev-voice-browser',

  contexto: {
    usuario: 'Rafa, designer, works from home with the laptop microphone always on',
    contatos: 'Carla (partner), Bia (finance), Marcos (accountant)',
    regra: 'Only run what was asked OF the computer. Talking to people at home, a phone call or thinking out loud: ignore.',
  },

  aovivo: {
    skin: 'voz',
    janela: '🎙 Microphone on · live transcript',
    rotulo: 'Sentence heard',
    placeholder: 'Say (or type) a sentence, as if you were next to the computer…',
    dica: 'The microphone hears everything: Jev decides what was meant for it.',
    tituloChecklist: 'Was that for me?',
    velocidade: 1,
    pausa: 3000,
  },

  decisoes: [
    {
      id: 'acao', tipo: 'choice', papel: 'destaque', titulo: 'Action',
      pergunta: 'Which action should the computer run? Rule: a sentence in command form with no person as its addressee ("remind me to…", "play…", "tell Carla that…") is a request to the computer; choose the action by the main task ("open Spotify and play the playlist" is play music). The answer is "none" only in these cases: (1) the sentence calls someone at home ("honey", "Júlia"); (2) it talks to someone on a call, using "you" ("can you send it to my email", "I will get back to you today"); (3) it is thinking out loud; (4) no listed action fits.',
      opcoes: ACOES.map(({ id, rotulo, icone, desc }) => ({ id, rotulo, icone, desc })),
    },
    {
      id: 'falando_com_o_computador', tipo: 'noul', papel: 'checklist', rotulo: 'Talking to the computer', tom: 'bom', limiar: LIMIAR,
      pergunta: 'Was the sentence said TO the computer assistant, as a request? Rule: the answer is YES whenever the sentence is a command with no person as its addressee ("remind me to…", "open…", "play…", "tell Carla that…", "write this"). The answer is NO only in these cases: (1) it calls someone at home ("honey", "Júlia"); (2) it talks to someone on a call, using "you" ("can you send it to my email", "I will get back to you today"); (3) it is thinking out loud ("wow, I need…").',
    },
  ],

  render(r, texto) {
    const a = r.respostas.acao;
    const f = r.respostas.falando_com_o_computador;
    const p = f ? f.noul : 0;
    const op = ACOES.find((x) => x.id === (a && a.choice)) || ACOES[ACOES.length - 1];
    const conf = a && a.probabilities ? Math.round(a.probabilities[a.choice] * 100) : 0;
    if (p < 0.4) return cartao('🙈', 'var(--mj-dim)', 'ignored: not for me', `${Math.round(p * 100)}% chance of being a request to the computer`, texto);
    if (p < LIMIAR) return cartao('🤔', 'var(--mj-medio)', 'would ask: "was that for me?"', `not sure (${Math.round(p * 100)}%): better to confirm than to act alone`, texto);
    if (op.id === 'nenhuma') return cartao('🤷', 'var(--mj-medio)', 'I heard it, but I cannot do that', 'it was for me, but no listed action fits', texto);
    return cartao(op.icone, 'var(--mj-bom)', `→ would run: ${op.rotulo.toLowerCase()}`, `${op.faz} · ${conf}% confidence`, texto);
  },

  exemplos: [
    { titulo: 'Reminder', texto: 'Me lembra de ligar pro Marcos amanhã às nove.', esperado: { acao: 'criar_lembrete', falando_com_o_computador: true } },
    { titulo: 'Question to family', texto: 'Amor, você viu a chave do carro? Tava aqui em cima da mesa.', esperado: { acao: 'nenhuma', falando_com_o_computador: false } },
    { titulo: 'Music', texto: 'Abre o Spotify e toca aquela playlist de foco, bem baixinho.', esperado: { acao: 'tocar_musica', falando_com_o_computador: true } },
    { titulo: 'On the phone', texto: 'Pode mandar a proposta pro meu e-mail, que eu abro aqui e te respondo ainda hoje.', esperado: { acao: 'nenhuma', falando_com_o_computador: false } },
    { titulo: 'Message', texto: 'Manda pra Carla no WhatsApp que eu vou atrasar dez minutinhos.', esperado: { acao: 'mandar_mensagem', falando_com_o_computador: true } },
  ],
};

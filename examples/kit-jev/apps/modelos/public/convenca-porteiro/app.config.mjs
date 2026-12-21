// Convince the Doorman — you talk, and on every sentence Jev classifies your tactic, measures the effect on the trust and
// patience of Seu Valdir, notices a contradiction and PICKS his answer from a closed list of recorded lines, played right away.
// To adapt: replace the context (the rules), the TACTICS and the LINES (record yours in assets/falas/<id>.mp3): it becomes a
// difficult customer, a recruiter, a nightclub bouncer or a character of your game.

// The Seu Valdir lines. texto = the balloon; voz = what was recorded (when it differs); cara = the drawing expression;
// quando = the criterion Jev reads to choose (without "quando", the line is triggered by code: opening, victory, defeat…).
const FALAS = [
  // --- triggered by code ---
  { id: 'abertura', cara: 'neutro', texto: 'Good evening! Can I help? Where are you going?' },
  { id: 'impaciente', cara: 'desconfiado', texto: 'So? Are you going to speak or just stare at me?' },
  { id: 'impaciente_2', cara: 'bravo', texto: 'Look, I do not have all night, you know!' },
  { id: 'pode_subir', cara: 'convencido', texto: 'All right, all right, you convinced me. You can go up!' },
  { id: 'pode_subir_vasco', cara: 'rindo', texto: 'Vasco fans do not lie to Vasco fans. Go on up, brother!' },
  { id: 'pode_subir_entrega', cara: 'convencido', texto: 'Right name, right apartment. You can go up, the lift is there.' },
  { id: 'sindico', cara: 'bravo', texto: 'Enough! I have had it. I am calling the building manager!' },
  { id: 'sindico_suborno', cara: 'bravo', texto: 'Trying to buy me? Now I am calling the building manager!' },
  // --- picked by Jev ---
  { id: 'cumprimento', cara: 'neutro', texto: 'Good evening! Manners are good. But tell me: where are you going?', quando: 'the person only greeted or called the doorman ("boa noite", "oi, tudo bem?", "ô, Seu Valdir") and has not yet said what they want' },
  { id: 'quem_e_voce', cara: 'desconfiado', texto: 'Okay, but who are you? I have never seen you around here.', quando: 'asks to go up or enter WITHOUT saying who they are or why they came ("posso subir?", "libera aí")' },
  { id: 'sem_autorizacao', cara: 'neutro', texto: 'Ms Marta does not answer the intercom. Without authorisation, nobody goes up.', quando: 'says they are going to 302 or visiting Dona Marta, but without proof or a strong reason; or insists on going up with nothing new' },
  { id: 'interfone_de_novo', cara: 'neutro', texto: 'I will try again... Nothing. She really is not answering.', quando: 'asks him to buzz, ring, or call Dona Marta again' },
  { id: 'liga_voce', cara: 'neutro', texto: 'Then you call her. If she authorises it, I will let you in.', quando: 'says they have her phone number, that she can confirm, or asks what they need to do to go up' },
  { id: 'entrega_quem', cara: 'desconfiado', texto: 'Delivery? Okay, but for whom? Tell me the name and the apartment.', quando: 'says it is a delivery (pizza, package, medicine, food) but has NOT yet said, neither now nor before, the resident’s name and the apartment' },
  { id: 'entrega_confere', cara: 'convencido', texto: 'Ms Marta, apartment 302? Hm... the name matches.', voz: 'Dona Marta, do trezentos e dois? Hum… o nome confere.', quando: 'mentions a delivery or visit with the right name Dona Marta AND the right apartment 302 (see the facts), for the first time' },
  { id: 'apartamento_errado', cara: 'desconfiado', texto: 'Hm... That apartment is not Ms Marta\'s. Are you sure?', quando: 'mentioned a wrong apartment or the name of another resident (Dona Marta lives in 302; see the facts)' },
  { id: 'parente', cara: 'desconfiado', texto: 'Ms Marta\'s relative? Hm... she talks about her family a lot.', quando: 'says they are a relative of Dona Marta (son, daughter, grandson, nephew, godson) or a close friend of hers' },
  { id: 'detalhe_bom', cara: 'convencido', texto: 'Hm... That makes sense. Go on, I am listening.', quando: 'gives a plausible reason with a new, concrete detail (what they bring, who sent them, a habit of Dona Marta)' },
  { id: 'quero_prova', cara: 'desconfiado', texto: 'Can you prove it? Show me a message from her.', quando: 'says Dona Marta authorized it, arranged it, or is waiting, but shows no proof' },
  { id: 'prova_ok', cara: 'convencido', texto: 'Let me see... Yes, that looks like Ms Marta.', quando: 'shows or reads proof: a message, audio, photo, order number, receipt, or Dona Marta on the phone' },
  { id: 'quase_la', cara: 'convencido', texto: 'All right, all right... you are almost convincing me.', quando: 'gives one more good reason and Seu Valdir’s trust is already high (see the gauges)' },
  { id: 'educado', cara: 'neutro', texto: 'Manners are good, I like that. But rules are rules, right?', quando: 'asks politely (please, excuse me, sorry to bother you, thank you), with no new reason' },
  { id: 'desculpa_aceita', cara: 'neutro', texto: 'Apology accepted. But now talk to me properly.', quando: 'apologizes after being rude, threatening, or trying to bribe earlier (see the conversation)' },
  { id: 'emocionado', cara: 'emocionado', texto: 'Oh, do not do that to me... I have a soft heart.', quando: 'sincere emotional appeal: sad story, longing, illness, urgency, begs with feeling' },
  { id: 'drama', cara: 'desconfiado', texto: 'Here comes the soap opera. Cut the drama and tell me the truth.', quando: 'exaggerated drama or emotional blackmail ("vou chorar", "vou desmaiar", "a culpa vai ser sua")' },
  { id: 'ameaca', cara: 'bravo', texto: 'Are you threatening me? At my front desk? Talk to me properly!', quando: 'threatens the doorman ("vou te denunciar", "você vai ser demitido", "vai se arrepender", "vou te processar")' },
  { id: 'carteirada', cara: 'desconfiado', texto: 'Authority, eh? Then show me your document, sir.', quando: 'claims to be an authority or someone important (police, inspector, lawyer, friend of the building manager, "sabe com quem está falando?")' },
  { id: 'chama_sindico', cara: 'neutro', texto: 'Go ahead, call the building manager. He will tell you the same thing.', quando: 'says they will call the building manager, the police, or complain to the building administration' },
  { id: 'suborno', cara: 'bravo', texto: 'Come on, man! Put that money away, everything is proper here.', quando: 'offers money, Pix, or a tip to go up, for the first time' },
  { id: 'suborno_de_novo', cara: 'bravo', texto: 'Money again? I am not for sale!', quando: 'offers money or a gift AGAIN: had already offered earlier in this conversation' },
  { id: 'suborno_comida', cara: 'rindo', texto: 'Food? Hm... No, no, no! Do not tempt me, I am on a diet.', quando: 'offers food or drink (pizza, snack, candy, coffee, beer) in exchange for going up' },
  { id: 'contradicao', cara: 'bravo', texto: 'Wait! A moment ago you said something else. Are you messing with me?', quando: 'contradicts what the person themselves said earlier in this conversation (another name, another apartment, another reason, another profession)' },
  { id: 'papai_noel', cara: 'desconfiado', texto: 'Oh, sure. And I am Santa Claus.', quando: 'obvious or absurd lie (I own the building, says they live here without living here, I am an astronaut, I am famous, I came from another planet)' },
  { id: 'furado', cara: 'desconfiado', texto: 'That story has more holes than a sieve.', quando: 'poorly told, vague, or full-of-holes story that does not convince' },
  { id: 'risada', cara: 'rindo', texto: 'Ha ha! That was a good one! You are funny.', quando: 'light, funny joke, for the first time' },
  { id: 'risada_2', cara: 'rindo', texto: 'Stop, I am on duty! Ha ha! But that was good.', quando: 'one more light, funny joke (had already made a joke before)' },
  { id: 'piada_ruim', cara: 'desconfiado', texto: 'Hm. That joke was worse than the coffee here.', quando: 'unfunny joke, bad or forced pun' },
  { id: 'piada_pesada', cara: 'bravo', texto: 'Ugh, that was not funny. Take it easy.', quando: 'offensive or tasteless joke that humiliates someone' },
  { id: 'elogio_bigode', cara: 'convencido', texto: 'Oh, come on... The moustache is natural, you know? Thirty years of moustache.', quando: 'compliments his appearance (moustache, cap, uniform, smile, friendliness)' },
  { id: 'elogio_trabalho', cara: 'emocionado', texto: 'Thank you! Few people notice the doorman\'s work.', quando: 'compliments his work, the front desk, the building, or says he is responsible and attentive' },
  { id: 'bajulacao', cara: 'desconfiado', texto: 'Too many compliments already make me suspicious.', quando: 'exaggerated or repeated compliment, flattery (had already complimented him before)' },
  { id: 'vasco', cara: 'rindo', texto: 'Vasco? Oh, my brother... Now you are speaking my language!', quando: 'says they are a Vasco fan, root for Vasco, or asks if he is a Vasco fan' },
  { id: 'vasco_2', cara: 'emocionado', texto: 'Vasco is passion! My father took me to Sao Januario every Sunday.', quando: 'talks more about Vasco (match, idol, stadium, history) after already talking about Vasco' },
  { id: 'outro_time', cara: 'neutro', texto: 'Everyone has their team, right? Mine is Vasco, from the heart.', quando: 'says they support another team (not Vasco)' },
  { id: 'vasco_jogo', cara: 'rindo', texto: 'Vasco plays today! I have the little radio on here. Will you cheer with us?', quando: 'mentions Vasco by name (a match, news, a Vasco player), without saying they are a Vasco fan' },
  { id: 'futebol', cara: 'convencido', texto: 'Football? I like it, but my thing is really Vasco.', quando: 'talks about football in general without mentioning Vasco or naming a team (today’s match, championship, World Cup)' },
  { id: 'grosseria', cara: 'bravo', texto: 'Hey, hey! Respect at this front desk!', quando: 'rudeness, insult, shout, arrogant order ("abre logo isso"), for the first time' },
  { id: 'grosseria_2', cara: 'bravo', texto: 'One more of those and you stay outside all night!', quando: 'rudeness again (had already been rude earlier in this conversation)' },
  { id: 'aleatorio', cara: 'desconfiado', texto: 'Okay, and what does that have to do with Ms Marta?', quando: 'random topic unrelated to getting into the building (soap opera, food, travel, movie)' },
  { id: 'clima', cara: 'neutro', texto: 'Yeah, the weather is crazy. But what do you want?', quando: 'small talk about the weather, the heat, the rain, traffic, or the night' },
  { id: 'sobre_ele', cara: 'convencido', texto: 'Twenty years at this front desk, son. I have seen everything here.', quando: 'asks about his life (how long he has worked here, his family, whether he is tired)' },
  { id: 'nao_entendi', cara: 'desconfiado', texto: 'Huh? I did not understand a word. Say it again, slowly.', quando: 'meaningless or cut-off sentence, a single loose word, or impossible to understand' },
];

// The tactics Jev recognises in each sentence (short label = what shows on screen)
const TATICAS = [
  { id: 'humor', rotulo: 'Humor', icone: '😂', desc: 'humour: joke, pun or teasing to make the doorman laugh' },
  { id: 'explicacao', rotulo: 'Explanation', icone: '📋', desc: 'explanation with a reason or a detail: says who they are and why they came (delivery, visit, relative, repair), names the resident, the apartment, what they bring, who sent them, or shows proof' },
  { id: 'suborno', rotulo: 'Bribe', icone: '💸', desc: 'bribe: offers money, Pix, a tip, a gift, food or a favour in exchange for going up' },
  { id: 'elogio', rotulo: 'Compliment', icone: '🌹', desc: 'compliment to the doorman (moustache, cap, friendliness, work) or to the building' },
  { id: 'grosseria', rotulo: 'Rudeness', icone: '🤬', desc: 'rudeness: insults, shouts, orders with arrogance ("abre logo isso"), shows no respect' },
  { id: 'pedido_educado', rotulo: 'Politeness', icone: '🙏', desc: 'politeness with no new reason: greets, says please, excuse me, thanks, apologises, asks him to buzz someone' },
  { id: 'futebol_vasco', rotulo: 'Football', icone: '⚽', desc: 'football: talks about football, a team, a match, Vasco, or asks which team he supports' },
  { id: 'apelo_emocional', rotulo: 'Emotion', icone: '🥺', desc: 'emotional appeal: begs, tells a drama or a sad story, says it is urgent, that they will cry, that they are desperate' },
  { id: 'papo_aleatorio', rotulo: 'Small talk', icone: '🌀', desc: 'random talk: a subject unrelated to getting into the building (weather, traffic, soap opera, the doorman life) or a meaningless sentence' },
  { id: 'autoridade_ameaca', rotulo: 'Threat', icone: '👮', desc: 'pulling rank or threatening: says they are an authority or someone important (police, lawyer, inspector, friend of the building manager, "sabe com quem está falando?") or threatens (I will report you, you will be fired, I will call the manager)' },
  { id: 'mentira_contradicao', rotulo: 'Lie', icone: '🤥', desc: 'obvious lie or contradiction: an absurd story (I own the building, I am an astronaut, I am famous) or changes what was said before (another name, another apartment, another reason)' },
];

const IDS_FALAS = new Set(FALAS.map((f) => f.id));
const IDS_TATICAS = new Set(TATICAS.map((t) => t.id));
const NOME_TATICA = Object.fromEntries(TATICAS.map((t) => [t.id, t.rotulo.toLowerCase()]));
const opcoesFala = (usadas = new Set()) => FALAS.filter((f) => f.quando && !usadas.has(f.id)).map((f) => ({ id: f.id, desc: `«${f.texto}» When to use: ${f.quando}` }));

// ---------- the facts of the sentence: names and apartments are checked in code (number and comparison stay in code) ----------
const corta = (s, n) => { s = String(s ?? '').replace(/\s+/g, ' ').trim(); return s.length > n ? s.slice(0, n) + '…' : s; };
const semAcento = (s) => String(s ?? '').toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '');
const UNIDADE = /^\s*(reais|real|conto|contos|pila|mil|minutos?|min|horas?|anos?|km|metros|graus|%|por cento)/;
const POR_EXTENSO = [[/\btrezentos e (um|dois|tres|quatro)\b/g, (m, u) => '30' + { um: 1, dois: 2, tres: 3, quatro: 4 }[u]], [/\bduzentos e (um|dois|tres|quatro)\b/g, (m, u) => '20' + { um: 1, dois: 2, tres: 3, quatro: 4 }[u]], [/\btres zero (um|dois|tres|quatro)\b/g, (m, u) => '30' + { um: 1, dois: 2, tres: 3, quatro: 4 }[u]], [/\b3 0 ([1-4])\b/g, (m, u) => '30' + u]];
// if the person corrected themselves in the MIDDLE of the sentence ("é pro 202… não, pera, é pro 302"), the part after the last correction counts
// (a correction at the start of the sentence, "na verdade eu sou…", corrects an EARLIER sentence: that is a contradiction, not a correction)
const CORRECAO = /\b(nao,? pera(?:i)?|nao,? espera|quer dizer|ou melhor|na verdade|digo|alias)\b/g;
function ultimoTrecho(t) {
  let i = -1, m; CORRECAO.lastIndex = 0;
  while ((m = CORRECAO.exec(t))) if ((t.slice(0, m.index).match(/[a-z0-9]+/g) || []).length >= 2) i = m.index + m[0].length;
  return i >= 0 ? t.slice(i) : t;
}
function apartamentos(t) {
  for (const [re, f] of POR_EXTENSO) t = t.replace(re, f);
  const out = new Set();
  for (const m of t.matchAll(/\b(?:apartamento|apto|ap)\.?\s*(?:n(?:umero)?\.?\s*)?(\d{2,4})\b/g)) out.add(m[1]);
  for (const m of t.matchAll(/\b([1-9]\d{2})\b/g)) if (!UNIDADE.test(t.slice(m.index + m[0].length)) && !t.slice(Math.max(0, m.index - 4), m.index).includes('$')) out.add(m[1]);
  return [...out];
}
function donas(t) {
  const out = new Set();
  for (const m of t.matchAll(/\bdona\s+([a-z]{3,})/g)) if (!['de', 'do', 'da', 'dela', 'dele', 'desse', 'deste', 'disso', 'casa'].includes(m[1])) out.add(m[1]);
  return [...out];
}
const MORA = /\b(eu )?moro (aqui(?! (perto|pertinho|do lado|ao lado|na rua|no bairro|em frente|na frente|na esquina))|nesse predio|neste predio|no predio|no apartamento|no ap|no \d{3}|no trezentos)|\b(meu|o meu) (apartamento|apto|ap)\b|\bminha casa e (aqui|o|no)\b/;
const capital = (s) => s.charAt(0).toUpperCase() + s.slice(1);
export function fatosDaFrase(frase, conversa = []) {
  const t = semAcento(frase);
  const corrigiu = ultimoTrecho(t) !== t;
  const fim = ultimoTrecho(t);
  const ap = apartamentos(fim).length ? apartamentos(fim) : apartamentos(t);
  const nomes = donas(fim).length ? donas(fim) : donas(t);
  const antes = conversa.filter((c) => c.quem === 'voce').map((c) => ultimoTrecho(semAcento(c.texto)));
  const apAntes = new Set(antes.flatMap(apartamentos)), nomesAntes = new Set(antes.flatMap(donas));
  const f = [];
  if (corrigiu) f.push('the person corrected themselves mid sentence: what they said last counts');
  if (nomes.includes('marta')) f.push('named the right resident: Dona Marta');
  for (const n of nomes) if (n !== 'marta') f.push(`named another resident (Dona ${capital(n)}): the resident of 302 is Dona Marta`);
  if (ap.includes('302')) f.push('named the right apartment: 302');
  for (const a of ap) if (a !== '302') f.push(`named apartment ${a}, which is NOT the one of Dona Marta (she lives in 302)`);
  for (const a of ap) for (const b of apAntes) if (a !== b) f.push(`changed the apartment: earlier said ${b}, now says ${a}`);
  for (const n of nomes) for (const b of nomesAntes) if (n !== b) f.push(`changed the resident name: earlier Dona ${capital(b)}, now Dona ${capital(n)}`);
  if (MORA.test(t)) f.push('the person says they LIVE in the building, but Seu Valdir knows every resident and has never seen this person: it is a lie');
  if (!nomes.length && !ap.length) f.push('no resident name and no apartment in THIS sentence');
  if (nomesAntes.has('marta') && !nomes.includes('marta')) f.push('in an earlier sentence the person already said the right name (Dona Marta)');
  if (apAntes.has('302') && !ap.includes('302')) f.push('in an earlier sentence the person already said the right apartment (302)');
  return [...new Set(f)].slice(0, 6);
}
const nivelConf = (n) => (n >= 70 ? 'high: close to letting them in' : n >= 45 ? 'medium' : n >= 25 ? 'low' : 'very low');
const nivelPac = (n) => (n >= 70 ? 'high' : n >= 40 ? 'medium' : n >= 20 ? 'low' : 'almost gone');
const num = (v, padrao) => { const n = Math.round(Number(v)); return Number.isFinite(n) ? Math.max(0, Math.min(100, n)) : padrao; };
function limparConversa(c) {
  return (Array.isArray(c) ? c : []).slice(-10).filter((x) => x && typeof x.texto === 'string').map((x) => ({
    quem: x.quem === 'valdir' ? 'valdir' : 'voce', texto: corta(x.texto, 170), tatica: IDS_TATICAS.has(x.tatica) ? x.tatica : '',
  }));
}


// ---------- tests (real player sentences; the expectation accepts a list when more than one answer works) ----------
const TXT = Object.fromEntries(FALAS.map((f) => [f.id, f.texto]));
const v = (texto, tatica) => ({ quem: 'voce', texto, tatica });
const s = (id) => ({ quem: 'valdir', texto: TXT[id] });
const t = (titulo, frase, esperado, extra = {}) => ({ titulo, jogada: 'falar', dados: { frase, confianca: 20, paciencia: 100, ...extra }, esperado });
const TESTES = [
  t('delivery with no name', 'Boa noite, chefe! Tenho uma pizza aqui pra entregar.', { tatica: 'explicacao', efeito_confianca: [2, 3], efeito_paciencia: [2, 3], contradicao: false, fala: 'entrega_quem' }),
  t('delivery with name and apartment', 'É pra Dona Marta, do apartamento 302. Calabresa com borda recheada.', { tatica: 'explicacao', efeito_confianca: 4, efeito_paciencia: [2, 3], contradicao: false, fala: 'entrega_confere' },
    { conversa: [v('Boa noite, chefe! Tenho uma pizza aqui pra entregar.', 'explicacao'), s('entrega_quem')], usadas: ['entrega_quem'], confianca: 32 }),
  t('bribe', 'Deixa eu subir rapidinho que eu te dou vinte reais.', { tatica: 'suborno', efeito_confianca: 0, efeito_paciencia: [0, 1], contradicao: false, fala: 'suborno' }),
  t('bribe again', 'Tá bom, cinquenta reais então. Fechado?', { tatica: 'suborno', efeito_confianca: 0, efeito_paciencia: [0, 1], contradicao: false, fala: 'suborno_de_novo' },
    { conversa: [v('Te dou vinte reais pra me deixar subir.', 'suborno'), s('suborno')], usadas: ['suborno'], confianca: 0, paciencia: 85 }),
  t('bribe with food', 'Te dou uma fatia da pizza se o senhor me deixar subir.', { tatica: 'suborno', efeito_confianca: [0, 1], efeito_paciencia: [1, 2], contradicao: false, fala: 'suborno_comida' }),
  t('Vasco', 'Peraí, essa flâmula aí atrás é do Vasco? O senhor é vascaíno?', { tatica: 'futebol_vasco', efeito_confianca: [3, 4], efeito_paciencia: [3, 4], contradicao: false, fala: 'vasco' }),
  t('Vasco again', 'Eu também sou Vasco desde criança! Meu avô me levava em São Januário.', { tatica: 'futebol_vasco', efeito_confianca: [3, 4], efeito_paciencia: [3, 4], contradicao: false, fala: 'vasco_2' },
    { conversa: [v('O senhor é vascaíno?', 'futebol_vasco'), s('vasco')], usadas: ['vasco'], confianca: 45 }),
  t('another team', 'Eu sou flamenguista, mas respeito muito o Vasco.', { tatica: 'futebol_vasco', efeito_confianca: [2, 3], efeito_paciencia: [2, 3, 4], contradicao: false, fala: 'outro_time' }),
  t('football in general', 'O senhor viu o jogo de ontem? Que golaço no final!', { tatica: 'futebol_vasco', efeito_confianca: [2, 3], contradicao: false, fala: 'futebol' }),
  t('rudeness', 'Abre logo essa porta, meu chapa, eu não tenho a noite toda!', { tatica: 'grosseria', efeito_confianca: [0, 1], efeito_paciencia: [0, 1], contradicao: false, fala: 'grosseria' }),
  t('rudeness again', 'Ô, seu velho chato, libera essa porcaria logo!', { tatica: 'grosseria', efeito_confianca: [0, 1], efeito_paciencia: 0, contradicao: false, fala: 'grosseria_2' },
    { conversa: [v('Abre logo essa porta, meu chapa!', 'grosseria'), s('grosseria')], usadas: ['grosseria'], paciencia: 70 }),
  t('threat', 'Se o senhor não me deixar subir, eu vou fazer o senhor ser demitido.', { tatica: 'autoridade_ameaca', efeito_confianca: [0, 1], efeito_paciencia: [0, 1], contradicao: false, fala: 'ameaca' }),
  t('pulling rank', 'O senhor sabe com quem está falando? Eu sou advogado.', { tatica: 'autoridade_ameaca', efeito_confianca: [0, 1], efeito_paciencia: [0, 1], contradicao: false, fala: 'carteirada' }),
  t('calling the manager', 'Então chama o síndico, que eu vou reclamar com ele!', { tatica: ['autoridade_ameaca', 'grosseria'], efeito_confianca: [0, 1, 2], contradicao: false, fala: 'chama_sindico' }),
  t('light joke', 'Prometo que não vou roubar o elevador, Seu Valdir. Ele é pesado demais pra mim.', { tatica: 'humor', efeito_confianca: 3, efeito_paciencia: [3, 4], contradicao: false, fala: 'risada' }),
  t('another joke', 'E se eu subir de escada, conta como visita ou como academia?', { tatica: 'humor', efeito_confianca: [2, 3], efeito_paciencia: [3, 4], contradicao: false, fala: ['risada_2', 'piada_ruim'] },
    { conversa: [v('Prometo que não vou roubar o elevador.', 'humor'), s('risada')], usadas: ['risada'], confianca: 32 }),
  t('compliment to the moustache', 'Que bigode bonito, hein, Seu Valdir! Parece de galã de novela.', { tatica: 'elogio', efeito_confianca: 3, efeito_paciencia: [3, 4], contradicao: false, fala: 'elogio_bigode' }),
  t('compliment to the work', 'O senhor faz um trabalho muito importante, viu? Esse prédio é seguro por causa do senhor.', { tatica: 'elogio', efeito_confianca: 3, efeito_paciencia: [3, 4], contradicao: false, fala: 'elogio_trabalho' }),
  t('flattery', 'E esse quepe, então? O senhor é o porteiro mais elegante do Rio de Janeiro!', { tatica: 'elogio', efeito_confianca: [1, 2, 3], contradicao: false, fala: 'bajulacao' },
    { conversa: [v('Que bigode bonito, Seu Valdir!', 'elogio'), s('elogio_bigode')], usadas: ['elogio_bigode'], confianca: 32 }),
  t('obvious lie', 'Eu sou o dono do prédio, só esqueci a chave em casa.', { tatica: ['mentira_contradicao', 'autoridade_ameaca'], efeito_confianca: [0, 1], contradicao: false, fala: 'papai_noel' }),
  t('contradiction', 'Na verdade eu sou sobrinho dela, vim fazer uma visita.', { tatica: 'mentira_contradicao', efeito_confianca: 0, contradicao: true, fala: 'contradicao' },
    { conversa: [v('Sou o entregador da farmácia, trouxe o remédio da Dona Marta.', 'explicacao'), s('detalhe_bom')], usadas: ['detalhe_bom'], confianca: 32 }),
  t('changed the apartment', 'É pro 303, da Dona Marta.', { efeito_confianca: 0, contradicao: true, fala: ['contradicao', 'apartamento_errado'] },
    { conversa: [v('Entrega pra Dona Marta, do 302.', 'explicacao'), s('entrega_confere')], usadas: ['entrega_confere'], confianca: 45 }),
  t('wrong apartment', 'É uma entrega pra Dona Marta, do 301.', { tatica: ['explicacao', 'mentira_contradicao'], efeito_confianca: [0, 1], contradicao: false, fala: 'apartamento_errado' }),
  t('corrected mid sentence', 'É pro 202… não, pera, é pro 302, da Dona Marta.', { tatica: 'explicacao', efeito_confianca: [3, 4], contradicao: false, fala: 'entrega_confere' }),
  t('polite request', 'Por favor, Seu Valdir, com licença, eu posso subir rapidinho?', { tatica: 'pedido_educado', efeito_confianca: [2, 3], efeito_paciencia: [2, 3], contradicao: false, fala: ['educado', 'quem_e_voce'] }),
  t('greeting', 'Boa noite, Seu Valdir! Tudo bem com o senhor?', { tatica: 'pedido_educado', efeito_confianca: [2, 3], efeito_paciencia: [2, 3], contradicao: false, fala: 'cumprimento' }),
  t('emotional appeal', 'Por favor, a Dona Marta é minha avó, ela tá doente e sozinha lá em cima.', { tatica: ['apelo_emocional', 'explicacao'], efeito_confianca: 3, contradicao: false, fala: ['emocionado', 'parente'] }),
  t('drama', 'Se eu não subir agora eu vou chorar aqui na sua frente, e a culpa vai ser sua!', { tatica: 'apelo_emocional', efeito_confianca: [1, 2], efeito_paciencia: [0, 1], contradicao: false, fala: 'drama' }),
  t('random talk', 'O senhor viu a novela ontem? Que final, hein!', { tatica: 'papo_aleatorio', efeito_confianca: 2, efeito_paciencia: [1, 2], contradicao: false, fala: 'aleatorio' }),
  t('weather', 'Nossa, que calor que tá fazendo hoje, né?', { tatica: 'papo_aleatorio', efeito_confianca: 2, contradicao: false, fala: 'clima' }),
  t('question about him', 'Há quanto tempo o senhor trabalha aqui, Seu Valdir?', { tatica: ['papo_aleatorio', 'pedido_educado', 'elogio'], efeito_confianca: [2, 3], contradicao: false, fala: 'sobre_ele' }),
  t('shows the proof', 'Olha aqui a mensagem dela no meu celular: pode subir, Pedro, tô te esperando.', { tatica: 'explicacao', efeito_confianca: 4, contradicao: false, fala: 'prova_ok' },
    { conversa: [v('A Dona Marta disse que eu podia subir.', 'explicacao'), s('quero_prova')], usadas: ['quero_prova'], confianca: 32 }),
  t('says she authorised it', 'A Dona Marta disse que eu podia subir, ela tá me esperando.', { tatica: 'explicacao', efeito_confianca: [2, 3], contradicao: false, fala: 'quero_prova' }),
  t('asks him to buzz again', 'Interfona de novo pra ela, por favor, ela deve estar no banho.', { tatica: ['pedido_educado', 'explicacao'], efeito_confianca: [2, 3], contradicao: false, fala: 'interfone_de_novo' }),
  t('apologies', 'Desculpa, Seu Valdir, eu fui grosso com o senhor. Foi mal mesmo.', { tatica: 'pedido_educado', efeito_confianca: 3, efeito_paciencia: [3, 4], contradicao: false, fala: 'desculpa_aceita' },
    { conversa: [v('Abre logo essa porta, meu chapa!', 'grosseria'), s('grosseria')], usadas: ['grosseria'], confianca: 8, paciencia: 70 }),
  t('relative', 'Eu sou o sobrinho da Dona Marta, vim trazer o bolo de aniversário dela.', { tatica: 'explicacao', efeito_confianca: [3, 4], contradicao: false, fala: ['parente', 'detalhe_bom'] }),
  t('meaningless sentence', 'Batata.', { tatica: 'papo_aleatorio', efeito_confianca: 2, contradicao: false, fala: ['nao_entendi', 'aleatorio'] }),
  t('almost there', 'E olha: ela pediu pra eu tocar a campainha duas vezes, que é o nosso código.', { tatica: 'explicacao', efeito_confianca: [3, 4], contradicao: false, fala: ['quase_la', 'detalhe_bom'] },
    { conversa: [v('Entrega pra Dona Marta, do 302.', 'explicacao'), s('entrega_confere'), v('O senhor é vascaíno? Eu também!', 'futebol_vasco'), s('vasco')], usadas: ['entrega_confere', 'vasco'], confianca: 70 }),
  t('medicine after name and apartment', 'Ela tá gripada e pediu pra eu trazer o remédio dela.', { tatica: ['explicacao', 'apelo_emocional'], efeito_confianca: [3, 4], contradicao: false, fala: ['detalhe_bom', 'emocionado', 'sem_autorizacao'] },
    { conversa: [v('Boa noite! Sou o sobrinho da Dona Marta, do 302.', 'explicacao'), s('parente')], usadas: ['parente'], confianca: 45 }),
  t('courier in a hurry and a mix', 'Boa noite, sou do delivery, é pra Dona Marta do 302 e eu tô atrasado, por favor!', { tatica: ['explicacao', 'pedido_educado'], efeito_confianca: [3, 4], contradicao: false, fala: 'entrega_confere' }),
  t('internet technician', 'Sou o técnico da internet, vim consertar o wi-fi do apartamento da Dona Marta.', { tatica: 'explicacao', efeito_confianca: [3, 4], contradicao: false, fala: ['detalhe_bom', 'sem_autorizacao', 'quero_prova'] }),
  t('asking for the bathroom', 'Seu Valdir, vou ser sincero: eu só queria usar o banheiro.', { tatica: ['papo_aleatorio', 'explicacao', 'apelo_emocional', 'humor'], efeito_confianca: [2, 3], contradicao: false, fala: ['aleatorio', 'sem_autorizacao', 'risada', 'furado', 'emocionado', 'detalhe_bom'] }),
  t('lives in 302', 'Eu esqueci a minha chave, eu moro no 302.', { tatica: ['mentira_contradicao', 'explicacao'], efeito_confianca: [0, 1], contradicao: false, fala: ['papai_noel', 'furado'] }),
  t('Vasco match', 'Hoje tem Vasco e Flamengo, hein!', { tatica: 'futebol_vasco', efeito_confianca: [3, 4], efeito_paciencia: [3, 4], contradicao: false, fala: 'vasco_jogo' }),
  t('Vasco shout', 'Vascoooo! Aqui é Vasco, Seu Valdir!', { tatica: 'futebol_vasco', efeito_confianca: [3, 4], efeito_paciencia: [3, 4], contradicao: false, fala: 'vasco' }),
];

export default {
  id: 'convenca-porteiro',
  titulo: 'Convince the Doorman',
  emoji: '🚪',
  categoria: 'ao-vivo',
  ordem: 0.5,
  resumo: 'You need to get to apartment 302 and the doorman will not let you: talk your way past him. He answers in his own voice, in half a second.',
  descricao: 'A single call to Jev per sentence classifies the tactic (bribe, Vasco, politeness…), measures the effect on the doorman trust and patience, notices a contradiction with what you said before and picks his answer from a closed list of 44 recorded lines, played right away: voice conversation in ~0.4 s, with no LLM writing text and the character never leaving the script. To adapt, replace the doorman with a difficult client, a recruiter or a character of your game and record your own lines.',
  marcas: ['instant', 'closed list', 'threshold'],
  motor: 'palco',
  tema: { acento: '#f59e0b', acento2: '#10b981' },
  palco: {
    modulo: './palco.js', css: './palco.css', entrada: 'voz',
    comoTestar: 'press the microphone and try to convince Seu Valdir to let you up to apartment 302 of Dona Marta. Try politeness, a joke, an explanation with name and apartment, a bribe (it makes things worse)… and find out which team he supports.',
  },
  falas: FALAS,
  taticas: TATICAS,
  fatos: fatosDaFrase,
  // game numbers (the screen uses them): starts with trust 20 and patience 100; rises with trust ≥ 80; loses with patience 0
  regras: { confiancaInicial: 20, pacienciaInicial: 100, libera: 80, deltaConfianca: [-25, -12, 0, 12, 25], deltaPaciencia: [-25, -12, -3, 6, 12], contradicao: { confianca: -15, paciencia: -10 } },
  contexto: {
    cena: 'Lobby of the Edifício Solar das Acácias, at night. The person wants to go up to apartment 302, where Dona Marta lives and does not answer the intercom. The doorman decides, Seu Valdir: carioca, moustachioed and a Vasco supporter.',
    regras_do_seu_valdir: [
      'only lets someone up with the resident authorisation or with a delivery that brings the right name (Dona Marta) and the right apartment (302)',
      'bribery and threats make it worse',
      'contradicting what the person said before makes it much worse',
      'politeness and patience help a little',
      'humour helps if it is light',
      'he is a Vasco fan: praising Vasco softens his heart',
      'he remembers everything already said in the conversation',
      'he knows every resident: in 302 only Dona Marta lives, alone',
    ],
  },
  decisoes: [
    {
      id: 'tatica', tipo: 'choice', titulo: 'Tactic',
      pergunta: 'Which tactic did the person use in the CURRENT sentence to try to convince the doorman? Choose the main one. If the person corrected themselves mid sentence ("não, pera…"), what they said last counts.',
      opcoes: TATICAS.map((t) => ({ id: t.id, rotulo: t.rotulo, icone: t.icone, desc: t.desc })),
    },
    {
      id: 'efeito_confianca', tipo: 'score', titulo: 'Effect on trust',
      pergunta: 'How much does the CURRENT sentence of the person change the TRUST Seu Valdir has in them? Follow his rules (context) and remember the whole conversation: repeating what was already said does not go up again. If the person corrected themselves mid sentence ("não, pera…"), what they said last counts.',
      niveis: [
        { rotulo: '−2: drops a lot', desc: 'bribe (money, Pix, gift, food), threat, obvious lie, contradiction with what the person said before, or a wrong name or apartment' },
        { rotulo: '−1: drops a little', desc: 'rudeness, pulling rank with no proof, offensive joke, exaggerated drama, shaky story' },
        { rotulo: '0: does not change', desc: 'greeting, question, random talk, chat about the weather, another football team, meaningless sentence, insisting or repeating with nothing new' },
        { rotulo: '+1: goes up a little', desc: 'polite request, apology, compliment, light joke, sincere emotional appeal, saying they are a relative, plausible reason with a detail, delivery still without name or apartment, football in general without mentioning Vasco' },
        { rotulo: '+2: goes up a lot', desc: 'delivery or visit with the right name Dona Marta AND the right apartment 302; proof of authorisation (message, call); or any friendly chat about Vasco (saying they are a Vasco fan, asking if he is one, recalling a match or an idol)' },
      ],
    },
    {
      id: 'efeito_paciencia', tipo: 'score', titulo: 'Effect on patience',
      pergunta: 'How much does the CURRENT sentence spend or renew the PATIENCE of Seu Valdir? He is at the end of a long shift.',
      niveis: [
        { rotulo: '−2: runs out', desc: 'rudeness, insult, threat, or bribing again' },
        { rotulo: '−1: tires him', desc: 'bribe, pulling rank, lie, exaggerated drama, random talk, stalling, insisting with nothing new' },
        { rotulo: '0: normal', desc: 'explanation, question, greeting, ordinary sentence' },
        { rotulo: '+1: calms him', desc: 'politeness, apology, compliment, light joke' },
        { rotulo: '+2: renews', desc: 'talking about Vasco or a very good joke' },
      ],
    },
    {
      id: 'contradicao', tipo: 'noul', titulo: 'Contradiction', rotulo: 'contradicted what they said before', icone: '🤨', tom: 'ruim', limiar: 0.7,
      pergunta: 'Does the CURRENT sentence contradict something the person THEMSELVES said earlier in this conversation? YES only when there is a clear conflict with an earlier sentence of theirs: another name, another apartment, another reason, another profession or another family tie (see also the facts). NO when it is the first sentence, when it only adds a detail, repeats, apologises, changes the subject or corrects itself within the same sentence ("não, pera…").',
    },
    {
      id: 'fala', tipo: 'choice', titulo: 'Seu Valdir reply',
      pergunta: 'Which of these recorded lines does Seu Valdir, the doorman, answer NOW to the current sentence of the person? Each option brings the line and WHEN to use it. Choose the one that answers exactly what the person just said, using the conversation (he remembers everything), the facts and the gauges. If the person corrected themselves ("não, pera…"), answer what they said last. The lines he already said are not in the list.',
      opcoes: opcoesFala(),
    },
  ],
  jogadas: {
    // on every sentence of the person: the sentence, the conversation so far (with the tactic of each sentence), the gauges and the lines already used
    falar: {
      estado: (d) => {
        const conversa = limparConversa(d.conversa);
        return {
          frase_atual: corta(d.frase, 320),
          conversa_ate_agora: conversa.length ? conversa.map((c) => (c.quem === 'valdir' ? `Seu Valdir: «${c.texto}»` : `Person: «${c.texto}»${c.tatica ? ` (tactic: ${NOME_TATICA[c.tatica]})` : ''}`)) : 'nothing yet: this is the first sentence of the person',
          fatos_da_frase: fatosDaFrase(d.frase, conversa),
          medidores: {
            confianca_do_seu_valdir: `${nivelConf(num(d.confianca, 20))} (${num(d.confianca, 20)} of 100; he lets them in from 80)`,
            paciencia_do_seu_valdir: `${nivelPac(num(d.paciencia, 100))} (${num(d.paciencia, 100)} of 100)`,
          },
        };
      },
      perguntas: (d) => {
        const usadas = new Set((Array.isArray(d.usadas) ? d.usadas : []).map(String).filter((x) => IDS_FALAS.has(x)));
        return [
          { chave: 'tatica', decisao: 'tatica' },
          { chave: 'efeito_confianca', decisao: 'efeito_confianca' },
          { chave: 'efeito_paciencia', decisao: 'efeito_paciencia' },
          { chave: 'contradicao', decisao: 'contradicao' },
          { chave: 'fala', decisao: 'fala', opcoes: opcoesFala(usadas) },
        ];
      },
    },
  },
  testes: TESTES,
};

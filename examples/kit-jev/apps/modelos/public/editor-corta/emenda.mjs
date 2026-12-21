// Editor That Cuts: the headless part. Runs in the browser and in Node (this is how tests check the splice).
//  1) criarVad: energy-based speech detector, with a threshold that adapts to room noise (10 ms frames).
//  2) criarFrases: reads the speech recognizer text and closes a sentence at each "final", with the time it arrived;
//     dividir() separates, in the same final, what is an editing command ("corta isso") and the same sentence restarted.
//  3) criarLigador: links each sentence to the VAD speech spans (the hard case: two sentences in one span, one sentence in
//     two spans, a final that arrives late, and noise with no text); criarSessao decides WHEN to link.
//  4) planoDaEmenda + emendar: what stays, what goes, and the splice with crossfade; wav() generates the file to download.
//  6) criarEdicao: Jev's answers become "keep", "remove" or "halfway (waiting for the next sentence)"; the editing
//     commands and repeated attempts of the same sentence are code rules (only the last attempt stays).
//  7) eventosDoRoteiro: the demo's simulated recognizer, on top of the measured times of the example.
// To adapt: the numbers in PADRAO (minimum speech, tail, pre/post splice, maximum pause) are the cutting rules.

export const QUADRO = 0.01; // 10 ms

export const PADRAO = {
  vad: {
    falaMin: 0.25,      // minimum speech to become a span (s)
    rabo: 0.35,         // silence that closes the span (s)
    acimaDoPiso: 14,    // the "on" threshold sits this many dB above room noise
    histerese: 5,       // "off" sits this many dB below "on"
    ligaMin: -52,       // never below this (very quiet room or digital silence)
    ligaMax: -26,       // never above this (noisy room)
    janelaPiso: 6,      // noise is measured over the last 6 s (10th percentile)
  },
  ligar: {
    latMax: 1.5,        // the recognizer shows the 1st piece of a sentence up to 1.5 s after it starts
    semTextoAte: 0.9,   // a textless span with less voice than this is noise/hesitation: drop; more than this: keep
    letrasPorSeg: 14,   // initial speech rate (letters per second of voice); after that it learns the speaker's rate
    folgaAtivo: 0.15,   // "speaking now" = voice in the last 150 ms before the final arrives
  },
  emenda: {
    antes: 0.14,        // starts the kept span 140 ms before the 1st voice
    depois: 0.22,       // and ends 220 ms after the last (syllable end and room air): splice of ~0.36 s
    folga: 0.03,        // minimum distance from the speech that was cut
    pausaMax: 0.8,      // silence longer than this inside what stays...
    pausaCurta: 0.45,   // ...becomes a silence of this length (video pacing: no long breath)
    xfade: 0.025,       // 25 ms crossfade at each splice
    borda: 0.012,       // fade in and out at the file edges
  },
};

const LETRAS = /[\p{L}\p{N}]/gu;
export const letras = (t) => (String(t || '').match(LETRAS) || []).length;
export const r3 = (x) => Math.round(x * 1000) / 1000;

// ---------- energy ----------
export function energiaDb(a, ini, fim) {
  let s = 0;
  for (let i = ini; i < fim; i++) s += a[i] * a[i];
  const rms = Math.sqrt(s / Math.max(1, fim - ini));
  return rms > 1e-6 ? 20 * Math.log10(rms) : -120;
}

// all 10 ms frames of a signal (Node and tests; in the browser, palco.js measures each block the capture sends)
export function quadrosDe(a, sr) {
  const q = Math.round(sr * QUADRO), n = Math.floor(a.length / q), out = new Float32Array(n);
  for (let i = 0; i < n; i++) out[i] = energiaDb(a, i * q, (i + 1) * q);
  return out;
}

// ---------- 1. Energy VAD, with adaptive threshold ----------
export function criarVad(op = {}) {
  const P = { ...PADRAO.vad, ...op };
  const db = [], voz = [], desl = [], segs = [];
  const nJan = Math.round(P.janelaPiso / QUADRO), jan = [];
  const rabo = Math.round(P.rabo / QUADRO), falaMin = Math.round(P.falaMin / QUADRO);
  let piso = -70, liga = P.ligaMin, desliga = P.ligaMin - P.histerese;
  let estado = 'silencio', cIni = 0, cUlt = 0, cVoz = 0, seg = null;

  function atualizarPiso() {
    const ord = jan.slice().sort((x, y) => x - y);
    piso = ord[Math.floor(ord.length * 0.1)];
    liga = Math.min(P.ligaMax, Math.max(P.ligaMin, piso + P.acimaDoPiso));
    desliga = liga - P.histerese;
  }

  function um(v) {
    const i = db.length;
    db.push(v); jan.push(v); if (jan.length > nJan) jan.shift();
    if (i < 40 || i % 20 === 0) atualizarPiso();
    const sim = v >= desliga;
    voz.push(sim ? 1 : 0); desl.push(desliga);
    if (estado === 'silencio') {
      if (v >= liga) { estado = 'talvez'; cIni = i; cUlt = i; cVoz = 1; }
    } else if (estado === 'talvez') {
      if (sim) { cVoz++; cUlt = i; }
      if (i - cUlt > rabo) estado = 'silencio';
      else if (cUlt - cIni + 1 >= falaMin && cVoz >= falaMin * 0.6) {
        estado = 'fala'; seg = { ia: cIni, ib: cUlt + 1, nv: cVoz, aberto: true }; segs.push(seg);
      }
    } else if (estado === 'fala') {
      if (sim) { seg.nv++; seg.ib = i + 1; }
      else if (i + 1 - seg.ib >= rabo) { seg.aberto = false; seg = null; estado = 'silencio'; }
    }
  }

  // voice (s) inside [t0, t1), counting only frames inside a span
  function vozEntre(t0, t1) {
    let n = 0;
    const i0 = Math.max(0, Math.floor(t0 / QUADRO + 1e-6)), i1 = Math.min(db.length, Math.ceil(t1 / QUADRO - 1e-6));
    for (const s of segs) {
      const a = Math.max(i0, s.ia), b = Math.min(i1, s.ib);
      for (let i = a; i < b; i++) n += voz[i];
    }
    return n * QUADRO;
  }

  // end of the last voice inside [t0, t1) (only frames inside spans); null if none
  function ultimaVoz(t0, t1) {
    const i0 = Math.max(0, Math.floor(t0 / QUADRO + 1e-6)), i1 = Math.min(db.length, Math.ceil(t1 / QUADRO - 1e-6));
    for (let i = i1 - 1; i >= i0; i--) if (voz[i] && segs.some((s) => i >= s.ia && i < s.ib)) return (i + 1) * QUADRO;
    return null;
  }

  // valleys inside [t0, t1]: short pauses (below "off") and, if none, the lowest frames
  function vales(t0, t1) {
    const i0 = Math.max(2, Math.ceil(t0 / QUADRO)), i1 = Math.min(db.length - 3, Math.floor(t1 / QUADRO));
    if (i1 - i0 < 3) return [];
    const sm = (i) => (db[i - 2] + db[i - 1] + db[i] + db[i + 1] + db[i + 2]) / 5;
    const out = [];
    let run = null;
    for (let i = i0; i <= i1; i++) {
      const baixo = sm(i) < desl[i] + 2;
      if (baixo) { if (!run) run = { a: i, b: i, min: sm(i) }; run.b = i; run.min = Math.min(run.min, sm(i)); }
      if ((!baixo || i === i1) && run) {
        const n = run.b - run.a + 1;
        out.push({ t: ((run.a + run.b + 1) / 2) * QUADRO, prof: Math.min(1, (n * QUADRO) / 0.15) * 0.8 + 0.2, pausa: true });
        run = null;
      }
    }
    if (!out.length) {
      // no pause at all: the deepest local minima (word boundaries)
      let ref = -120; for (let i = i0; i <= i1; i++) ref = Math.max(ref, sm(i));
      for (let i = i0 + 2; i <= i1 - 2; i++) {
        const v = sm(i);
        if (v <= sm(i - 1) && v <= sm(i + 1) && v <= sm(i - 2) && v <= sm(i + 2)) {
          const queda = ref - v;
          if (queda >= 6) out.push({ t: (i + 0.5) * QUADRO, prof: Math.min(0.5, queda / 40), pausa: false });
        }
      }
    }
    return out.sort((x, y) => y.prof - x.prof).slice(0, 6);
  }

  return {
    empurrar(lista) { for (const v of lista) um(v); },
    // closes the open span (end of recording)
    fechar() {
      if (estado === 'talvez' && cUlt - cIni + 1 >= falaMin * 0.6) segs.push({ ia: cIni, ib: cUlt + 1, nv: cVoz, aberto: false });
      if (seg) seg.aberto = false;
      seg = null; estado = 'silencio';
    },
    segmentos: () => segs.map((s) => ({ a: s.ia * QUADRO, b: s.ib * QUADRO, voz: s.nv * QUADRO, aberto: s.aberto })),
    vozEntre, vales, ultimaVoz,
    get agora() { return db.length * QUADRO; },
    get quadros() { return db; },
    get vozes() { return voz; },
    get estado() { return estado; },
    // silence since the last voice of a span (0 if someone is speaking now)
    get silencio() { if (estado !== 'silencio') return 0; const u = segs[segs.length - 1]; return u ? Math.max(0, db.length - u.ib) * QUADRO : db.length * QUADRO; },
    get piso() { return piso; },
    get limiar() { return liga; },
    falandoEm(t, janela = 0.15) { return vozEntre(t - janela, t) >= Math.min(0.06, janela * 0.4); },
  };
}

// ---------- 2. recognizer sentences ----------
// receber(final, parcial, t): the recognizer returns EVERYTHING it has closed (final) + what it is still hearing (partial).
// Each time the final grows, a sentence is born (or more, if dividir() finds a command or a restart inside it):
// { texto, tFinal, tPrimeiro, tCompleto, seguinte, comando, grupo }:
//  - tPrimeiro: the time of its 1st partial;
//  - tCompleto: the time when the partial already had ALL its words (audio that starts after that belongs to the next);
//  - seguinte: the partial that already existed when it closed (the next sentence already started);
//  - grupo: pieces of the same final share the same group (the linker divides the final's voice between them).
const palavrasDe = (t) => (String(t).toLowerCase().match(/[\p{L}\p{N}]+/gu) || []);
export function criarFrases(aoFechar) {
  let final = '', tPrimeiro = null, parcial = '', tCresceu = null, nParcial = 0, grupo = 0;
  let tPal = [];   // tPal[i] = the time word i of the partial appeared (gives the time of each piece of the final)
  const receber = (f, p, t) => {
    f = String(f || '').replace(/\s+/g, ' ').trim();
    p = String(p || '').replace(/\s+/g, ' ').trim();
    if (f.length > final.length && f.startsWith(final)) {
      const texto = f.slice(final.length).trim();
      final = f;
      // did the previous partial already carry all words of the final? then they were complete at tCresceu
      const completo = tCresceu != null && palavrasDe(parcial).length >= palavrasDe(texto).length ? tCresceu : t;
      if (texto) {
        const pedacos = dividir(texto);
        grupo++;
        pedacos.forEach((pd, k) => {
          const ultimo = k === pedacos.length - 1;
          const tP = pd.i0 === 0 ? (tPrimeiro == null ? t : tPrimeiro) : (tPal[pd.i0] ?? t);
          const tC = ultimo ? completo : (tPal[pd.i1 - 1] ?? completo);
          // the time the 1st word of the next piece appeared: this piece's voice ended before that
          const tProx = ultimo ? null : tPal[pd.i1] ?? null;
          aoFechar({ texto: pd.texto, tFinal: t, tPrimeiro: Math.min(tP, t), tCompleto: Math.min(tC, t), seguinte: ultimo ? p : '', comando: pd.comando, grupo, ...(tProx != null ? { tProxPrimeiro: Math.min(tProx, t) } : {}) });
        });
      }
      tPrimeiro = p ? t : null;
      tCresceu = p ? t : null; nParcial = palavrasDe(p).length;
      tPal = new Array(nParcial).fill(t);
    } else if (f !== final) {
      final = f; // the recognizer restarted: continue from here
    }
    if (p && tPrimeiro == null) tPrimeiro = t;
    const n = palavrasDe(p).length;
    if (n > nParcial) tCresceu = t;   // the partial gained a new word
    for (let k = tPal.length; k < n; k++) tPal.push(t);
    nParcial = n;
    parcial = p;
  };
  return {
    receber,
    // end of recording: what has not closed becomes the last final (goes through the same path, commands included)
    fecharParcial(t) { if (parcial) receber((final + ' ' + parcial).trim(), '', t); },
    pendente() { return parcial ? { texto: parcial, tPrimeiro: tPrimeiro == null ? null : tPrimeiro } : null; },
    get parcial() { return parcial; },
    limpar() { final = ''; tPrimeiro = null; parcial = ''; tPal = []; },
  };
}

// ---------- 2b. what the person says TO THE EDITOR, and the same sentence restarted ----------
// Chrome's recognizer often returns, in a single final, the content and the command ("o preço é trezentos reais corta
// isso o preço é duzentos"). dividir() splits the final into pieces: commands for editing and restarts of the same
// sentence. A command is an explicit order, so the code decides, not Jev:
//  - 'anterior': removes the command and what was said before it ("corta isso", "apaga essa parte", "esquece o que eu falei",
//    "isso eu corto depois", "vou de novo", "não, peraí", "ops", "errei");
//  - 'tudo': removes everything before it ("apaga tudo", "vou começar do zero");
//  - 'bastidor': only it is removed ("peraí", "tá gravando?", "valendo").
const semAcento = (s) => String(s).toLowerCase().normalize('NFD').replace(/[̀-ͯ]/g, '');
// words of the text without accents, with the position in the original text (the same word count as the reader)
function palavrasCom(texto) {
  const out = [], re = /[\p{L}\p{N}]+/gu;
  let m;
  while ((m = re.exec(texto))) out.push({ n: semAcento(m[0]), o: m[0].toLowerCase(), ini: m.index, fim: m.index + m[0].length });
  return out;
}
// what is sent to be cut. "essa"/"esse" alone only count if no noun follows ("corta essa cebola" is
// a recipe, not a command): after them, only the end of the final or a word that does not follow "essa" (article, pronoun...)
const DEPOIS_DEM = '(?=$| (?:o|a|os|as|um|uma|eu|e|entao|hoje|vamos|vou|agora|bom|ta|nao|de|do|da)(?![a-z0-9]))';
const OBJ = `(?:isso(?: ai| aqui| tudo| que eu (?:falei|disse))?|isto|essa (?:parte|frase|ai|aqui|ultima(?: frase| parte)?)|esse (?:pedaco|trecho|ai|aqui|ultimo(?: pedaco| trecho)?)|(?:essa|esse)${DEPOIS_DEM}|a ultima(?: frase| parte)?|o ultimo(?: pedaco| trecho)?|o que eu (?:falei|disse)|tudo isso|daqui|(?:that|this|it)(?: (?:part|sentence|phrase|one))?|the last (?:part|sentence|phrase)|what i (?:said|told you)|all of (?:that|it))`;
const CORTAR = '(?:corta|corte|cortar|apaga|apague|apagar|tira|tire|tirar|deleta|delete|deletar|exclui|exclua|excluir|remove|remova|remover|cut|cuts|remove|removes|delete|deletes|erase|erases|drop|drops|trash|trashes)';
const ESQUECER = '(?:esquece|esqueca|esquecam|ignora|ignore|ignorem|desconsidera|desconsidere|forget|ignores?)';
const REFAZER = '(?:de novo|denovo|novamente|refazer|recomecar|comecar de novo|gravar de novo|regravar|falar de novo|fazer de novo|outra vez|again|redo|restart|start over|start again|record again)';
const QUEM = '(?:eu vou|vou|vamos|deixa eu|bora|vou ter que|tenho que|preciso|i will|i\'ll|we will|we\'ll|let me|i am going to|i\'m going to|i need to|i have to)';
const OBJ_EN = `(?:that|this|it|that part|that sentence|the last part|the last sentence|what i said|all of (?:that|it))`;
// explicit orders: valid anywhere in the final (this is the case of a command glued to content)
const ORDENS = [
  { tipo: 'tudo', re: `(?:${CORTAR}|${ESQUECER}|zera) (?:tudo(?! que| de| o que| isso que)|all(?: of that)?|everything)(?! (?:that|the))` },
  { tipo: 'tudo', re: `${QUEM} (?:comecar|recomecar|gravar|fazer) (?:tudo )?(?:de novo )?do (?:zero|comeco|inicio)|${QUEM} (?:start|restart|record) (?:all )?(?:again )?from (?:scratch|the beginning|zero)` },
  { tipo: 'anterior', re: `isso (?:ai |aqui )?(?:eu |a gente )?(?:corto|corta|cortamos|apago|apaga|tiro|tira|edito|deleto)(?: depois| na edicao| fora)?` },
  { tipo: 'anterior', re: `${CORTAR} ${OBJ}` },
  { tipo: 'anterior', re: `${ESQUECER} ${OBJ}` },
  { tipo: 'anterior', re: `${QUEM} ${REFAZER}(?! (?:pra|para|a|ao|na|no|em|ate|la)(?![a-z0-9]))` },
];
// error and backstage interjections; where they apply: 'qualquer' place · 'inicioFim' (start or end of final) · 'inicio' ·
// 'inteiroFim' (the whole final, or its end) — and always when glued to an already accepted command
const SOLTAS = [
  { tipo: 'anterior', re: '(?:ops|putz|oops|my bad)(?: (?:errei|me enrolei|falei errado|i messed up|i was wrong))?', onde: 'qualquer' },
  { tipo: 'anterior', re: 'droga(?: (?:errei|me enrolei|falei errado))?', onde: 'inicioFim' },
  { tipo: 'anterior', re: '(?:errei|me enrolei|me embolei|falei errado|troquei tudo)(?: tudo| de novo| aqui| ai)?', onde: 'qualquer' },
  { tipo: 'anterior', re: '(?:nao era isso|that is not it|that is wrong|not that)', onde: 'inicioFim' },
  { tipo: 'anterior', re: '(?:nao (?:pera|perai|pera ai)|no,? wait|hold on|wait a second)', onde: 'qualquer' },
  { tipo: 'anterior', re: '(?:nao (?:espera ai|calma)(?: ai)?|wait up|no,? hold on)', onde: 'inicioFim' },
  { tipo: 'anterior', re: '(?:comeca|recomeca|faz|grava|fala) de novo|(?:start|begin|record|try) again', onde: 'inicioFim' },
  { tipo: 'anterior', re: 'nao nao(?: nao)*|no,? no(?:,? no)*', onde: 'inicio' },
  { tipo: 'anterior', re: '(?:de novo|outra vez|mais uma vez|again|once more|one more time)', onde: 'inicio' },
  { tipo: 'anterior', re: '(?:corta|apaga|deleta)(?: ai| isso ai)?|(?:cut|delete|remove|erase) (?:that|this|it)(?: out)?', onde: 'inteiroFim' },
  { tipo: 'bastidor', re: '(?:pera|perai|pera ai|wait)', onde: 'qualquer' },
  { tipo: 'bastidor', re: '(?:espera ai|calma ai|hold on)', onde: 'inicioFim' },
  { tipo: 'bastidor', re: '(?:ja )?(?:ta|esta) gravando|valendo|tres dois um|(?:is this|am i) recording|three two one', onde: 'inicioFim' },
];
// whoever comes before the verb turns it into a description, not an order ("o editor corta isso sozinho", "não apaga isso")
const SUJEITO = new Set(['nao', 'nunca', 'eu', 'ele', 'ela', 'eles', 'elas', 'voce', 'voces', 'nos', 'editor', 'programa', 'app', 'aplicativo', 'sistema', 'ferramenta', 'ia', 'jev', 'que', 'onde', 'quando', 'como', 'porque', 'se', 'ja', 'so', 'sempre', 'tambem', 'automaticamente', 'not', 'never', 'i', 'he', 'she', 'they', 'you', 'we', 'program', 'system', 'tool', 'ai', 'that', 'where', 'when', 'how', 'because', 'if', 'already', 'only', 'always', 'also', 'automatically']);
const ENCHE = new Set(['ah', 'eh', 'e', 'hum', 'hm', 'tipo', 'assim', 'entao', 'bom', 'ta', 'ok', 'beleza', 'ne', 'uh', 'um', 'like', 'so', 'well', 'okay', 'fine']);
const CONJ = new Set(['e', 'ou', 'mas', 'nem', 'and', 'or', 'but', 'nor']);   // "... e você pode..." is parallelism, not a restart (with accent: "é" is not "e")
const PESO = { tudo: 3, anterior: 2, bastidor: 1 };

export function dividir(texto) {
  const t = String(texto || '').replace(/\s+/g, ' ').trim();
  const ws = palavrasCom(t);
  if (!ws.length) return [{ texto: t, i0: 0, i1: 0, comando: null }];
  const n = ws.length;
  const s = ws.map((w) => w.n).join(' ');
  const pos = []; let c = 0;
  for (const w of ws) { pos.push(c); c += w.n.length + 1; }
  const idx = (ch) => { let i = 0; while (i < n && pos[i] < ch) i++; return i; };
  const achar = (lista) => {
    const out = [];
    for (const it of lista) {
      const rx = new RegExp(`(?<![a-z0-9])(?:${it.re})(?![a-z0-9])`, 'g');
      let m;
      while ((m = rx.exec(s))) { if (m[0].length) out.push({ ...it, i: idx(m.index), j: idx(m.index + m[0].length) }); else rx.lastIndex++; }
    }
    return out;
  };
  const pausaAntes = (i) => i > 0 && /[,.;:!?…—–]/.test(t.slice(ws[i - 1].fim, ws[i].ini));
  const descreve = (i) => {
    if (i === 0 || pausaAntes(i)) return false;
    const a = ws[i - 1].n;
    return SUJEITO.has(a) || (a === 'gente' && i >= 2 && ws[i - 2].n === 'a');
  };
  const cmds = achar(ORDENS).filter((o) => !descreve(o.i));
  // free words enter at the start, at the end (those that can) or glued to an already accepted command (in chain: "ops não peraí")
  let soltas = achar(SOLTAS), mudou = true;
  while (mudou) {
    mudou = false;
    soltas = soltas.filter((x) => {
      const lugar = x.onde === 'qualquer' ? !descreve(x.i)
        : x.onde === 'inicio' ? x.i === 0
        : x.onde === 'inicioFim' ? x.i === 0 || (x.j === n && !descreve(x.i))
        : (x.i === 0 && x.j === n) || (x.j === n && !descreve(x.i));
      const ok = lugar || cmds.some((o) => o.j === x.i || o.i === x.j);
      if (ok) { cmds.push(x); mudou = true; }
      return !ok;
    });
  }
  // joins commands that touch or overlap; the strongest sets the type
  cmds.sort((a, b) => a.i - b.i || b.j - a.j);
  const spans = [];
  for (const x of cmds) {
    const u = spans[spans.length - 1];
    if (u && x.i <= u.j) { u.j = Math.max(u.j, x.j); if (PESO[x.tipo] > PESO[u.tipo]) u.tipo = x.tipo; }
    else spans.push({ i: x.i, j: x.j, tipo: x.tipo });
  }
  // the "é", the "então" right after the command stay with it (up to 2 words), not with the content that follows
  for (const sp of spans) { let k = 0; while (k < 2 && sp.j < n - 1 && ENCHE.has(ws[sp.j].n) && !spans.some((o) => o.i === sp.j)) { sp.j++; k++; } }
  // the pieces: content between commands (split where the same sentence restarts) and the commands
  const brutos = [];
  let a = 0;
  for (const sp of spans) {
    if (sp.i > a) for (const [x, y] of recomecos(ws, a, sp.i, t)) brutos.push({ i0: x, i1: y, comando: null });
    brutos.push({ i0: sp.i, i1: sp.j, comando: sp.tipo });
    a = sp.j;
  }
  if (a < n) for (const [x, y] of recomecos(ws, a, n, t)) brutos.push({ i0: x, i1: y, comando: null });
  // restart on the other side of a command: "...a câmera o segundo jeito é gravar ops vou de novo o segundo jeito é..."
  // — what comes after the command says where the sentence it wants cut started (only that sentence goes, not the whole piece)
  for (let k = 1; k < brutos.length - 1; k++) {
    if (!brutos[k].comando || brutos[k + 1].comando) continue;
    let a = k - 1;
    while (a >= 0 && brutos[a].comando) a--;
    if (a < 0) continue;
    const A = brutos[a], B = brutos[k + 1];
    if (B.i1 - B.i0 < 3) continue;
    let corte = -1;
    for (let q = A.i1 - 3; q > A.i0; q--) if (ws[q].n === ws[B.i0].n && ws[q + 1].n === ws[B.i0 + 1].n && ws[q + 2].n === ws[B.i0 + 2].n) { corte = q; break; }
    if (corte > A.i0) { brutos.splice(a, 1, { i0: A.i0, i1: corte, comando: null }, { i0: corte, i1: A.i1, comando: null }); k++; }
  }
  // a piece with only "não", "é", "então" does not stay alone: glued to a command it is part of it ("não, apaga isso");
  // otherwise, it goes with the content that follows ("então | o segredo é" → "então o segredo é")
  for (let k = 0; k < brutos.length; k++) {
    const b = brutos[k];
    if (b.comando || !ws.slice(b.i0, b.i1).every((w) => ENCHE.has(w.n) || w.n === 'nao' || w.n === 'ops')) continue;
    const prox = brutos[k + 1], ant = brutos[k - 1];
    const viz = prox && prox.comando ? prox : ant && ant.comando ? ant : prox || null;
    if (!viz) continue;
    viz.i0 = Math.min(viz.i0, b.i0); viz.i1 = Math.max(viz.i1, b.i1);
    brutos.splice(k, 1); k--;
  }
  return brutos.map((b) => ({ ...b, texto: t.slice(ws[b.i0].ini, b.i1 < n ? ws[b.i1].ini : t.length).replace(/[\s,;:—–-]+$/, '').trim() }));
}

// where the same sentence restarts inside a content span. Two cases:
//  - the start of the span repeats: "hoje eu vou mostrar como hoje eu vou mostrar três..." (2 words are enough if the
//    abandoned start is short: "o segundo o segundo jeito é..."; otherwise 3);
//  - a sequence of 3+ words repeats in the middle: "fala pessoal hoje eu vou te mostrar hoje eu vou te mostrar como..."
//    becomes "fala pessoal" | "hoje eu vou te mostrar" | "hoje eu vou te mostrar como..." (the attempt abandoned in the middle).
// If the sentence has punctuation (typed text), the period also separates. Who decides whether the attempt goes is the rule
// of the same start (mesmoComeco), not this function: here we only find where to split.
function recomecos(ws, a, b, t) {
  const cortes = new Set();
  let ini = a;
  for (let j = a + 1; j < b; j++) {
    if (t && /[.!?…]/.test(t.slice(ws[j - 1].fim, ws[j].ini))) { cortes.add(j); ini = j; continue; }
    if (CONJ.has(ws[j - 1].o)) continue;              // "... e você pode...": parallelism, not a restart
    const igual = (p, k) => { if (j + k > b) return false; for (let q = 0; q < k; q++) if (ws[j + q].n !== ws[p + q].n) return false; return true; };
    let achou = -1;
    if (igual(ini, j - ini <= 3 ? 2 : 3)) achou = ini;
    else for (let p = Math.max(ini + 1, j - 12); p < j - 1 && achou < 0; p++) if (igual(p, 3)) achou = p;
    if (achou < 0) continue;
    if (achou > ini) cortes.add(achou);
    cortes.add(j); ini = j;
  }
  const lista = [...cortes].sort((x, y) => x - y), out = [];
  let x0 = a;
  for (const c of lista) { if (c > x0) out.push([x0, c]); x0 = c; }
  out.push([x0, b]);
  return out;
}

// the start of a sentence to compare attempts (without the "e", the "então", the "é" at the start)
export function comecoDe(texto) {
  const w = palavrasCom(String(texto || '')).map((x) => x.n);
  let i = 0;
  while (i < w.length - 1 && ENCHE.has(w[i])) i++;
  return w.slice(i);
}
// a = previous attempt, b = the new one: is it the same sentence restarted?
//  'prefixo' the previous is the start of the new one (or equal to it) · 'forte' 4+ equal words at the start ·
//  'curto' abandoned 2-word start · 'medio' 3 equal, or 2 of a previous 3-word one ("a gente vê... a gente
//  sente" may be style): then the code asks for more proof (the previous stayed halfway, or Jev saw that it redid it)
export function mesmoComeco(a, b) {
  let k = 0;
  while (k < a.length && k < b.length && a[k] === b[k]) k++;
  if (a.length >= 2 && k === a.length) return 'prefixo';
  if (k >= 4) return 'forte';
  if (k >= 2 && a.length <= 2) return 'curto';
  if (k >= 3 || (k >= 2 && a.length === 3)) return 'medio';
  return null;
}

// ---------- 3. linking sentences ↔ VAD spans ----------
export function criarLigador(vad, op = {}) {
  const P = { ...PADRAO.ligar, ...op };
  let cursor = 0;            // the audio before this already has an owner
  const semTexto = [];       // speech spans that no sentence claimed: { ini, fim, voz, manter }
  const ritmos = [];         // voice letters per second of already linked sentences (someone who speaks fast always speaks fast)
  const ritmo = () => {
    if (ritmos.length < 2) return P.letrasPorSeg;
    const o = ritmos.slice(-7).sort((a, b) => a - b);
    return Math.min(24, Math.max(9, o[Math.floor(o.length / 2)]));
  };
  const esperada = (t) => Math.max(0.25, letras(t) / ritmo());

  // speech pieces between de and ate (trimmed VAD spans), with each one's voice
  function pecas(de, ate) {
    return vad.segmentos().filter((s) => s.b > de + 1e-6 && s.a < ate - 1e-6).map((s) => {
      const a = Math.max(s.a, de), b = Math.min(s.b, ate);
      return { a, b, voz: vad.vozEntre(a, b), aberto: s.aberto && s.b >= ate - 1e-6 };
    }).filter((p) => p.voz > 0);
  }

  // frase = { texto, tFinal, tPrimeiro, tCompleto, seguinte }  →  { ini, fim, estimado, vale }
  // prox (optional) = what is already known about the next sentence: { texto, tFinal, tCompleto } if it has closed, or
  //                   { texto, parcial: true } if it is still being said
  function ligar(frase, prox) {
    const tF = frase.tFinal;
    const D = esperada(frase.texto);
    let ps = pecas(cursor, tF);

    // a) noise with no text before the sentence: ended well before the recognizer started hearing this sentence
    if (frase.tPrimeiro != null && frase.tPrimeiro < tF - 0.05) {
      const limite = frase.tPrimeiro - P.latMax;
      while (ps.length > 1 && ps[0].b < limite) {
        const p = ps.shift();
        semTexto.push({ ini: p.a, fim: p.b, voz: p.voz, manter: p.voz >= P.semTextoAte });
      }
    }
    if (!ps.length) return estimar(frase, D);

    // b) speech that started after the recognizer already had all the words of this sentence belongs to the next sentence
    let depois = 0;
    if (frase.tCompleto != null && frase.tCompleto < tF - 0.05) {
      while (ps.length > 1 && ps[ps.length - 1].a > frase.tCompleto) { ps.pop(); depois++; }
    }
    // c) where the sentence ends: choose the boundary that best divides voice between this sentence and what came after
    const ultimo = ps[ps.length - 1];
    const falando = vad.falandoEm(tF, P.folgaAtivo) && (ultimo.aberto || ultimo.b > tF - P.folgaAtivo);
    const proxima = falando || !!frase.seguinte || depois > 0 || !!prox;
    // how much voice should remain for the next sentence, and how far to measure:
    //  - the next one has closed: all its words came before it became complete → remainder ≈ its length
    //  - the partial already existed when this one closed: those words came before the end of this one
    let Dn = null, ateB = tF;
    if (prox && !prox.parcial && prox.texto) { Dn = esperada(prox.texto); ateB = Math.max(tF, prox.tCompleto ?? prox.tFinal ?? tF); }
    else if (frase.seguinte) Dn = esperada(frase.seguinte);
    const ini = ps[0].a;
    // candidates for the end: the end of each piece (j = last piece included) and, inside the last, the valleys
    const cands = [];
    for (let i = 0; i < ps.length - 1; i++) cands.push({ c: ps[i].b, j: i, prof: 1, pausa: true });
    if (!falando) cands.push({ c: vad.ultimaVoz(ultimo.a, ultimo.b) ?? ultimo.b, j: ps.length - 1, prof: 1, pausa: true });
    // valleys only INSIDE the last span (two sentences glued in the same span), never in the silence after it
    if (falando || ps.length === 1) for (const v of vad.vales(Math.max(ultimo.a + 0.15, ini + Math.min(0.3, D * 0.4)), Math.min(tF, ultimo.b) - 0.08)) cands.push({ c: v.t, j: ps.length - 1, prof: v.prof, pausa: v.pausa, vale: true });
    // a long pause INSIDE the sentence is rare (between sentences it is normal): each pause above 0.45 s included costs
    const pausaDentro = (j) => { let x = 0; for (let k = 0; k < j; k++) x += Math.max(0, ps[k + 1].a - ps[k].b - 0.45); return x; };
    // piece of a split final: the 1st word of the next piece had already appeared at tProxPrimeiro, so its voice
    // started earlier (the recognizer shows the word ~0.3 s after hearing it): an end after that costs a lot
    const teto = frase.tProxPrimeiro != null ? frase.tProxPrimeiro - 0.12 : null;
    let melhor = null;
    for (const k of cands) {
      const vA = vad.vozEntre(ini, k.c), vB = vad.vozEntre(k.c, ateB);
      let custo = Math.abs(vA - D) / Math.max(D, 0.4);                       // does the voice match the text length?
      if (proxima) custo += Dn != null ? 0.6 * Math.abs(vB - Dn) / Math.max(Dn, 0.4) : 0;   // the remainder belongs to the next sentence
      else custo += 1.5 * vB / Math.max(D, 0.4);                                  // with no next sentence, a remainder costs
      custo += 1.6 * pausaDentro(k.j);
      if (vA < 0.12) custo += 3;
      if (k.vale) custo += 1.1 * (1 - k.prof) + (k.pausa ? 0.1 : 0.35);
      if (teto != null && k.c > teto) custo += 3 * (k.c - teto) / 0.25;
      if (!melhor || custo < melhor.custo) melhor = { ...k, custo };
    }
    if (!melhor) return estimar(frase, D);
    const fim = melhor.c;
    cursor = Math.max(cursor, fim);
    // learns the speaker's rate (only with clean links: end in a real pause and enough voice)
    const vozFrase = vad.vozEntre(ini, fim);
    if (!melhor.vale && vozFrase >= 0.6 && letras(frase.texto) >= 8) ritmos.push(letras(frase.texto) / vozFrase);
    return { ini: r3(ini), fim: r3(fim), estimado: false, vale: !!melhor.vale };
  }

  // several pieces of the same final (a command or a restart in the middle): the boundaries between them are chosen
  // TOGETHER, so each piece gets voice the length of its text (a short piece does not get the next one's voice
  // just because the pause before it was short). Links all but the last, whose end depends on what comes after the final
  // (done by ligar()). Returns null when it cannot (no voice): then each piece is linked alone.
  function ligarGrupo(fs) {
    const m = fs.length, tF = fs[0].tFinal, f0 = fs[0];
    let ps = pecas(cursor, tF);
    if (f0.tPrimeiro != null && f0.tPrimeiro < tF - 0.05) {
      const limite = f0.tPrimeiro - P.latMax;
      while (ps.length > 1 && ps[0].b < limite) { const q = ps.shift(); semTexto.push({ ini: q.a, fim: q.b, voz: q.voz, manter: q.voz >= P.semTextoAte }); }
    }
    if (!ps.length) return null;
    const ini = ps[0].a;
    const ult = fs[m - 1];
    const fimUlt = Math.min(tF, ult.tCompleto != null ? ult.tCompleto : tF);   // its last word had already appeared
    const cands = [];
    for (let i = 0; i < ps.length - 1; i++) cands.push({ c: ps[i].b, prof: 1, pausa: true, vale: false });
    for (const q of ps) for (const v of vad.vales(q.a + 0.12, Math.min(tF, q.b) - 0.08)) cands.push({ c: v.t, prof: v.prof, pausa: v.pausa, vale: true });
    cands.sort((a, b) => a.c - b.c);
    const N = cands.length, INF = 1e9;
    if (N < m - 1) return null;
    const D = fs.map((f) => esperada(f.texto));
    const teto = fs.map((f) => (f.tProxPrimeiro != null ? f.tProxPrimeiro - 0.12 : null));
    const longas = (x, y) => { let t = 0; for (let k = 0; k < ps.length - 1; k++) if (ps[k].b >= x && ps[k + 1].a <= y) t += Math.max(0, ps[k + 1].a - ps[k].b - 0.45); return t; };
    const voz = (x, y, d) => { const v = vad.vozEntre(x, y); return Math.abs(v - d) / Math.max(d, 0.4) + (v < 0.12 ? 3 : 0) + 1.6 * longas(x, y); };
    const pen = (k, c) => (c.vale ? 1.1 * (1 - c.prof) + (c.pausa ? 0.1 : 0.35) : 0) + (teto[k] != null && c.c > teto[k] ? 3 * (c.c - teto[k]) / 0.25 : 0);
    // custo[k][j] = best cost with boundary k (between piece k and k+1) at candidate j
    const custo = [], de = [];
    for (let k = 0; k < m - 1; k++) {
      custo.push(new Array(N).fill(INF)); de.push(new Array(N).fill(-1));
      for (let j = 0; j < N; j++) {
        const c = cands[j];
        if (k === 0) { custo[0][j] = voz(ini, c.c, D[0]) + pen(0, c); continue; }
        for (let i = 0; i < j; i++) {
          if (custo[k - 1][i] >= INF || cands[i].c > c.c - 0.1) continue;
          const v = custo[k - 1][i] + voz(cands[i].c, c.c, D[k]) + pen(k, c);
          if (v < custo[k][j]) { custo[k][j] = v; de[k][j] = i; }
        }
      }
    }
    let melhor = -1, mc = INF;
    for (let j = 0; j < N; j++) {
      if (custo[m - 2][j] >= INF) continue;
      const v = custo[m - 2][j] + 0.6 * voz(cands[j].c, Math.max(cands[j].c, fimUlt), D[m - 1]);
      if (v < mc) { mc = v; melhor = j; }
    }
    if (melhor < 0) return null;
    const idx = [];
    for (let k = m - 2, j = melhor; k >= 0; k--) { idx.unshift(j); j = de[k][j]; }
    const bordas = [ini, ...idx.map((j) => cands[j].c)];
    const spans = [];
    for (let k = 0; k < m - 1; k++) {
      const pk = pecas(bordas[k], bordas[k + 1]);
      const a = pk.length ? pk[0].a : bordas[k], b = bordas[k + 1];
      const vozK = vad.vozEntre(a, b);
      if (!cands[idx[k]].vale && vozK >= 0.6 && letras(fs[k].texto) >= 8) ritmos.push(letras(fs[k].texto) / vozK);
      spans.push({ ini: r3(a), fim: r3(b), estimado: false, vale: !!cands[idx[k]].vale });
    }
    cursor = Math.max(cursor, bordas[m - 1]);
    return spans;
  }

  // no voice at all for the sentence (speech too quiet for the VAD): estimate from the final's time
  function estimar(frase, D) {
    const fim = Math.max(cursor + 0.3, frase.tFinal - 0.55);
    const ini = Math.max(cursor, fim - D);
    cursor = Math.max(cursor, fim);
    return { ini: r3(ini), fim: r3(fim), estimado: true, vale: false };
  }

  // end of recording: what remains after the last sentence is a textless span
  function finalizar(tFim) {
    for (const p of pecas(cursor, tFim)) semTexto.push({ ini: p.a, fim: p.b, voz: p.voz, manter: p.voz >= P.semTextoAte });
    cursor = tFim;
  }

  return { ligar, ligarGrupo, finalizar, semTexto, esperada, get ritmo() { return ritmo(); }, get cursor() { return cursor; } };
}

// ---------- 3b. the session: VAD + reader + linker, and WHEN to link each sentence ----------
// Sentence k is linked to the audio when (a) sentence k+1 has closed, (b) there were 0.7 s of silence and 1 s has passed since its final
// arrived, or (c) 2 s after the final; at the end of the recording, all. Jev does not wait for this: it decides from the text right away.
// aoFechar(frase) → sentence object (the screen creates the block); aoLigar(obj, span) when its time is ready.
export function criarSessao({ aoFechar, aoLigar, vad: opVad, ligar: opLigar } = {}) {
  const vad = criarVad(opVad), lig = criarLigador(vad, opLigar);
  const fila = [];
  const leitor = criarFrases((f) => { fila.push({ f, obj: aoFechar ? aoFechar(f) : { ...f } }); });
  function ligarProntas(tudo) {
    while (fila.length) {
      const [k, prox] = fila;
      const t = vad.agora, tF = k.f.tFinal;
      const pronta = tudo || (t >= tF + 0.05 && (prox || (t >= tF + 1.0 && vad.silencio >= 0.7) || t >= tF + 2.0));
      if (!pronta) break;
      fila.shift();
      // what comes after: the other pieces of the same final (together), otherwise the next sentence, otherwise the partial
      const resto = [];
      for (const it of fila) { if (it.f.grupo == null || it.f.grupo !== k.f.grupo) break; resto.push(it.f); }
      // pieces of the same final: the boundaries between them come out together; the last piece follows the usual path
      if (resto.length) {
        const spans = lig.ligarGrupo([k.f, ...resto]);
        if (spans) {
          const itens = [k, ...fila.slice(0, resto.length - 1)];
          fila.splice(0, resto.length - 1);
          itens.forEach((it, i) => { Object.assign(it.obj, spans[i]); if (aoLigar) aoLigar(it.obj, spans[i]); });
          continue;
        }
      }
      const u = resto[resto.length - 1];
      const ev = u ? { texto: resto.map((x) => x.texto).join(' '), tFinal: u.tFinal, tCompleto: u.tCompleto }
        : prox ? { texto: prox.f.texto, tFinal: prox.f.tFinal, tCompleto: prox.f.tCompleto } : (leitor.parcial ? { texto: leitor.parcial, parcial: true } : null);
      const span = lig.ligar(k.f, ev);
      Object.assign(k.obj, span);
      if (aoLigar) aoLigar(k.obj, span);
    }
  }
  return {
    vad, lig, leitor,
    quadros(dbs) { vad.empurrar(dbs); ligarProntas(false); },
    texto(final, parcial, t) { leitor.receber(final, parcial, t); ligarProntas(false); },
    // end of recording: the leftover partial becomes the last sentence, and everything is linked
    fechar(tFim) {
      leitor.fecharParcial(tFim);
      leitor.limpar();
      vad.fechar();
      ligarProntas(true);
      lig.finalizar(tFim);
    },
    get pendentes() { return fila.length; },
  };
}

// ---------- 4. splice plan ----------
// items: [{ ini, fim, manter }] in order (sentences and textless spans). Returns the regions of the original that stay.
// trim = removes silence before the 1st speech and after the last (at the end); live stays false.
export function planoDaEmenda(itens, duracao, op = {}) {
  const P = { ...PADRAO.emenda, ...op };
  const aparar = op.aparar !== false;
  const lista = itens.filter((x) => x && x.fim > x.ini).map((x) => ({ ini: Math.max(0, x.ini), fim: Math.min(duracao, x.fim), manter: !!x.manter }))
    .sort((a, b) => a.ini - b.ini);
  const regioes = [];
  let i = 0, silencio = 0;
  while (i < lista.length) {
    if (!lista[i].manter) { i++; continue; }
    let j = i;
    while (j + 1 < lista.length && lista[j + 1].manter) j++;
    const antesCorte = i > 0 ? lista[i - 1] : null, depoisCorte = j + 1 < lista.length ? lista[j + 1] : null;
    let a = antesCorte ? Math.max(antesCorte.fim + P.folga, lista[i].ini - P.antes) : (aparar ? lista[i].ini - P.antes : 0);
    let b = depoisCorte ? Math.min(depoisCorte.ini - P.folga, lista[j].fim + P.depois) : (aparar ? lista[j].fim + P.depois : duracao);
    a = Math.max(0, Math.min(a, lista[i].ini)); b = Math.min(duracao, Math.max(b, lista[j].fim));
    // long silences inside what stays become short pauses
    let ca = a;
    for (let k = i; k < j; k++) {
      const gap = lista[k + 1].ini - lista[k].fim;
      if (gap > P.pausaMax) {
        regioes.push([ca, lista[k].fim + P.pausaCurta / 2]);
        silencio += gap - P.pausaCurta;
        ca = lista[k + 1].ini - P.pausaCurta / 2;
      }
    }
    regioes.push([ca, b]);
    i = j + 1;
  }
  const limpas = regioes.map(([a, b]) => [r3(a), r3(b)]).filter(([a, b]) => b - a > 0.06);
  const xf = P.xfade;
  const soma = limpas.reduce((s, [a, b]) => s + (b - a), 0);
  const duracaoEditada = Math.max(0, soma - Math.max(0, limpas.length - 1) * xf);
  return { regioes: limpas, duracao: r3(duracao), duracaoEditada: r3(duracaoEditada), cortado: r3(Math.max(0, duracao - duracaoEditada)), silencioEncurtado: r3(silencio), xfade: xf, borda: P.borda };
}

// original time → edited version time (null if the instant was cut)
export function paraEditado(t, plano) {
  let off = 0;
  for (let i = 0; i < plano.regioes.length; i++) {
    const [a, b] = plano.regioes[i];
    if (t >= a && t <= b) return off + (t - a);
    off += (b - a) - plano.xfade;
  }
  return null;
}
// and the reverse (so the edited-version cursor returns to the place in the original)
export function paraOriginal(te, plano) {
  let off = 0;
  for (const [a, b] of plano.regioes) {
    const len = b - a;
    if (te <= off + len) return a + Math.max(0, te - off);
    off += len - plano.xfade;
  }
  const u = plano.regioes[plano.regioes.length - 1];
  return u ? u[1] : 0;
}

// ---------- 5. the splice (sample by sample, with constant-power crossfade) ----------
export function emendar(pcm, sr, plano) {
  const R = plano.regioes.map(([a, b]) => [Math.max(0, Math.round(a * sr)), Math.min(pcm.length, Math.round(b * sr))]).filter(([a, b]) => b > a);
  const nx = Math.max(1, Math.round(plano.xfade * sr));
  const out = new Float32Array(R.reduce((s, [a, b]) => s + (b - a), 0));
  let pos = 0;
  R.forEach(([a, b], i) => {
    // from the 2nd region on, the first nx samples mix with the end of the previous one (room air does not "jump")
    const m = i ? Math.min(nx, b - a, pos) : 0;
    for (let k = 0; k < m; k++) {
      const th = ((k + 0.5) / m) * (Math.PI / 2);
      out[pos - m + k] = out[pos - m + k] * Math.cos(th) + pcm[a + k] * Math.sin(th);
    }
    for (let s = a + m; s < b; s++) out[pos++] = pcm[s];
  });
  const res = out.subarray(0, pos);
  const nb = Math.min(Math.round(plano.borda * sr), Math.floor(res.length / 2));
  for (let k = 0; k < nb; k++) { const g = k / nb; res[k] *= g; res[res.length - 1 - k] *= g; }
  return res;
}

// ---------- 6. the decisions: what Jev answered becomes "keep", "remove" or "halfway (waiting)" ----------
// measured in tests: positive refaz/continua sit at 0.57–0.93 and negatives at most 0.27
// The code decides by itself what is an explicit rule:
//  - editing command (dividir): the command goes, and if it says so, what was said before (or everything);
//  - the same sentence restarted (mesmoComeco): only the LAST attempt stays. If the last stays halfway and is
//    abandoned, the previous attempt becomes valid again (only goes when the new one completes).
// Cutting without the person asking is the most expensive error in this app: thresholds are intentionally high.
// 'refaz' is higher because "restarted the same sentence" removes the previous sentence from the cut.
export const LIMIAR = { tipo: 0.5, refaz: 0.62, continua: 0.5, apagar: 0.6, refazComeco: 0.35 };
// a long sentence only goes with strong evidence: hesitation/backstage are short by nature
const LONGA = { palavras: 7, confianca: 0.8 };
export const MOTIVO = { hesitacao: 'hesitation', bastidor: 'behind-the-scenes', metade: 'incomplete phrase', repeticao: 'repetition', refeita: 'restarted phrase', apagada: 'spoken cut command', comando: 'spoken command', manual: 'manual cut', sem_texto: 'no speech' };
const JANELA = { frases: 10, segundos: 45 };   // how far back to look for another attempt of the same sentence

export function criarEdicao(op = {}) {
  const L = { ...LIMIAR, ...op };
  const frases = [];
  let nConteudo = 0;

  function nova(texto, extra = {}) {
    const f = { n: frases.length + 1, texto, status: 'pendente', motivo: null, gancho: null, manual: false, ...extra };
    frases.push(f);
    return f;
  }
  const chave = (f) => (f.manual ? (f.status === 'cortada' ? 'manual_cortada' : 'manual_mantida') : f.status === 'cortada' ? 'cortada_' + (f.motivo || 'bastidor') : f.status);
  const antes = (f) => frases.slice(0, f.n - 1);
  const porN = (n) => frases[n - 1];
  // the whole sentence: the head (the part that started) and its continuations
  const cabeca = (x) => { let y = x; while (y.continua) y = porN(y.continua); return y; };
  const corrente = (x) => { const out = [x]; let y = x; while (y.continuadaPor) { y = porN(y.continuadaPor); out.push(y); } return out; };

  // which sentence to compare with ("redid the previous one?"): the most recent that is not backstage, hesitation or repetition
  function comparavel(f) {
    for (const x of antes(f).reverse()) {
      if (x.comando) continue;
      if (['mantida', 'suspensa', 'pendente'].includes(x.status)) return x;
      if (x.status === 'cortada' && x.motivo === 'metade' && !x.manual) return x;   // becomes "redone" if it is redone
      if (x.status === 'cortada' && ['hesitacao', 'bastidor', 'repeticao'].includes(x.motivo)) continue;
      return null;
    }
    return null;
  }
  // the halfway sentence still waiting for the continuation (skips hesitations on the way)
  function suspensa(f) {
    for (const x of antes(f).reverse()) {
      if (x.status === 'suspensa') return x;
      if (x.status === 'cortada' && x.motivo === 'hesitacao') continue;
      return null;
    }
    return null;
  }

  // what goes to Jev (the "frase" play)
  function dadosPara(f) {
    const c = comparavel(f), m = suspensa(f);
    f._c = c; f._m = m;
    return {
      frase: f.texto,
      anteriores: antes(f).slice(-3).map((x) => ({ texto: x.texto, status: chave(x) })),
      ...(c ? { comparar: c.texto } : {}),
      ...(m ? { metade: m.texto } : {}),
      ...(nConteudo < 2 ? { abertura: true } : {}),
      ...(comecoDe(f.texto).length <= 14 ? { curta: true } : {}),   // short sentence: may be an editing order
    };
  }

  function por(f, status, motivo) {
    if (f.manual) return false;
    if (f.status === status && f.motivo === motivo) return false;
    f.status = status; f.motivo = motivo;
    return true;
  }
  function cortarFrase(x, motivo, mud, marca) {
    for (const y of corrente(cabeca(x))) if (por(y, 'cortada', motivo)) { mud.add(y); Object.assign(y, marca); }
  }

  // what was said before the "corta isso" command: the most recent whole sentence (skips hesitations and backstage)
  function ditoAntes(f) {
    for (const x of antes(f).reverse()) {
      if (x.comando === 'bastidor') continue;
      if (x.comando) return null;                     // another command already cut: no longer goes back
      if (x.manual) return null;                      // you chose this sentence by click: the command does not touch it
      if (x.status === 'cortada' && ['hesitacao', 'bastidor'].includes(x.motivo)) continue;
      if (x.status === 'cortada' && x.motivo === 'apagada') return null;
      return x;
    }
    return null;
  }

  // editing command (from the code, or Jev heard a cut order): does not go through the other rules
  function aplicarComando(f) {
    const mud = new Set([f]);
    f.status = 'cortada'; f.motivo = 'comando'; f.confianca = f.confianca ?? 1;
    if (f.comando === 'tudo') {
      for (const x of antes(f)) if (x.status !== 'cortada' && por(x, 'cortada', 'apagada')) { mud.add(x); x.apagadaPor = f.n; }
    } else if (f.comando === 'anterior') {
      const alvo = ditoAntes(f);
      if (alvo) cortarFrase(alvo, 'apagada', mud, { apagadaPor: f.n });
    } else {
      // "peraí", "tá gravando": only it goes; the halfway sentence before it will not be continued
      const m = suspensa(f);
      if (m && por(m, 'cortada', 'metade')) mud.add(m);
    }
    return [...mud];
  }

  // previous attempts of the SAME sentence (same start) that sentence f ends: only the last attempt stays
  function tentativas(f, refazC) {
    const out = [];
    const b = comecoDe(f.texto);
    if (b.length < 2 || f.continua) return out;
    let vistas = 0;
    for (const x of antes(f).reverse()) {
      if (++vistas > JANELA.frases) break;
      if (f.tFinal != null && x.tFinal != null && f.tFinal - x.tFinal > JANELA.segundos) break;
      if (x.manual || x.comando || x.continua) continue;
      if (x.status === 'cortada' && x.motivo !== 'metade') continue;
      const tipo = mesmoComeco(comecoDe(x.texto), b);
      if (!tipo) continue;
      // 3 equal words may be parallelism ("você pode gravar... você pode gravar..."): needs more proof
      if (tipo === 'medio' && !(x.status === 'suspensa' || x.motivo === 'metade' || (x === f._c && refazC >= L.refazComeco))) continue;
      out.push(x);
    }
    return out;
  }
  function encerrarTentativas(f, lista, mud) {
    for (const x of lista || []) cortarFrase(x, 'refeita', mud, { refeitaPor: f.n });
    if (lista && lista.length) f.refez = f.refez || lista[0].n;
  }

  // r = Jev's answers ({ tipo, refaz, continua, gancho, apagar }); returns the sentences that changed
  function aplicar(f, r) {
    if (f.comando) return aplicarComando(f);
    const mud = new Set([f]);
    const pt = (r && r.tipo && r.tipo.probabilities) || {};
    const [top, pTop] = Object.entries(pt).sort((a, b) => b[1] - a[1])[0] || ['conteudo', 1];
    let tipo = top !== 'conteudo' && pTop >= L.tipo ? top : 'conteudo';
    // a long sentence classified as hesitation/backstage/repetition with low confidence is still content:
    // without this, a normal sentence of the recording could "go" without anyone ordering a cut
    const palavras = String(f.texto || '').trim().split(/\s+/).filter(Boolean).length;
    if (tipo !== 'conteudo' && tipo !== 'metade' && palavras >= LONGA.palavras && pTop < LONGA.confianca) tipo = 'conteudo';
    const refaz = r && r.refaz ? r.refaz.noul : 0, apagar = r && r.apagar ? r.apagar.noul : 0;
    let continua = r && r.continua ? r.continua.noul : 0;
    const c = f._c, m = f._m;
    f.probs = { tipo: pt, refaz: r && r.refaz ? refaz : null, continua: r && r.continua ? continua : null, apagar: r && r.apagar ? apagar : null };
    f.confianca = tipo === 'conteudo' ? (pt.conteudo ?? 1) : pTop;
    if (r && r.gancho && r.gancho.probabilities) f.gancho = +Object.entries(r.gancho.probabilities).sort((a, b) => b[1] - a[1])[0][0];
    // Jev heard a cut order that the code did not know ("isso não ficou bom, de novo"): becomes a command
    if (apagar >= L.apagar && ['bastidor', 'hesitacao'].includes(tipo) && palavras <= 8) { f.comando = 'anterior'; f.confianca = apagar; return aplicarComando(f); }
    const novas = ['bastidor', 'hesitacao'].includes(tipo) ? [] : tentativas(f, refaz);
    if (m && novas.includes(m)) continua = 0;          // restarted the sentence from scratch: it is not its continuation
    if (novas.length && tipo === 'repeticao') tipo = 'conteudo';
    let continuou = false;
    if (m && continua >= L.continua && continua >= refaz && !['bastidor', 'hesitacao'].includes(tipo)) {
      // the previous sentence was not abandoned: this is its continuation
      if (por(m, 'mantida', null)) mud.add(m);
      m.continuadaPor = f.n; f.continua = m.n; continuou = true;
      if (tipo !== 'metade') tipo = 'conteudo';
      if (tipo === 'conteudo') { const h = cabeca(m); encerrarTentativas(h, h._tentativas, mud); h._tentativas = null; }   // the sentence became whole: the previous attempts go
    } else if (c && refaz >= L.refaz && !['bastidor', 'hesitacao'].includes(tipo) && !novas.includes(c)) {
      // new attempt of the previous one (Jev saw it, even without the same start): the previous one goes
      if (tipo === 'metade') novas.push(c);
      else { cortarFrase(c, 'refeita', mud, { refeitaPor: f.n }); f.refez = c.n; }
      if (tipo === 'repeticao') tipo = 'conteudo';
    }
    if (tipo === 'conteudo') { por(f, 'mantida', null); nConteudo++; }
    else if (tipo === 'metade') por(f, 'suspensa', null);
    else por(f, 'cortada', tipo);
    // the same sentence restarted: previous attempts go when this one stays; if it stays halfway, they wait
    if (f.status === 'mantida') encerrarTentativas(f, novas, mud);
    else if (f.status === 'suspensa') f._tentativas = novas;
    // the halfway sentence that nobody continued: goes (a hesitation in the middle still keeps waiting)
    if (m && !continuou && m.status === 'suspensa' && tipo !== 'hesitacao' && por(m, 'cortada', 'metade')) mud.add(m);
    return [...mud];
  }

  // the person clicks a block: toggles keep ↔ remove (and Jev no longer changes that sentence)
  function alternar(f) {
    const sai = f.status !== 'cortada';
    f.manual = false;
    por(f, sai ? 'cortada' : 'mantida', sai ? 'manual' : null);
    f.manual = true;
    return f;
  }

  // end of recording: what is still waiting becomes a decision
  function resolverFim() {
    const mud = [];
    for (const f of frases) {
      if (f.status === 'suspensa' && por(f, 'cortada', 'metade')) mud.push(f);
      if (f.status === 'pendente' && por(f, 'mantida', null)) mud.push(f);
    }
    return mud;
  }

  return { frases, nova, dadosPara, aplicar, aplicarComando, alternar, resolverFim, get nConteudo() { return nConteudo; } };
}

// items for the plan: sentences (with the time the linker found) and textless spans
export function itensDoPlano(frases, semTexto = []) {
  return [
    ...frases.filter((f) => f.ini != null && f.fim > f.ini).map((f) => ({ ini: f.ini, fim: f.fim, manter: f.status !== 'cortada' })),
    ...semTexto.map((s) => ({ ini: s.ini, fim: s.fim, manter: !!s.manter })),
  ];
}

// ---------- 7. the demo: the simulated recognizer on top of the measured sentences ----------
// a partial shortly after each word and the final ~0.6 s after the voice ends (as Chrome does)
export function eventosDoRoteiro(frases, { atrasoPalavra = 0.32, atrasoFinal = 0.62 } = {}) {
  const ev = [];
  let final = '', tUlt = 0;
  for (const f of frases) {
    const ditas = [];
    for (const [p, , t1] of f.palavras) {
      ditas.push(p);
      ev.push({ t: r3(Math.max(t1 + atrasoPalavra, tUlt + 0.01)), final, parcial: ditas.join(' ') });
    }
    final = (final + ' ' + f.texto).trim();
    tUlt = Math.max(f.voz[1] + atrasoFinal, tUlt + 0.02);
    ev.push({ t: r3(tUlt), final, parcial: '' });
  }
  return ev;
}

// ---------- karaoke: the time of each word, spread across the sentence's voice ----------
export function palavrasNoTempo(texto, ini, fim, vad) {
  const ps = String(texto || '').split(/\s+/).filter(Boolean);
  if (!ps.length) return [];
  const pesos = ps.map((p) => Math.max(1, letras(p)) + 1);
  const W = pesos.reduce((s, x) => s + x, 0);
  // frames with voice inside the sentence (if the VAD has no voice, spread evenly)
  const marcas = [];
  if (vad) {
    const v = vad.vozes;
    for (let i = Math.floor(ini / QUADRO); i < Math.min(v.length, Math.ceil(fim / QUADRO)); i++) if (v[i]) marcas.push(i * QUADRO);
  }
  const tempo = (fr) => {
    if (marcas.length < 4) return ini + fr * (fim - ini);
    const x = fr * (marcas.length - 1), i = Math.floor(x);
    return marcas[i] + (x - i) * QUADRO;
  };
  let acc = 0;
  return ps.map((p, i) => { const t0 = tempo(acc / W); acc += pesos[i]; return { p, t0: r3(t0), t1: r3(i === ps.length - 1 ? fim : tempo(acc / W)) }; });
}

// ---------- .wav (PCM 16 bits, mono) ----------
export function wav(pcm, sr) {
  const n = pcm.length, buf = new ArrayBuffer(44 + n * 2), v = new DataView(buf);
  const s = (o, t) => { for (let i = 0; i < t.length; i++) v.setUint8(o + i, t.charCodeAt(i)); };
  s(0, 'RIFF'); v.setUint32(4, 36 + n * 2, true); s(8, 'WAVE'); s(12, 'fmt ');
  v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, 1, true); v.setUint32(24, sr, true);
  v.setUint32(28, sr * 2, true); v.setUint16(32, 2, true); v.setUint16(34, 16, true); s(36, 'data'); v.setUint32(40, n * 2, true);
  for (let i = 0; i < n; i++) { const x = Math.max(-1, Math.min(1, pcm[i])); v.setInt16(44 + i * 2, x < 0 ? x * 0x8000 : x * 0x7fff, true); }
  return new Uint8Array(buf);
}

// Voice: microphone (the browser Web Speech API, en-US, live partials) and "Simulate speech", which emits partials
// word by word through the SAME microphone path (onTexto(final, parcial)).
export const SR = typeof window !== 'undefined' ? (window.SpeechRecognition || window.webkitSpeechRecognition) : null;

export function mensagemErro(err) {
  return ({
    'not-allowed': 'The browser blocked the microphone. Allow access at the padlock in the address bar and try again — or use Simulate speech.',
    'service-not-allowed': 'Speech recognition is not enabled in this browser. Use Chrome, Edge or Safari — or use Simulate speech.',
    'audio-capture': 'No microphone found. Connect a microphone or use Simulate speech.',
    network: 'Browser speech recognition needs internet access and failed right now. Try again or use Simulate speech.',
    'language-not-supported': 'English speech recognition is not available in this browser.',
  })[err] || `The microphone stopped (${err}). Try again or use Simulate speech.`;
}

export function criarMicrofone({ onTexto, onEstado, onNivel }) {
  const M = { ligado: false, rec: null, fatal: false, anteriores: '', sessao: '', medidor: null };

  async function iniciarMedidor() {
    try {
      if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) return;
      const stream = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true } });
      if (!M.ligado) { stream.getTracks().forEach((t) => t.stop()); return; }
      const AC = window.AudioContext || window.webkitAudioContext;
      const ac = new AC();
      const src = ac.createMediaStreamSource(stream);
      const an = ac.createAnalyser(); an.fftSize = 512;
      src.connect(an);
      const buf = new Uint8Array(an.fftSize);
      let raf;
      const loop = () => {
        an.getByteTimeDomainData(buf);
        let s = 0; for (let i = 0; i < buf.length; i++) { const v = (buf[i] - 128) / 128; s += v * v; }
        onNivel && onNivel(Math.min(1, Math.sqrt(s / buf.length) * 4.2));
        raf = requestAnimationFrame(loop);
      };
      loop();
      M.medidor = { parar() { cancelAnimationFrame(raf); stream.getTracks().forEach((t) => t.stop()); ac.close().catch(() => {}); } };
    } catch { /* no meter: continue with recognition only */ }
  }

  function ligar() {
    if (M.ligado) return desligar();
    if (!SR) { onEstado('erro', 'This browser has no speech recognition (Firefox does not). Use Chrome, Edge or Safari — or use Simulate speech, or type below.'); return false; }
    if (!window.isSecureContext) { onEstado('erro', 'The microphone only works on a secure connection (https).'); return false; }
    let rec;
    try { rec = new SR(); } catch { onEstado('erro', 'Could not start speech recognition in this browser.'); return false; }
    rec.lang = 'en-US'; rec.continuous = true; rec.interimResults = true; rec.maxAlternatives = 1;
    rec.onstart = () => { if (M.rec === rec) onEstado('ouvindo'); };
    rec.onresult = (e) => {
      if (M.rec !== rec) return;
      let fin = '', par = '';
      for (let i = 0; i < e.results.length; i++) {
        const r = e.results[i];
        if (r.isFinal) fin += r[0].transcript + ' '; else par += r[0].transcript;
      }
      M.sessao = fin;
      onTexto((M.anteriores + ' ' + fin).replace(/\s+/g, ' ').trim(), par.trim());
    };
    rec.onerror = (e) => {
      if (M.rec !== rec) return;
      if (e.error === 'no-speech' || e.error === 'aborted') return;
      M.fatal = true;
      onEstado('erro', mensagemErro(e.error));
      desligar(true);
    };
    rec.onend = () => {
      if (M.rec !== rec) return;
      M.anteriores = (M.anteriores + ' ' + M.sessao).replace(/\s+/g, ' ').trim(); M.sessao = '';
      if (M.ligado && !M.fatal) { try { rec.start(); } catch { desligar(true); } }
    };
    Object.assign(M, { ligado: true, rec, fatal: false, anteriores: '', sessao: '' });
    try { rec.start(); } catch { M.fatal = true; onEstado('erro', 'Could not turn on the microphone in this browser.'); desligar(true); return false; }
    iniciarMedidor();
    return true;
  }

  function desligar(silencioso) {
    const rec = M.rec;
    M.ligado = false; M.rec = null;
    if (M.medidor) { M.medidor.parar(); M.medidor = null; }
    try { rec && rec.stop(); } catch { /* already stopped */ }
    onNivel && onNivel(0);
    onEstado('parado', silencioso ? null : 'Microphone off.');
  }

  return { ligar, desligar, get ligado() { return M.ligado; } };
}

// Simulated speech: word-by-word partials, finals at each sentence end (like the real recognizer).
export function simularFala(texto, { onTexto, onNivel, onFim, velocidade = 1 }) {
  const frases = String(texto).match(/[^.!?]+[.!?]*/g) || [texto];
  let f = 0, w = 0, final = '', timer = null, parado = false, pausado = false;
  const palavras = () => frases[f].trim().split(/\s+/);
  function passo() {
    if (parado || pausado) return;
    if (f >= frases.length) { onNivel && onNivel(0); onFim && onFim(); return; }
    const P = palavras();
    w++;
    const parcial = P.slice(0, w).join(' ');
    const ultima = P[w - 1] || '';
    onNivel && onNivel(0.35 + Math.random() * 0.55);
    if (w >= P.length) {
      final = (final + ' ' + parcial).trim();
      onTexto(final, '');
      f++; w = 0;
      timer = setTimeout(passo, 520 / velocidade);
      return;
    }
    onTexto(final, parcial);
    const extra = /[,;:]$/.test(ultima) ? 230 : 0;
    timer = setTimeout(passo, (190 + extra + Math.random() * 60) / velocidade);
    setTimeout(() => { if (!parado) onNivel && onNivel(0.12); }, 110 / velocidade);
  }
  timer = setTimeout(passo, 250);
  return {
    parar() { parado = true; clearTimeout(timer); onNivel && onNivel(0); },
    pausar() { pausado = true; clearTimeout(timer); },
    continuar() { if (parado || !pausado) return; pausado = false; timer = setTimeout(passo, 200); },
    get ativo() { return !parado && f < frases.length; },
  };
}

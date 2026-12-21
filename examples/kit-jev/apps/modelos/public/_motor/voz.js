// Voice of the apps "ao vivo" (stage engine): browser microphone (Web Speech API, partials while you speak),
// typing that counts as speech and simulated speech — the demonstration goes through the SAME microphone path.
import { el } from './ui.js';

export const SR = typeof window !== 'undefined' ? (window.SpeechRecognition || window.webkitSpeechRecognition) : null;

const MIC = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="9" y="2.5" width="6" height="12" rx="3"/><path d="M5 11a7 7 0 0 0 14 0M12 18v3.5"/></svg>';
const TECLADO = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="2.5" y="6" width="19" height="12" rx="2.5"/><path d="M6.5 10h.01M10 10h.01M13.5 10h.01M17 10h.01M7.5 14h9"/></svg>';

export function mensagemErro(err) {
  return ({
    'not-allowed': 'The browser blocked the microphone. Allow it in the address bar lock — or use the examples, or type.',
    'service-not-allowed': 'Speech recognition is not allowed in this browser. Use Chrome, Edge or Safari — or type.',
    'audio-capture': 'No microphone found. Connect a microphone — or use the examples, or type.',
    network: 'Browser speech recognition needs the internet and failed right now. Try again — or type.',
    'language-not-supported': 'Speech recognition for this language is not available in this browser.',
  })[err] || `The microphone stopped (${err}). Try again — or type.`;
}

// Continuous-recognition microphone. onTexto(final, parcial): final = everything closed since start().
// meter: false does not open the 2nd getUserMedia for the volume meter (for apps that already record their own audio: in Safari on
// iPhone, two captures can kill the recording)
export function criarMicrofone({ onTexto, onEstado, onNivel, medidor = true }) {
  const M = { ligado: false, rec: null, fatal: false, anteriores: '', sessao: '', medidor: null };

  async function iniciarMedidor() {
    try {
      if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) return;
      const stream = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true } });
      if (!M.ligado) { stream.getTracks().forEach((t) => t.stop()); return; }
      const AC = window.AudioContext || window.webkitAudioContext;
      const ac = new AC();
      const an = ac.createAnalyser(); an.fftSize = 512;
      ac.createMediaStreamSource(stream).connect(an);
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
    } catch { /* no meter: it goes on with the recognition only */ }
  }

  function ligar() {
    if (M.ligado) return true;
    if (!SR) { onEstado('erro', 'This browser has no speech recognition (Firefox has none). Use Chrome, Edge or Safari — or type.'); return false; }
    if (!window.isSecureContext) { onEstado('erro', 'The microphone only works on a secure connection (https or localhost).'); return false; }
    let rec;
    try { rec = new SR(); } catch { onEstado('erro', 'I could not start speech recognition in this browser.'); return false; }
    rec.lang = 'pt-BR'; rec.continuous = true; rec.interimResults = true; rec.maxAlternatives = 1;
    rec.onstart = () => { if (M.rec === rec) onEstado('ouvindo'); };
    rec.onresult = (e) => {
      if (M.rec !== rec) return;
      let fin = '', par = '';
      for (let i = 0; i < e.results.length; i++) {
        const r = e.results[i];
        if (r.isFinal) fin += r[0].transcript + ' '; else par += r[0].transcript;
      }
      M.sessao = fin;
      onTexto((M.anteriores + ' ' + fin).replace(/\s+/g, ' ').trim(), par.replace(/\s+/g, ' ').trim());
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
      else if (M.rec === rec) M.rec = null;   // stop({ waitFinal }): the last final already arrived
    };
    Object.assign(M, { ligado: true, rec, fatal: false, anteriores: '', sessao: '' });
    try { rec.start(); } catch { M.fatal = true; onEstado('erro', 'I could not turn the microphone on in this browser.'); desligar(true); return false; }
    if (medidor) iniciarMedidor();
    return true;
  }

  // waitFinal: the recognizer still delivers the last sentence (up to 1.5 s) instead of dropping it
  function desligar(silencioso, { esperarFinal = false } = {}) {
    const rec = M.rec;
    M.ligado = false;
    if (esperarFinal && rec) setTimeout(() => { if (M.rec === rec) M.rec = null; }, 1500); else M.rec = null;
    if (M.medidor) { M.medidor.parar(); M.medidor = null; }
    try { rec && rec.stop(); } catch { /* already stopped */ }
    onNivel && onNivel(0);
    onEstado('parado', silencioso ? null : 'Microphone off.');
  }

  return { ligar, desligar, get ligado() { return M.ligado; } };
}

// Simulated speech: word-by-word partials and a final result at each sentence end, like the real recognizer.
export function simularFala(texto, { onTexto, onNivel, onFim, velocidade = 1 }) {
  const frases = String(texto).match(/(?:\d\.\d|[^.!?…])+[.!?…]*/g) || [String(texto)];   // "1.200" does not close a sentence
  let f = 0, w = 0, final = '', timer = null, parado = false;
  const palavras = () => frases[f].trim().split(/\s+/).filter(Boolean);
  function passo() {
    if (parado) return;
    if (f >= frases.length) { onNivel && onNivel(0); onFim && onFim(); return; }
    const P = palavras();
    if (!P.length) { f++; return passo(); }
    w++;
    const parcial = P.slice(0, w).join(' ');
    const ultima = P[w - 1] || '';
    onNivel && onNivel(0.35 + Math.random() * 0.55);
    if (w >= P.length) {
      final = (final + ' ' + parcial).trim();
      onTexto(final, '');
      f++; w = 0;
      timer = setTimeout(passo, 560 / velocidade);
      return;
    }
    onTexto(final, parcial);
    const extra = /[,;:]$/.test(ultima) ? 260 : 0;
    timer = setTimeout(passo, (200 + extra + Math.random() * 70) / velocidade);
    setTimeout(() => { if (!parado) onNivel && onNivel(0.12); }, 110 / velocidade);
  }
  timer = setTimeout(passo, 250);
  return { parar() { parado = true; clearTimeout(timer); onNivel && onNivel(0); }, get ativo() { return !parado && f < frases.length; } };
}

// Ready voice bar: microphone, what you are saying (final + partial), a field to type and examples.
//   onTexto(final, parcial)     → on every change
//   onPausa(texto, {final, parcial}) → on a short speech (or typing) pause: it is time to ask Jev
//                                 (empty partial = the sentence already closed)
//   onFrase(frase)              → each sentence the recognizer closed (or Enter in the field)
//   onExemplo(texto, ex)        → before "falar" a clicked example (e.g. clear() to start a fresh round);
//                                 return false to keep it quiet
//   onNivel(v)                  → voice volume, 0 to 1 (microphone or simulated speech), several times per second
export function barraVoz({ exemplos = [], dica = 'Press the microphone and speak — or type', placeholder = 'Type and press Enter', pausaMs = 380, onTexto, onPausa, onFrase, onExemplo, onNivel, rotuloExemplos = 'Examples' } = {}) {
  // final = what closed since the last clear(); prefix = what already existed when the current source (microphone or
  // simulated speech) started; the microphone returns the session's accumulated text, so micBase keeps what came before clear()
  let final = '', parcial = '', ultimaPausa = '', tPausa = null, sim = null, prefixo = '', micBase = '', micTotal = '';
  const junta = (a, b) => (a + ' ' + b).replace(/\s+/g, ' ').trim();
  const nivel = el('span', { class: 'mj-voz-nivel', 'aria-hidden': 'true' });
  const btMic = el('button', { class: 'mj-voz-mic', type: 'button', 'aria-label': 'Turn on the microphone', 'aria-pressed': 'false', title: 'Speak' }, [nivel, el('span', { class: 'mj-voz-ic', html: MIC })]);
  const fin = el('span', { class: 'fin' }), par = el('span', { class: 'par' });
  const linha = el('p', { class: 'mj-voz-linha', 'aria-live': 'polite' }, [fin, par]);
  const estado = el('p', { class: 'mj-voz-estado', text: dica });
  const campo = el('input', { class: 'mj-voz-campo', type: 'text', placeholder, 'aria-label': 'Type what you would say', autocomplete: 'off', enterkeyhint: 'send' });
  const btTec = el('button', { class: 'mj-voz-tec', type: 'button', title: 'Type instead of speaking', 'aria-label': 'Type instead of speaking', html: TECLADO });
  const botaoEx = (ex) => el('button', {
    class: 'mj-voz-ex', type: 'button', title: 'Simulate this speech',
    text: typeof ex === 'string' ? ex : (ex.rotulo || ex.texto),
    onclick: () => { const t = typeof ex === 'string' ? ex : ex.texto; if (onExemplo && onExemplo(t, ex) === false) return; simular(t); },
  });
  const lista = el('div', { class: 'mj-voz-ex-lista' }, exemplos.map(botaoEx));
  const exWrap = el('div', { class: 'mj-voz-ex-wrap' }, [el('span', { class: 'mj-voz-ex-t', text: rotuloExemplos }), lista]);
  if (!exemplos.length) exWrap.style.display = 'none';
  const no = el('div', { class: 'mj-voz' }, [
    btMic,
    el('div', { class: 'mj-voz-meio' }, [linha, estado]),
    el('div', { class: 'mj-voz-lado' }, [el('div', { class: 'mj-voz-digitar' }, [btTec, campo]), exWrap]),
  ]);

  function desenhar() {
    const t = final.length > 220 ? '…' + final.slice(-220) : final;
    fin.textContent = t ? t + (parcial ? ' ' : '') : '';
    par.textContent = parcial;
    no.classList.toggle('tem-texto', !!(final || parcial));
    linha.scrollTop = linha.scrollHeight;   // the line shows 2 rows: the newest words stay in view
  }

  function pausa() {
    clearTimeout(tPausa); tPausa = null;
    const t = (final + ' ' + parcial).replace(/\s+/g, ' ').trim();
    if (!t || t === ultimaPausa) return;
    ultimaPausa = t;
    onPausa && onPausa(t, { final, parcial });
  }

  // fin = everything closed since the last clear(); par = what is still being said
  function receber(novoFinal, novoParcial) {
    const antes = final;
    final = novoFinal.replace(/\s+/g, ' ').trim();
    parcial = (novoParcial || '').replace(/\s+/g, ' ').trim();
    desenhar();
    onTexto && onTexto(final, parcial);
    if (final.length > antes.length && final.startsWith(antes)) {
      const frase = final.slice(antes.length).trim();
      if (frase) onFrase && onFrase(frase);
      pausa();
    } else {
      clearTimeout(tPausa); tPausa = setTimeout(pausa, pausaMs);
    }
  }

  function setEstado(tipo, msg) {
    no.classList.toggle('ouvindo', tipo === 'ouvindo');
    no.classList.toggle('erro', tipo === 'erro');
    btMic.setAttribute('aria-pressed', String(tipo === 'ouvindo'));
    btMic.setAttribute('aria-label', tipo === 'ouvindo' ? 'Turn off the microphone' : 'Turn on the microphone');
    estado.textContent = tipo === 'ouvindo' ? 'Listening… go ahead' : (msg || dica);
  }

  const mic = criarMicrofone({
    onTexto: (f, p) => {
      micTotal = f;
      const desde = f.startsWith(micBase) ? f.slice(micBase.length) : f;
      receber(junta(prefixo, desde), p);
    },
    onEstado: setEstado,
    onNivel: (v) => { no.style.setProperty('--mj-voz-n', v.toFixed(3)); onNivel && onNivel(v); },
  });

  function ligarMic() {
    pararSim();
    if (mic.ligado) return true;
    prefixo = final; micBase = ''; micTotal = '';
    return mic.ligar();
  }

  btMic.addEventListener('click', () => { if (mic.ligado) mic.desligar(); else ligarMic(); });
  btTec.addEventListener('click', () => { no.classList.add('digitando'); campo.focus(); });
  campo.addEventListener('input', () => {
    parcial = campo.value.trim(); desenhar(); onTexto && onTexto(final, parcial);
    clearTimeout(tPausa); tPausa = setTimeout(pausa, Math.max(pausaMs, 520));
  });
  campo.addEventListener('keydown', (e) => {
    if (e.key !== 'Enter') return;
    e.preventDefault();
    const t = campo.value.trim(); campo.value = '';
    if (!t) return;
    parcial = '';
    receber(junta(final, t), '');
  });

  function pararSim() { if (sim) { sim.parar(); sim = null; } no.classList.remove('simulando'); }

  // simulated speech through the same microphone path; returns a promise that finishes at the end of speech
  function simular(texto, { velocidade = 1, sinal } = {}) {
    pararSim();
    if (mic.ligado) mic.desligar(true);
    prefixo = final;
    return new Promise((ok, falha) => {
      sim = simularFala(texto, {
        velocidade,
        onTexto: (f, p) => receber(junta(prefixo, f), p),
        onNivel: (v) => { no.style.setProperty('--mj-voz-n', v.toFixed(3)); onNivel && onNivel(v); },
        onFim: () => { sim = null; no.classList.remove('simulando'); ok(); },
      });
      no.classList.add('simulando');
      if (sinal) {
        if (sinal.aborted) { pararSim(); falha(new DOMException('parou', 'AbortError')); return; }
        sinal.addEventListener('abort', () => { pararSim(); falha(new DOMException('parou', 'AbortError')); }, { once: true });
      }
    });
  }

  // starts a fresh round: forgets what was said (the microphone stays on, if it was on)
  function limpar() {
    clearTimeout(tPausa); tPausa = null;
    micBase = micTotal;
    final = ''; parcial = ''; ultimaPausa = ''; prefixo = '';
    campo.value = '';
    desenhar();
  }

  return {
    no,
    simular,
    limpar,
    ligar: ligarMic,
    desligar: () => mic.desligar(),
    parar: () => { pararSim(); if (mic.ligado) mic.desligar(true); },
    dica: (t) => { estado.textContent = t; },
    exemplos: (nova = []) => { lista.replaceChildren(...nova.map(botaoEx)); exWrap.style.display = nova.length ? '' : 'none'; },   // replace the examples
    get texto() { return (final + ' ' + parcial).replace(/\s+/g, ' ').trim(); },
    get final() { return final; },
    get ouvindo() { return mic.ligado; },
  };
}

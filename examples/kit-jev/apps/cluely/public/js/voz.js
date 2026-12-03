// Copilot ear: browser speech recognition (Web Speech API, en-US) over the MICROPHONE or over the AUDIO of
// a shared tab/screen (Chrome ≥ 135 accepts a MediaStreamTrack in start()), and the SIMULATED meeting, which sends
// partials word by word through the same path as the microphone.
// The same audio is kept in the last ~40 s of buffer (PCM, in this tab’s memory only): when an utterance ends, the slice goes
// to the ROBUST transcription on the server (Whisper with the AI/programming glossary as context).
export const SR = typeof window !== 'undefined' ? (window.SpeechRecognition || window.webkitSpeechRecognition || null) : null;
// start(track) arrived along with the local recognition APIs; without them, the browser would ignore the track and use the microphone
export const TRILHA_OK = !!SR && ('processLocally' in SR.prototype || typeof SR.available === 'function');

export function mensagemErro(err) {
  return ({
    'not-allowed': 'The browser blocked the microphone. Allow access from the padlock in the address bar — or use a simulation.',
    'service-not-allowed': 'Speech recognition is not allowed in this browser. Use Chrome or Edge on a computer — or a simulation.',
    'audio-capture': 'No microphone found. Connect a microphone or use a simulation.',
    network: 'Browser speech recognition needs the internet and failed just now. Try again.',
    'language-not-supported': 'Speech recognition in English is not available in this browser.',
  })[err] || `Speech recognition stopped (${err}).`;
}

// ---------------------------------------------------------------- PCM recorder (~40 s ring) → 16 kHz WAV
const WORKLET = 'class G extends AudioWorkletProcessor{process(i){const c=i[0]&&i[0][0];if(c)this.port.postMessage(c.slice(0));return true}}registerProcessor("mc-grava",G)';
async function criarGravador(ac, fonte) {
  const pedacos = [];            // { t: performance.now() at the END of the chunk, d: Float32Array }
  try {
    await ac.audioWorklet.addModule(URL.createObjectURL(new Blob([WORKLET], { type: 'text/javascript' })));
    const no = new AudioWorkletNode(ac, 'mc-grava');
    const mudo = ac.createGain(); mudo.gain.value = 0;
    fonte.connect(no); no.connect(mudo); mudo.connect(ac.destination);
    no.port.onmessage = (e) => {
      pedacos.push({ t: performance.now(), d: e.data });
      const corte = performance.now() - 40000;
      while (pedacos.length && pedacos[0].t < corte) pedacos.shift();
    };
  } catch { return null; }
  const taxa = ac.sampleRate;
  return {
    // returns the audio between two instants (performance.now) as 16 kHz mono 16-bit WAV
    recortar(tIni, tFim) {
      const sel = pedacos.filter((p) => p.t >= tIni && p.t - (p.d.length / taxa) * 1000 <= tFim);
      const n = sel.reduce((s, p) => s + p.d.length, 0);
      if (n < taxa * 0.4) return null;
      const bruto = new Float32Array(n);
      let o = 0; for (const p of sel) { bruto.set(p.d, o); o += p.d.length; }
      const passo = taxa / 16000, m = Math.floor(n / passo);
      const pcm = new Int16Array(m);
      for (let i = 0; i < m; i++) {
        const a = Math.floor(i * passo), b = Math.min(n, Math.floor((i + 1) * passo));
        let s = 0; for (let k = a; k < b; k++) s += bruto[k];
        const v = Math.max(-1, Math.min(1, s / Math.max(1, b - a)));
        pcm[i] = v < 0 ? v * 0x8000 : v * 0x7fff;
      }
      const buf = new ArrayBuffer(44 + pcm.length * 2), dv = new DataView(buf);
      const txt = (o2, s2) => { for (let i = 0; i < s2.length; i++) dv.setUint8(o2 + i, s2.charCodeAt(i)); };
      txt(0, 'RIFF'); dv.setUint32(4, 36 + pcm.length * 2, true); txt(8, 'WAVE'); txt(12, 'fmt ');
      dv.setUint32(16, 16, true); dv.setUint16(20, 1, true); dv.setUint16(22, 1, true); dv.setUint32(24, 16000, true);
      dv.setUint32(28, 32000, true); dv.setUint16(32, 2, true); dv.setUint16(34, 16, true); txt(36, 'data'); dv.setUint32(40, pcm.length * 2, true);
      new Int16Array(buf, 44).set(pcm);
      return { blob: new Blob([buf], { type: 'audio/wav' }), duracao_s: +(m / 16000).toFixed(2) };
    },
  };
}

// A continuous recognizer that restarts on its own. onParcial(texto, meta) on every change; onFinal(texto, meta) on every sentence.
// meta: { t_ini, t_fim, alternativas, forcado }. If the browser takes too long to close the sentence (> 1.5 s without change), we close it ourselves.
export function criarOuvinte({ trilha = null, onParcial, onFinal, onEstado, onNivel }) {
  const O = { ligado: false, rec: null, fatal: false, medidor: null, gravador: null };

  async function medidor() {
    try {
      let stream = trilha ? new MediaStream([trilha]) : null;
      let proprio = false;
      if (!stream) {
        if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) return;
        stream = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true } });
        proprio = true;
      }
      if (!O.ligado) { if (proprio) stream.getTracks().forEach((t) => t.stop()); return; }
      const AC = window.AudioContext || window.webkitAudioContext;
      const ac = new AC();
      const fonte = ac.createMediaStreamSource(stream);
      const an = ac.createAnalyser(); an.fftSize = 512;
      fonte.connect(an);
      O.gravador = await criarGravador(ac, fonte);
      const buf = new Uint8Array(an.fftSize);
      let raf;
      const loop = () => {
        an.getByteTimeDomainData(buf);
        let s = 0; for (let i = 0; i < buf.length; i++) { const v = (buf[i] - 128) / 128; s += v * v; }
        if (onNivel) onNivel(Math.min(1, Math.sqrt(s / buf.length) * 4.2));
        raf = requestAnimationFrame(loop);
      };
      loop();
      O.medidor = { parar() { cancelAnimationFrame(raf); if (proprio) stream.getTracks().forEach((t) => t.stop()); ac.close().catch(() => {}); } };
    } catch { /* no meter and no recorder: keep going with recognition alone */ }
  }

  function novo() {
    const rec = new SR();
    rec.lang = 'en-US'; rec.continuous = true; rec.interimResults = true; rec.maxAlternatives = 3;
    const emitidos = new Set();
    let ignorarAte = 0, tIni = null, ultimaParcial = '', timer = null;
    const fechar = (texto, meta) => {
      clearTimeout(timer); timer = null;
      const t = texto.replace(/\s+/g, ' ').trim();
      if (t) onFinal(t, { t_ini: tIni || performance.now() - 2500, t_fim: performance.now(), ...meta });
      tIni = null; ultimaParcial = '';
    };
    rec.onstart = () => { if (O.rec === rec) onEstado('ouvindo'); };
    rec.onresult = (e) => {
      if (O.rec !== rec) return;
      let parcial = '';
      for (let i = Math.max(e.resultIndex, ignorarAte); i < e.results.length; i++) {
        const r = e.results[i];
        if (r.isFinal) {
          if (emitidos.has(i)) continue;
          emitidos.add(i);
          const alts = [];
          for (let k = 0; k < r.length; k++) alts.push({ t: r[k].transcript.trim(), c: +(r[k].confidence || 0).toFixed(3) });
          fechar(r[0].transcript, { alternativas: alts });
        } else parcial += r[0].transcript;
      }
      parcial = parcial.replace(/\s+/g, ' ').trim();
      if (parcial) {
        if (!tIni) tIni = performance.now();
        if (parcial !== ultimaParcial) {
          ultimaParcial = parcial;
          clearTimeout(timer);
          // safety net: the recognizer sometimes does not close the sentence; after 1.5 s idle, we close it ourselves
          timer = setTimeout(() => { if (O.rec === rec && ultimaParcial) { ignorarAte = e.results.length; fechar(ultimaParcial, { forcado: true }); } }, 1500);
        }
      }
      onParcial(parcial, { t_ini: tIni });
    };
    rec.onerror = (e) => {
      if (O.rec !== rec || e.error === 'no-speech' || e.error === 'aborted') return;
      O.fatal = true;
      onEstado('erro', mensagemErro(e.error));
      desligar(true);
    };
    rec.onend = () => {
      if (O.rec !== rec) return;
      if (ultimaParcial) fechar(ultimaParcial, { forcado: true });
      if (O.ligado && !O.fatal) {
        try { O.rec = novo(); trilha ? O.rec.start(trilha) : O.rec.start(); } catch { desligar(true); }
      }
    };
    return rec;
  }

  function ligar() {
    if (!SR) { onEstado('erro', 'This browser has no speech recognition (Firefox has none). Use Chrome or Edge — or a simulation.'); return false; }
    if (!window.isSecureContext) { onEstado('erro', 'The microphone only works on a secure connection (https).'); return false; }
    Object.assign(O, { ligado: true, fatal: false });
    try { O.rec = novo(); trilha ? O.rec.start(trilha) : O.rec.start(); } catch {
      O.fatal = true; onEstado('erro', 'Could not start speech recognition in this browser.'); desligar(true); return false;
    }
    medidor();
    return true;
  }

  function desligar(silencioso) {
    const rec = O.rec;
    O.ligado = false; O.rec = null;
    if (O.medidor) { O.medidor.parar(); O.medidor = null; }
    O.gravador = null;
    try { if (rec) rec.stop(); } catch { /* already stopped */ }
    if (onNivel) onNivel(0);
    onEstado('parado', silencioso ? null : 'Stopped listening.');
  }

  return {
    ligar, desligar,
    get ligado() { return O.ligado; },
    recortar(tIni, tFim) { return O.gravador ? O.gravador.recortar(tIni, tFim) : null; },
  };
}

// ---------------------------------------------------------------- ElevenLabs Scribe v2 Realtime
// Browser recognition drops whole utterances and gets English terms wrong. Measured with a meeting generated in
// ElevenLabs (149 s, 22 utterances, 67 terms, test/voz11): the app with the Chrome recognizer kept 43% of the terms and
// missed half the conversation; the real-time Scribe, with the context terms, caught all 22 utterances and ~97% of the terms,
// with the final text 0.6–1.3 s after the end of each utterance.
// The audio goes from the browser STRAIGHT to ElevenLabs (WebSocket), with a single-use token that your server issues
// (the key never reaches the browser). The listener has the same interface as criarOuvinte.
const WORKLET_16K = `class P extends AudioWorkletProcessor{constructor(){super();this.r=sampleRate/16000;this.a=0;this.s=0;this.n=0;this.b=new Int16Array(1600);this.i=0}
process(i){const c=i[0]&&i[0][0];if(!c)return true;for(let k=0;k<c.length;k++){this.s+=c[k];this.n++;this.a+=1;if(this.a>=this.r){this.a-=this.r;
const v=Math.max(-1,Math.min(1,this.s/this.n));this.s=0;this.n=0;this.b[this.i++]=v<0?v*32768:v*32767;
if(this.i===this.b.length){this.port.postMessage(this.b.buffer,[this.b.buffer]);this.b=new Int16Array(1600);this.i=0}}}return true}}registerProcessor("mc-16k",P)`;
const ERROS_SCRIBE = {
  quota_exceeded: 'The ElevenLabs transcription quota ran out.',
  auth_error: 'ElevenLabs refused the transcription session.',
  unaccepted_terms: 'The ElevenLabs account needs to accept the transcription terms.',
};
function paraBase64(buf) {
  const u = new Uint8Array(buf);
  let s = '';
  for (let i = 0; i < u.length; i += 0x8000) s += String.fromCharCode.apply(null, u.subarray(i, i + 0x8000));
  return btoa(s);
}
export function criarOuvinteScribe({ trilha = null, keyterms = [], sid, tokenUrl = '/api/stt-token', onParcial, onFinal, onEstado, onNivel }) {
  const O = { ligado: false, fatal: false, ws: null, ac: null, stream: null, proprio: false, raf: null, fila: [], tIni: null, ultima: '', tentativas: 0 };
  const termos = keyterms.map((t) => String(t).replace(/[^\p{L}\p{N} .\-]/gu, '').trim()).filter((t) => t.length >= 2 && t.length <= 20).slice(0, 50);

  function enviar(msg) {
    if (O.ws && O.ws.readyState === 1) O.ws.send(msg);
    else { O.fila.push(msg); if (O.fila.length > 60) O.fila.shift(); }     // keep up to ~6 s while connecting
  }
  async function conectar() {
    const r = await fetch(tokenUrl, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ sid }) });
    const j = await r.json().catch(() => ({}));
    if (!r.ok || !j.token) throw new Error((j.error && j.error.message) || 'Could not open the ElevenLabs transcript.');
    const q = new URLSearchParams([['model_id', 'scribe_v2_realtime'], ['audio_format', 'pcm_16000'], ['commit_strategy', 'vad'],
      ['vad_silence_threshold_secs', '0.7'], ['language_code', 'en'], ...termos.map((t) => ['keyterms', t]), ['token', j.token]]);
    const ws = new WebSocket('wss://api.elevenlabs.io/v1/speech-to-text/realtime?' + q);
    O.ws = ws;
    ws.onopen = () => { O.tentativas = 0; const f = O.fila; O.fila = []; for (const m of f) ws.send(m); };
    ws.onmessage = (m) => {
      let d; try { d = JSON.parse(m.data); } catch { return; }
      const tipo = d.message_type, texto = String(d.text || '').replace(/\s+/g, ' ').trim();
      if (tipo === 'session_started') onEstado('ouvindo');
      else if (tipo === 'partial_transcript') {
        if (!texto) return;
        if (!O.tIni) O.tIni = performance.now();
        if (texto !== O.ultima) { O.ultima = texto; onParcial(texto, { t_ini: O.tIni, scribe: true }); }
      } else if (tipo === 'committed_transcript') {
        const ini = O.tIni || performance.now() - 2500;
        O.tIni = null; O.ultima = '';
        if (texto) onFinal(texto, { t_ini: ini, t_fim: performance.now(), scribe: true });
      } else if (ERROS_SCRIBE[tipo]) { O.fatal = true; onEstado('erro', ERROS_SCRIBE[tipo]); desligar(true); }
    };
    ws.onclose = () => {
      if (O.ws !== ws || !O.ligado || O.fatal) return;
      // session closed by the server (maximum time, network): new token and keep going; the audio from the gap stays queued
      if (++O.tentativas > 5) { onEstado('erro', 'The ElevenLabs transcript dropped and did not come back.'); desligar(true); return; }
      setTimeout(() => { if (O.ligado) conectar().catch((e) => { onEstado('erro', e.message); desligar(true); }); }, 300 * O.tentativas);
    };
  }
  async function iniciarAudio() {
    let stream = trilha ? new MediaStream([trilha]) : null;
    if (!stream) {
      stream = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true } });
      O.proprio = true;
    }
    if (!O.ligado) { if (O.proprio) stream.getTracks().forEach((t) => t.stop()); return; }
    O.stream = stream;
    const AC = window.AudioContext || window.webkitAudioContext;
    const ac = new AC(); O.ac = ac;
    const fonte = ac.createMediaStreamSource(stream);
    await ac.audioWorklet.addModule(URL.createObjectURL(new Blob([WORKLET_16K], { type: 'text/javascript' })));
    const no = new AudioWorkletNode(ac, 'mc-16k');
    const mudo = ac.createGain(); mudo.gain.value = 0;
    fonte.connect(no); no.connect(mudo); mudo.connect(ac.destination);
    no.port.onmessage = (e) => enviar(JSON.stringify({ message_type: 'input_audio_chunk', audio_base_64: paraBase64(e.data), commit: false, sample_rate: 16000 }));
    if (onNivel) {
      const an = ac.createAnalyser(); an.fftSize = 512; fonte.connect(an);
      const buf = new Uint8Array(an.fftSize);
      const loop = () => {
        an.getByteTimeDomainData(buf);
        let s = 0; for (let i = 0; i < buf.length; i++) { const v = (buf[i] - 128) / 128; s += v * v; }
        onNivel(Math.min(1, Math.sqrt(s / buf.length) * 4.2));
        O.raf = requestAnimationFrame(loop);
      };
      loop();
    }
  }
  function ligar() {
    if (!window.isSecureContext) { onEstado('erro', 'The microphone only works on a secure connection (https).'); return false; }
    if (!window.WebSocket || !window.AudioWorkletNode) { onEstado('erro', 'This browser cannot send the audio to the transcript. Use Chrome or Edge.'); return false; }
    Object.assign(O, { ligado: true, fatal: false, fila: [], tentativas: 0 });
    // the audio starts being kept right away; the connection opens in parallel (~0.3 s) and receives whatever was queued
    iniciarAudio().catch((e) => { onEstado('erro', e && e.name === 'NotAllowedError' ? mensagemErro('not-allowed') : 'Could not open the microphone.'); desligar(true); });
    conectar().catch((e) => { onEstado('erro', e.message); desligar(true); });
    return true;
  }
  function desligar(silencioso) {
    const ws = O.ws;
    O.ligado = false; O.ws = null;
    if (O.raf) cancelAnimationFrame(O.raf);
    if (O.ac) O.ac.close().catch(() => {});
    if (O.proprio && O.stream) O.stream.getTracks().forEach((t) => t.stop());
    O.ac = null; O.stream = null;
    try { if (ws) ws.close(); } catch { /* already closed */ }
    if (onNivel) onNivel(0);
    onEstado('parado', silencioso ? null : 'Stopped listening.');
  }
  return { ligar, desligar, get ligado() { return O.ligado; }, recortar() { return null; }, scribe: true };
}

// Simulated meeting: partials word by word and a final at every utterance, like the real recognizer.
// After a question from the other person, "you" take a moment to answer (time to read the copilot).
export function simular(falas, { vel, onParcial, onFinal, onFim }) {
  let i = 0, w = 0, timer = null, parado = false, pausado = false;
  function passo() {
    if (parado || pausado) return;
    if (i >= falas.length) { if (onFim) onFim(); return; }
    const f = falas[i];
    const P = f.t.split(/\s+/);
    w++;
    if (w >= P.length) {
      onFinal(f.t, f, i);
      const prox = falas[i + 1];
      const espera = 850 + Math.random() * 250 + (prox && prox.q === 'v' && f.q === 'o' && /\?\s*$/.test(f.t) ? 2600 : prox && prox.q === 'v' && f.q === 'o' ? 1300 : 0);
      i++; w = 0;
      timer = setTimeout(passo, espera / vel());
      return;
    }
    onParcial(P.slice(0, w).join(' '), f, i, w, P.length);
    const ult = P[w - 1];
    const extra = /[,;:]$/.test(ult) ? 230 : /[.?!]$/.test(ult) ? 330 : 0;
    timer = setTimeout(passo, (175 + extra + Math.random() * 70) / vel());
  }
  timer = setTimeout(passo, 500);
  return {
    parar() { parado = true; clearTimeout(timer); },
    pausar() { if (!parado) { pausado = true; clearTimeout(timer); } },
    continuar() { if (parado || !pausado) return; pausado = false; timer = setTimeout(passo, 250); },
    get ativo() { return !parado && i < falas.length; },
    get pausado() { return pausado; },
  };
}

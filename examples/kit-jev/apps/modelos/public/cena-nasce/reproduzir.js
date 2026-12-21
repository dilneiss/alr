/**
 * Script player: pure module (no DOM, no fetch, no voice) to run in node and in the browser.
 *
 * It does NOT narrate and does NOT move by itself. There are two separate moments:
 *   1. `aoFrase` — only SHOWS the sentence on the teleprompter (the scene does not happen yet);
 *   2. `aoConsumir` — fires when the reading of that sentence is recognized; that is when the scene is born.
 * This way the story only happens after the reading, never before.
 */

const PALAVRAS_VAZIAS = new Set(['de', 'da', 'do', 'das', 'dos', 'a', 'o', 'as', 'os', 'e', 'que', 'com', 'para', 'na', 'no', 'um', 'uma', 'em', 'por', 'se', 'ao', 'mais', 'mas']);

const normalizar = (texto) => String(texto ?? '')
  .toLowerCase()
  .normalize('NFD')
  .replace(/[\u0300-\u036f]/g, '')
  .replace(/[^a-z0-9\s]/g, ' ')
  .replace(/\s+/g, ' ')
  .trim();

/** Words that count for recognition: no accents, 3+ letters, outside the empty list. */
export const palavrasChave = (texto) => normalizar(texto)
  .split(' ')
  .filter((p) => p.length >= 3 && !PALAVRAS_VAZIAS.has(p));

/** How many keywords from the target appeared in what was said (detailed). */
export function coberturaDetalhe(alvo, dito) {
  const quero = palavrasChave(alvo);
  if (!quero.length) return { quanto: 1, acertos: 0, total: 0 };
  const tem = new Set(palavrasChave(dito));
  const acertos = quero.filter((p) => tem.has(p)).length;
  return { quanto: acertos / quero.length, acertos, total: quero.length };
}

/** How much of the target already appeared in what was said (0..1). */
export function cobertura(alvo, dito) {
  return coberturaDetalhe(alvo, dito).quanto;
}

export function criarPlayer({
  roteiro,
  aoFrase = () => {},
  aoConsumir = () => {},
  aoFim = () => {},
  coberturaMinima = 0.6,
} = {}) {
  const frases = (roteiro?.frases || []).filter((f) => typeof f === 'string' && f.trim());
  const total = frases.length;
  let estado = 'idle';
  let indice = 0;
  let morto = false;
  const consumidas = new Set();
  let ditoAcumulado = '';

  const encerrar = () => {
    if (morto) return;
    estado = 'fim';
    aoFim();
  };

  // Emits the current sentence once; the stage advances it.
  const emitir = () => {
    if (morto) return;
    if (indice >= total) { encerrar(); return; }
    if (!consumidas.has(indice)) {
      consumidas.add(indice);
      aoFrase(frases[indice], indice);
    }
  };

  // the sentence is only "consumed" (becomes a scene) after its reading is recognized
  const avancar = () => {
    if (morto) return;
    aoConsumir(frases[indice], indice);
    if (morto) return;
    indice += 1;
    if (indice >= total) { encerrar(); return; }
    emitir();
  };

  const tocar = () => {
    if (morto || estado === 'tocando') return;
    if (estado === 'fim' || indice >= total) return;
    estado = 'tocando';
    emitir();
  };

  /** Truly shuts down: no callback touches the stage again. */
  const parar = () => { morto = true; estado = 'parado'; };

  /**
   * New text from the microphone. Only the current sentence can be completed by speech, once, and with
   * at least two matched keywords — repeating the old sentence does not bring the story back.
   */
  const receberFala = (texto) => {
    if (morto || estado === 'fim' || total === 0) return false;
    const pedaco = normalizar(texto);
    if (!pedaco) return false;
    ditoAcumulado = (ditoAcumulado + ' ' + pedaco).trim();
    const alvo = frases[indice] || '';
    const { quanto, acertos, total: quantasChave } = coberturaDetalhe(alvo, ditoAcumulado);
    if (acertos < Math.min(2, quantasChave)) return false;
    if (quanto < coberturaMinima) return false;
    ditoAcumulado = '';
    if (estado === 'idle') tocar();   // shows nothing until here: the first sentence enters the screen
    avancar();
    return true;
  };

  /** Restart listening: clears only the spoken text, keeps the script and the current sentence. */
  const zerarEscuta = () => { ditoAcumulado = ''; };

  const descrever = () => ({
    estado,
    indice,
    total,
    frase: frases[indice] || null,
  });

  return { tocar, receberFala, zerarEscuta, parar, estado: descrever, total, frases };
}

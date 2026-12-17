// Tron engine: arena, collisions, sensors (flood fill + territory) and the classic bot.
// Jev receives the sensors for each option (straight/left/right) and CHOOSES; nothing here decides for Jev,
// except the "classic bot" (opponent) and the honest fallback when Jev's decision arrives late.

export const W = 48, H = 32;
export const DIRS = [[0, -1], [1, 0], [0, 1], [-1, 0]]; // 0 norte (cima), 1 leste, 2 sul, 3 oeste
export const DIR_NOME = ['north (up)', 'east (right)', 'south (down)', 'west (left)'];
export const MOVES = { seguir_reto: 0, virar_esquerda: 3, virar_direita: 1 };
export const MOVE_IDS = Object.keys(MOVES);
const idx = (x, y) => y * W + x;
const dentro = (x, y) => x >= 0 && y >= 0 && x < W && y < H;

// ------------------------------------------------------------------ match
// Random starts (facing each other), never symmetric: with mirrored states, two Jevs would play mirrored.
export function largadas(rnd = Math.random) {
  const r = (a, b) => a + Math.floor(rnd() * (b - a + 1));
  for (;;) {
    const a = { x: r(7, 11), y: r(9, 22), dir: 1 }, b = { x: r(36, 40), y: r(9, 22), dir: 3 };
    const espelhoPonto = b.x === W - 1 - a.x && b.y === H - 1 - a.y;
    const espelhoLinha = b.x === W - 1 - a.x && b.y === a.y;
    if (!espelhoPonto && !espelhoLinha) return [a, b];
  }
}

export function novaArena(bikes, starts = largadas()) {
  const board = new Uint8Array(W * H);
  const B = bikes.map((b, i) => ({ ...b, i, x: starts[i].x, y: starts[i].y, dir: starts[i].dir, vivo: true, causa: null, crash: null, len: 1 }));
  for (const b of B) board[idx(b.x, b.y)] = b.i + 1;
  return { board, bikes: B, k: 0, fim: null };
}

export function destino(b, move) {
  const d = (b.dir + (MOVES[move] ?? 0)) % 4;
  return { d, x: b.x + DIRS[d][0], y: b.y + DIRS[d][1] };
}

// Applies a simultaneous step. moves[i] = 'seguir_reto' | 'virar_esquerda' | 'virar_direita'.
export function passo(A, moves) {
  A.k++;
  const vivos = A.bikes.filter((b) => b.vivo);
  const prox = new Map(vivos.map((b) => [b.i, destino(b, moves[b.i] || 'seguir_reto')]));
  const mortes = [];
  for (const b of vivos) {
    const n = prox.get(b.i);
    let causa = null;
    if (!dentro(n.x, n.y)) causa = 'parede';
    else if (A.board[idx(n.x, n.y)]) causa = A.board[idx(n.x, n.y)] === b.i + 1 ? 'proprio' : 'rastro';
    else if (vivos.some((o) => o !== b && prox.get(o.i).x === n.x && prox.get(o.i).y === n.y)) causa = 'frente';
    if (causa) mortes.push({ b, causa, n });
  }
  for (const m of mortes) { m.b.vivo = false; m.b.causa = m.causa; m.b.crash = { x: Math.max(0, Math.min(W - 1, m.n.x)), y: Math.max(0, Math.min(H - 1, m.n.y)) }; }
  for (const b of vivos) {
    if (!b.vivo) continue;
    const n = prox.get(b.i);
    b.dir = n.d; b.x = n.x; b.y = n.y; b.len++;
    A.board[idx(b.x, b.y)] = b.i + 1;
  }
  const restam = A.bikes.filter((b) => b.vivo);
  if (restam.length <= 1) A.fim = { vencedor: restam.length ? restam[0].i : null, k: A.k };
  return mortes.map((m) => ({ i: m.b.i, causa: m.causa }));
}

// ------------------------------------------------------------------ breadth-first search
const Q = new Int32Array(W * H);
function bfs(board, sx, sy, dist0, bloqueio = -1) {
  const dist = new Int16Array(W * H).fill(-1);
  let h = 0, t = 0;
  const s = idx(sx, sy);
  dist[s] = dist0; Q[t++] = s;
  while (h < t) {
    const c = Q[h++], x = c % W, y = (c / W) | 0, nd = dist[c] + 1;
    if (x > 0) { const v = c - 1; if (dist[v] < 0 && !board[v] && v !== bloqueio) { dist[v] = nd; Q[t++] = v; } }
    if (x < W - 1) { const v = c + 1; if (dist[v] < 0 && !board[v] && v !== bloqueio) { dist[v] = nd; Q[t++] = v; } }
    if (y > 0) { const v = c - W; if (dist[v] < 0 && !board[v] && v !== bloqueio) { dist[v] = nd; Q[t++] = v; } }
    if (y < H - 1) { const v = c + W; if (dist[v] < 0 && !board[v] && v !== bloqueio) { dist[v] = nd; Q[t++] = v; } }
  }
  return { dist, n: t };
}

// ------------------------------------------------------------------ sensors for one bike
export function sensores(A, bi) {
  const b = A.bikes[bi];
  const o = A.bikes.find((x) => x.i !== bi);
  const oVivo = o && o.vivo;
  const oProx = oVivo ? [0, 1, 3].map((t) => { const d = (o.dir + t) % 4; return [o.x + DIRS[d][0], o.y + DIRS[d][1]]; }).filter(([x, y]) => dentro(x, y) && !A.board[idx(x, y)]) : [];
  const opcoes = {};
  for (const id of MOVE_IDS) {
    const n = destino(b, id);
    if (!dentro(n.x, n.y) || A.board[idx(n.x, n.y)]) {
      const cel = dentro(n.x, n.y) ? A.board[idx(n.x, n.y)] : 0;
      opcoes[id] = { bate: true, motivo: !dentro(n.x, n.y) ? 'into the wall' : cel === b.i + 1 ? 'into its own trail' : 'into the opponent trail' };
      continue;
    }
    const c = idx(n.x, n.y);
    A.board[c] = 255; // ocupa a casa nova durante a análise
    const meu = bfs(A.board, n.x, n.y, 1);
    let reta = 0; { let x = n.x + DIRS[n.d][0], y = n.y + DIRS[n.d][1]; while (dentro(x, y) && !A.board[idx(x, y)]) { reta++; x += DIRS[n.d][0]; y += DIRS[n.d][1]; } }
    A.board[c] = 0;
    // space: empty cells reachable from the new cell (including itself)
    let espaco = 1, terr = 1, terrOp = 0, contato = false;
    const md = meu.dist;
    for (let v = 0; v < W * H; v++) if (md[v] > 1) espaco++;
    if (oVivo) {
      const op = bfs(A.board, o.x, o.y, 0, c).dist;
      for (let v = 0; v < W * H; v++) {
        if (v === c || A.board[v]) continue;
        const a = md[v], e = op[v];
        if (a > 0 && e > 0) { contato = true; if (a < e) terr++; else if (e < a) terrOp++; }
        else if (a > 0) terr++;
        else if (e > 0) terrOp++;
      }
    } else terr = espaco;
    opcoes[id] = {
      bate: false,
      risco_de_frente: oProx.some(([x, y]) => x === n.x && y === n.y),
      espaco, reta, territorio: terr, territorio_oponente: terrOp, separados: !contato,
    };
  }
  let oponente = null;
  if (o) {
    const f = DIRS[b.dir], l = DIRS[(b.dir + 3) % 4];
    const dx = o.x - b.x, dy = o.y - b.y;
    const rel = (o.dir - b.dir + 4) % 4;
    oponente = {
      vivo: oVivo,
      frente: dx * f[0] + dy * f[1],
      esquerda: dx * l[0] + dy * l[1],
      distancia: Math.abs(dx) + Math.abs(dy),
      direcao: ['the same direction as you', 'to your right', 'opposite your direction', 'to your left'][rel],
    };
  }
  return { opcoes, oponente };
}

// ------------------------------------------------------------------ classic bot (and fallback)
// Classic Tron heuristic: never crash, maximize reachable space, prefer going straight.
export function roboClassico(A, bi, s = sensores(A, bi)) {
  let best = 'seguir_reto', score = -Infinity;
  for (const id of MOVE_IDS) {
    const o = s.opcoes[id];
    const sc = o.bate ? -1e9 : o.espaco * 4 - (o.risco_de_frente ? 800 : 0) + (id === 'seguir_reto' ? 2 : 0);
    if (sc > score) { score = sc; best = id; }
  }
  return best;
}

// ------------------------------------------------------------------ isolated regions (early finish)
// If the bikes end up in regions that do not touch, the match is decided by each one's space.
export function espacoDaMoto(A, bi) {
  const b = A.bikes[bi];
  let melhor = 0;
  for (const [dx, dy] of DIRS) {
    const x = b.x + dx, y = b.y + dy;
    if (!dentro(x, y) || A.board[idx(x, y)]) continue;
    melhor = Math.max(melhor, bfs(A.board, x, y, 1).n);
  }
  return melhor;
}
export function isoladas(A) {
  const [a, b] = A.bikes;
  if (!a || !b || !a.vivo || !b.vivo) return false;
  const d = bfs(A.board, a.x, a.y, 0).dist;
  for (const [dx, dy] of DIRS) { const x = b.x + dx, y = b.y + dy; if (dentro(x, y) && d[idx(x, y)] > 0) return false; }
  return true;
}

// ------------------------------------------------------------------ what goes to Jev
function textoOponente(op, cor) {
  if (!op) return 'no opponent';
  if (!op.vivo) return `bike ${cor} already crashed`;
  const fr = op.frente === 0 ? 'level with you' : op.frente > 0 ? `${op.frente} cells ahead` : `${-op.frente} cells behind`;
  const lado = op.esquerda === 0 ? 'on the same line' : op.esquerda > 0 ? `${op.esquerda} to the left` : `${-op.esquerda} to the right`;
  return `bike ${cor}: ${fr} and ${lado} (distance ${op.distancia}), heading ${op.direcao}`;
}

// View for one bike: sensors for each option, already computed by code (Jev only compares and chooses).
export function visaoMoto(A, bi, s = sensores(A, bi)) {
  const b = A.bikes[bi];
  const o = A.bikes.find((x) => x.i !== bi);
  const livres = MOVE_IDS.filter((id) => !s.opcoes[id].bate);
  const maxEsp = Math.max(0, ...livres.map((id) => s.opcoes[id].espaco));
  const opcoes = {};
  for (const id of MOVE_IDS) {
    const x = s.opcoes[id];
    if (x.bate) { opcoes[id] = `CRASHES ${x.motivo} (defeat)`; continue; }
    opcoes[id] = {
      casa: x.risco_de_frente ? 'free, but the opponent may enter it at the same time: head-on crash risk' : 'free',
      espaco: x.espaco,
      beco: x.espaco < Math.min(60, maxEsp * 0.6),
      territorio: x.territorio,
      territorio_oponente: x.territorio_oponente,
      vantagem: x.territorio - x.territorio_oponente,
      livre_em_frente: x.reta,
    };
  }
  const separados = livres.length > 0 && livres.every((id) => s.opcoes[id].separados);
  return {
    voce: `bike ${b.cor} at column ${b.x + 1} of ${W} and row ${b.y + 1} of ${H}, heading ${DIR_NOME[b.dir]}`,
    oponente: textoOponente(s.oponente, o ? o.cor : ''),
    situacao: !o || !o.vivo ? 'alone in the arena' : separados ? 'separate regions: only space matters' : 'contesting the same region',
    opcoes,
  };
}

export const REGRAS = 'Tron 48×32: every bike leaves a trail; hitting the wall or any trail is defeat; two bikes in the same cell crash both. espaco = cells you can still reach; territorio = cells you reach before the opponent.';

export function perguntasMoto(cor, chave = '') {
  const s = chave ? `_${chave}` : '';
  return {
    [`movimento${s}`]: {
      type: 'choice',
      instructions: `You pilot bike ${cor}. Choose this step's move: never an option that CRASHES; avoid head-on crash risk and dead ends; prefer more space; with similar space, prefer more territory advantage (cut off the opponent).`,
      criteria: {
        seguir_reto: 'Go straight: keep the direction',
        virar_esquerda: 'Turn left',
        virar_direita: 'Turn right',
      },
    },
    [`modo${s}`]: {
      type: 'choice',
      instructions: `Which strategy describes bike ${cor}'s moment?`,
      criteria: {
        sobreviver: 'Survive: separate regions, tight space or dead ends nearby; the focus is not crashing',
        atacar: 'Attack: contesting the region, some option gives a clear territory advantage; cut off the opponent',
        fugir: 'Escape: opponent a few cells away or head-on crash risk; open distance',
      },
    },
  };
}

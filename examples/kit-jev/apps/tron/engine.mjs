// Tron engine: arena, collisions, sensors (flood fill + territory) and the classic bot.
// Jev receives the sensors for each option (straight/left/right) and CHOOSES; nothing here decides for Jev,
// except the "classic bot" (opponent) and the honest fallback when Jev's decision arrives late.

export const W = 48, H = 32;
export const DIRS = [[0, -1], [1, 0], [0, 1], [-1, 0]]; // 0 north (up), 1 east, 2 south, 3 west
export const DIR_NAME = ['north (up)', 'east (right)', 'south (down)', 'west (left)'];
export const MOVES = { straight: 0, turn_left: 3, turn_right: 1 };
export const MOVE_IDS = Object.keys(MOVES);
const idx = (x, y) => y * W + x;
const inside = (x, y) => x >= 0 && y >= 0 && x < W && y < H;

// ------------------------------------------------------------------ match
// Random starts (facing each other), never symmetric: with mirrored states, two Jevs would play mirrored.
export function startPositions(rnd = Math.random) {
  const r = (a, b) => a + Math.floor(rnd() * (b - a + 1));
  for (;;) {
    const a = { x: r(7, 11), y: r(9, 22), dir: 1 }, b = { x: r(36, 40), y: r(9, 22), dir: 3 };
    const mirrorPoint = b.x === W - 1 - a.x && b.y === H - 1 - a.y;
    const mirrorLine = b.x === W - 1 - a.x && b.y === a.y;
    if (!mirrorPoint && !mirrorLine) return [a, b];
  }
}

export function newArena(bikes, starts = startPositions()) {
  const board = new Uint8Array(W * H);
  const B = bikes.map((b, i) => ({ ...b, i, x: starts[i].x, y: starts[i].y, dir: starts[i].dir, alive: true, cause: null, crash: null, len: 1 }));
  for (const b of B) board[idx(b.x, b.y)] = b.i + 1;
  return { board, bikes: B, k: 0, over: null };
}

export function destination(b, move) {
  const d = (b.dir + (MOVES[move] ?? 0)) % 4;
  return { d, x: b.x + DIRS[d][0], y: b.y + DIRS[d][1] };
}

// Applies a simultaneous step. moves[i] = 'straight' | 'turn_left' | 'turn_right'.
export function step(A, moves) {
  A.k++;
  const aliveBikes = A.bikes.filter((b) => b.alive);
  const nextPositions = new Map(aliveBikes.map((b) => [b.i, destination(b, moves[b.i] || 'straight')]));
  const deaths = [];
  for (const b of aliveBikes) {
    const n = nextPositions.get(b.i);
    let cause = null;
    if (!inside(n.x, n.y)) cause = 'wall';
    else if (A.board[idx(n.x, n.y)]) cause = A.board[idx(n.x, n.y)] === b.i + 1 ? 'own_trail' : 'trail';
    else if (aliveBikes.some((o) => o !== b && nextPositions.get(o.i).x === n.x && nextPositions.get(o.i).y === n.y)) cause = 'ahead';
    if (cause) deaths.push({ b, cause, n });
  }
  for (const m of deaths) { m.b.alive = false; m.b.cause = m.cause; m.b.crash = { x: Math.max(0, Math.min(W - 1, m.n.x)), y: Math.max(0, Math.min(H - 1, m.n.y)) }; }
  for (const b of aliveBikes) {
    if (!b.alive) continue;
    const n = nextPositions.get(b.i);
    b.dir = n.d; b.x = n.x; b.y = n.y; b.len++;
    A.board[idx(b.x, b.y)] = b.i + 1;
  }
  const remaining = A.bikes.filter((b) => b.alive);
  if (remaining.length <= 1) A.over = { winner: remaining.length ? remaining[0].i : null, k: A.k };
  return deaths.map((m) => ({ i: m.b.i, cause: m.cause }));
}

// ------------------------------------------------------------------ breadth-first search
const Q = new Int32Array(W * H);
function bfs(board, sx, sy, dist0, blocked = -1) {
  const dist = new Int16Array(W * H).fill(-1);
  let h = 0, t = 0;
  const s = idx(sx, sy);
  dist[s] = dist0; Q[t++] = s;
  while (h < t) {
    const c = Q[h++], x = c % W, y = (c / W) | 0, nd = dist[c] + 1;
    if (x > 0) { const v = c - 1; if (dist[v] < 0 && !board[v] && v !== blocked) { dist[v] = nd; Q[t++] = v; } }
    if (x < W - 1) { const v = c + 1; if (dist[v] < 0 && !board[v] && v !== blocked) { dist[v] = nd; Q[t++] = v; } }
    if (y > 0) { const v = c - W; if (dist[v] < 0 && !board[v] && v !== blocked) { dist[v] = nd; Q[t++] = v; } }
    if (y < H - 1) { const v = c + W; if (dist[v] < 0 && !board[v] && v !== blocked) { dist[v] = nd; Q[t++] = v; } }
  }
  return { dist, n: t };
}

// ------------------------------------------------------------------ sensors for one bike
export function sensors(A, bi) {
  const b = A.bikes[bi];
  const o = A.bikes.find((x) => x.i !== bi);
  const opponentAlive = o && o.alive;
  const opponentNext = opponentAlive ? [0, 1, 3].map((t) => { const d = (o.dir + t) % 4; return [o.x + DIRS[d][0], o.y + DIRS[d][1]]; }).filter(([x, y]) => inside(x, y) && !A.board[idx(x, y)]) : [];
  const options = {};
  for (const id of MOVE_IDS) {
    const n = destination(b, id);
    if (!inside(n.x, n.y) || A.board[idx(n.x, n.y)]) {
      const cell = inside(n.x, n.y) ? A.board[idx(n.x, n.y)] : 0;
      options[id] = { crashes: true, reason: !inside(n.x, n.y) ? 'into the wall' : cell === b.i + 1 ? 'into its own trail' : 'into the opponent trail' };
      continue;
    }
    const c = idx(n.x, n.y);
    A.board[c] = 255; // occupies the new cell during analysis
    const mine = bfs(A.board, n.x, n.y, 1);
    let straightLine = 0; { let x = n.x + DIRS[n.d][0], y = n.y + DIRS[n.d][1]; while (inside(x, y) && !A.board[idx(x, y)]) { straightLine++; x += DIRS[n.d][0]; y += DIRS[n.d][1]; } }
    A.board[c] = 0;
    // space: empty cells reachable from the new cell (including itself)
    let space = 1, territory = 1, opponentTerritory = 0, contact = false;
    const md = mine.dist;
    for (let v = 0; v < W * H; v++) if (md[v] > 1) space++;
    if (opponentAlive) {
      const op = bfs(A.board, o.x, o.y, 0, c).dist;
      for (let v = 0; v < W * H; v++) {
        if (v === c || A.board[v]) continue;
        const a = md[v], e = op[v];
        if (a > 0 && e > 0) { contact = true; if (a < e) territory++; else if (e < a) opponentTerritory++; }
        else if (a > 0) territory++;
        else if (e > 0) opponentTerritory++;
      }
    } else territory = space;
    options[id] = {
      crashes: false,
      head_on_risk: opponentNext.some(([x, y]) => x === n.x && y === n.y),
      space, straightLine, territory: territory, opponent_territory: opponentTerritory, separate: !contact,
    };
  }
  let opponent = null;
  if (o) {
    const f = DIRS[b.dir], l = DIRS[(b.dir + 3) % 4];
    const dx = o.x - b.x, dy = o.y - b.y;
    const rel = (o.dir - b.dir + 4) % 4;
    opponent = {
      alive: opponentAlive,
      ahead: dx * f[0] + dy * f[1],
      left: dx * l[0] + dy * l[1],
      distance: Math.abs(dx) + Math.abs(dy),
      direction: ['the same direction as you', 'to your right', 'opposite your direction', 'to your left'][rel],
    };
  }
  return { options, opponent };
}

// ------------------------------------------------------------------ classic bot (and fallback)
// Classic Tron heuristic: never crash, maximize reachable space, prefer going straight.
export function classicBot(A, bi, s = sensors(A, bi)) {
  let best = 'straight', score = -Infinity;
  for (const id of MOVE_IDS) {
    const o = s.options[id];
    const sc = o.crashes ? -1e9 : o.space * 4 - (o.head_on_risk ? 800 : 0) + (id === 'straight' ? 2 : 0);
    if (sc > score) { score = sc; best = id; }
  }
  return best;
}

// ------------------------------------------------------------------ isolated regions (early finish)
// If the bikes end up in regions that do not touch, the match is decided by each one's space.
export function bikeSpace(A, bi) {
  const b = A.bikes[bi];
  let best = 0;
  for (const [dx, dy] of DIRS) {
    const x = b.x + dx, y = b.y + dy;
    if (!inside(x, y) || A.board[idx(x, y)]) continue;
    best = Math.max(best, bfs(A.board, x, y, 1).n);
  }
  return best;
}
export function isolated(A) {
  const [a, b] = A.bikes;
  if (!a || !b || !a.alive || !b.alive) return false;
  const d = bfs(A.board, a.x, a.y, 0).dist;
  for (const [dx, dy] of DIRS) { const x = b.x + dx, y = b.y + dy; if (inside(x, y) && d[idx(x, y)] > 0) return false; }
  return true;
}

// ------------------------------------------------------------------ what goes to Jev
function opponentText(op, color) {
  if (!op) return 'no opponent';
  if (!op.alive) return `bike ${color} already crashed`;
  const aheadText = op.ahead === 0 ? 'level with you' : op.ahead > 0 ? `${op.ahead} cells ahead` : `${-op.ahead} cells behind`;
  const side = op.left === 0 ? 'on the same line' : op.left > 0 ? `${op.left} to the left` : `${-op.left} to the right`;
  return `bike ${color}: ${aheadText} and ${side} (distance ${op.distance}), heading ${op.direction}`;
}

// View for one bike: sensors for each option, already computed by code (Jev only compares and chooses).
export function bikeView(A, bi, s = sensors(A, bi)) {
  const b = A.bikes[bi];
  const o = A.bikes.find((x) => x.i !== bi);
  const freeMoves = MOVE_IDS.filter((id) => !s.options[id].crashes);
  const maxSpace = Math.max(0, ...freeMoves.map((id) => s.options[id].space));
  const options = {};
  for (const id of MOVE_IDS) {
    const x = s.options[id];
    if (x.crashes) { options[id] = `CRASHES ${x.reason} (defeat)`; continue; }
    options[id] = {
      cell: x.head_on_risk ? 'free, but the opponent may enter it at the same time: head-on crash risk' : 'free',
      space: x.space,
      deadEnd: x.space < Math.min(60, maxSpace * 0.6),
      territory: x.territory,
      opponent_territory: x.opponent_territory,
      advantage: x.territory - x.opponent_territory,
      clear_ahead: x.straightLine,
    };
  }
  const separate = freeMoves.length > 0 && freeMoves.every((id) => s.options[id].separate);
  return {
    you: `bike ${b.color} at column ${b.x + 1} of ${W} and row ${b.y + 1} of ${H}, heading ${DIR_NAME[b.dir]}`,
    opponent: opponentText(s.opponent, o ? o.color : ''),
    situation: !o || !o.alive ? 'alone in the arena' : separate ? 'separate regions: only space matters' : 'contesting the same region',
    options,
  };
}

export const RULES = 'Tron 48×32: every bike leaves a trail; hitting the wall or any trail is defeat; two bikes in the same cell crash both. space = cells you can still reach; territory = cells you reach before the opponent.';

export function bikeQuestions(color, key = '') {
  const s = key ? `_${key}` : '';
  return {
    [`movement${s}`]: {
      type: 'choice',
      instructions: `You pilot bike ${color}. Choose this step's move: never an option that CRASHES; avoid head-on crash risk and dead ends; prefer more space; with similar space, prefer more territory advantage (cut off the opponent).`,
      criteria: {
        straight: 'Go straight: keep the direction',
        turn_left: 'Turn left',
        turn_right: 'Turn right',
      },
    },
    [`mode${s}`]: {
      type: 'choice',
      instructions: `Which strategy describes bike ${color}'s moment?`,
      criteria: {
        survive: 'Survive: separate regions, tight space or dead ends nearby; the focus is not crashing',
        attack: 'Attack: contesting the region, some option gives a clear territory advantage; cut off the opponent',
        escape: 'Escape: opponent a few cells away or head-on crash risk; open distance',
      },
    },
  };
}

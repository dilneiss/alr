// Catalog of the 100 apps (catalogo/catalogo.json): search, selection by number, id, or category, and memory estimate.
import path from 'node:path';
import { RAIZ, lerJson, ErroKit } from './util.mjs';

const CAT = lerJson(path.join(RAIZ, 'catalogo', 'catalogo.json'), null);
if (!CAT) throw new ErroKit('missing_catalog', 'catalogo/catalogo.json not found: the kit folder is incomplete.');

export const APPS = CAT.apps;
export const CATEGORIAS = CAT.categorias;
const POR_ID = new Map(APPS.map((a) => [a.id, a]));

// Memory the base always uses (Caddy, login, gateway, hub) plus the server that hosts the models
export const RAM_BASE_MB = CAT.ram.base_mb;
export const RAM_MODELOS_MB = CAT.ram.modelos_mb;

export const porId = (id) => POR_ID.get(id) || null;
const semAcento = (s) => String(s || '').toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '');

export function buscar(texto) {
  const q = semAcento(texto).split(/\s+/).filter(Boolean);
  if (!q.length) return APPS;
  return APPS.filter((a) => {
    const alvo = semAcento([a.id, a.titulo, a.resumo, a.categoria_nome, (a.marcas || []).join(' '), a.motor || '', a.entrada || ''].join(' '));
    return q.every((p) => alvo.includes(p));
  });
}

// Accepts: all · works · models · light · category:<id> · 7 · 18-27 · ids (separated by spaces or commas)
export function resolverSelecao(termos) {
  const ids = new Set(), unknown = [];
  for (const bruto of termos.flatMap((t) => String(t).split(',')).map((t) => t.trim()).filter(Boolean)) {
    const t = semAcento(bruto);
    if (t === 'all' || t === 'everything') APPS.forEach((a) => ids.add(a.id));
    else if (t === 'works' || t === 'full' || t === 'big') APPS.filter((a) => a.tipo === 'obra').forEach((a) => ids.add(a.id));
    else if (t === 'models') APPS.filter((a) => a.tipo === 'modelo').forEach((a) => ids.add(a.id));
    else if (t === 'light') APPS.filter((a) => !a.pesado).forEach((a) => ids.add(a.id));
    else if (t.startsWith('category:')) {
      const c = t.slice(9);
      const achou = APPS.filter((a) => a.categoria === c);
      if (!achou.length) unknown.push(bruto); else achou.forEach((a) => ids.add(a.id));
    } else if (/^\d+-\d+$/.test(t)) {
      const [a, b] = t.split('-').map(Number);
      for (let n = Math.min(a, b); n <= Math.max(a, b); n++) { const x = APPS.find((y) => y.n === n); if (x) ids.add(x.id); }
    } else if (/^\d+$/.test(t)) {
      const x = APPS.find((y) => y.n === +t); if (x) ids.add(x.id); else unknown.push(bruto);
    } else if (POR_ID.has(t)) ids.add(t);
    else unknown.push(bruto);
  }
  return { ids: APPS.filter((a) => ids.has(a.id)).map((a) => a.id), unknown };
}

export function estimarRam(ids, { stt = false } = {}) {
  const lista = ids.map(porId).filter(Boolean);
  let mb = RAM_BASE_MB;
  if (lista.some((a) => a.tipo === 'modelo')) mb += RAM_MODELOS_MB;
  for (const a of lista) if (a.tipo === 'obra') mb += a.ram_mb;
  if (stt && ids.includes('cluely')) mb += 700;
  return mb;
}

// Hostinger VPS plans (memory in MB) and the minimum the kit accepts for the selection
export const PLANOS = [
  { name: 'KVM 1', ram_mb: 4096 }, { name: 'KVM 2', ram_mb: 8192 }, { name: 'KVM 4', ram_mb: 16384 }, { name: 'KVM 8', ram_mb: 32768 },
];
export function planoMinimo(mbUsados) {
  // headroom: the system, Docker, and build spikes use the rest
  return PLANOS.find((p) => mbUsados <= p.ram_mb * 0.7) || PLANOS[PLANOS.length - 1];
}

export function linhaApp(a) {
  const extras = [a.pesado ? 'heavy' : '', a.entrada ? { voz: 'voice', camera: 'camera', jogo: 'game' }[a.entrada] || a.entrada : '', ...(a.precisa || [])].filter(Boolean);
  return `${String(a.n).padStart(3)}  ${a.emoji} ${a.titulo} (${a.id})${extras.length ? ` [${extras.join(', ')}]` : ''}`;
}

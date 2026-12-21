// Jev Models — one server for all model apps (jev.<your domain>/m/<id>/).
// Each app is one file public/<id>/app.config.mjs; the engine (public/_motor/) builds the screen and this server
// builds the questions from the model and calls Jev through the gateway (the key stays only in the gateway).
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { createApp, callJev, HttpError } from '../../shared/server/kit.mjs';
import { montar, conferirModelo, ErroEntrada } from './lib/decidir.mjs';

const DIR = path.dirname(fileURLToPath(import.meta.url));
let NUMEROS = {};   // each model's number in the kit catalog (numeros.json)
try { NUMEROS = JSON.parse(fs.readFileSync(path.join(DIR, 'numeros.json'), 'utf8')); } catch { /* no numbers: the hub numbers them */ }
const PUB = path.join(DIR, 'public');
const app = createApp({ name: 'modelos', publicDir: new URL('./public/', import.meta.url), maxBody: 120_000 });

// ---------- loads and checks the models (reloads when the file changes: create and edit without restarting) ----------
const modelos = new Map();
const problemas = {};
const versao = {};
async function carregar(id) {
  const arq = path.join(PUB, id, 'app.config.mjs');
  let st; try { st = fs.statSync(arq); } catch { modelos.delete(id); delete problemas[id]; return null; }
  if (versao[id] === st.mtimeMs && modelos.has(id)) return modelos.get(id);
  versao[id] = st.mtimeMs;
  try {
    const spec = (await import(pathToFileURL(arq).href + '?v=' + st.mtimeMs)).default;
    const p = conferirModelo(spec);
    if (spec.id !== id) p.push(`id "${spec.id}" differs from folder "${id}"`);
    if (p.length) problemas[id] = p; else delete problemas[id];
    modelos.set(id, spec);
    return spec;
  } catch (e) {
    problemas[id] = ['did not load: ' + e.message]; modelos.delete(id);
    return null;
  }
}
async function carregarTodos() {
  const ids = fs.readdirSync(PUB).filter((d) => !d.startsWith('_') && fs.existsSync(path.join(PUB, d, 'app.config.mjs')));
  for (const id of ids) await carregar(id);
  for (const id of [...modelos.keys()]) if (!ids.includes(id)) modelos.delete(id);
}
await carregarTodos();
console.log(`[models] ${modelos.size} models loaded` + (Object.keys(problemas).length ? `; with problems: ${Object.keys(problemas).join(', ')}` : ''));
for (const [id, p] of Object.entries(problemas)) console.log(`  · ${id}: ${p.join(' | ')}`);

function resumo(spec) {
  return {
    id: spec.id, titulo: spec.titulo, emoji: spec.emoji, categoria: spec.categoria, resumo: spec.resumo,
    descricao: spec.descricao, marcas: spec.marcas || [], motor: spec.motor, acento: spec.tema && spec.tema.acento,
    ordem: spec.ordem ?? 999, n: NUMEROS[spec.id] || null, origem: spec.origem || null, entrada: (spec.palco && spec.palco.entrada) || null,
  };
}

app.get('/catalogo.json', async () => (await carregarTodos(), {
  ok: true, total: modelos.size,
  apps: [...modelos.values()].filter((s) => !problemas[s.id]).map(resumo).sort((a, b) => (a.ordem - b.ordem) || a.titulo.localeCompare(b.titulo, 'pt-BR')),
}));
app.get('/_problemas.json', async () => (await carregarTodos(), { ok: true, problemas }));

// /<id> without trailing slash: redirects to /<id>/ (relative address, works behind Caddy's /m/)
app.get(/^\/(?<id>[a-z0-9-]+)$/, async ({ params, res }) => {
  if (!(await carregar(params.id))) throw new HttpError(404, 'App not found');
  res.writeHead(301, { Location: `${params.id}/` }); res.end();
});

app.post('/:id/api/decide', async ({ params, body, ip }) => {
  const spec = await carregar(params.id);
  if (!spec) throw new HttpError(404, 'App not found');
  if (problemas[params.id]) throw new HttpError(503, 'This app is still being built.');
  let m;
  try { m = montar(spec, body || {}); }
  catch (e) { if (e instanceof ErroEntrada) throw new HttpError(400, e.message, 'bad_request'); throw e; }
  const r = await callJev({ app: 'm-' + spec.id, ip, state: m.state, questions: m.questions, cache: !!spec.cache });
  return { ok: true, ...m.ler(r.answers), latencia_ms: r.latency_ms, custo: r.cost, _jev: r.debug };
}, { rate: 120 });

app.start(+(process.env.PORT || 4120));

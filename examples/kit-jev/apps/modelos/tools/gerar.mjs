// Generates public/<id>/index.html for every model and checks all app.config.mjs files.
// Usage: node apps/modelos/tools/gerar.mjs        (exits with code 1 if any model has a problem)
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { conferirModelo } from '../lib/decidir.mjs';

const RAIZ = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const PUB = path.join(RAIZ, 'public');

export const CATEGORIAS = {
  'ao-vivo': 'Live: talk, show your face, play',
  imediata: 'Instant AI: the screen reacts while you use it',
  atendimento: 'Support and inbox',
  confianca: 'Trust and safety',
  vendas: 'Sales, marketing and creators',
  dados: 'Data and back office',
  construtores: 'For people building with AI',
  voz: 'Voice and real time',
  educacao: 'Education',
  radares: 'Radars and alerts',
  juridico: 'Legal and public sector',
  'casa-jogos': 'Home and games',
};

const esc = (s) => String(s ?? '').replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
export const favicon = (emoji) => `data:image/svg+xml,${encodeURIComponent(`<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 100'><text y='.9em' font-size='88'>${emoji || '⚡'}</text></svg>`)}`;

export function paginaApp(spec, { motor = '../_motor/', hosted = true } = {}) {
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${esc(spec.titulo)} · Jev</title>
<meta name="description" content="${esc(spec.resumo)}">
<meta name="theme-color" content="${spec.tema && spec.tema.modo === 'claro' ? '#f5f3ee' : '#0a0b10'}">
<link rel="icon" href="${favicon(spec.emoji)}">
<link rel="preload" href="${motor}fontes/onest-wght.woff2" as="font" type="font/woff2" crossorigin>
<link rel="stylesheet" href="${motor}motor.css">
${hosted ? '<script>window.MJ_HOSTED = true; window.MJ_KIT = true;</script>\n' : ''}</head>
<body>
<noscript>This app needs JavaScript.</noscript>
<script type="module">
  import { iniciar } from '${motor}motor.js';
  import spec from './app.config.mjs';
  iniciar(spec);
</script>
</body>
</html>
`;
}

export async function carregarTodos() {
  const ids = fs.readdirSync(PUB).filter((d) => !d.startsWith('_') && fs.existsSync(path.join(PUB, d, 'app.config.mjs'))).sort();
  const out = [];
  for (const id of ids) {
    const arq = path.join(PUB, id, 'app.config.mjs');
    let spec = null, problemas = [];
    try {
      spec = (await import(pathToFileURL(arq).href + '?t=' + fs.statSync(arq).mtimeMs)).default;
      problemas = conferirModelo(spec);
      if (spec.id !== id) problemas.push(`id "${spec.id}" does not match folder "${id}"`);
      if (!CATEGORIAS[spec.categoria]) problemas.push(`unknown category: ${spec.categoria}`);
    } catch (e) { problemas = ['failed to load: ' + e.message]; }
    out.push({ id, spec, problemas });
  }
  return out;
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const so = (() => { const i = process.argv.indexOf('--so'); return i > 0 ? process.argv[i + 1].split(',') : null; })();
  const todos = (await carregarTodos()).filter((x) => !so || so.includes(x.id));
  let ruins = 0;
  for (const { id, spec, problemas } of todos) {
    if (spec) fs.writeFileSync(path.join(PUB, id, 'index.html'), paginaApp(spec));
    if (problemas.length) { ruins++; console.log(`✗ ${id}: ${problemas.join(' | ')}`); }
  }
  const porCat = {};
  for (const { spec } of todos) if (spec) porCat[spec.categoria] = (porCat[spec.categoria] || 0) + 1;
  console.log(`${todos.length} models, ${todos.length - ruins} ok, ${ruins} with problems`);
  console.log(Object.entries(porCat).map(([k, v]) => `${k}: ${v}`).join(' · '));
  process.exit(ruins ? 1 : 0);
}

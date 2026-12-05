import { readFileSync, writeFileSync } from 'node:fs';

const src = readFileSync('crates/alr-cli/src/playground_server.rs', 'utf8');
const start = src.lastIndexOf('r#####"<!DOCTYPE html>');
const html = src.slice(start, src.indexOf('"#####', start));
const dict = JSON.parse(readFileSync('static/alr-i18n-en.json', 'utf8'));
const norm = (s) => s.replace(/\s+/g, ' ').trim();

const found = new Map();
const push = (value, where) => {
  const v = norm(value);
  if (!v || v.length < 2) return;
  if (Object.prototype.hasOwnProperty.call(dict, v)) return;
  if (!/[A-Za-zÀ-ÿ]/.test(v)) return;
  if (!found.has(v)) found.set(v, where);
};

// Keyed preset metadata rendered into the DOM by the decision view.
const KEYED = /(\w+):\s*(["'])((?:\\.|(?!\2)[^\\\n])*)\2/g;
for (const m of html.matchAll(KEYED)) {
  const key = m[1];
  if (!['name', 'description', 'summary', 'detail', 'metric', 'action_text', 'explanation'].includes(key)) continue;
  push(m[3].replace(/\\n/g, ' ').replace(/\\(['"])/g, '$1'), key);
}

// Prose inside template literals rendered by the decision view.
for (const m of html.matchAll(/`([^`]{3,600})`/g)) {
  const block = m[1];
  if (!/(Pontua|Confian|Nível|RESPOSTA|Sim |Não|Escolheu|Racioc|Cadeia|Conex|Presets|Calibrad|despacho|Rotear)/i.test(block)) continue;
  for (const line of block.split('\n')) {
    const stripped = line.replace(/\$\{[^}]*\}/g, ' ').trim();
    if (!stripped || /[<>{}]/.test(stripped)) continue;
    push(stripped, 'template');
  }
}

const sorted = Object.fromEntries([...found.entries()].sort((a, b) => a[0].localeCompare(b[0], 'pt')));
writeFileSync('/tmp/keys.json', JSON.stringify(Object.keys(sorted), null, 2));
console.log(`KEYS ${Object.keys(sorted).length}`);
console.log(Object.keys(sorted).join('\n'));

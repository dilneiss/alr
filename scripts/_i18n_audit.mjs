import { readFileSync } from 'node:fs';

const src = readFileSync('crates/alr-cli/src/playground_server.rs', 'utf8');
const dict = JSON.parse(readFileSync('static/alr-i18n-en.json', 'utf8'));
const start = src.lastIndexOf('r#####"<!DOCTYPE html>');
const end = src.indexOf('"#####', start);
const html = src.slice(start + 7, end);
if (html.length < 100000) throw new Error(`bad slice ${html.length}`);

const norm = (s) => s.replace(/\s+/g, ' ').trim();
const ACCENT = /[áàâãéêíóôõúüçÁÀÂÃÉÊÍÓÔÕÚÜÇ]/;
const PT_WORDS =
  /\b(de|da|do|das|dos|para|com|uma|um|os|as|que|não|sem|em|no|na|nos|nas|por|seu|sua|é|ou|ao|aos|tem|está|estão|ser|mais|como|quando|então|isso|este|esta|pelo|pela|se|nível|conta|pronto|urgente|dados|não|ação|ações|cada|todo|toda|entre|sobre|também|já|nós|você|qual|quais|quantos|abaixo|acima|após|antes|durante)\b/i;

const htmlStartLine = src.slice(0, start + 7).split('\n').length;
const lineOf = (pos) => htmlStartLine + (html.slice(0, pos).match(/\n/g) || []).length;
const MIN_LINE = Number(process.env.MIN_LINE || 0);
const MAX_LINE = Number(process.env.MAX_LINE || 1e9);

const candidates = new Map();
function add(raw, pos) {
  const line = lineOf(pos || 0);
  if (line < MIN_LINE || line > MAX_LINE) return;
  const value = norm(raw);
  if (!value || value.length < 2) return;
  if (!/[A-Za-zÀ-ÿ]/.test(value)) return;
  if (Object.prototype.hasOwnProperty.call(dict, value)) return;
  if (!ACCENT.test(value) && !PT_WORDS.test(value)) return;
  if (/^(https?:|\/|\.|#|\d+$)/.test(value)) return;
  if (/^[\d\s.,%$×•·–—-]+$/.test(value)) return;
  candidates.set(value, (candidates.get(value) || 0) + 1);
}

// text nodes in markup
for (const m of html.matchAll(/>([^<>{}]{3,200})</g)) add(m[1], m.index);
// quoted JS strings
for (const m of html.matchAll(/(['"])((?:\\.|(?!\1)[^\\\n]){3,240})\1/g)) {
  const raw = m[2].replace(/\\n/g, ' ').replace(/\\(['"])/g, '$1');
  if (/[<>{}]/.test(raw)) continue;
  add(raw, m.index);
}
// template-literal prose lines
for (const m of html.matchAll(/`([^`]{3,400})`/g)) {
  for (const line of m[1].split(/\n/)) {
    const stripped = line.replace(/\$\{[^}]*\}/g, ' ').trim();
    if (stripped.length > 2) add(stripped, m.index);
  }
}

const out = [...candidates.keys()].sort((a, b) => a.localeCompare(b, 'pt'));
console.log(out.join('\n'));
console.log(`\nMISSING ${out.length} / dict=${Object.keys(dict).length}`);

import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';

const ROOT = process.cwd();
const ACC = /[áàâãéêíóôõúüçÁÀÂÃÉÊÍÓÔÕÚÜÇ]/u;
const out = [];

function scan(full) {
  if (!/\.(m?js|json|html|css|md|txt)$/.test(full)) return;
  let text;
  try { text = readFileSync(full, 'utf8'); } catch { return; }
  text.split(/\r?\n/).forEach((line, i) => {
    if (ACC.test(line)) out.push(`${relative(ROOT, full).replace(/\\/g, '/')}:${i + 1}: ${line.trim().slice(0, 220)}`);
  });
}

function walk(dir) {
  if (!statSync(dir).isDirectory()) { scan(dir); return; }
  for (const entry of readdirSync(dir)) {
    if (entry === 'node_modules' || entry === 'fonts') continue;
    const full = join(dir, entry);
    if (statSync(full).isDirectory()) walk(full);
    else scan(full);
  }
}

for (const d of process.argv.slice(2)) walk(join(ROOT, d));
console.log(out.join('\n'));
console.log(`\nLINES ${out.length}`);

import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';

const ROOT = process.cwd();
const SKIP = new Set(['node_modules', '.git', 'target', 'dist', 'build', '.venv-gpu', 'artifacts', 'candidates', 'data']);
const ACC = /[áàâãéêíóôõúüçÁÀÂÃÉÊÍÓÔÕÚÜÇ]/u;

/** @type {{file: string, lines: number, chars: number}[]} */
const hits = [];

function walk(dir) {
  for (const entry of readdirSync(dir)) {
    if (SKIP.has(entry)) continue;
    const full = join(dir, entry);
    const st = statSync(full);
    if (st.isDirectory()) { walk(full); continue; }
    if (!/\.(m?js|cjs|ts|json|md|html|css|rs|toml|yml|yaml|txt|py|sh)$/.test(entry)) continue;
    let text;
    try { text = readFileSync(full, 'utf8'); } catch { continue; }
    if (!ACC.test(text)) continue;
    let lines = 0; let chars = 0;
    for (const line of text.split(/\r?\n/)) {
      const m = line.match(new RegExp(ACC.source, 'gu'));
      if (m) { lines += 1; chars += m.length; }
    }
    hits.push({ file: relative(ROOT, full).replace(/\\/g, '/'), lines, chars });
  }
}

walk(join(ROOT, 'examples', 'kit-jev'));
walk(join(ROOT, 'scripts'));
walk(join(ROOT, 'docs'));
walk(join(ROOT, 'tests'));
walk(join(ROOT, 'crates'));
hits.sort((a, b) => b.chars - a.chars);
let total = 0;
for (const h of hits) { total += h.chars; console.log(`${String(h.chars).padStart(6)} ${String(h.lines).padStart(4)}  ${h.file}`); }
console.log(`\nTOTAL files=${hits.length} chars=${total}`);

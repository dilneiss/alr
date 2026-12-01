#!/usr/bin/env node
// Repo-wide inventory of Portuguese content that still needs translation.
//
// The playground has its own gate (`scripts/i18n_audit.mjs`); this script covers
// everything else: docs, Rust sources, kit apps, scripts and the root READMEs.
//
// Usage:
//   node scripts/translate_audit.mjs            # human-readable report
//   node scripts/translate_audit.mjs --json     # machine-readable summary
//   node scripts/translate_audit.mjs --check    # exit 1 when anything is left
//
// Data is exempt by policy (AGENTS.md section 2.1): pt-BR state fixtures, tickets,
// training corpora and the i18n dictionaries themselves are skipped here.

import fs from 'node:fs';
import path from 'node:path';

const ROOT = process.cwd();

const SKIP_DIRS = new Set([
  '.git',
  'node_modules',
  'target',
  'dist',
  'build',
  '.cargo',
  '.svelte-kit',
  'models',
]);

// Directories holding data rather than prose about the engine.
const SKIP_PATHS = [
  'data/',
  'static/alr-i18n-en.json',
  'static/alr-i18n.js',
  'examples/kit-jev/catalogo/catalogo.json',
  'package-lock.json',
];

// Portuguese is the authoring language of the Playground markup; `static/alr-i18n-en.json`
// translates it at runtime and `scripts/i18n_audit.mjs` enforces full coverage there.
const RUNTIME_TRANSLATED = new Set(['crates/alr-cli/src/playground_server.rs']);

const TEXT_EXT = new Set([
  '.md',
  '.rs',
  '.js',
  '.mjs',
  '.cjs',
  '.ts',
  '.tsx',
  '.html',
  '.css',
  '.json',
  '.toml',
  '.yaml',
  '.yml',
  '.sh',
  '.ps1',
  '.txt',
]);

const ACCENTED = /[ãõçáéíóúâêôàÃÕÇÁÉÍÓÚÂÊÔ]/;

// Words that are Portuguese regardless of accents. Kept narrow to avoid matching
// English ("a", "e", "de" appear in code identifiers and shell commands).
const PT_WORDS = new RegExp(
  '\\b(' +
    [
      'você',
      'voce',
      'não',
      'nao',
      'também',
      'tambem',
      'então',
      'entao',
      'é',
      'são',
      'está',
      'esta',
      'isso',
      'isto',
      'aquele',
      'essa',
      'esse',
      'para',
      'pelo',
      'pela',
      'mais',
      'menos',
      'quando',
      'onde',
      'porque',
      'porém',
      'mas',
      'apenas',
      'sempre',
      'nunca',
      'todos',
      'todas',
      'cada',
      'deve',
      'precisa',
      'fazer',
      'usar',
      'usado',
      'usada',
      'arquivo',
      'arquivos',
      'usuário',
      'usuario',
      'tela',
      'telas',
      'botão',
      'botao',
      'servidor',
      'servidores',
      'caminho',
      'exemplo',
      'exemplos',
      'primeiro',
      'primeira',
      'depois',
      'antes',
      'configuração',
      'configuracao',
      'execução',
      'execucao',
      'decisão',
      'decisao',
      'decisões',
      'decisoes',
      'memória',
      'memoria',
      'aprendizado',
      'conhecimento',
      'resposta',
      'respostas',
      'pergunta',
      'perguntas',
      'cliente',
      'clientes',
      'atendimento',
      'pedido',
      'pedidos',
      'valor',
      'valores',
      'número',
      'numero',
      'código',
      'codigo',
      'função',
      'funcao',
      'teste',
      'testes',
      'erro',
      'erros',
      'lista',
      'abaixo',
      'acima',
      'segundo',
      'durante',
      'sobre',
      'entre',
      'através',
      'atraves',
      'porém',
      'também',
      'será',
      'sera',
      'foram',
      'estão',
      'estao',
      'tem',
      'têm',
      'bem',
      'muito',
      'pouco',
      'grande',
      'novo',
      'nova',
      'criar',
      'cria',
      'remove',
      'remover',
      'adicionar',
      'atualizar',
      'retorna',
      'retornar',
      'recebe',
      'envia',
      'enviar',
      'gravar',
      'ler',
      'escrever',
      'salvar',
      'carregar',
      'iniciar',
      'parar',
      'fim',
      'início',
      'inicio',
      'hoje',
      'agora',
      'aqui',
      'ali',
      'nós',
      'nos',
      'ele',
      'ela',
      'eles',
      'elas',
      'seu',
      'sua',
      'seus',
      'suas',
      'meu',
      'minha',
      'nosso',
      'nossa',
      'este',
      'esta',
      'estes',
      'estas',
      'aquele',
      'aquela',
      'qual',
      'quais',
      'como',
      'assim',
      'também',
    ].join('|') +
    ')\\b',
);

function isSkipped(relPath) {
  return SKIP_PATHS.some((p) => relPath === p || relPath.startsWith(p));
}

function walk(dir, out = []) {
  let entries;
  try {
    entries = fs.readdirSync(dir, { withFileTypes: true });
  } catch {
    return out;
  }
  for (const entry of entries) {
    if (entry.isDirectory()) {
      if (SKIP_DIRS.has(entry.name)) continue;
      const rel = path.relative(ROOT, path.join(dir, entry.name)).replace(/\\/g, '/');
      if (isSkipped(rel + '/')) continue;
      walk(path.join(dir, entry.name), out);
      continue;
    }
    if (!entry.isFile()) continue;
    const abs = path.join(dir, entry.name);
    const rel = path.relative(ROOT, abs).replace(/\\/g, '/');
    if (isSkipped(rel)) continue;
    if (!TEXT_EXT.has(path.extname(entry.name).toLowerCase())) continue;
    out.push(rel);
  }
  return out;
}

function areaOf(rel) {
  const top = rel.split('/')[0];
  if (rel.includes('/')) return top;
  return '(root)';
}

const files = walk(ROOT);
const findings = [];
const runtimeTranslated = [];

for (const rel of files) {
  let text;
  try {
    text = fs.readFileSync(path.join(ROOT, rel), 'utf8');
  } catch {
    continue;
  }
  if (!text) continue;

  const lines = text.split(/\r?\n/);
  let hits = 0;
  for (const line of lines) {
    if (ACCENTED.test(line) || PT_WORDS.test(line)) hits += 1;
  }
  if (hits === 0) continue;

  if (RUNTIME_TRANSLATED.has(rel)) {
    runtimeTranslated.push({ file: rel, ptLines: hits });
    continue;
  }

  findings.push({
    file: rel,
    area: areaOf(rel),
    lines: lines.length,
    ptLines: hits,
    ratio: Number((hits / Math.max(lines.length, 1)).toFixed(3)),
  });
}

findings.sort((a, b) => b.ptLines - a.ptLines);

const byArea = new Map();
for (const f of findings) {
  const cur = byArea.get(f.area) || { area: f.area, files: 0, ptLines: 0 };
  cur.files += 1;
  cur.ptLines += f.ptLines;
  byArea.set(f.area, cur);
}
const areas = [...byArea.values()].sort((a, b) => b.ptLines - a.ptLines);

const summary = {
  filesWithPortuguese: findings.length,
  totalPortugueseLines: findings.reduce((acc, f) => acc + f.ptLines, 0),
  areas,
  top: findings.slice(0, 30),
};

if (process.argv.includes('--json')) {
  console.log(JSON.stringify(summary, null, 2));
} else {
  console.log('Portuguese content inventory (prose/UI/code only; data fixtures skipped)\n');
  for (const f of runtimeTranslated) {
    console.log(
      `Runtime-translated source (not counted): ${f.file} (${f.ptLines} PT lines -> static/alr-i18n-en.json)\n`,
    );
  }
  console.log('By area:');
  for (const a of areas) {
    console.log(`  ${a.area.padEnd(14)} ${String(a.files).padStart(4)} files  ${String(a.ptLines).padStart(7)} lines`);
  }
  console.log(
    `\nTOTAL: ${summary.filesWithPortuguese} files, ${summary.totalPortugueseLines} lines still containing Portuguese\n`,
  );
  console.log('Top files:');
  for (const f of summary.top) {
    console.log(`  ${String(f.ptLines).padStart(6)}  ${String(f.lines).padStart(6)}  ${f.file}`);
  }
}

if (process.argv.includes('--check') && findings.length > 0) {
  console.error(`\ntranslation gaps: ${findings.length} files still contain Portuguese.`);
  process.exit(1);
}

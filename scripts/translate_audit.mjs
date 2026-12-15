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
//   node scripts/translate_audit.mjs --details  # include matching line numbers/text
//
// Data is exempt by policy (AGENTS.md section 2.1): pt-BR state fixtures, tickets,
// training corpora and the i18n dictionaries themselves are skipped here.
//
// The `--check` gate accepts three refinements:
//   --allowlist <path>  file with exempt paths/globs, one per line (`#` comments)
//                       (default: scripts/translate_audit_allowlist.txt)
//   --scope <list>      comma-separated path prefixes the gate enforces
//   inline blocks       lines between `i18n-exempt:start` / `i18n-exempt:end`
//                       markers (or any line carrying `i18n-exempt`) are skipped,
//                       so a pt-BR fixture can live inside an English file.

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
  '.venv-gpu',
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
      'adotar',
      'capacidade',
      'carregando',
      'fechados',
      'livre',
      'pico',
      'teto',
      'ilimitados',
      'obtido',
      'alocado',
      'entradas',
      'simulado',
      'investido',
      'filtrar',
      'categoria',
      'todas',
      'retorno',
      'quantidade',
      'taxa',
      'cripto',
      'saldo',
      'acerto',
      'detalhes',
      'configurar',
      'registrado',
      'visualizador',
      'competidor',
      'nesta',
      'definir',
      'atual',
      'anterior',
      'superado',
      'moeda',
      'moedas',
      'vencedores',
      'peso',
      'fator',
      'intensidade',
      'executando',
      'autonomamente',
      'ordens',
      'reconectar',
      'consolidado',
      'fechar',
      'cancelar',
      'salvar',
      'novos',
      'realizado',
      'tentando',
      'desconectado',
      'inicie',
      'oficial',
      'pares',
      'consumo',
      'recursos',
      'custo',
      'rotina',
      'simulador',
      'contrafactual',
      'dimensionamento',
      'impacto',
      'fluxo',
      'indicadores',
      'pesos',
      'justificativa',
      'contexto',
      'manualmente',
      'registros',
      'avisos',
      'acumulados',
      'fatores',
      'alvo',
      'iminente',
      'busca',
      'quantitativos',
      'vender',
      'comprar',
      'mercados',
      'empatados',
      'tendência',
      'tendencia',
      'seguidor',
      'mutante',
      'rompimento',
      'gerado',
      'trocas',
      'ruidosa',
      'barras',
      'adversas',
      'consecutivas',
      'ativas',
      'planejado',
      'planejada',
      'neutro',
      'milissegundo',
      'concorrentes',
      'universo',
      'racional',
      'ativos',
      'liquidez',
      'volatilidade',
      'confluência',
      'confluencia',
      'altistas',
      'baixistas',
      'compradora',
      'vendedora',
      'exposição',
      'exposicao',
      'insuficientes',
      'padrão',
      'padrao',
    ].join('|') +
    ')\\b',
  'i',
);

function isSkipped(relPath) {
  return SKIP_PATHS.some((p) => relPath === p || relPath.startsWith(p));
}

function argValue(flag) {
  const idx = process.argv.indexOf(flag);
  return idx >= 0 && idx + 1 < process.argv.length ? process.argv[idx + 1] : null;
}

function globToRegExp(glob) {
  const escaped = glob.replace(/[.+^${}()|[\]\\]/g, '\\$&').replace(/\*/g, '.*').replace(/\?/g, '.');
  return new RegExp(`^${escaped}$`);
}

// Exempt paths: data fixtures, frozen artifacts and files translated at runtime.
function loadAllowlist() {
  const listPath = argValue('--allowlist') || 'scripts/translate_audit_allowlist.txt';
  const patterns = [];
  let raw;
  try {
    raw = fs.readFileSync(path.join(ROOT, listPath), 'utf8');
  } catch {
    return { listPath, patterns };
  }
  for (const line of raw.split(/\r?\n/)) {
    const entry = line.split('#')[0].trim();
    if (!entry) continue;
    patterns.push({ glob: entry, regex: globToRegExp(entry) });
  }
  return { listPath, patterns };
}

function isAllowlisted(relPath, patterns) {
  return patterns.some(({ regex }) => regex.test(relPath));
}

function loadScope() {
  const raw = argValue('--scope');
  if (!raw) return null;
  return raw
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean);
}

function inScope(relPath, scope) {
  if (!scope) return true;
  return scope.some((prefix) =>
    prefix.endsWith('/') ? relPath.startsWith(prefix) : relPath === prefix || relPath.startsWith(prefix + '/'),
  );
}

// Code files: only comments and string literals are prose. Identifiers such as
// `el.remove()` or `tem` are not Portuguese, so `--check` must not read them.
const CODE_EXT = new Set(['.rs', '.js', '.mjs', '.cjs', '.ts', '.tsx', '.py', '.sh', '.ps1']);
const STRING_LITERAL = /"([^"\\]*(?:\\.[^"\\]*)*)"|'([^'\\]*(?:\\.[^'\\]*)*)'|`([^`]*)`/g;

function proseOf(line, ext) {
  if (!CODE_EXT.has(ext)) return line;
  const trimmed = line.trimStart();
  if (trimmed.startsWith('//') || trimmed.startsWith('#') || trimmed.startsWith('*')) return line;
  const parts = [];
  const commentAt = line.indexOf('//');
  if (commentAt >= 0) parts.push(line.slice(commentAt));
  for (const m of line.matchAll(STRING_LITERAL)) parts.push(m[1] || m[2] || m[3] || '');
  return parts.join(' ');
}

// Skips inline `i18n-exempt` lines and whole `i18n-exempt:start` .. `i18n-exempt:end` blocks.
function countPortugueseLines(text, ext, proseOnly) {
  let hits = 0;
  let exemptDepth = 0;
  for (const line of text.split(/\r?\n/)) {
    if (line.includes('i18n-exempt:start')) {
      exemptDepth += 1;
      continue;
    }
    if (line.includes('i18n-exempt:end')) {
      exemptDepth = Math.max(0, exemptDepth - 1);
      continue;
    }
    if (exemptDepth > 0 || line.includes('i18n-exempt')) continue;
    const subject = proseOnly ? proseOf(line, ext) : line;
    if (ACCENTED.test(subject) || PT_WORDS.test(subject)) hits += 1;
  }
  return hits;
}

function matchingLines(text, ext, proseOnly) {
  const matches = [];
  let exemptDepth = 0;
  text.split(/\r?\n/).forEach((line, index) => {
    if (line.includes('i18n-exempt:start')) {
      exemptDepth += 1;
      return;
    }
    if (line.includes('i18n-exempt:end')) {
      exemptDepth = Math.max(0, exemptDepth - 1);
      return;
    }
    if (exemptDepth > 0 || line.includes('i18n-exempt')) return;
    const subject = proseOnly ? proseOf(line, ext) : line;
    if (ACCENTED.test(subject) || PT_WORDS.test(subject)) {
      matches.push({ line: index + 1, text: line.trim() });
    }
  });
  return matches;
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

const allowlist = loadAllowlist();
const scope = loadScope();
// `--check` is a responsibility gate: it inspects prose (comments and string
// literals), not identifiers, so English code never trips it.
const checkProseOnly = process.argv.includes('--check');
const files = walk(ROOT);
const findings = [];
const runtimeTranslated = [];
const allowlistedFiles = [];

for (const rel of files) {
  let text;
  try {
    text = fs.readFileSync(path.join(ROOT, rel), 'utf8');
  } catch {
    continue;
  }
  if (!text) continue;

  if (!inScope(rel, scope)) continue;
  if (isAllowlisted(rel, allowlist.patterns)) {
    allowlistedFiles.push(rel);
    continue;
  }

  const lines = text.split(/\r?\n/);
  const ext = path.extname(rel).toLowerCase();
  const hits = countPortugueseLines(text, ext, checkProseOnly);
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
    ...(process.argv.includes('--details')
      ? { matches: matchingLines(text, ext, checkProseOnly) }
      : {}),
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
  if (scope) console.log(`Scope: ${scope.join(', ')}`);
  if (allowlistedFiles.length) {
    console.log(`Exempt by allowlist (${allowlist.listPath}): ${allowlistedFiles.length} files\n`);
  }
  console.log('Top files:');
  for (const f of summary.top) {
    console.log(`  ${String(f.ptLines).padStart(6)}  ${String(f.lines).padStart(6)}  ${f.file}`);
  }
}

if (process.argv.includes('--check') && findings.length > 0) {
  console.error(`\ntranslation gaps: ${findings.length} files still contain Portuguese.`);
  for (const f of findings.slice(0, 40)) {
    console.error(`  ${String(f.ptLines).padStart(6)}  ${f.file}`);
  }
  if (findings.length > 40) console.error(`  ... and ${findings.length - 40} more`);
  process.exit(1);
}
if (process.argv.includes('--check')) {
  console.log('translation gate: OK');
}

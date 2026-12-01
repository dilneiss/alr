#!/usr/bin/env node
/**
 * Playground i18n audit.
 *
 * Extracts the HTML embedded in the Rust sources, collects every string the
 * browser renders as its own text node (plus translatable attributes) and
 * reports which ones are missing from the English dictionary.
 *
 * The traversal mirrors static/alr-i18n.js: text inside script, style, pre,
 * code, textarea, kbd and samp is never translated, so it is not a candidate.
 *
 * Usage:
 *   node scripts/i18n_audit.mjs            # report missing entries
 *   node scripts/i18n_audit.mjs --json     # machine-readable report
 *   node scripts/i18n_audit.mjs --check    # exit 1 when coverage is incomplete
 */
import { readFileSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const DICTIONARY_PATH = join(ROOT, "static/alr-i18n-en.json");
const DICT = JSON.parse(readFileSync(DICTIONARY_PATH, "utf8"));

const SOURCES = [
  "crates/alr-cli/src/playground_server.rs",
  "crates/alr-cli/src/learning_lab.rs",
  "crates/alr-cli/src/kit_jev.rs",
];

const SKIP = new Set(["script", "style", "pre", "code", "textarea", "kbd", "samp"]);
const ATTRS = ["placeholder", "title", "aria-label", "alt"];

const ENTITIES = {
  amp: "&",
  lt: "<",
  gt: ">",
  quot: '"',
  apos: "'",
  nbsp: " ",
  ge: "\u2265",
  le: "\u2264",
  rarr: "\u2192",
  larr: "\u2190",
  hellip: "\u2026",
  mdash: "\u2014",
  ndash: "\u2013",
  times: "\u00d7",
  middot: "\u00b7",
  deg: "\u00b0",
  micro: "\u00b5",
};

/** Decodes the entities the playground markup uses, so keys match rendered text nodes. */
function decode(value) {
  return value
    .replace(/&#(\d+);/g, (_, code) => String.fromCodePoint(Number(code)))
    .replace(/&#x([0-9a-f]+);/gi, (_, code) => String.fromCodePoint(parseInt(code, 16)))
    .replace(/&([a-z]+);/gi, (whole, name) => {
      const mapped = ENTITIES[name.toLowerCase()];
      return mapped === undefined ? whole : mapped;
    });
}

/** Returns every raw Rust string literal that contains an HTML document. */
function htmlBlocks(source) {
  const blocks = [];
  const re = /r(#*)("""|")/g;
  let match;
  while ((match = re.exec(source))) {
    const hashes = match[1];
    const start = match.index + match[0].length;
    const end = source.indexOf(`"${hashes}`, start);
    if (end === -1) continue;
    const body = source.slice(start, end);
    if (/<!DOCTYPE html>/i.test(body)) blocks.push(body);
  }
  return blocks;
}

/** Text nodes as the browser splits them, skipping elements the walker ignores. */
function collectText(html) {
  const out = [];
  const stack = [];
  const stripped = html.replace(/<!--[\s\S]*?-->/g, " ");
  const tokens = stripped.match(/<[^>]*>|[^<]+/g) || [];
  for (const token of tokens) {
    if (token.startsWith("<")) {
      if (token.startsWith("<!") || token.startsWith("<?")) continue;
      const closing = /^<\s*\/\s*([a-zA-Z0-9-]+)/.exec(token);
      if (closing) {
        const name = closing[1].toLowerCase();
        const position = stack.map((entry) => entry.name).lastIndexOf(name);
        if (position !== -1) stack.length = position;
        continue;
      }
      const opening = /^<\s*([a-zA-Z0-9-]+)/.exec(token);
      if (!opening) continue;
      const name = opening[1].toLowerCase();
      if (token.endsWith("/>") || /^<(br|hr|img|input|meta|link|source|area|base|col|embed|param|track|wbr)\b/i.test(token)) {
        continue;
      }
      stack.push({ name, skip: /\bdata-i18n-skip\b/i.test(token) });
      continue;
    }
    if (stack.some((entry) => entry.skip || SKIP.has(entry.name))) continue;
    const value = decode(token).replace(/\s+/g, " ").trim();
    if (value) out.push(value);
  }
  return out;
}

function collectAttrs(html) {
  const out = [];
  for (const attr of ATTRS) {
    const re = new RegExp(`${attr}="([^"]*)"`, "gi");
    let match;
    while ((match = re.exec(html))) {
      const value = decode(match[1]).replace(/\s+/g, " ").trim();
      if (value) out.push(value);
    }
  }
  return out;
}

/** Portuguese markers: accented characters or high-frequency function words. */
const PT_WORDS =
  /\b(de|da|do|das|dos|para|com|sem|não|uma|que|como|mais|você|seu|sua|pelo|pela|aos|nas|nos|é|são|está|será|ao|à|em)\b/i;

function looksPortuguese(value) {
  if (/[ãõçáéíóúâêôàÃÕÇÁÉÍÓÚÂÊÔÀ]/.test(value)) return true;
  return PT_WORDS.test(value) && /[a-zA-Z]{3,}/.test(value);
}

function isTechnical(value) {
  if (!/[a-zA-Z]{2,}/.test(value)) return true;
  if (/^[\s\w.-]*$/.test(value) && !value.includes(" ")) return true;
  if (/^[{}[\]().,:;"'`=<>|/\\*&%$#@!?+-]+$/.test(value)) return true;
  return false;
}

const report = { blocks: 0, candidates: 0, covered: 0, missing: [] };
const missing = new Set();

for (const relative of SOURCES) {
  let source;
  try {
    source = readFileSync(join(ROOT, relative), "utf8");
  } catch {
    continue;
  }
  for (const block of htmlBlocks(source)) {
    report.blocks += 1;
    for (const raw of [...collectText(block), ...collectAttrs(block)]) {
      if (isTechnical(raw)) continue;
      if (!looksPortuguese(raw)) continue;
      report.candidates += 1;
      if (Object.prototype.hasOwnProperty.call(DICT, raw)) report.covered += 1;
      else missing.add(raw);
    }
  }
}

report.missing = [...missing].sort();

if (process.argv.includes("--json")) {
  console.log(JSON.stringify(report, null, 2));
} else if (process.argv.includes("--check")) {
  if (report.missing.length) {
    console.error(`${report.missing.length} user-facing strings are missing from the English dictionary:`);
    for (const value of report.missing) console.error(`  - ${value}`);
    process.exit(1);
  }
  console.log(`i18n coverage complete: ${report.candidates} strings, all translated.`);
} else {
  console.log(`html blocks: ${report.blocks}`);
  console.log(`translatable candidates: ${report.candidates}`);
  console.log(`covered by dictionary: ${report.covered}`);
  console.log(`missing: ${report.missing.length}`);
  for (const value of report.missing.slice(0, 40)) console.log(`  - ${value}`);
  if (report.missing.length > 40) console.log(`  ... ${report.missing.length - 40} more`);
}

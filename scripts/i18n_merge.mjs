#!/usr/bin/env node
/**
 * Merges translation additions into a dictionary file.
 *
 * Usage: node scripts/i18n_merge.mjs <additions.json> [dictionary.json]
 * Default dictionary: static/alr-i18n-en.json
 *
 * Keys already present are kept as they are, so this is safe to re-run.
 */
import { readFileSync, writeFileSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const additionsPath = process.argv[2];
if (!additionsPath) {
  console.error("usage: node scripts/i18n_merge.mjs <additions.json> [dictionary.json]");
  process.exit(2);
}
const dictionaryPath = process.argv[3] || join(ROOT, "static/alr-i18n-en.json");

const additions = JSON.parse(readFileSync(additionsPath, "utf8"));
const dictionary = JSON.parse(readFileSync(dictionaryPath, "utf8"));

let added = 0;
let kept = 0;
for (const [source, target] of Object.entries(additions)) {
  if (Object.prototype.hasOwnProperty.call(dictionary, source)) {
    kept += 1;
    continue;
  }
  dictionary[source] = target;
  added += 1;
}

const sorted = {};
for (const key of Object.keys(dictionary).sort((a, b) => a.localeCompare(b, "pt-BR"))) {
  sorted[key] = dictionary[key];
}

writeFileSync(dictionaryPath, `${JSON.stringify(sorted, null, 2)}\n`, "utf8");
console.log(`merged ${added} new entries, kept ${kept} existing (${Object.keys(sorted).length} total)`);

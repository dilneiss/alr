#!/usr/bin/env node
/**
 * Renders `examples/kit-jev/catalogo/CATALOG.md` from `catalogo.json`.
 *
 * The catalog JSON is the single source of truth for app numbering, names,
 * summaries and categories, so the Markdown page never drifts from the data.
 *
 * Usage: node scripts/build_kit_catalog_md.mjs
 */
import { readFileSync, writeFileSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const CATALOG = join(ROOT, "examples/kit-jev/catalogo/catalogo.json");
const OUTPUT = join(ROOT, "examples/kit-jev/catalogo/CATALOG.md");

const catalog = JSON.parse(readFileSync(CATALOG, "utf8"));

const groups = new Map();
for (const app of catalog.apps) {
  const key = app.categoria;
  if (!groups.has(key)) {
    groups.set(key, { name: app.categoria_nome, order: app.categoria_ordem, apps: [] });
  }
  groups.get(key).apps.push(app);
}

const sections = [...groups.values()]
  .sort((a, b) => a.order - b.order)
  .map((group) => {
    const rows = group.apps
      .sort((a, b) => a.n - b.n)
      .map((app) => {
        const notes = [];
        if (app.pesado) notes.push("heavy");
        for (const need of app.precisa || []) notes.push(need);
        const suffix = notes.length ? ` _(${notes.join(", ")})_` : "";
        const location = String(app.arquivo || "").split(" (")[0];
        return `| ${app.n} | ${app.emoji} **${app.titulo}**${suffix} | ${app.resumo} | \`${location}\` |`;
      });

    return [
      `## ${group.name}`,
      "",
      "| No. | App | What it does | Where to change it |",
      "|---|---|---|---|",
      ...rows,
      "",
    ].join("\n");
  });

const header = [
  "# The 100 kit apps",
  "",
  "Number, name and what each one does. To install, tell your agent the number or the name (or run",
  "`node kit/jev-kit.mjs apps escolher 1 5 18-27`). Apps 1 to 17 are **large** (each has its own server and",
  "address); apps 18 to 100 are **models** (one file each, all on a single server).",
  "",
  "This page is generated from `catalogo.json` by `node scripts/build_kit_catalog_md.mjs`.",
  "",
].join("\n");

writeFileSync(OUTPUT, `${header}\n${sections.join("\n")}`, "utf8");
console.log(`wrote ${OUTPUT} (${catalog.apps.length} apps, ${groups.size} categories)`);

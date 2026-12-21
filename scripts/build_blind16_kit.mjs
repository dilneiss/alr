#!/usr/bin/env node
/**
 * Builds blind batch 16 from the public roteiros of five additional Kit-JEV
 * runtime apps. The requests are produced by the same `decidir.mjs::montar`
 * function that the apps use, so each case carries the real `conversa` or
 * `agente` state shape and the app's actual questions.
 *
 * This is a regression and paraphrase-robustness batch, not an independent
 * human holdout.
 */
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const catalog = JSON.parse(readFileSync(join(ROOT, "data/kit_jev_100.json"), "utf8"));
const byId = new Map(catalog.apps.map((app) => [app.id, app]));
const { montar } = await import(
  pathToFileURL(join(ROOT, "examples/kit-jev/apps/modelos/lib/decidir.mjs")).href
);

const SELECTED = [
  "copiloto-live-commerce",
  "facilitador-reuniao",
  "memoria-escolhe", // i18n-exempt: stable demo app ID
  "responde-com-fonte",
  "roteador-modelos",
];

const apps = [];
for (const id of SELECTED) {
  const base = byId.get(id);
  if (!base) throw new Error(`catalog is missing app ${id}`);
  const spec = (
    await import(
      pathToFileURL(join(ROOT, `examples/kit-jev/apps/modelos/public/${id}/app.config.mjs`)).href
    )
  ).default;
  if (!spec || spec.id !== id) throw new Error(`app config mismatch for ${id}`);

  const casos = [];
  for (const roteiro of spec.roteiros || []) {
    if (spec.motor === "conversa") {
      const history = [];
      for (const fala of roteiro.falas || []) {
        if (fala.esperado && Object.keys(fala.esperado).length) {
          const built = montar(spec, {
            historico: history.map((turn) => ({ quem: turn.quem, texto: turn.texto })),
            atual: { quem: fala.quem, texto: fala.texto },
          });
          casos.push({
            request: { state: built.state, questions: built.questions },
            esperado: fala.esperado,
          });
        }
        history.push(fala);
      }
    } else if (spec.motor === "agente") {
      for (const pedido of roteiro.pedidos || []) {
        if (!pedido.esperado || !Object.keys(pedido.esperado).length) continue;
        const built = montar(spec, { pedido: pedido.texto });
        casos.push({
          request: { state: built.state, questions: built.questions },
          esperado: pedido.esperado,
        });
      }
    }
  }

  const app = JSON.parse(JSON.stringify(base));
  app.id = `${id}-blind16`;
  app.titulo = `${base.titulo} (blind 16)`;
  app.modelo = true;
  app.decisoes = (spec.decisoes || []).length;
  app.com_gabarito = true;
  app.casos = casos;
  apps.push(app);
}

const doc = {
  versao: 1,
  gerado_em: "2026-12-16T00:00:00.000Z",
  origem: "blind-batch-16-runtime-roteiros",
  total: apps.length,
  modelos: apps.length,
  com_exemplos: apps.length,
  com_gabarito: apps.length,
  apps,
};
const out = join(ROOT, "data/blind16_kit_jev.json");
writeFileSync(out, `${JSON.stringify(doc, null, 1)}\n`, "utf8");
let checks = 0;
for (const app of apps) {
  const appChecks = app.casos.reduce((sum, c) => sum + Object.keys(c.esperado).length, 0);
  checks += appChecks;
  console.log(app.id, "cases", app.casos.length, "checks", appChecks);
}
console.log("total apps", apps.length, "checks", checks);

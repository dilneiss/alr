#!/usr/bin/env node
/**
 * Gera o catálogo executável dos 100 apps do Kit JEV para o Playground do ALR.
 *
 * - Lê `examples/kit-jev/catalogo/catalogo.json` (os 100 apps).
 * - Para cada um dos 83 modelos, monta com o próprio `lib/decidir.mjs` do kit:
 *     * casos com exemplos reais (dados, paresDemo, exemplos, provas, presets);
 *     * a resposta esperada (gabarito) quando o modelo a declara;
 *     * um request de smoke a partir das decisões quando não há exemplo fixo.
 * - Grava `data/kit_jev_100.json`, consumido pelo Playground (/kit).
 *
 * Uso: node scripts/build_kit_jev_100.mjs
 */
import { readdirSync, existsSync, readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const MODELOS = join(ROOT, "examples/kit-jev/apps/modelos");
const PUBLIC = join(MODELOS, "public");
const CATALOGO = join(ROOT, "examples/kit-jev/catalogo/catalogo.json");
const SAIDA = join(ROOT, "data/kit_jev_100.json");

const LIMITE_ITENS = 6;

const { montar } = await import(pathToFileURL(join(MODELOS, "lib/decidir.mjs")).href);

const catalogo = JSON.parse(readFileSync(CATALOGO, "utf8"));
const decisoesVisiveis = (spec) =>
  (spec.decisoes || []).filter((d) => d.papel !== "so-tela");

function opcoesDe(dec, ctx, entrada) {
  let op = typeof dec.opcoes === "function" ? dec.opcoes(ctx, entrada) : dec.opcoes;
  if (!op) return null;
  if (!Array.isArray(op)) op = Object.entries(op).map(([id, desc]) => ({ id, desc }));
  const criteria = {};
  for (const o of op) criteria[String(o.id)] = String(o.desc || o.rotulo || o.id);
  return Object.keys(criteria).length >= 2 ? criteria : null;
}

function niveisDe(dec) {
  return (dec.niveis || []).map((n) =>
    typeof n === "string"
      ? n
      : n.rotulo && n.desc && n.rotulo !== n.desc
        ? `${n.rotulo}: ${n.desc}`
        : n.desc || n.rotulo
  );
}

/** Request mínimo a partir das decisões, para modelos que só têm entrada interativa. */
function requestDoSchema(spec) {
  const ctx = typeof spec.contexto === "function" ? spec.contexto() : spec.contexto || {};
  const questions = {};
  for (const dec of decisoesVisiveis(spec)) {
    if (dec.tipo === "choice") {
      const criteria = opcoesDe(dec, ctx, {});
      if (!criteria) throw new Error(`decisão "${dec.id}" sem opções`);
      questions[dec.id] = { type: "choice", instructions: dec.pergunta, criteria };
    } else if (dec.tipo === "score") {
      const criteria = niveisDe(dec);
      if (criteria.length < 2) throw new Error(`decisão "${dec.id}" sem níveis`);
      questions[dec.id] = { type: "score", instructions: dec.pergunta, criteria };
    } else if (dec.tipo === "noul") {
      const q = { type: "noul", instructions: dec.pergunta };
      if (dec.criterios || dec.criteria) q.criteria = dec.criterios || dec.criteria;
      questions[dec.id] = q;
    } else {
      throw new Error(`decisão "${dec.id}" com tipo inválido`);
    }
  }
  return {
    state: { contexto: ctx, tarefa: spec.resumo, observacao: "validação de schema do modelo no ALR" },
    questions,
  };
}

function caso(request, esperado) {
  return { request, esperado: esperado || {} };
}

// ---------------------------------------------------------------------------
// Construtores por motor
// ---------------------------------------------------------------------------
function casosFluxo(spec) {
  const dados = (spec.dados || []).filter((d) => d && d.id != null);
  if (!dados.length) return null;
  const decs = decisoesVisiveis(spec);
  const casos = [];
  for (let i = 0; i < dados.length; i += LIMITE_ITENS) {
    const lote = dados.slice(i, i + LIMITE_ITENS);
    const montado = montar(spec, { itens: lote.map((it) => ({ ref: it.id, chave: it.id })) });
    const esperado = {};
    lote.forEach((item, idx) => {
      decs.forEach((dec, j) => {
        if (item.esperado && item.esperado[dec.id] !== undefined) {
          esperado[`i${idx}_${j}`] = item.esperado[dec.id];
        }
      });
    });
    casos.push(caso({ state: montado.state, questions: montado.questions }, esperado));
  }
  return casos;
}

function casosPares(spec) {
  const pares = Array.isArray(spec.paresDemo) ? spec.paresDemo : [];
  if (!pares.length) return null;
  const decs = decisoesVisiveis(spec);
  const casos = [];
  for (let i = 0; i < pares.length; i += LIMITE_ITENS) {
    const lote = pares.slice(i, i + LIMITE_ITENS);
    const entrada = lote.map(([a, b, esperado], idx) => ({
      a: { ref: a },
      b: { ref: b },
      id: `par${i + idx}`,
    }));
    const montado = montar(spec, { pares: entrada });
    const esperado = {};
    lote.forEach(([, , exp], idx) => {
      decs.forEach((dec, j) => {
        if (exp && exp[dec.id] !== undefined) esperado[`p${idx}_${j}`] = exp[dec.id];
      });
    });
    casos.push(caso({ state: montado.state, questions: montado.questions }, esperado));
  }
  return casos;
}

function casosAoVivo(spec) {
  const exemplos = Array.isArray(spec.exemplos) ? spec.exemplos : [];
  if (!exemplos.length) return null;
  const decs = decisoesVisiveis(spec);
  const casos = [];
  for (const exemplo of exemplos.slice(0, 8)) {
    const texto = exemplo && (exemplo.texto || exemplo.fala);
    if (!texto) continue;
    let montado;
    try {
      montado = montar(spec, { texto });
    } catch {
      continue;
    }
    const esperado = {};
    for (const dec of decs) {
      if (!dec.porLinha && exemplo.esperado && exemplo.esperado[dec.id] !== undefined) {
        esperado[dec.id] = exemplo.esperado[dec.id];
      }
    }
    casos.push(caso({ state: montado.state, questions: montado.questions }, esperado));
  }
  return casos.length ? casos : null;
}

function casosProvas(spec) {
  const p = spec.provas;
  if (!p || !p.pergunta || !Array.isArray(p.exemplos) || !p.exemplos.length) return null;
  const montado = montar(spec, { pergunta: p.pergunta, exemplos: p.exemplos.slice(0, 10) });
  const esperado = {};
  p.exemplos.slice(0, 10).forEach((exemplo, idx) => {
    if (exemplo.rotulo !== undefined) esperado[`e${idx}`] = exemplo.rotulo;
  });
  return [caso({ state: montado.state, questions: montado.questions }, esperado)];
}

function casosLaboratorio(spec) {
  const preset = spec.laboratorio && (spec.laboratorio.presets || [])[0];
  if (!preset || !preset.questions) return null;
  const montado = montar(spec, { state: preset.state, questions: preset.questions });
  return [caso({ state: montado.state, questions: montado.questions }, {})];
}

function montarCasos(spec) {
  switch (spec.motor) {
    case "fluxo":
      return casosFluxo(spec);
    case "pares":
      return casosPares(spec);
    case "aovivo":
      return casosAoVivo(spec);
    case "provas":
      return casosProvas(spec);
    case "laboratorio":
      return casosLaboratorio(spec);
    default:
      return null;
  }
}

// ---------------------------------------------------------------------------
// Montagem do catálogo
// ---------------------------------------------------------------------------
const idsModelos = new Set(
  readdirSync(PUBLIC).filter((id) => existsSync(join(PUBLIC, id, "app.config.mjs")))
);

const apps = [];
for (const item of catalogo.apps) {
  const app = {
    n: item.n,
    id: item.id,
    tipo: item.tipo,
    titulo: item.titulo,
    emoji: item.emoji,
    categoria: item.categoria,
    resumo: item.resumo,
    modelo: false,
  };

  if (!idsModelos.has(item.id)) {
    apps.push(app);
    continue;
  }

  let spec;
  try {
    spec = (await import(pathToFileURL(join(PUBLIC, item.id, "app.config.mjs")).href)).default;
  } catch (err) {
    apps.push({ ...app, erro: `import: ${err.message}` });
    continue;
  }

  const decs = decisoesVisiveis(spec);
  let casos = null;
  let erro = null;
  try {
    casos = montarCasos(spec);
  } catch (err) {
    erro = `exemplos: ${err.message}`;
  }

  let smoke = null;
  try {
    smoke = requestDoSchema(spec);
  } catch (err) {
    erro = erro || `schema: ${err.message}`;
  }

  if ((!casos || !casos.length) && !smoke) {
    apps.push({ ...app, modelo: true, erro: erro || "sem exemplo executável" });
    continue;
  }

  const temGabarito = (casos || []).some((c) => Object.keys(c.esperado).length > 0);
  apps.push({
    ...app,
    modelo: true,
    motor: spec.motor,
    decisoes: decs.length,
    origem: casos && casos.length ? "exemplos" : "schema",
    com_gabarito: temGabarito,
    casos: casos || [],
    smoke,
    erro,
  });
}

const modelos = apps.filter((a) => a.modelo);
const payload = {
  versao: 1,
  gerado_em: new Date().toISOString(),
  origem: "examples/kit-jev (Kit JEV 100 apps)",
  total: apps.length,
  modelos: modelos.length,
  com_exemplos: modelos.filter((a) => (a.casos || []).length > 0).length,
  com_gabarito: modelos.filter((a) => a.com_gabarito).length,
  apps,
};

mkdirSync(join(ROOT, "data"), { recursive: true });
writeFileSync(SAIDA, JSON.stringify(payload), "utf8");

const kb = Math.round(Buffer.byteLength(JSON.stringify(payload)) / 1024);
console.log(
  `Kit JEV: ${payload.total} apps | ${payload.modelos} modelos | ` +
    `${payload.com_exemplos} com exemplos reais | ${payload.com_gabarito} com gabarito | ${kb} KB`
);
const comErro = modelos.filter((a) => a.erro);
if (comErro.length) {
  console.log("Avisos:");
  for (const a of comErro) console.log(` - ${a.id}: ${a.erro}`);
}

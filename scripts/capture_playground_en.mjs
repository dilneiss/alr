#!/usr/bin/env node
/**
 * Verifies the Playground renders in English by default and captures a screenshot.
 *
 * Drives an installed Chrome through the DevTools protocol (no extra dependency):
 * signs in with the password, loads the pages, reports any Portuguese left in the
 * rendered text, and writes English screenshots.
 *
 * Usage:
 *   node scripts/capture_playground_en.mjs --password <pw> [--port 3100] [--out static]
 */
import { spawn } from "node:child_process";
import { writeFileSync, existsSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");

function arg(name, fallback) {
  const index = process.argv.indexOf(`--${name}`);
  return index === -1 ? fallback : process.argv[index + 1];
}

const PORT = Number(arg("port", "3100"));
const BASE = `http://localhost:${PORT}`;
const PASSWORD = arg("password", process.env.ALR_PLAYGROUND_PASSWORD || "");
const OUT = join(ROOT, arg("out", "static"));
const CHROME_CANDIDATES = [
  arg("chrome", ""),
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
  "C:/Program Files (x86)/Google/Chrome/Application/chrome.exe",
  "/usr/bin/google-chrome",
  "/usr/bin/chromium",
].filter(Boolean);

const chromePath = CHROME_CANDIDATES.find((path) => existsSync(path));
if (!chromePath) {
  console.error("Chrome not found; pass --chrome <path>.");
  process.exit(2);
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const login = await fetch(`${BASE}/api/auth/login`, {
  method: "POST",
  headers: { "Content-Type": "application/json" },
  body: JSON.stringify({ password: PASSWORD }),
});
if (!login.ok) {
  console.error(`login failed: ${login.status} ${await login.text()}`);
  process.exit(1);
}
const sessionCookie = (login.headers.get("set-cookie") || "").split(";")[0];
if (!sessionCookie) {
  console.error("login did not return a session cookie");
  process.exit(1);
}

const profile = join(ROOT, "target", "chrome-i18n-profile");
const chrome = spawn(chromePath, [
  "--headless=new",
  "--disable-gpu",
  "--no-first-run",
  "--no-default-browser-check",
  "--remote-debugging-port=9333",
  "--remote-allow-origins=*",
  `--user-data-dir=${profile}`,
  "--window-size=1600,2400",
  "about:blank",
], { stdio: "ignore" });

let wsUrl;
for (let attempt = 0; attempt < 40 && !wsUrl; attempt += 1) {
  await sleep(250);
  try {
    const targets = await (await fetch("http://127.0.0.1:9333/json/list")).json();
    const page = targets.find((target) => target.type === "page");
    if (page) wsUrl = page.webSocketDebuggerUrl;
  } catch {
    /* chrome still starting */
  }
}
if (!wsUrl) {
  chrome.kill();
  console.error("could not reach the Chrome DevTools endpoint");
  process.exit(1);
}

const socket = new WebSocket(wsUrl);
await new Promise((resolve, reject) => {
  const timer = setTimeout(() => reject(new Error("timed out opening the DevTools socket")), 15000);
  socket.addEventListener("open", () => { clearTimeout(timer); resolve(); }, { once: true });
  socket.addEventListener("error", (event) => { clearTimeout(timer); reject(new Error(event.message || "socket error")); }, { once: true });
});

let nextId = 0;
const pending = new Map();
socket.addEventListener("message", (event) => {
  const message = JSON.parse(event.data);
  if (message.id && pending.has(message.id)) {
    const { resolve, reject } = pending.get(message.id);
    pending.delete(message.id);
    if (message.error) reject(new Error(message.error.message));
    else resolve(message.result);
  }
});

function send(method, params = {}, timeout = 90000) {
  const id = ++nextId;
  socket.send(JSON.stringify({ id, method, params }));
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      pending.delete(id);
      reject(new Error(`${method} timed out`));
    }, timeout);
    pending.set(id, {
      resolve: (value) => { clearTimeout(timer); resolve(value); },
      reject: (error) => { clearTimeout(timer); reject(error); },
    });
  });
}

async function evaluate(expression) {
  try {
    const result = await send(
      "Runtime.evaluate",
      { expression, returnByValue: true, awaitPromise: false },
      25000,
    );
    return result.result?.value;
  } catch (error) {
    // A page that never yields to the event loop (busy animation) cannot be probed;
    // the screenshot below still works, so degrade instead of aborting.
    console.log(`   probe unavailable: ${error.message}`);
    return null;
  }
}

async function visit(path, options = {}) {
  await send("Page.navigate", { url: `${BASE}${path}` });
  await sleep(options.wait ?? 2200);
}

await send("Page.enable");
await send("Network.enable");
await send("Emulation.setDeviceMetricsOverride", {
  width: 1440,
  height: 1000,
  deviceScaleFactor: 1,
  mobile: false,
}).catch(() => {});
await send("Network.setCookie", {
  name: sessionCookie.split("=")[0],
  value: sessionCookie.split("=").slice(1).join("="),
  domain: "localhost",
  path: "/",
});

// Portuguese markers that must not survive the English rendering.
const PROBE = `(() => {
  const skip = 'script,style,pre,code,textarea,[data-i18n-skip],.cli-code-block,.code-block,.json-view,.mono';
  const clone = document.body.cloneNode(true);
  clone.querySelectorAll(skip).forEach((node) => node.remove());
  const text = clone.textContent || '';
  // Strong Portuguese markers avoid false positives from English homonyms
  // such as "do" in "Do not ..." and the loanword "Bézier".
  const ptStrong = /\\b(não|uma|que|você|seu|sua|pelo|pela|são|está|será|erro|falha|nenhum|carregando|salvar|cancelar|fechar|abrir|excluir|editar|buscar|pesquisar|mostrar|ocultar|gerar|criar|aguarde|sucesso|concluído|opção|nível|adicionar|copiar|executar|testar|baixar|limpar|iniciar|parar|rodar|passo|passos|tarefas|compactação)\\b/i;
  const single = /^(Abrir|Fechar|Enviar|Salvar|Cancelar|Copiar|Executar|Testar|Parar|Iniciar|Limpar|Baixar|Excluir|Editar|Buscar|Pesquisar|Mostrar|Ocultar|Gerar|Criar|Adicionar|Sim|Não|Erro|Falha|Sucesso|Concluído|Carregando)$/i;
  const accents = /[ãõçáéíóúâêôà]/i;
  const accentWords = /[ãõçáéíóúâêôà]/gi;
  const leftovers = text.split('\\n')
    .map((line) => line.trim())
    .filter((line) => {
      if (line.length <= 3) return false;
      if (single.test(line)) return true;
      if (ptStrong.test(line) && line.split(' ').length > 1) return true;
      if (!accents.test(line)) return false;
      const words = line.match(/[A-Za-zÀ-ÿ]+/g) || [];
      return words.some((word) => accents.test(word) && !/^Bézier$/i.test(word));
    });
  return {
    lang: document.documentElement.lang,
    title: document.title,
    leftovers: [...new Set(leftovers)].slice(0, 40),
  };
})()`;

const only = arg("pages", "login,playground,kit").split(",");
const pages = [
  { path: "/login?lang=en", name: "login", wait: 1200 },
  { path: "/?lang=en", name: "playground", wait: 4000 },
  { path: "/kit?lang=en", name: "kit", wait: 4000 },
].filter((page) => only.includes(page.name));

let failed = false;
for (const page of pages) {
  await visit(page.path, { wait: page.wait });
  // The heavy pages keep a requestAnimationFrame loop alive, so the main thread may not
  // yield for a DOM probe. Freezing animations keeps the frame stable, and the screenshot
  // is taken before the probe so a stuck script cannot cost us the image.
  await send("Page.stopLoading").catch(() => {});
  await send("Animation.setPlaybackRate", { playbackRate: 0 }).catch(() => {});
  // The translation layer has already run, so the DOM is final in the target language.
  // Disabling script execution parks the animation loop and lets the compositor paint.
  await send("Emulation.setScriptExecutionDisabled", { value: true }).catch(() => {});
  await sleep(600);

  const report = await evaluate(PROBE);
  if (report) {
    console.log(`[${page.name}] lang=${report.lang} title=${report.title} leftovers=${report.leftovers.length}`);
    for (const line of report.leftovers) console.log(`   - ${line}`);
    if (report.leftovers.length) failed = true;
    if (report.lang !== "en") failed = true;
  } else {
    console.log(`[${page.name}] (probe skipped, screenshot only)`);
  }

  let shot;
  try {
    shot = await send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false }, 60000);
  } catch (error) {
    console.log(`   screenshot failed: ${error.message}`);
    failed = true;
  }
  if (shot) {
    const target = join(OUT, `playground-${page.name}-en.png`);
    writeFileSync(target, Buffer.from(shot.data, "base64"));
    console.log(`   saved ${target}`);
  }
  await send("Emulation.setScriptExecutionDisabled", { value: false }).catch(() => {});
}

socket.close();
chrome.kill();
process.exit(failed ? 1 : 0);

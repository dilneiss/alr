// Starts the Jev gateway (the only place that knows the OpenRouter key) and this app together, on your computer or server.
//   1) copy .env.example to .env and paste your OpenRouter key
//   2) node start.mjs        (Node 22 or newer)
//   3) open http://localhost:3000
import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const DIR = path.dirname(fileURLToPath(import.meta.url));
try {
  for (const line of fs.readFileSync(path.join(DIR, '.env'), 'utf8').split('\n')) {
    const m = line.match(/^\s*([A-Z0-9_]+)\s*=\s*(.*)\s*$/);
    if (m && !process.env[m[1]]) process.env[m[1]] = m[2].replace(/^["']|["']$/g, '');
  }
} catch { /* no .env: use the system variables */ }
if (!(process.env.OPENROUTER_API_KEY || '').startsWith('sk-or-')) {
  console.error('Missing the key: create the .env file with OPENROUTER_API_KEY=sk-or-... (see .env.example)');
  process.exit(1);
}
const id = fs.readdirSync(path.join(DIR, 'apps')).find((d) => fs.existsSync(path.join(DIR, 'apps', d, 'server.mjs')));
const PORT = +(process.env.PORT || 3000);
const GATEWAY_PORT = +(process.env.GATEWAY_PORT || 8787);
const GW = `http://127.0.0.1:${GATEWAY_PORT}`;

const children = [];
function start(name, args, cwd, env) {
  const p = spawn(process.execPath, args, { cwd, env: { ...process.env, ...env }, stdio: 'inherit' });
  p.on('exit', (c) => { console.log(`[${name}] exited (${c})`); for (const f of children) if (f !== p) f.kill(); process.exit(c || 0); });
  children.push(p);
}
start('gateway', ['server.mjs'], path.join(DIR, 'gateway'), { PORT: String(GATEWAY_PORT), DATA_DIR: path.join(DIR, 'data', 'gateway'), GATE_FILE: path.join(DIR, 'gate.json') });
setTimeout(() => start(id, ['server.mjs'], path.join(DIR, 'apps', id), {
  PORT: String(PORT), JEV_GATEWAY_URL: GW, DATA_DIR: path.join(DIR, 'data', id),
  LOCAL_LLM_URL: `${GW}/v1/llm/${id}`, LOCAL_LLM_MODEL: 'cloud', LOCAL_LLM_LABEL: 'Gemini 2.5 Flash-Lite in the cloud (OpenRouter)',
  FAST_LLM_URL: `${GW}/v1/llm/${id}`, NOTAS_LLM: `${GW}/v1/llm/${id}`, FAST_LLM_LABEL: 'Gemini 2.5 Flash-Lite in the cloud (OpenRouter)', FAST_LLM_PARALLEL: '2',
  STT_URL: `${GW}/v1/stt-disabled/inference`,
}), 600);
process.on('SIGINT', () => { for (const f of children) f.kill(); process.exit(0); });
console.log(`\nOpen http://localhost:${PORT}  (Ctrl+C to stop)\n`);

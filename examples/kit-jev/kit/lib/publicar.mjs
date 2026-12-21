// Publishes the selected apps to the Hostinger VPS: checks the gate against the API, builds the folder, uploads it, writes
// the configuration (secrets through ssh stdin, never on the command line), starts the containers, and waits for them to be ready.
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { RAIZ, lerEstado, gravarEstado, marcarPasso, lerSegredo, segredoGerado, aleatorio, senhaLegivel, agora, saida, ErroKit, esperar, VERSAO } from './util.mjs';
import { exigirPortao } from './portao.mjs';
import { listarVps } from './hostinger.mjs';
import { ssh, sshAoVivo, enviarPasta, gravarArquivoRemoto, testarSsh } from './ssh.mjs';
import { montar, hostHub } from './montagem.mjs';
import { porId } from './catalogo.mjs';

export const DESTINO = '/opt/jev-kit/app';

export function credenciaisLogin(estado) {
  const user = (estado.choices.login?.user || 'admin').trim().toLowerCase();
  const password = segredoGerado('apps-login-password.txt', senhaLegivel);
  return { user, password };
}

function hashSenha(senha) {
  const sal = crypto.randomBytes(16);
  return `scrypt:${sal.toString('hex')}:${crypto.scryptSync(senha, sal, 64).toString('hex')}`;
}
const linhaEnv = (k, v) => `${k}=${String(v).replace(/[\r\n]/g, '')}\n`;
const escRe = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

// Checks everything that must exist before touching the VPS
export async function conferirAntes(estado) {
  const e = estado.choices;
  const faltas = [];
  if (!e.vps?.id) faltas.push('choose the VPS (node kit/jev-kit.mjs vps choose <id>)');
  if (!e.apps?.length) faltas.push('choose the apps (node kit/jev-kit.mjs apps choose …)');
  if (!e.domain?.name) faltas.push('set the address (node kit/jev-kit.mjs domain …)');
  if (!lerSegredo('openrouter')) faltas.push('the OpenRouter key (node kit/jev-kit.mjs token openrouter)');
  if (!estado.steps.prepare) faltas.push('prepare the VPS (node kit/jev-kit.mjs prepare)');
  if (faltas.length) throw new ErroKit('missing_steps', `Before publishing, these are missing:\n  - ${faltas.join('\n  - ')}`);
}

export async function publicar() {
  const estado = lerEstado();
  await conferirAntes(estado);
  const e = estado.choices;

  // 1. gate, again and right now: the destination IP must belong to an active VPS in this Hostinger account
  saida.titulo('1/6 Gate: confirming the VPS through the Hostinger API');
  await exigirPortao({ redo: true });
  const vps = (await listarVps()).find((v) => String(v.id) === String(e.vps.id));
  if (!vps) throw new ErroKit('gate_closed', `VPS ${e.vps.id} is no longer in your Hostinger account.`, 3);
  if (vps.state !== 'running') throw new ErroKit('vps_stopped', `VPS ${vps.id} is "${vps.state}". Start it in hPanel and try again.`);
  if (vps.ip !== e.vps.ip) throw new ErroKit('ip_changed', `The VPS IP changed (${e.vps.ip} → ${vps.ip}). Run "node kit/jev-kit.mjs vps choose ${vps.id}" again.`);
  saida.ok(`VPS ${vps.id} (${vps.plan}, ${vps.ip}) active in your account`);
  const t = testarSsh(vps.ip);
  if (!t.ok) throw new ErroKit('ssh', `No SSH access to the VPS (${t.reason}): ${t.error}`);

  // 2. the folder with the platform and the selected apps
  saida.titulo('2/6 Building the apps folder');
  const m = montar({ apps: e.apps, dominio: e.domain.name, publicos: e.public || [], cpusVps: vps.cpus, emailAcme: e.domain.email || '' });
  saida.ok(`${m.obras.length} full apps + ${m.modelos.length} models · ${m.servicos.length + 3} containers`);

  // 3. upload
  saida.titulo('3/6 Uploading to the VPS');
  await enviarPasta(vps.ip, m.folder, DESTINO);
  saida.ok(`files in ${DESTINO}`);

  // 4. configuration and secrets (only on the VPS, mode 600 files in /etc/jev-kit)
  saida.titulo('4/6 Writing the configuration to the VPS');
  const { user, password } = credenciaisLogin(estado);
  const hub = hostHub(e.domain.name);
  const orc = e.budget || {};
  const authSecret = segredoGerado('sessions-secret.txt', () => aleatorio(48));
  gravarArquivoRemoto(vps.ip, '/etc/jev-kit/gateway.env',
    linhaEnv('OPENROUTER_API_KEY', lerSegredo('openrouter')) + linhaEnv('BUDGET_DAILY_USD', orc.day ?? 2) + linhaEnv('BUDGET_TOTAL_USD', orc.total ?? 20) +
    linhaEnv('APP_DAILY_USD', orc.app_day ?? 1) + linhaEnv('RATE_PER_MIN', 240) + linhaEnv('LLM_MODEL', e.llm === 'off' ? 'off' : (e.llm_model || 'google/gemini-2.5-flash-lite')) +
    linhaEnv('PUBLIC_HUB_URL', `https://${hub}`) + linhaEnv('GATE_FILE', '/run/jev-kit/gate.json'));
  gravarArquivoRemoto(vps.ip, '/etc/jev-kit/auth.env',
    linhaEnv('AUTH_USER', user) + linhaEnv('AUTH_PASS_HASH', hashSenha(password)) + linhaEnv('AUTH_SECRET', authSecret) +
    linhaEnv('HUB_HOST', hub) + linhaEnv('ALLOWED_HOST_RE', `^(jev|jev-[a-z0-9-]+)\\.${escRe(e.domain.name)}$`) + linhaEnv('COOKIE_NAME', 'jevkit_s'));
  const rotuloLlm = e.llm === 'off' ? 'Text model disabled' : 'Gemini 2.5 Flash-Lite on the cloud (OpenRouter)';
  gravarArquivoRemoto(vps.ip, '/etc/jev-kit/apps.env',
    linhaEnv('LOCAL_LLM_MODEL', 'cloud') + linhaEnv('LOCAL_LLM_LABEL', rotuloLlm) + linhaEnv('FAST_LLM_MODEL', 'cloud') + linhaEnv('FAST_LLM_LABEL', rotuloLlm) +
    linhaEnv('STT_URL', 'http://gateway:8787/v1/stt-disabled/inference') + (e.llm === 'off' ? linhaEnv('LOCAL_LLM_URL', 'off') : ''));
  gravarArquivoRemoto(vps.ip, '/etc/jev-kit/cluely.env', lerSegredo('elevenlabs') ? linhaEnv('ELEVENLABS_API_KEY', lerSegredo('elevenlabs')) : '# without ElevenLabs: transcription uses the browser speech recognition\n');
  gravarArquivoRemoto(vps.ip, '/etc/jev-kit/comentarios.env', (lerSegredo('youtube') ? linhaEnv('YOUTUBE_API_KEY', lerSegredo('youtube')) : '# without a YouTube Data API key: only the example videos\n') + (e.youtube_channel ? linhaEnv('YOUTUBE_CHANNEL_ID', e.youtube_channel) : ''));
  // the gate stamp the gateway requires (no secrets at all)
  // in the same file (without replacing it): the gateway reads the stamp through a bind mount and re-reads it every minute
  gravarArquivoRemoto(vps.ip, '/etc/jev-kit/gate.json', JSON.stringify({
    ok: true, source: 'hostinger-api', vps_id: vps.id, ip: vps.ip, hostname: vps.hostname, ptr: vps.ptr, plan: vps.plan, verified_at: agora(), kit_version: VERSAO,
  }, null, 1) + '\n', '644', { noLugar: true });
  saida.ok('gateway.env, auth.env, apps.env, and the gate stamp written (only root can read the .env files)');

  // 5. start the containers
  saida.titulo('5/6 Building and starting the containers (the first time takes 3 to 10 minutes)');
  const c = await sshAoVivo(vps.ip, `cd ${DESTINO}/deploy && docker compose --progress plain up -d --build --remove-orphans 2>&1 | grep --line-buffered -vE '^\\s*$|^#[0-9]+ (sha256:|extracting|resolve |transferring|DONE 0\\.)'; exit \${PIPESTATUS[0]}`);
  if (c !== 0) throw new ErroKit('compose', 'docker compose failed (see the lines above). Run "node kit/jev-kit.mjs logs" for more details.');
  // The Caddyfile arrives in a new folder on each publish: the Caddy container must start again to read the new
  // file (the HTTPS certificate stays in the volume and is not requested again)
  const rc = ssh(vps.ip, `cd ${DESTINO}/deploy && docker compose up -d --no-deps --force-recreate caddy 2>&1 | tail -2`, { timeout: 120_000 });
  if (rc.status !== 0) throw new ErroKit('caddy', `Caddy did not start with the new configuration: ${rc.stdout.trim().slice(-200)}`);

  // 6. wait for everything to be up
  saida.titulo('6/6 Waiting for the containers');
  const servicos = ['caddy', 'auth', 'gateway', ...m.servicos];
  let faltam = servicos;
  for (let i = 0; i < 40 && faltam.length; i++) {
    const r = ssh(vps.ip, `cd ${DESTINO}/deploy && docker compose ps --format '{{.Service}} {{.State}}'`, { timeout: 30_000 });
    const rodando = new Set(r.stdout.split('\n').filter((l) => / running$/.test(l)).map((l) => l.split(' ')[0]));
    faltam = servicos.filter((s) => !rodando.has(s));
    if (faltam.length) await esperar(3000);
  }
  if (faltam.length) throw new ErroKit('startup', `Did not start: ${faltam.join(', ')}. Run "node kit/jev-kit.mjs logs ${faltam[0]}".`);
  saida.ok(`${servicos.length} containers running`);

  marcarPasso(estado, 'publish', { vps: vps.id, apps: e.apps.length, domain: e.domain.name });
  delete estado.steps.verify;
  estado.last_publish = { at: agora(), apps: [...e.apps], domain: e.domain.name, vps: vps.id };
  gravarEstado(estado);
  return { hub, user, m };
}

export function nomeServico(id) {
  const a = porId(id);
  if (!a) return id;
  return a.tipo === 'modelo' ? 'app-modelos' : `app-${id}`;
}

export function caminhoEstado() { return path.join(RAIZ, '.kit', 'state.json'); }
export const existe = (p) => fs.existsSync(p);

#!/usr/bin/env node
// Kit Jev · 100 apps — an installer that your agent (Claude Code, Codex, Gemini…) runs step by step.
// Usage: node kit/jev-kit.mjs <command> [options]      ·      node kit/jev-kit.mjs help
import fs from 'node:fs';
import path from 'node:path';
import { RAIZ, VERSAO, LINK_VPS, ErroKit, saida, lerEstado, gravarEstado, marcarPasso, lerSegredo, gravarSegredo, prepararArquivoSegredo,
  conferirFormatoSegredo, arquivoSegredo, rotuloSegredo, NOMES_SEGREDO, rodar, existeComando, tamanhoLegivel, agora, segredoGerado, senhaLegivel } from './lib/util.mjs';
import { verificarPortao, exigirPortao, lerPortao, portaoValido, mensagemSemVps, vpsDoPortao, imprimirPortao } from './lib/portao.mjs';
import * as H from './lib/hostinger.mjs';
import { APPS, CATEGORIAS, porId, buscar, resolverSelecao, estimarRam, planoMinimo, linhaApp } from './lib/catalogo.mjs';
import { chavePublica, gerarChave, testarSsh, ssh, esquecerHost } from './lib/ssh.mjs';
import { apontaPara } from './lib/dns.mjs';
import { hostHub, urlDoApp, nomesDns } from './lib/montagem.mjs';
import { publicar, credenciaisLogin, DESTINO, nomeServico } from './lib/publicar.mjs';
import { verificar } from './lib/verificar.mjs';
import { exportar } from './lib/exportar.mjs';

const args = process.argv.slice(2).filter((a) => a !== '--json');
const [cmd = 'help', sub, ...resto] = args;
const flag = (nome) => args.includes(`--${nome}`);
const opcao = (nome) => { const i = args.indexOf(`--${nome}`); return i >= 0 && args[i + 1] && !args[i + 1].startsWith('--') ? args[i + 1] : null; };
const semFlags = (lista) => lista.filter((a, i) => !a.startsWith('--') && !(i > 0 && lista[i - 1].startsWith('--') && ['user', 'destination', 'port', 'email', 'day', 'total', 'app-day', 'model', 'channel'].includes(lista[i - 1].slice(2))));

// ======================================================================= next setup step
function vpsEscolhida(e) { return e.choices.vps?.id ? e.choices.vps : null; }

export function proximoPasso(e = lerEstado()) {
  const p = lerPortao();
  const esc = e.choices;
  if (!lerSegredo('hostinger')) return { step: 'hostinger_token', next: 'Introduce the kit in three lines and explain the requirement: it only works with a Hostinger VPS. Ask for the Hostinger API token (https://hpanel.hostinger.com/api → "Generate token", valid for one month and shown only once). Run "node kit/jev-kit.mjs token hostinger --open" to open the file where the person can paste the token, then run "node kit/jev-kit.mjs gate".' };
  if (!p) return { step: 'gate', next: 'Run "node kit/jev-kit.mjs gate" to check the VPS through the Hostinger API.' };
  if (!p.ok && (p.reason === 'no_vps' || p.reason === 'vps_inactive')) return { step: 'no_vps', next: `STOP HERE. The account has no active Hostinger VPS. Kindly explain that the kit requires one, share ${LINK_VPS}, and ask them to return when its status is "Active". Do not install or export anything, and do not suggest workarounds.` };
  if (!p.ok) return { step: 'gate', next: `The gate check failed (${p.reason}). Run "node kit/jev-kit.mjs gate" and follow the message, including creating a new token if needed.` };
  if (!portaoValido(p)) return { step: 'gate', next: 'The Hostinger verification has expired (valid for 7 days). Run "node kit/jev-kit.mjs gate".' };
  if (!vpsEscolhida(e)) return { step: 'vps', next: 'Run "node kit/jev-kit.mjs vps", review the VPS options, and agree on which one to use. Then run "node kit/jev-kit.mjs vps choose <id>".' };
  if (!esc.apps?.length) return { step: 'apps', next: 'Ask what the person wants to solve (support, sales, content, data, voice, games, and more), then show relevant apps ("node kit/jev-kit.mjs apps" or "apps search <keywords>"). Choose with "node kit/jev-kit.mjs apps choose <numbers, ids, or all>".' };
  if (!lerSegredo('openrouter')) return { step: 'openrouter', next: 'Ask for an OpenRouter key (openrouter.ai/keys; set a credit limit. US$5 can cover tens of thousands of decisions). Run "node kit/jev-kit.mjs token openrouter --open", then "node kit/jev-kit.mjs token openrouter --test".' };
  if (!esc.domain?.name) return { step: 'domain', next: 'Ask whether the person wants to use a custom domain. Without one: run "node kit/jev-kit.mjs domain hostinger" for the VPS free address with HTTPS. With one: run "node kit/jev-kit.mjs domain <example.com>".' };
  if (!esc.login?.user) return { step: 'login', next: 'Ask which email address the person wants to use to sign in to the apps, then run "node kit/jev-kit.mjs login --user <email>" (a password is generated and displayed).' };
  if (!e.steps.ssh) return { step: 'ssh', next: 'VPS access: run "node kit/jev-kit.mjs ssh test". If it fails, ask whether the kit may register its SSH key on the VPS through the Hostinger API. After they say yes, run "node kit/jev-kit.mjs ssh register --confirm" and test again.' };
  if (esc.domain.type === 'custom' && !e.steps.dns) return { step: 'dns', next: 'The domain must point to the VPS. Run "node kit/jev-kit.mjs domain dns". If the domain is in this Hostinger account, ask for permission and run with --confirm. Otherwise, show the A records for the person to create with their provider, then run "node kit/jev-kit.mjs domain check" until they pass.' };
  if (!e.steps.prepare) return { step: 'prepare', next: 'Run "node kit/jev-kit.mjs vps diagnose". If the VPS is already running services, recommend a snapshot ("node kit/jev-kit.mjs snapshot"; create it only after the person says yes). If ports 80/443 are occupied, explain what is using them and ask before running "vps open-ports --confirm". Then run "node kit/jev-kit.mjs prepare".' };
  if (!e.steps.publish || pendenteRepublicar(e)) return { step: 'publish', next: 'Run "node kit/jev-kit.mjs publish" (the first run takes 3 to 10 minutes). Let the person know it will take a while.' };
  if (!e.steps.verify) return { step: 'verify', next: 'Run "node kit/jev-kit.mjs verify". The HTTPS certificate may take a few minutes the first time.' };
  return { step: 'ready', next: 'Installation is ready. Show the addresses and login ("node kit/jev-kit.mjs status"). Offer to adapt an app for the person’s business (each app file is in the catalog), add or remove apps, make an app public for a website, export an app to another project, or adjust the budget.' };
}

function pendenteRepublicar(e) {
  const u = e.last_publish;
  if (!u) return true;
  return JSON.stringify([...u.apps].sort()) !== JSON.stringify([...(e.choices.apps || [])].sort()) || u.domain !== e.choices.domain?.name;
}

// ======================================================================= commands
const C = {};

C.session = async () => {
  const e = lerEstado();
  const prox = proximoPasso(e);
  const p = lerPortao();
  const esc = e.choices;
  const feito = [];
  if (p?.ok) feito.push(`Hostinger gate ✓ (${p.n_vps} VPS)`);
  if (esc.vps?.id) feito.push(`VPS ${esc.vps.id} (${esc.vps.plan}, ${esc.vps.ip}) ✓`);
  if (esc.apps?.length) feito.push(`${esc.apps.length} apps chosen ✓`);
  if (lerSegredo('openrouter')) feito.push('OpenRouter key ✓');
  if (esc.domain?.name) feito.push(`address ${hostHub(esc.domain.name)} ✓`);
  if (e.steps.ssh) feito.push('SSH ✓');
  if (e.steps.prepare) feito.push('VPS prepared ✓');
  if (e.steps.publish) feito.push(`published on ${new Date(e.steps.publish.at).toLocaleString('en-US')} ✓`);
  if (e.steps.verify) feito.push('verified ✓');
  const linhas = [
    `[Kit Jev · 100 apps · v${VERSAO}] ${prox.step === 'ready' ? 'Installation ready.' : 'Setup in progress.'}`,
    `Completed: ${feito.length ? feito.join(' · ') : 'nothing yet (new setup)'}`,
    `NEXT STEP (${prox.step}): ${prox.next}`,
  ];
  if (flag('hook')) linhas.push('Kit rule: in your FIRST reply in this session, whatever the person says (even "hi"), guide them through this next step in English. Read AGENTS.md before running any kit command. Never display tokens or keys.');
  if (saida.json) return saida.dados({ version: VERSAO, ...prox, done: feito });
  console.log(linhas.join('\n'));
};

C.next = async () => { const p = proximoPasso(); if (saida.json) return saida.dados(p); console.log(`NEXT STEP (${p.step}): ${p.next}`); };

C.check = async () => {
  saida.titulo('This computer');
  const [maior] = process.versions.node.split('.').map(Number);
  (maior >= 20 ? saida.ok : saida.falha).call(saida, `Node ${process.versions.node}${maior >= 20 ? '' : ' (version 20 or newer required; 22 recommended)'}`);
  const itens = [['ssh', 'VPS access'], ['ssh-keygen', 'create the kit key'], ['tar', 'transfer files'], ['curl', 'Hostinger API fallback']];
  let falta = maior < 20;
  for (const [c, para] of itens) { const ok = existeComando(c); if (!ok && c !== 'curl') falta = true; (ok ? saida.ok : saida.falha).call(saida, `${c} (${para})${ok ? '' : ' not found'}`); }
  if (falta) saida.linha(process.platform === 'win32'
    ? '\nOn Windows 10/11: Settings → Apps → Optional features → "OpenSSH Client". tar is included with Windows.'
    : '\nInstall missing items with your system package manager (macOS includes them; get Node at https://nodejs.org).');
  saida.dados({ node: process.versions.node, missing: falta });
  if (falta) process.exitCode = 1;
};

C.token = async () => {
  const nome = sub;
  if (!NOMES_SEGREDO.includes(nome)) throw new ErroKit('usage', `Use: node kit/jev-kit.mjs token <${NOMES_SEGREDO.join('|')}> [--open | --paste | --test]`);
  if (flag('paste')) {
    // The person pasted the value in the conversation: the agent sends it through stdin (never as an argument), and the kit saves it.
    const valor = fs.readFileSync(0, 'utf8').trim().split(/\r?\n/)[0].trim();
    gravarSegredo(nome, valor);
    saida.ok(`Saved in segredos/: ${rotuloSegredo(nome)} (${valor.length} characters; only you can read the file)`);
  } else if (flag('open')) {
    const arq = prepararArquivoSegredo(nome);
    const abrir = process.platform === 'darwin' ? ['open', ['-e', arq]] : process.platform === 'win32' ? ['notepad', [arq]] : ['xdg-open', [arq]];
    const r = rodar(abrir[0], abrir[1], { timeout: 15_000 });
    saida.ok(r.status === 0 ? `Opened ${path.relative(RAIZ, arq)} in a text editor` : `Open ${path.relative(RAIZ, arq)} in a text editor`);
    saida.linha('  Paste the value on the blank line, save, and close the file. Then run the same command with --test.');
    return;
  }
  const valor = lerSegredo(nome);
  const erro = conferirFormatoSegredo(nome, valor);
  if (erro) { saida.falha(erro); saida.linha(`  File: ${path.relative(RAIZ, arquivoSegredo(nome))}`); process.exitCode = 2; return; }
  saida.ok(`${rotuloSegredo(nome)}: OK (${valor.length} characters)`);
  if (flag('test') || flag('paste')) {
    if (nome === 'hostinger') return C.gate();
    if (nome === 'openrouter') {
      const t0 = performance.now();
      const testMessage = 'Quero comprar, aceita pix?'; // i18n-exempt: Brazilian Portuguese customer-message fixture
      const r = await fetch('https://openrouter.ai/api/alpha/decisions', { method: 'POST', headers: { Authorization: `Bearer ${valor}`, 'Content-Type': 'application/json', 'X-Title': 'Kit Jev' },
        body: JSON.stringify({ model: 'typesafe/jev-1.13', state: { message: testMessage }, questions: { purchase: { type: 'noul', instructions: 'Does the person want to buy?' } } }) }).catch((e) => ({ ok: false, status: 0, text: async () => e.message }));
      const texto = await r.text();
      let j = {}; try { j = JSON.parse(texto); } catch { /* HTML or empty */ }
      if (r.ok && j.answers) { saida.ok(`Jev responded with your key in ${Math.round(performance.now() - t0)} ms (cost US$ ${(+j.usage?.cost || 0).toFixed(6)})`); return; }
      saida.falha(r.status === 401 ? 'OpenRouter rejected the key (401): copy it again from openrouter.ai/keys' : r.status === 402 ? 'The OpenRouter account has no credit (402): add credit at openrouter.ai/credits' : `OpenRouter returned ${r.status}: ${String(j.error?.message || texto).slice(0, 160)}`);
      process.exitCode = 2;
    }
  }
};

C.gate = async () => {
  saida.titulo('Gate: does the account have a Hostinger VPS?');
  if (!lerSegredo('hostinger')) { saida.falha('Hostinger API token is missing'); saida.proximo('node kit/jev-kit.mjs token hostinger --open'); process.exitCode = 3; return; }
  const p = await verificarPortao();
  if (p.ok) {
    saida.ok(`GATE OPEN: ${p.n_vps} active VPS instance(s) on the account`);
    for (const v of p.vps) saida.item(`${v.id} · ${v.plan} · ${tamanhoLegivel(v.ram_mb)} · ${v.ip} · ${v.os} · ${v.state}`);
    saida.proximo(lerEstado().choices.vps?.id ? proximoPasso().next : 'Choose a VPS: node kit/jev-kit.mjs vps');
  } else if (p.reason === 'no_vps' || p.reason === 'vps_inactive') {
    saida.falha('GATE CLOSED'); saida.linha('\n' + mensagemSemVps()); process.exitCode = 3;
  } else {
    saida.falha(`GATE CLOSED: ${p.detail || p.reason}`); process.exitCode = 3;
  }
  saida.dados(p);
};

C.vps = async () => {
  if (sub === 'choose') return vpsEscolher(resto[0]);
  if (sub === 'diagnose') return vpsDiagnostico();
  if (sub === 'open-ports') return vpsLiberarPortas();
  if (sub === 'restore-ports') return vpsDevolverPortas();
  await exigirPortao();
  const lista = await H.listarVps();
  saida.titulo(`VPS instances in your Hostinger account (${lista.length})`);
  const e = lerEstado();
  for (const v of lista) {
    const marca = String(e.choices.vps?.id) === String(v.id) ? '→' : ' ';
    saida.linha(` ${marca} ${v.id}  ${v.plan.padEnd(6)} ${String(v.cpus).padStart(2)} vCPU · ${tamanhoLegivel(v.ram_mb).padStart(5)} · ${v.ip || 'no IP'} · ${v.os || '?'} · ${v.state}${v.firewall_id ? ' · Hostinger firewall active' : ''}`);
  }
  saida.dados(lista);
  if (!e.choices.vps?.id) saida.proximo(lista.length === 1 ? `node kit/jev-kit.mjs vps choose ${lista[0].id}` : 'Choose one: node kit/jev-kit.mjs vps choose <id>');
};

async function vpsEscolher(id) {
  if (!id) throw new ErroKit('usage', 'Usage: node kit/jev-kit.mjs vps choose <id>');
  await exigirPortao();
  const v = (await H.listarVps()).find((x) => String(x.id) === String(id));
  if (!v) throw new ErroKit('vps', `VPS ${id} is not in your account. View the list: node kit/jev-kit.mjs vps`);
  if (v.state !== 'running') saida.aviso(`VPS status is "${v.state}": start it in hPanel before publishing`);
  if (!/ubuntu|debian/i.test(v.os)) saida.aviso(`System is "${v.os}": the kit is built for Ubuntu 24.04 (or Debian). You can reinstall through hPanel, but that erases the VPS.`);
  const e = lerEstado();
  const trocou = e.choices.vps?.id && String(e.choices.vps.id) !== String(v.id);
  e.choices.vps = { id: v.id, ip: v.ip, plan: v.plan, ram_mb: v.ram_mb, cpus: v.cpus, hostname: v.hostname, os: v.os, firewall_id: v.firewall_id };
  if (trocou) { for (const p of ['ssh', 'prepare', 'publish', 'verify', 'dns']) delete e.steps[p]; delete e.last_publish; }
  if (e.choices.domain?.type === 'hostinger') e.choices.domain = { type: 'hostinger', name: v.hostname };
  marcarPasso(e, 'vps', { id: v.id });
  gravarEstado(e);
  saida.ok(`VPS ${v.id} chosen (${v.plan}, ${tamanhoLegivel(v.ram_mb)}, ${v.ip})`);
  saida.proximo(proximoPasso(e).next);
}

function lerChaveValor(texto) {
  const o = {};
  for (const l of texto.split('\n')) { const i = l.indexOf('='); if (i > 0) { const k = l.slice(0, i).trim(); (o[k] ||= []).push(l.slice(i + 1).trim()); } }
  return o;
}

async function vpsDiagnostico({ silencioso = false } = {}) {
  const e = lerEstado();
  const v = e.choices.vps;
  if (!v) throw new ErroKit('no_vps', 'Choose a VPS first: node kit/jev-kit.mjs vps');
  const script = fs.readFileSync(path.join(RAIZ, 'kit', 'remoto', 'diagnostico.sh'), 'utf8');
  const r = ssh(v.ip, 'bash -s', { entrada: script, timeout: 60_000 });
  if (r.status !== 0 || !r.stdout.includes('DONE=ok')) throw new ErroKit('ssh', `Could not run the VPS diagnostic: ${r.stderr.trim().slice(-200)}`);
  const d = lerChaveValor(r.stdout);
  const um = (k) => (d[k] || [''])[0];
  const ocupantes = [...new Set([...(d.PORT_80_CONTAINER || []), ...(d.PORT_443_CONTAINER || [])])];
  const doKit = (s) => /project=jevkit/.test(s);
  const conflito = (um('PORT_80') !== 'free' || um('PORT_443') !== 'free') && !(ocupantes.length && ocupantes.every(doKit));
  const diag = { os: um('OS'), arch: um('ARCH'), ram_mb: +um('RAM_MB'), ram_free_mb: +um('RAM_FREE_MB'), swap_mb: +um('SWAP_MB'), disk_free_gb: +um('DISK_FREE_GB'), cpus: +um('CPUS'),
    docker: um('DOCKER'), compose: um('COMPOSE'), port_80: um('PORT_80'), port_443: um('PORT_443'), occupants: ocupantes, port_conflict: conflito, ufw: um('UFW'), kit_running: +um('KIT_RUNNING') || 0 };
  e.diagnostic = { at: agora(), ...diag };
  gravarEstado(e);
  if (silencioso) return diag;
  saida.titulo(`VPS ${v.id} diagnostic (read-only)`);
  saida.item(`${diag.os} · ${diag.arch} · ${diag.cpus} vCPU · ${tamanhoLegivel(diag.ram_mb)} of RAM (${tamanhoLegivel(diag.ram_free_mb)} free) · swap ${tamanhoLegivel(diag.swap_mb)} · ${diag.disk_free_gb} GB free`);
  saida.item(`Docker: ${diag.docker === 'no' ? 'not installed (the prepare step will install it)' : `${diag.docker} · Compose ${diag.compose}`}`);
  saida.item(`system firewall (ufw): ${diag.ufw}`);
  if (conflito) {
    saida.falha(`ports 80/443 occupied by another program: 80=${diag.port_80} · 443=${diag.port_443}${ocupantes.length ? ` · containers: ${ocupantes.join(', ')}` : ''}`);
    saida.linha('  The kit needs these ports for HTTPS. Options: (1) free them with "node kit/jev-kit.mjs vps open-ports --confirm"');
    saida.linha('  (for those services; restore them with "vps restore-ports"); (2) use another VPS; (3) reinstall the VPS through hPanel.');
  } else saida.ok(`Ports 80/443: ${diag.kit_running ? 'already used by the kit' : 'free'}`);
  if (diag.kit_running) saida.item(`The kit already has ${diag.kit_running} containers running on this VPS`);
  const precisa = estimarRam(e.choices.apps || []);
  if (e.choices.apps?.length && precisa > diag.ram_mb * 0.8) saida.aviso(`The ${e.choices.apps.length} selected apps need about ${tamanhoLegivel(precisa)} of RAM; this VPS has ${tamanhoLegivel(diag.ram_mb)}. Remove some apps or use a larger VPS.`);
  saida.dados(diag);
  return diag;
}

async function vpsLiberarPortas() {
  if (!flag('confirm')) throw new ErroKit('needs_confirmation', 'This stops the programs using VPS ports 80/443. Ask the person, then run again with --confirm after they say yes.', 4);
  const e = lerEstado();
  const diag = await vpsDiagnostico({ silencioso: true });
  if (!diag.port_conflict) { saida.ok('Ports 80/443 are already free'); return; }
  const parados = [];
  for (const oc of diag.occupants) {
    const nome = oc.split(' ')[0];
    if (/project=jevkit/.test(oc)) continue;
    const pol = ssh(e.choices.vps.ip, `docker inspect -f '{{.HostConfig.RestartPolicy.Name}}' ${nome}`).stdout.trim() || 'no';
    const r = ssh(e.choices.vps.ip, `docker update --restart=no ${nome} >/dev/null && docker stop ${nome} >/dev/null && echo stopped`);
    if (r.stdout.includes('stopped')) { parados.push({ type: 'docker', name: nome, restart: pol }); saida.ok(`Container ${nome} stopped (automatic restart disabled)`); }
    else saida.falha(`Could not stop ${nome}: ${r.stderr.trim().slice(-160)}`);
  }
  for (const prog of new Set([diag.port_80, diag.port_443])) {
    if (['free', 'docker-proxy', 'busy', ''].includes(prog)) continue;
    const servico = { nginx: 'nginx', apache2: 'apache2', httpd: 'apache2', caddy: 'caddy', lighttpd: 'lighttpd', traefik: 'traefik', haproxy: 'haproxy' }[prog];
    if (!servico) { saida.falha(`Port ${prog} is not a service the kit can stop safely. Resolve this on the VPS or use another VPS.`); continue; }
    const r = ssh(e.choices.vps.ip, `systemctl stop ${servico} && systemctl disable ${servico} >/dev/null 2>&1; systemctl is-active ${servico} || true`);
    if (!/^active/m.test(r.stdout)) { parados.push({ type: 'systemd', name: servico }); saida.ok(`Service ${servico} stopped and disabled`); }
    else saida.falha(`Service ${servico} is still active`);
  }
  e.opened_ports = [...(e.opened_ports || []), ...parados.map((p) => ({ ...p, at: agora() }))];
  gravarEstado(e);
  const depois = await vpsDiagnostico({ silencioso: true });
  (depois.port_conflict ? saida.falha : saida.ok).call(saida, depois.port_conflict ? 'Ports are still occupied' : 'Ports 80/443 are free');
}

async function vpsDevolverPortas() {
  if (!flag('confirm')) throw new ErroKit('needs_confirmation', 'This stops the kit apps (docker compose down) and restarts the programs stopped by the kit. Run with --confirm after the person says yes.', 4);
  const e = lerEstado();
  const ip = e.choices.vps.ip;
  ssh(ip, `[ -d ${DESTINO}/deploy ] && cd ${DESTINO}/deploy && docker compose stop caddy >/dev/null 2>&1 || true`);
  for (const p of [...(e.opened_ports || [])].reverse()) {
    const r = p.type === 'docker' ? ssh(ip, `docker update --restart=${p.restart || 'no'} ${p.name} >/dev/null && docker start ${p.name} >/dev/null && echo ok`)
      : ssh(ip, `systemctl enable --now ${p.name} >/dev/null 2>&1 && echo ok`);
    (r.stdout.includes('ok') ? saida.ok : saida.falha).call(saida, `${p.type} ${p.name} ${r.stdout.includes('ok') ? 'restored' : 'not restored'}`);
  }
  e.opened_ports = [];
  gravarEstado(e);
}

C.apps = async () => {
  const e = lerEstado();
  if (sub === 'choose' || sub === 'add' || sub === 'remove') {
    await exigirPortao();
    const { ids, unknown } = resolverSelecao(semFlags(resto));
    if (unknown.length) saida.aviso(`Unrecognized: ${unknown.join(', ')} (see "node kit/jev-kit.mjs apps")`);
    let atual = new Set(sub === 'choose' ? [] : e.choices.apps || []);
    if (sub === 'remove') ids.forEach((i) => atual.delete(i)); else ids.forEach((i) => atual.add(i));
    e.choices.apps = APPS.filter((a) => atual.has(a.id)).map((a) => a.id);
    e.choices.public = (e.choices.public || []).filter((i) => atual.has(i));
    gravarEstado(e);
    const ram = estimarRam(e.choices.apps);
    saida.ok(`${e.choices.apps.length} apps selected (${e.choices.apps.filter((i) => porId(i).tipo === 'obra').length} full apps, ${e.choices.apps.filter((i) => porId(i).tipo === 'modelo').length} models) · estimated memory ~${tamanhoLegivel(ram)}`);
    const vps = e.choices.vps;
    if (vps?.ram_mb && ram > vps.ram_mb * 0.7) saida.aviso(`The selected VPS has ${tamanhoLegivel(vps.ram_mb)}: for this selection, the minimum safe plan is ${planoMinimo(ram).name}. Remove heavy apps or switch VPS.`);
    const pesados = e.choices.apps.filter((i) => porId(i).pesado);
    if (pesados.length) saida.aviso(`Heavy apps in this selection: ${pesados.join(', ')} (see the catalog for details)`);
    if (e.steps.publish) saida.proximo('To apply these changes to the VPS: node kit/jev-kit.mjs publish');
    else saida.proximo(proximoPasso(e).next);
    return saida.dados({ apps: e.choices.apps, ram_mb: ram });
  }
  if (sub === 'public' || sub === 'private') {
    const { ids } = resolverSelecao(semFlags(resto));
    const pub = new Set(e.choices.public || []);
    for (const i of ids) { if (!(e.choices.apps || []).includes(i)) { saida.aviso(`${i} is not among the selected apps`); continue; } if (sub === 'public') pub.add(i); else pub.delete(i); }
    e.choices.public = [...pub];
    gravarEstado(e);
    saida.ok(`Public (open without login): ${e.choices.public.join(', ') || 'none'}`);
    if (sub === 'public' && e.choices.public.length) saida.aviso('A public app uses OpenRouter credit for every visitor; the gateway daily budget still applies (node kit/jev-kit.mjs budget)');
    saida.proximo('To apply these changes to the VPS: node kit/jev-kit.mjs publish');
    return;
  }
  if (sub === 'chosen') {
    const lista = (e.choices.apps || []).map(porId);
    saida.titulo(`Selected apps (${lista.length})`);
    for (const a of lista) saida.linha(`${linhaApp(a)}${(e.choices.public || []).includes(a.id) ? '  · public' : ''}${e.choices.domain?.name ? `\n       ${urlDoApp(a.id, e.choices.domain.name)}` : ''}`);
    return saida.dados(lista);
  }
  if (sub === 'info') {
    const a = porId(resto[0]) || APPS.find((x) => x.n === +resto[0]);
    if (!a) throw new ErroKit('app', `Unknown app: ${resto[0]}`);
    saida.titulo(`${a.emoji} ${a.titulo} (${a.id}, no. ${a.n})`);
    saida.linha(`${a.resumo}\n${a.descricao || ''}`);
    saida.item(`type: ${a.tipo === 'obra' ? 'full app (dedicated container and subdomain)' : `model (engine ${a.motor}, single file)`}`);
    saida.item(`edit at: ${a.arquivo}`);
    if (a.precisa?.length) saida.item(`requires: ${a.precisa.join(', ')}`);
    if (a.notas) saida.item(a.notas);
    return saida.dados(a);
  }
  const lista = sub === 'search' ? buscar(resto.join(' ')) : sub && sub.startsWith('category') ? APPS.filter((a) => a.categoria === (resto[0] || sub.split(':')[1])) : APPS;
  const escolhidos = new Set(e.choices.apps || []);
  let cat = null;
  saida.titulo(sub === 'search' ? `Search: "${resto.join(' ')}" (${lista.length})` : `Catalog (${lista.length} apps)`);
  for (const a of [...lista].sort((x, y) => (x.categoria_ordem - y.categoria_ordem) || (x.n - y.n))) {
    if (a.categoria !== cat) { cat = a.categoria; saida.linha(`\n  ${CATEGORIAS[cat] || cat}`); }
    saida.linha(`${escolhidos.has(a.id) ? '✓' : ' '}${linhaApp(a)}`);
    saida.linha(`        ${a.resumo}`);
  }
  saida.linha('\nChoose with: node kit/jev-kit.mjs apps choose <numbers, ranges (18-27), IDs, category:<id>, light, or all>');
  saida.dados(lista);
};

C.domain = async () => {
  const e = lerEstado();
  if (sub === 'dns') return dominioDns();
  if (sub === 'check') return dominioConferir();
  if (!sub) {
    saida.linha(e.choices.domain?.name ? `Address: https://${hostHub(e.choices.domain.name)} (${e.choices.domain.type === 'hostinger' ? 'free VPS address' : 'custom domain'})` : 'Address not set yet.');
    return saida.dados(e.choices.domain || null);
  }
  if (!e.choices.vps?.id) throw new ErroKit('no_vps', 'Choose a VPS first (node kit/jev-kit.mjs vps).');
  const email = opcao('email') || e.choices.domain?.email || '';
  if (sub === 'hostinger') {
    const nome = e.choices.vps.hostname;
    if (!/\.hstgr\.cloud$/.test(nome || '')) throw new ErroKit('domain', `VPS name is "${nome}", not the free *.hstgr.cloud address. Use a custom domain: node kit/jev-kit.mjs domain <example.com>`);
    const r = await apontaPara(`jev.${nome}`, e.choices.vps.ip);
    if (!r.ok) throw new ErroKit('domain', `jev.${nome} does not point to the VPS (${r.public.join(', ') || 'no response'}). Use a custom domain.`);
    e.choices.domain = { type: 'hostinger', name: nome, email };
    marcarPasso(e, 'dns', { type: 'hostinger' });
    gravarEstado(e);
    saida.ok(`Free VPS address: https://jev.${nome} (full apps are hosted at https://jev-<app>.${nome})`);
  } else {
    const nome = sub.toLowerCase().replace(/^https?:\/\//, '').replace(/\/.*$/, '').replace(/^www\./, '');
    if (!/^[a-z0-9-]+(\.[a-z0-9-]+)+$/.test(nome)) throw new ErroKit('domain', `Invalid domain: ${sub}`);
    e.choices.domain = { type: 'custom', name: nome, email };
    delete e.steps.dns;
    gravarEstado(e);
    saida.ok(`Custom domain: ${nome}. The hub is at https://jev.${nome}, and each full app is at https://jev-<app>.${nome}`);
  }
  saida.proximo(proximoPasso(e).next);
};

async function dominioDns() {
  const e = lerEstado();
  const d = e.choices.domain, v = e.choices.vps;
  if (!d?.name || !v) throw new ErroKit('usage', 'Choose a VPS and domain first.');
  if (d.type === 'hostinger') { saida.ok('The free VPS address already points to the right place'); return; }
  const obras = (e.choices.apps || []).filter((i) => porId(i).tipo === 'obra');
  const nomes = nomesDns(obras);
  const zona = await H.lerZonaDns(d.name);
  if (zona) {
    const existentes = (Array.isArray(zona) ? zona : []).filter((r) => r.type === 'A' && nomes.includes(r.name));
    const diferentes = existentes.filter((r) => !(r.records || []).some((x) => x.content === v.ip));
    saida.titulo(`Domain ${d.name} is in this Hostinger account`);
    saida.linha(`  A records the kit will create (TTL 5 min), all pointing to ${v.ip}:`);
    for (const n of nomes) saida.item(`${n}.${d.name}`);
    if (diferentes.length) saida.aviso(`These records already exist and point elsewhere (they will be replaced): ${diferentes.map((r) => r.name).join(', ')}`);
    if (!flag('confirm')) { saida.proximo('Ask the person, then run "node kit/jev-kit.mjs domain dns --confirm"'); process.exitCode = 4; return; }
    await H.gravarRegistrosA(d.name, nomes, v.ip, { confirm: true });
    saida.ok(`${nomes.length} A records added to Hostinger DNS`);
  } else {
    saida.titulo(`DNS for ${d.name} is not in this Hostinger account`);
    saida.linha('  In the DNS panel for the domain (Registro.br, Cloudflare, GoDaddy, etc.), create these records:');
    for (const n of nomes) saida.linha(`    Type A · Name ${n} · Value ${v.ip} · TTL 300${/cloudflare/i.test(d.name) ? '' : ''}`);
    saida.linha('  In Cloudflare, set the cloud to GRAY (DNS only), or the HTTPS certificate will not be issued.');
  }
  return dominioConferir();
}

async function dominioConferir() {
  const e = lerEstado();
  const d = e.choices.domain, v = e.choices.vps;
  const obras = (e.choices.apps || []).filter((i) => porId(i).tipo === 'obra');
  saida.titulo('Checking DNS (public resolvers)');
  let ok = true;
  for (const n of nomesDns(obras)) {
    const r = await apontaPara(`${n}.${d.name}`, v.ip);
    (r.ok ? saida.ok : saida.falha).call(saida, `${n}.${d.name} → ${r.public.join(', ') || 'not found yet'}`);
    ok &&= r.ok;
  }
  if (ok) { marcarPasso(e, 'dns', { type: 'custom' }); gravarEstado(e); saida.proximo(proximoPasso(e).next); }
  else { saida.linha('  New DNS records can take 1 to 30 minutes to appear. Run "node kit/jev-kit.mjs domain check" again.'); process.exitCode = 5; }
}

C.login = async () => {
  const e = lerEstado();
  const usuario = opcao('user');
  if (usuario) {
    e.choices.login = { user: usuario.trim().toLowerCase() };
    gravarEstado(e);
  }
  if (!e.choices.login?.user) throw new ErroKit('usage', 'Usage: node kit/jev-kit.mjs login --user <email>');
  if (flag('new-password')) { fs.rmSync(path.join(RAIZ, 'segredos', 'apps-login-password.txt'), { force: true }); saida.aviso('New password generated; it takes effect after the next "publish".'); }
  const { user: u, password: senha } = credenciaisLogin(e);
  saida.titulo('App login (shared by all apps)');
  saida.linha(`  username: ${u}\n  password: ${senha}\n  (stored in segredos/apps-login-password.txt)`);
  if (!usuario && !flag('new-password')) return;
  saida.proximo(proximoPasso(e).next);
};

C.ssh = async () => {
  const e = lerEstado();
  const v = e.choices.vps;
  if (sub === 'key') { const pub = gerarChave(); saida.ok('Kit key is ready (segredos/ssh/jev-kit)'); saida.linha(`  public key: ${pub}`); return; }
  if (sub === 'use-mine') {
    const arq = resto[0] && path.resolve(resto[0]);
    if (!arq || !fs.existsSync(arq)) throw new ErroKit('usage', 'Usage: node kit/jev-kit.mjs ssh use-mine <path to your private key>');
    e.choices.ssh = { own_key: arq }; gravarEstado(e); saida.ok(`Using key ${arq}`);
  }
  if (!v) throw new ErroKit('no_vps', 'Choose a VPS first (node kit/jev-kit.mjs vps).');
  if (sub === 'register' || sub === 'remove') {
    await exigirPortao();
    const pub = sub === 'register' ? gerarChave() : chavePublica();
    if (!pub) throw new ErroKit('ssh', 'The kit does not have an SSH key yet.');
    if (sub === 'register') await H.adicionarChaveSsh(v.id, pub, { confirm: flag('confirm') });
    else await H.removerChaveSsh(v.id, pub, { confirm: flag('confirm') });
    saida.ok(sub === 'register' ? 'Kit key registered on the VPS through the Hostinger API (available within 1 minute)' : 'Kit key removed from the VPS');
    if (sub === 'remove') { delete e.steps.ssh; gravarEstado(e); return; }
  }
  // Test the connection by default.
  let t = testarSsh(v.ip);
  for (let i = 0; i < 6 && !t.ok && sub === 'register'; i++) { await new Promise((r) => setTimeout(r, 10_000)); t = testarSsh(v.ip); }
  if (t.ok) {
    marcarPasso(e, 'ssh', { architecture: t.architecture, os: t.os }); gravarEstado(e);
    saida.ok(`connected to the VPS by SSH (${t.os}, ${t.architecture})`);
    saida.proximo(proximoPasso(e).next);
    return;
  }
  delete e.steps.ssh; gravarEstado(e);
  if (t.reason === 'host_changed') { esquecerHost(v.ip); saida.aviso('The VPS was reinstalled (new fingerprint): removed the old one; run "ssh test" again.'); }
  else if (t.reason === 'key_rejected') {
    saida.falha('the VPS rejected the kit key');
    saida.linha('  To fix this, choose an option (ask the person):');
    saida.linha('    a) register through the Hostinger API: node kit/jev-kit.mjs ssh register --confirm');
    saida.linha(`    b) add it manually: hPanel → VPS → Settings → SSH Keys → Add, then paste:\n       ${chavePublica() || gerarChave()}`);
    saida.linha('    c) use a key the person already has: node kit/jev-kit.mjs ssh use-mine <path>');
  } else saida.falha(`SSH connection failed (${t.reason}): ${t.error}`);
  process.exitCode = 6;
};

C.snapshot = async () => {
  const e = lerEstado();
  const v = e.choices.vps;
  if (!v) throw new ErroKit('no_vps', 'Choose a VPS first.');
  await exigirPortao();
  const s = await H.lerSnapshot(v.id);
  if (sub !== 'create') {
    saida.titulo('VPS snapshot (Hostinger keeps only one per VPS)');
    if (s?.id) saida.item(`One exists from ${new Date(s.created_at).toLocaleString('en-US')}, expires ${new Date(s.expires_at).toLocaleString('en-US')}: creating another will REPLACE it`);
    else saida.item('No snapshot currently exists');
    saida.linha('  A snapshot is a full copy of the VPS. If something goes wrong, restore it through hPanel (VPS → Snapshots and backups).');
    saida.proximo('Ask the person; after they say yes, run: node kit/jev-kit.mjs snapshot create --confirm');
    return saida.dados(s);
  }
  const det = await H.detalheVps(v.id);
  if (det.lock === 'locked') throw new ErroKit('vps_busy', 'The VPS is busy with another Hostinger task (backup or snapshot). Wait a few minutes and try again.');
  await H.criarSnapshot(v.id, { confirm: flag('confirm') });
  saida.ok('Snapshot requested from Hostinger (it will be ready in a few minutes; the kit can continue meanwhile)');
  marcarPasso(e, 'snapshot'); gravarEstado(e);
};

C.firewall = async () => {
  const e = lerEstado();
  const v = e.choices.vps;
  if (!v) throw new ErroKit('no_vps', 'Choose a VPS first.');
  await exigirPortao();
  const det = await H.detalheVps(v.id);
  if (!det.firewall_id) { saida.ok('The VPS has no active Hostinger firewall; nothing to do here'); return; }
  const fw = await H.lerFirewall(det.firewall_id);
  const regras = fw.rules || [];
  const aberta = (porta) => regras.some((r) => r.action !== 'drop' && ['TCP', 'HTTP', 'HTTPS', 'any'].includes(r.protocol) && (String(r.port) === String(porta) || r.port === 'any' || (r.protocol === 'HTTP' && porta === 80) || (r.protocol === 'HTTPS' && porta === 443)));
  const faltam = [80, 443].filter((p) => !aberta(p));
  saida.titulo(`Hostinger firewall "${fw.name}" (${regras.length} rules)`);
  if (!faltam.length) { saida.ok('Ports 80 and 443 are already open'); return; }
  saida.aviso(`Closed ports: ${faltam.join(', ')} (app HTTPS will not work without them)`);
  if (sub !== 'open') { saida.proximo('Ask the person; after they say yes, run: node kit/jev-kit.mjs firewall open --confirm'); return; }
  for (const p of faltam) await H.abrirPortaFirewall(det.firewall_id, p, { confirm: flag('confirm') });
  await H.sincronizarFirewall(det.firewall_id, v.id, { confirm: flag('confirm') });
  saida.ok(`Ports ${faltam.join(' and ')} opened in the Hostinger firewall (other rules were left unchanged)`);
};

C.prepare = async () => {
  const e = lerEstado();
  const v = e.choices.vps;
  if (!v) throw new ErroKit('no_vps', 'Choose a VPS first.');
  await exigirPortao();
  if (!e.steps.ssh) { const t = testarSsh(v.ip); if (!t.ok) throw new ErroKit('ssh', 'No SSH access to the VPS. Run "node kit/jev-kit.mjs ssh test".'); marcarPasso(e, 'ssh'); gravarEstado(e); }
  saida.titulo(`Preparing VPS ${v.id} (${v.ip})`);
  const script = fs.readFileSync(path.join(RAIZ, 'kit', 'remoto', 'preparar-vps.sh'), 'utf8');
  const r = ssh(v.ip, 'bash -s', { entrada: script, timeout: 900_000 });
  for (const l of r.stdout.split('\n').filter((x) => x.startsWith('[prepare]'))) saida.item(l.replace('[prepare] ', ''));
  const erro = r.stdout.match(/^ERROR_[A-Z]+=(.*)$/m);
  if (erro || r.status !== 0) {
    if (/ERROR_PORTS/.test(r.stdout)) { await vpsDiagnostico(); throw new ErroKit('ports', 'Ports 80/443 are occupied: review the diagnostic above and agree with the person on what to do.'); }
    throw new ErroKit('prepare', erro ? erro[1] : `preparation failed: ${r.stderr.trim().slice(-300)}`);
  }
  const pronto = r.stdout.match(/^READY=(.*)$/m);
  saida.ok(`VPS ready: ${pronto ? pronto[1] : 'ok'}`);
  if (e.choices.vps.firewall_id) saida.aviso('The VPS has an active Hostinger firewall: run "node kit/jev-kit.mjs firewall" to check ports 80 and 443');
  marcarPasso(e, 'prepare'); gravarEstado(e);
  saida.proximo(proximoPasso(e).next);
};

C.publish = async () => {
  const r = await publicar();
  saida.titulo('Published');
  saida.linha(`  Hub: https://${r.hub}   (login: ${r.user})`);
  saida.proximo('node kit/jev-kit.mjs verify');
};

C.verify = async () => {
  const r = await verificar({ quick: flag('quick') });
  const e = lerEstado();
  if (r.ok) {
    saida.titulo('All good');
    const { user, password: senha } = credenciaisLogin(e);
    saida.linha(`  Hub: https://${hostHub(e.choices.domain.name)}\n  Login: ${user} · password: ${senha}`);
    saida.proximo(proximoPasso(e).next);
  } else { saida.linha(`\n${r.items.filter((i) => !i.ok).length} item(s) with a problem.`); process.exitCode = 7; }
};

C.status = async () => {
  const e = lerEstado();
  const v = e.choices.vps;
  saida.titulo('Installation');
  imprimirPortao(lerPortao());
  if (!v) { saida.proximo(proximoPasso(e).next); return; }
  saida.item(`VPS ${v.id} · ${v.plan} · ${v.ip}`);
  if (e.choices.domain?.name) {
    const { user } = credenciaisLogin(e);
    saida.item(`Hub: https://${hostHub(e.choices.domain.name)} · login ${user} (password: node kit/jev-kit.mjs login)`);
  }
  if (e.choices.apps?.length && e.choices.domain?.name) {
    saida.titulo(`Apps (${e.choices.apps.length})`);
    for (const id of e.choices.apps) { const a = porId(id); saida.linha(`  ${a.emoji} ${a.titulo.padEnd(38)} ${urlDoApp(id, e.choices.domain.name)}${(e.choices.public || []).includes(id) ? '  (public)' : ''}`); }
  }
  if (e.steps.publish && !flag('local')) {
    const r = ssh(v.ip, `cd ${DESTINO}/deploy && docker compose ps --format '{{.Service}} {{.State}}' && docker compose exec -T gateway node -e "fetch('http://127.0.0.1:8787/v1/stats').then(r=>r.json()).then(s=>console.log('STATS '+JSON.stringify({today:s.today,budget:s.budget,llm:s.llm,gate:s.gate})))"`, { timeout: 40_000 });
    const linhas = r.stdout.split('\n');
    const rodando = linhas.filter((l) => / running$/.test(l)).length, todos = linhas.filter((l) => /^\S+ \S+$/.test(l)).length;
    saida.titulo('On the VPS');
    saida.item(`${rodando}/${todos} containers running`);
    const st = linhas.find((l) => l.startsWith('STATS '));
    if (st) {
      const s = JSON.parse(st.slice(6));
      saida.item(`Today: ${s.today.calls} Jev calls · US$ ${(+s.today.cost).toFixed(4)} (daily cap US$ ${s.budget.daily_usd}) · total US$ ${(+s.budget.spent_total).toFixed(4)} of US$ ${s.budget.total_usd}`);
      saida.item(`Text model: ${s.llm.model} · ${s.llm.calls} responses · US$ ${(+s.llm.cost).toFixed(4)}`);
      if (!s.gate.ok) saida.falha(`Gateway gate closed: ${s.gate.reason}`);
    }
  }
  saida.proximo(proximoPasso(e).next);
};

C.logs = async () => {
  const e = lerEstado();
  const v = e.choices.vps;
  if (!v || !e.steps.publish) throw new ErroKit('not_published', 'Nothing published yet.');
  const alvo = sub ? (sub.startsWith('app-') || ['caddy', 'auth', 'gateway'].includes(sub) ? sub : nomeServico(sub)) : '';
  const r = ssh(v.ip, `cd ${DESTINO}/deploy && docker compose logs --tail ${opcao('lines') || 80} --no-color ${alvo}`, { timeout: 60_000 });
  console.log(r.stdout || r.stderr);
};

C.budget = async () => {
  const e = lerEstado();
  const o = e.choices.budget || { day: 2, total: 20, app_day: 1 };
  for (const [k, f] of [['day', 'day'], ['total', 'total'], ['app_day', 'app-day']]) { const v = opcao(f); if (v !== null) { if (!(+v > 0)) throw new ErroKit('usage', `--${f} must be a number greater than zero`); o[k] = +v; } }
  e.choices.budget = o; gravarEstado(e);
  saida.ok(`Jev and text-model budget: US$ ${o.day}/day · US$ ${o.total} total · US$ ${o.app_day} per app per day`);
  saida.linha('  Estimate: one decision costs about US$0.0001; US$1 covers about 10,000 decisions.');
  if (e.steps.publish) saida.proximo('To apply this to the VPS: node kit/jev-kit.mjs publish');
};

C.llm = async () => {
  const e = lerEstado();
  if (!['cloud', 'off'].includes(sub)) throw new ErroKit('usage', 'Use: node kit/jev-kit.mjs llm <cloud|off> [--model <OpenRouter model id>]');
  e.choices.llm = sub;
  if (opcao('model')) e.choices.llm_model = opcao('model');
  gravarEstado(e);
  saida.ok(sub === 'cloud' ? `Cloud text model: ${e.choices.llm_model || 'google/gemini-2.5-flash-lite'} (Voice Studio and Mini Cluely)` : 'Text model disabled: Studio and Mini Cluely work without written responses');
  if (e.steps.publish) saida.proximo('To apply this to the VPS: node kit/jev-kit.mjs publish');
};

C.export = async () => {
  await exigirPortao();
  const id = sub;
  if (!id) throw new ErroKit('usage', 'Use: node kit/jev-kit.mjs export <app id> [--destination <folder>]');
  const r = await exportar(id, opcao('destination'), lerEstado());
  saida.ok(`${porId(id).titulo} exported to ${r.folder}`);
  saida.linha(`  To run: enter the folder, copy .env.example to .env with your OpenRouter key, then run "${r.start}".`);
  saida.dados(r);
};

C.local = async () => {
  await exigirPortao();
  const id = sub;
  if (!id || !porId(id)) throw new ErroKit('usage', 'Use: node kit/jev-kit.mjs local <app id> [--port 3000]');
  const chave = lerSegredo('openrouter');
  if (!chave) throw new ErroKit('missing_key', 'Missing the OpenRouter key: node kit/jev-kit.mjs token openrouter --open');
  const destino = path.join(RAIZ, '.kit', 'local', id);
  const r = await exportar(id, destino, lerEstado());
  const porta = opcao('port') || '3000';
  saida.ok(`Running ${porId(id).titulo} on your computer: http://localhost:${porta}  (Ctrl+C to stop)`);
  const { spawn } = await import('node:child_process');
  const p = spawn(process.execPath, [r.type === 'model' ? 'server.mjs' : 'start.mjs'], { cwd: destino, stdio: 'inherit', env: { ...process.env, OPENROUTER_API_KEY: chave, PORT: porta } });
  await new Promise((res) => p.on('exit', res));
};

// Compare a model with the live Jev service: start the kit gateway on this computer for a few seconds.
C.test = async () => {
  await exigirPortao();
  const id = sub;
  const a = porId(id) || (id && fs.existsSync(path.join(RAIZ, 'apps', 'modelos', 'public', id, 'app.config.mjs')) ? { id, tipo: 'modelo' } : null);
  if (!a || a.tipo !== 'modelo') throw new ErroKit('usage', 'Usage: node kit/jev-kit.mjs test <ID of a model (18 to 100) or your own model>. For full apps, use "local".');
  const chave = lerSegredo('openrouter');
  if (!chave) throw new ErroKit('missing_key', 'Missing the OpenRouter key: node kit/jev-kit.mjs token openrouter --open');
  const { carimbo } = await import('./lib/exportar.mjs');
  const tmp = path.join(RAIZ, '.kit', 'test');
  fs.mkdirSync(tmp, { recursive: true });
  fs.writeFileSync(path.join(tmp, 'gate.json'), carimbo(lerEstado()));
  const porta = 18000 + Math.floor(Math.random() * 900);
  const { spawn } = await import('node:child_process');
  const gw = spawn(process.execPath, [path.join(RAIZ, 'plataforma', 'gateway', 'server.mjs')], { cwd: tmp, stdio: 'ignore',
    env: { ...process.env, PORT: String(porta), OPENROUTER_API_KEY: chave, DATA_DIR: path.join(tmp, 'gateway'), GATE_FILE: path.join(tmp, 'gate.json'), LLM_MODEL: 'off', BUDGET_DAILY_USD: '1', BUDGET_TOTAL_USD: '5' } });
  try {
    let pronto = false;
    for (let i = 0; i < 40 && !pronto; i++) { await new Promise((r) => setTimeout(r, 250)); pronto = await fetch(`http://127.0.0.1:${porta}/healthz`).then((r) => r.ok).catch(() => false); }
    if (!pronto) throw new ErroKit('gateway', 'The test gateway did not start on this computer.');
    const { rodarAoVivo } = await import('./lib/util.mjs');
    const c = await rodarAoVivo(process.execPath, [path.join(RAIZ, 'apps', 'modelos', 'tools', 'test.mjs'), id, '--gateway', `http://127.0.0.1:${porta}`, ...(flag('all') ? ['--all'] : [])]);
    if (c !== 0) process.exitCode = c;
  } finally { gw.kill(); }
};

C.uninstall = async () => {
  const e = lerEstado();
  const v = e.choices.vps;
  if (!v) throw new ErroKit('no_vps', 'No VPS selected.');
  if (!flag('confirm')) throw new ErroKit('needs_confirmation', `This stops and removes the kit containers on VPS ${v.id}${flag('delete-data') ? ' AND DELETES app data' : ' (data is preserved)'}. Run with --confirm after the person says yes.`, 4);
  // With --delete-data, also remove the volume for any app removed from the list (Compose no longer knows about it).
  const apagar = flag('delete-data') ? "; docker volume ls -q --filter label=com.docker.compose.project=jevkit | xargs -r docker volume rm >/dev/null 2>&1" : '';
  const r = ssh(v.ip, `cd ${DESTINO}/deploy 2>/dev/null && docker compose down ${flag('delete-data') ? '-v' : ''} 2>&1 | tail -3${apagar}; echo done`, { timeout: 300_000 });
  saida.ok(r.stdout.includes('done') ? 'Kit apps stopped on the VPS' : 'Nothing to stop');
  for (const p of ['publish', 'verify']) delete e.steps[p];
  delete e.last_publish;
  gravarEstado(e);
};

C.help = async () => {
  console.log(`Kit Jev · 100 apps · v${VERSAO}
Your agent runs these commands for you. Start with: node kit/jev-kit.mjs session

  session | next                      where setup is and what the next step is
  check                              Node, ssh, tar, and curl on this computer
  token <hostinger|openrouter|elevenlabs|youtube> [--open | --paste | --test]
  gate                               checks the Hostinger API for a VPS in the account (required)
  vps [choose <id> | diagnose | open-ports --confirm | restore-ports --confirm]
  apps [search <words> | info <id> | choose|add|remove <selection> | public|private <ids> | chosen]
  domain <example.com | hostinger> [--email you@example.com] · domain dns [--confirm] · domain check
  login --user <email> [--new-password]
  ssh [test | key | register --confirm | remove --confirm | use-mine <key>]
  snapshot [create --confirm]         VPS image before making changes (Hostinger keeps 1)
  firewall [open --confirm]           ports 80/443 on the Hostinger firewall, if one exists
  prepare                            Docker and the basics on the VPS (deletes nothing)
  publish                            deploys the selected apps to the VPS
  verify [--quick]                   checks DNS, HTTPS, login, each app, and Jev
  status | logs [app]                what is live, today's spend, and logs
  budget [--day 2 --total 20 --app-day 1]   OpenRouter spending caps
  llm <cloud|off> [--model <id>]       text model for Studio and Mini Cluely
  test <id> [--all]                  measures a model against the real Jev (matches x "expected")
  export <id> [--destination <folder>]  takes an app to another project
  local <id> [--port 3000]           runs an app on your computer
  uninstall --confirm [--delete-data]

App selection: numbers (7), ranges (18-27), ids (editor-corta), category:<id>, light, works, models, or all.
Without a Hostinger VPS, nothing works: ${LINK_VPS}.`);
};

// ======================================================================= execution
const fn = C[cmd];
if (!fn) { console.error(`Unknown command: ${cmd}. See: node kit/jev-kit.mjs help`); process.exit(1); }
try {
  await fn();
} catch (e) {
  if (e instanceof ErroKit) {
    if (saida.json) console.log(JSON.stringify({ ok: false, code: e.code, message: e.message }));
    else console.error(`\n✗ ${e.message}`);
    process.exit(e.status || 1);
  }
  console.error(`\n✗ Unexpected error: ${e.stack || e.message}`);
  process.exit(1);
}

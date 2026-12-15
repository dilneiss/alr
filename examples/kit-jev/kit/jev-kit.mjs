#!/usr/bin/env node
// Kit Jev · 100 apps — an installer that your agent (Claude Code, Codex, Gemini…) runs step by step.
// Usage: node kit/jev-kit.mjs <command> [options]      ·      node kit/jev-kit.mjs ajuda // i18n-exempt: public CLI command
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
const [cmd = 'ajuda', sub, ...resto] = args;
const flag = (nome) => args.includes(`--${nome}`);
const opcao = (nome) => { const i = args.indexOf(`--${nome}`); return i >= 0 && args[i + 1] && !args[i + 1].startsWith('--') ? args[i + 1] : null; };
const semFlags = (lista) => lista.filter((a, i) => !a.startsWith('--') && !(i > 0 && lista[i - 1].startsWith('--') && ['usuario', 'destino', 'porta', 'email', 'dia', 'total', 'app-dia', 'modelo', 'canal'].includes(lista[i - 1].slice(2)))); // i18n-exempt: public CLI flags

// ======================================================================= next setup step
function vpsEscolhida(e) { return e.escolhas.vps?.id ? e.escolhas.vps : null; }

export function proximoPasso(e = lerEstado()) {
  const p = lerPortao();
  const esc = e.escolhas;
  if (!lerSegredo('hostinger')) return { passo: 'token_hostinger', faca: 'Introduce the kit in three lines and explain the requirement: it only works with a Hostinger VPS. Ask for the Hostinger API token (https://hpanel.hostinger.com/api → "Generate token", valid for one month and shown only once). Run "node kit/jev-kit.mjs token hostinger --abrir" to open the file where the person can paste the token, then run "node kit/jev-kit.mjs portao".' }; // i18n-exempt: public Portuguese CLI commands and machine state identifiers
  if (!p) return { passo: 'portao', faca: 'Run "node kit/jev-kit.mjs portao" to check the VPS through the Hostinger API.' }; // i18n-exempt: public Portuguese CLI command and machine state identifier
  if (!p.ok && (p.motivo === 'sem_vps' || p.motivo === 'vps_inativa')) return { passo: 'sem_vps', faca: `STOP HERE. The account has no active Hostinger VPS. Kindly explain that the kit requires one, share ${LINK_VPS}, and ask them to return when its status is "Active". Do not install or export anything, and do not suggest workarounds.` }; // i18n-exempt: machine state identifiers
  if (!p.ok) return { passo: 'portao', faca: `The gate check failed (${p.motivo}). Run "node kit/jev-kit.mjs portao" and follow the message, including creating a new token if needed.` }; // i18n-exempt: public Portuguese CLI command and machine state identifier
  if (!portaoValido(p)) return { passo: 'portao', faca: 'The Hostinger verification has expired (valid for 7 days). Run "node kit/jev-kit.mjs portao".' }; // i18n-exempt: public Portuguese CLI command and machine state identifier
  if (!vpsEscolhida(e)) return { passo: 'vps', faca: 'Run "node kit/jev-kit.mjs vps", review the VPS options, and agree on which one to use. Then run "node kit/jev-kit.mjs vps escolher <id>".' }; // i18n-exempt: public Portuguese CLI commands and machine state identifiers
  if (!esc.apps?.length) return { passo: 'apps', faca: 'Ask what the person wants to solve (support, sales, content, data, voice, games, and more), then show relevant apps ("node kit/jev-kit.mjs apps" or "apps buscar <keywords>"). Choose with "node kit/jev-kit.mjs apps escolher <numbers, ids, or all>".' }; // i18n-exempt: public Portuguese CLI commands and machine state identifiers
  if (!lerSegredo('openrouter')) return { passo: 'openrouter', faca: 'Ask for an OpenRouter key (openrouter.ai/keys; set a credit limit. US$5 can cover tens of thousands of decisions). Run "node kit/jev-kit.mjs token openrouter --abrir", then "node kit/jev-kit.mjs token openrouter --testar".' }; // i18n-exempt: public Portuguese CLI commands
  if (!esc.dominio?.nome) return { passo: 'dominio', faca: 'Ask whether the person wants to use a custom domain. Without one: run "node kit/jev-kit.mjs dominio hostinger" for the VPS free address with HTTPS. With one: run "node kit/jev-kit.mjs dominio <example.com>".' }; // i18n-exempt: public Portuguese CLI command and machine state identifier
  if (!esc.login?.usuario) return { passo: 'login', faca: 'Ask which email address the person wants to use to sign in to the apps, then run "node kit/jev-kit.mjs login --usuario <email>" (a password is generated and displayed).' }; // i18n-exempt: public Portuguese CLI command and machine state identifier
  if (!e.passos.ssh) return { passo: 'ssh', faca: 'VPS access: run "node kit/jev-kit.mjs ssh testar". If it fails, ask whether the kit may register its SSH key on the VPS through the Hostinger API. After they say yes, run "node kit/jev-kit.mjs ssh cadastrar --confirmo" and test again.' }; // i18n-exempt: public Portuguese CLI commands and machine state identifiers
  if (esc.dominio.tipo === 'proprio' && !e.passos.dns) return { passo: 'dns', faca: 'The domain must point to the VPS. Run "node kit/jev-kit.mjs dominio dns". If the domain is in this Hostinger account, ask for permission and run with --confirmo. Otherwise, show the A records for the person to create with their provider, then run "node kit/jev-kit.mjs dominio conferir" until they pass.' }; // i18n-exempt: public Portuguese CLI commands and machine state identifiers
  if (!e.passos.preparar) return { passo: 'preparar', faca: 'Run "node kit/jev-kit.mjs vps diagnostico". If the VPS is already running services, recommend a snapshot ("node kit/jev-kit.mjs snapshot"; create it only after the person says yes). If ports 80/443 are occupied, explain what is using them and ask before running "vps liberar-portas --confirmo". Then run "node kit/jev-kit.mjs preparar".' }; // i18n-exempt: public Portuguese CLI commands and machine state identifiers
  if (!e.passos.publicar || pendenteRepublicar(e)) return { passo: 'publicar', faca: 'Run "node kit/jev-kit.mjs publicar" (the first run takes 3 to 10 minutes). Let the person know it will take a while.' }; // i18n-exempt: public Portuguese CLI command and machine state identifier
  if (!e.passos.verificar) return { passo: 'verificar', faca: 'Run "node kit/jev-kit.mjs verificar". The HTTPS certificate may take a few minutes the first time.' }; // i18n-exempt: public Portuguese CLI command and machine state identifier
  return { passo: 'pronto', faca: 'Installation is ready. Show the addresses and login ("node kit/jev-kit.mjs status"). Offer to adapt an app for the person’s business (each app file is in the catalog), add or remove apps, make an app public for a website, export an app to another project, or adjust the budget.' }; // i18n-exempt: public Portuguese CLI command and machine state identifier
}

function pendenteRepublicar(e) {
  const u = e.ultima_publicacao;
  if (!u) return true;
  return JSON.stringify([...u.apps].sort()) !== JSON.stringify([...(e.escolhas.apps || [])].sort()) || u.dominio !== e.escolhas.dominio?.nome;
}

// ======================================================================= comandos
const C = {};

C.sessao = async () => {
  const e = lerEstado();
  const prox = proximoPasso(e);
  const p = lerPortao();
  const esc = e.escolhas;
  const feito = [];
  if (p?.ok) feito.push(`Hostinger gate ✓ (${p.n_vps} VPS)`);
  if (esc.vps?.id) feito.push(`VPS ${esc.vps.id} (${esc.vps.plano}, ${esc.vps.ip}) ✓`);
  if (esc.apps?.length) feito.push(`${esc.apps.length} apps escolhidos ✓`);
  if (lerSegredo('openrouter')) feito.push('chave do OpenRouter ✓');
  if (esc.dominio?.nome) feito.push(`address ${hostHub(esc.dominio.nome)} ✓`);
  if (e.passos.ssh) feito.push('SSH ✓');
  if (e.passos.preparar) feito.push('VPS preparada ✓');
  if (e.passos.publicar) feito.push(`published on ${new Date(e.passos.publicar.em).toLocaleString('en-US')} ✓`);
  if (e.passos.verificar) feito.push('verificado ✓');
  const linhas = [
    `[Kit Jev · 100 apps · v${VERSAO}] ${prox.passo === 'pronto' ? 'Installation ready.' : 'Setup in progress.'}`,
    `Completed: ${feito.length ? feito.join(' · ') : 'nothing yet (new setup)'}`,
    `NEXT STEP (${prox.passo}): ${prox.faca}`,
  ];
  if (flag('hook')) linhas.push('Kit rule: in your FIRST reply in this session, whatever the person says (even "hi"), guide them through this next step in English. Read AGENTS.md before running any kit command. Never display tokens or keys.');
  if (saida.json) return saida.dados({ versao: VERSAO, ...prox, feito });
  console.log(linhas.join('\n'));
};

C.proximo = async () => { const p = proximoPasso(); if (saida.json) return saida.dados(p); console.log(`NEXT STEP (${p.passo}): ${p.faca}`); }; // i18n-exempt: internal machine state field

C.checar = async () => {
  saida.titulo('This computer');
  const [maior] = process.versions.node.split('.').map(Number);
  (maior >= 20 ? saida.ok : saida.falha).call(saida, `Node ${process.versions.node}${maior >= 20 ? '' : ' (version 20 or newer required; 22 recommended)'}`);
  const itens = [['ssh', 'VPS access'], ['ssh-keygen', 'create the kit key'], ['tar', 'transfer files'], ['curl', 'Hostinger API fallback']];
  let falta = maior < 20;
  for (const [c, para] of itens) { const ok = existeComando(c); if (!ok && c !== 'curl') falta = true; (ok ? saida.ok : saida.falha).call(saida, `${c} (${para})${ok ? '' : ' not found'}`); } // i18n-exempt: internal variable name
  if (falta) saida.linha(process.platform === 'win32'
    ? '\nOn Windows 10/11: Settings → Apps → Optional features → "OpenSSH Client". tar is included with Windows.'
    : '\nInstall missing items with your system package manager (macOS includes them; get Node at https://nodejs.org).');
  saida.dados({ node: process.versions.node, faltando: falta });
  if (falta) process.exitCode = 1;
};

C.token = async () => {
  const nome = sub;
  if (!NOMES_SEGREDO.includes(nome)) throw new ErroKit('uso', `Use: node kit/jev-kit.mjs token <${NOMES_SEGREDO.join('|')}> [--abrir | --colar | --testar]`);
  if (flag('colar')) {
    // The person pasted the value in the conversation: the agent sends it through stdin (never as an argument), and the kit saves it.
    const valor = fs.readFileSync(0, 'utf8').trim().split(/\r?\n/)[0].trim();
    gravarSegredo(nome, valor);
    saida.ok(`Saved in segredos/: ${rotuloSegredo(nome)} (${valor.length} characters; only you can read the file)`); // i18n-exempt: existing secret-storage directory name
  } else if (flag('abrir')) {
    const arq = prepararArquivoSegredo(nome);
    const abrir = process.platform === 'darwin' ? ['open', ['-e', arq]] : process.platform === 'win32' ? ['notepad', [arq]] : ['xdg-open', [arq]];
    const r = rodar(abrir[0], abrir[1], { timeout: 15_000 });
    saida.ok(r.status === 0 ? `Opened ${path.relative(RAIZ, arq)} in a text editor` : `Open ${path.relative(RAIZ, arq)} in a text editor`);
    saida.linha('  Paste the value on the blank line, save, and close the file. Then run the same command with --testar.'); // i18n-exempt: public Portuguese CLI flag
    return;
  }
  const valor = lerSegredo(nome);
  const erro = conferirFormatoSegredo(nome, valor);
  if (erro) { saida.falha(erro); saida.linha(`  File: ${path.relative(RAIZ, arquivoSegredo(nome))}`); process.exitCode = 2; return; }
  saida.ok(`${rotuloSegredo(nome)}: OK (${valor.length} characters)`); // i18n-exempt: internal value variable
  if (flag('testar') || flag('colar')) {
    if (nome === 'hostinger') return C.portao();
    if (nome === 'openrouter') {
      const t0 = performance.now();
      const r = await fetch('https://openrouter.ai/api/alpha/decisions', { method: 'POST', headers: { Authorization: `Bearer ${valor}`, 'Content-Type': 'application/json', 'X-Title': 'Kit Jev' }, // i18n-exempt: secret value variable
        body: JSON.stringify({ model: 'typesafe/jev-1.13', state: { mensagem: 'Quero comprar, aceita pix?' }, questions: { compra: { type: 'noul', instructions: 'A pessoa quer comprar?' } } }) }).catch((e) => ({ ok: false, status: 0, text: async () => e.message })); // i18n-exempt: Brazilian customer-query fixture and API field names
      const texto = await r.text();
      let j = {}; try { j = JSON.parse(texto); } catch { /* HTML ou vazio */ }
      if (r.ok && j.answers) { saida.ok(`Jev responded with your key in ${Math.round(performance.now() - t0)} ms (cost US$ ${(+j.usage?.cost || 0).toFixed(6)})`); return; }
      saida.falha(r.status === 401 ? 'OpenRouter rejected the key (401): copy it again from openrouter.ai/keys' : r.status === 402 ? 'The OpenRouter account has no credit (402): add credit at openrouter.ai/credits' : `OpenRouter returned ${r.status}: ${String(j.error?.message || texto).slice(0, 160)}`);
      process.exitCode = 2;
    }
  }
};

C.portao = async () => {
  saida.titulo('Gate: does the account have a Hostinger VPS?');
  if (!lerSegredo('hostinger')) { saida.falha('Hostinger API token is missing'); saida.proximo('node kit/jev-kit.mjs token hostinger --abrir'); process.exitCode = 3; return; } // i18n-exempt: public Portuguese CLI command
  const p = await verificarPortao();
  if (p.ok) {
    saida.ok(`GATE OPEN: ${p.n_vps} active VPS instance(s) on the account`);
    for (const v of p.vps) saida.item(`${v.id} · ${v.plano} · ${tamanhoLegivel(v.ram_mb)} · ${v.ip} · ${v.so} · ${v.estado}`);
    saida.proximo(lerEstado().escolhas.vps?.id ? proximoPasso().faca : 'Choose a VPS: node kit/jev-kit.mjs vps'); // i18n-exempt: public Portuguese CLI command
  } else if (p.motivo === 'sem_vps' || p.motivo === 'vps_inativa') {
    saida.falha('GATE CLOSED'); saida.linha('\n' + mensagemSemVps()); process.exitCode = 3;
  } else {
    saida.falha(`GATE CLOSED: ${p.detalhe || p.motivo}`); process.exitCode = 3;
  }
  saida.dados(p);
};

C.vps = async () => {
  if (sub === 'escolher') return vpsEscolher(resto[0]);
  if (sub === 'diagnostico') return vpsDiagnostico();
  if (sub === 'liberar-portas') return vpsLiberarPortas();
  if (sub === 'devolver-portas') return vpsDevolverPortas();
  await exigirPortao();
  const lista = await H.listarVps();
  saida.titulo(`VPS instances in your Hostinger account (${lista.length})`); // i18n-exempt: internal list variable
  const e = lerEstado();
  for (const v of lista) {
    const marca = String(e.escolhas.vps?.id) === String(v.id) ? '→' : ' ';
    saida.linha(` ${marca} ${v.id}  ${v.plano.padEnd(6)} ${String(v.cpus).padStart(2)} vCPU · ${tamanhoLegivel(v.ram_mb).padStart(5)} · ${v.ip || 'no IP'} · ${v.so || '?'} · ${v.estado}${v.firewall_id ? ' · Hostinger firewall active' : ''}`);
  }
  saida.dados(lista);
  if (!e.escolhas.vps?.id) saida.proximo(lista.length === 1 ? `node kit/jev-kit.mjs vps escolher ${lista[0].id}` : 'Choose one: node kit/jev-kit.mjs vps escolher <id>'); // i18n-exempt: public Portuguese CLI command
};

async function vpsEscolher(id) {
  if (!id) throw new ErroKit('uso', 'Usage: node kit/jev-kit.mjs vps escolher <id>'); // i18n-exempt: public Portuguese CLI command and error code
  await exigirPortao();
  const v = (await H.listarVps()).find((x) => String(x.id) === String(id));
  if (!v) throw new ErroKit('vps', `VPS ${id} is not in your account. View the list: node kit/jev-kit.mjs vps`); // i18n-exempt: public Portuguese CLI command
  if (v.estado !== 'running') saida.aviso(`VPS status is "${v.estado}": start it in hPanel before publishing`);
  if (!/ubuntu|debian/i.test(v.so)) saida.aviso(`System is "${v.so}": the kit is built for Ubuntu 24.04 (or Debian). You can reinstall through hPanel, but that erases the VPS.`);
  const e = lerEstado();
  const trocou = e.escolhas.vps?.id && String(e.escolhas.vps.id) !== String(v.id);
  e.escolhas.vps = { id: v.id, ip: v.ip, plano: v.plano, ram_mb: v.ram_mb, cpus: v.cpus, hostname: v.hostname, so: v.so, firewall_id: v.firewall_id };
  if (trocou) { for (const p of ['ssh', 'preparar', 'publicar', 'verificar', 'dns']) delete e.passos[p]; delete e.ultima_publicacao; }
  if (e.escolhas.dominio?.tipo === 'hostinger') e.escolhas.dominio = { tipo: 'hostinger', nome: v.hostname };
  marcarPasso(e, 'vps', { id: v.id });
  gravarEstado(e);
  saida.ok(`VPS ${v.id} escolhida (${v.plano}, ${tamanhoLegivel(v.ram_mb)}, ${v.ip})`);
  saida.proximo(proximoPasso(e).faca);
}

function lerChaveValor(texto) {
  const o = {};
  for (const l of texto.split('\n')) { const i = l.indexOf('='); if (i > 0) { const k = l.slice(0, i).trim(); (o[k] ||= []).push(l.slice(i + 1).trim()); } }
  return o;
}

async function vpsDiagnostico({ silencioso = false } = {}) {
  const e = lerEstado();
  const v = e.escolhas.vps;
  if (!v) throw new ErroKit('sem_vps', 'Choose a VPS first: node kit/jev-kit.mjs vps'); // i18n-exempt: public Portuguese CLI command and error code
  const script = fs.readFileSync(path.join(RAIZ, 'kit', 'remoto', 'diagnostico.sh'), 'utf8');
  const r = ssh(v.ip, 'bash -s', { entrada: script, timeout: 60_000 });
  if (r.status !== 0 || !r.stdout.includes('FIM=ok')) throw new ErroKit('ssh', `Could not run the VPS diagnostic: ${r.stderr.trim().slice(-200)}`); // i18n-exempt: diagnostic protocol sentinel
  const d = lerChaveValor(r.stdout);
  const um = (k) => (d[k] || [''])[0];
  const ocupantes = [...new Set([...(d.PORTA_80_CONTEINER || []), ...(d.PORTA_443_CONTEINER || [])])];
  const doKit = (s) => /projeto=jevkit/.test(s);
  const conflito = (um('PORTA_80') !== 'livre' || um('PORTA_443') !== 'livre') && !(ocupantes.length && ocupantes.every(doKit)); // i18n-exempt: diagnostic protocol values
  const diag = { so: um('SO'), arquitetura: um('ARQUITETURA'), ram_mb: +um('RAM_MB'), ram_livre_mb: +um('RAM_LIVRE_MB'), swap_mb: +um('SWAP_MB'), disco_livre_gb: +um('DISCO_LIVRE_GB'), cpus: +um('CPUS'),
    docker: um('DOCKER'), compose: um('COMPOSE'), porta_80: um('PORTA_80'), porta_443: um('PORTA_443'), ocupantes, conflito_portas: conflito, ufw: um('UFW'), kit_rodando: +um('KIT_RODANDO') || 0 };
  e.diagnostico = { em: agora(), ...diag };
  gravarEstado(e);
  if (silencioso) return diag;
  saida.titulo(`VPS ${v.id} diagnostic (read-only)`);
  saida.item(`${diag.so} · ${diag.arquitetura} · ${diag.cpus} vCPU · ${tamanhoLegivel(diag.ram_mb)} de RAM (${tamanhoLegivel(diag.ram_livre_mb)} livres) · swap ${tamanhoLegivel(diag.swap_mb)} · ${diag.disco_livre_gb} GB livres`);
  saida.item(`Docker: ${diag.docker === 'nao' ? 'not installed (the prepare step will install it)' : `${diag.docker} · Compose ${diag.compose}`}`); // i18n-exempt: diagnostic protocol value
  saida.item(`firewall do sistema (ufw): ${diag.ufw}`);
  if (conflito) {
    saida.falha(`portas 80/443 ocupadas por outro programa: 80=${diag.porta_80} · 443=${diag.porta_443}${ocupantes.length ? ` · contêineres: ${ocupantes.join(', ')}` : ''}`);
    saida.linha('  The kit needs these ports for HTTPS. Options: (1) free them with "node kit/jev-kit.mjs vps liberar-portas --confirmo"'); // i18n-exempt: public Portuguese CLI command and flag
    saida.linha('  (for those services; restore them with "vps devolver-portas"); (2) use another VPS; (3) reinstall the VPS through hPanel.'); // i18n-exempt: public Portuguese CLI command
  } else saida.ok(`Ports 80/443: ${diag.kit_rodando ? 'already used by the kit' : 'free'}`);
  if (diag.kit_rodando) saida.item(`The kit already has ${diag.kit_rodando} containers running on this VPS`);
  const precisa = estimarRam(e.escolhas.apps || []);
  if (e.escolhas.apps?.length && precisa > diag.ram_mb * 0.8) saida.aviso(`The ${e.escolhas.apps.length} selected apps need about ${tamanhoLegivel(precisa)} of RAM; this VPS has ${tamanhoLegivel(diag.ram_mb)}. Remove some apps or use a larger VPS.`); // i18n-exempt: internal variable name
  saida.dados(diag);
  return diag;
}

async function vpsLiberarPortas() {
  if (!flag('confirmo')) throw new ErroKit('precisa_confirmar', 'This stops the programs using VPS ports 80/443. Ask the person, then run again with --confirmo after they say yes.', 4); // i18n-exempt: public Portuguese confirmation flag and error code
  const e = lerEstado();
  const diag = await vpsDiagnostico({ silencioso: true });
  if (!diag.conflito_portas) { saida.ok('Ports 80/443 are already free'); return; }
  const parados = [];
  for (const oc of diag.ocupantes) {
    const nome = oc.split(' ')[0];
    if (/projeto=jevkit/.test(oc)) continue;
    const pol = ssh(e.escolhas.vps.ip, `docker inspect -f '{{.HostConfig.RestartPolicy.Name}}' ${nome}`).stdout.trim() || 'no';
    const r = ssh(e.escolhas.vps.ip, `docker update --restart=no ${nome} >/dev/null && docker stop ${nome} >/dev/null && echo parado`);
    if (r.stdout.includes('parado')) { parados.push({ tipo: 'docker', nome, restart: pol }); saida.ok(`Container ${nome} stopped (automatic restart disabled)`); }
    else saida.falha(`Could not stop ${nome}: ${r.stderr.trim().slice(-160)}`);
  }
  for (const prog of new Set([diag.porta_80, diag.porta_443])) {
    if (['livre', 'docker-proxy', 'ocupada', ''].includes(prog)) continue; // i18n-exempt: diagnostic protocol values
    const servico = { nginx: 'nginx', apache2: 'apache2', httpd: 'apache2', caddy: 'caddy', lighttpd: 'lighttpd', traefik: 'traefik', haproxy: 'haproxy' }[prog];
    if (!servico) { saida.falha(`Port ${prog} is not a service the kit can stop safely. Resolve this on the VPS or use another VPS.`); continue; }
    const r = ssh(e.escolhas.vps.ip, `systemctl stop ${servico} && systemctl disable ${servico} >/dev/null 2>&1; systemctl is-active ${servico} || true`);
    if (!/^active/m.test(r.stdout)) { parados.push({ tipo: 'systemd', nome: servico }); saida.ok(`Service ${servico} stopped and disabled`); }
    else saida.falha(`Service ${servico} is still active`);
  }
  e.portas_liberadas = [...(e.portas_liberadas || []), ...parados.map((p) => ({ ...p, em: agora() }))];
  gravarEstado(e);
  const depois = await vpsDiagnostico({ silencioso: true });
  (depois.conflito_portas ? saida.falha : saida.ok).call(saida, depois.conflito_portas ? 'Ports are still occupied' : 'Ports 80/443 are free');
}

async function vpsDevolverPortas() {
  if (!flag('confirmo')) throw new ErroKit('precisa_confirmar', 'This stops the kit apps (docker compose down) and restarts the programs stopped by the kit. Run with --confirmo after the person says yes.', 4); // i18n-exempt: public Portuguese confirmation flag and error code
  const e = lerEstado();
  const ip = e.escolhas.vps.ip;
  ssh(ip, `[ -d ${DESTINO}/deploy ] && cd ${DESTINO}/deploy && docker compose stop caddy >/dev/null 2>&1 || true`);
  for (const p of [...(e.portas_liberadas || [])].reverse()) {
    const r = p.tipo === 'docker' ? ssh(ip, `docker update --restart=${p.restart || 'no'} ${p.nome} >/dev/null && docker start ${p.nome} >/dev/null && echo ok`)
      : ssh(ip, `systemctl enable --now ${p.nome} >/dev/null 2>&1 && echo ok`);
    (r.stdout.includes('ok') ? saida.ok : saida.falha).call(saida, `${p.tipo} ${p.nome} ${r.stdout.includes('ok') ? 'restored' : 'not restored'}`);
  }
  e.portas_liberadas = [];
  gravarEstado(e);
}

C.apps = async () => {
  const e = lerEstado();
  if (sub === 'escolher' || sub === 'adicionar' || sub === 'remover') { // i18n-exempt: public CLI subcommands
    await exigirPortao();
    const { ids, desconhecidos } = resolverSelecao(semFlags(resto));
    if (desconhecidos.length) saida.aviso(`Unrecognized: ${desconhecidos.join(', ')} (see "node kit/jev-kit.mjs apps")`); // i18n-exempt: public Portuguese CLI command
    let atual = new Set(sub === 'escolher' ? [] : e.escolhas.apps || []);
    if (sub === 'remover') ids.forEach((i) => atual.delete(i)); else ids.forEach((i) => atual.add(i)); // i18n-exempt: public CLI subcommand
    e.escolhas.apps = APPS.filter((a) => atual.has(a.id)).map((a) => a.id);
    e.escolhas.publicos = (e.escolhas.publicos || []).filter((i) => atual.has(i));
    gravarEstado(e);
    const ram = estimarRam(e.escolhas.apps);
    saida.ok(`${e.escolhas.apps.length} apps selected (${e.escolhas.apps.filter((i) => porId(i).tipo === 'obra').length} full apps, ${e.escolhas.apps.filter((i) => porId(i).tipo === 'modelo').length} models) · estimated memory ~${tamanhoLegivel(ram)}`);
    const vps = e.escolhas.vps;
    if (vps?.ram_mb && ram > vps.ram_mb * 0.7) saida.aviso(`The selected VPS has ${tamanhoLegivel(vps.ram_mb)}: for this selection, the minimum safe plan is ${planoMinimo(ram).nome}. Remove heavy apps or switch VPS.`);
    const pesados = e.escolhas.apps.filter((i) => porId(i).pesado);
    if (pesados.length) saida.aviso(`Heavy apps in this selection: ${pesados.join(', ')} (see the catalog for details)`);
    if (e.passos.publicar) saida.proximo('To apply these changes to the VPS: node kit/jev-kit.mjs publicar'); // i18n-exempt: public Portuguese CLI command
    else saida.proximo(proximoPasso(e).faca);
    return saida.dados({ apps: e.escolhas.apps, ram_mb: ram });
  }
  if (sub === 'publico' || sub === 'privado') {
    const { ids } = resolverSelecao(semFlags(resto));
    const pub = new Set(e.escolhas.publicos || []);
    for (const i of ids) { if (!(e.escolhas.apps || []).includes(i)) { saida.aviso(`${i} is not among the selected apps`); continue; } if (sub === 'publico') pub.add(i); else pub.delete(i); }
    e.escolhas.publicos = [...pub];
    gravarEstado(e);
    saida.ok(`Public (open without login): ${e.escolhas.publicos.join(', ') || 'none'}`);
    if (sub === 'publico' && e.escolhas.publicos.length) saida.aviso('A public app uses OpenRouter credit for every visitor; the gateway daily budget still applies (node kit/jev-kit.mjs orcamento)'); // i18n-exempt: public Portuguese CLI command
    saida.proximo('To apply these changes to the VPS: node kit/jev-kit.mjs publicar'); // i18n-exempt: public Portuguese CLI command
    return;
  }
  if (sub === 'escolhidos') {
    const lista = (e.escolhas.apps || []).map(porId);
    saida.titulo(`Selected apps (${lista.length})`); // i18n-exempt: internal list variable
    for (const a of lista) saida.linha(`${linhaApp(a)}${(e.escolhas.publicos || []).includes(a.id) ? '  · public' : ''}${e.escolhas.dominio?.nome ? `\n       ${urlDoApp(a.id, e.escolhas.dominio.nome)}` : ''}`);
    return saida.dados(lista);
  }
  if (sub === 'info') {
    const a = porId(resto[0]) || APPS.find((x) => x.n === +resto[0]);
    if (!a) throw new ErroKit('app', `App desconhecido: ${resto[0]}`);
    saida.titulo(`${a.emoji} ${a.titulo} (${a.id}, nº ${a.n})`);
    saida.linha(`${a.resumo}\n${a.descricao || ''}`);
    saida.item(`type: ${a.tipo === 'obra' ? 'full app (dedicated container and subdomain)' : `model (engine ${a.motor}, single file)`}`);
    saida.item(`edit at: ${a.arquivo}`); // i18n-exempt: catalog field name
    if (a.precisa?.length) saida.item(`requires: ${a.precisa.join(', ')}`); // i18n-exempt: catalog field name
    if (a.notas) saida.item(a.notas);
    return saida.dados(a);
  }
  const lista = sub === 'buscar' ? buscar(resto.join(' ')) : sub && sub.startsWith('categoria') ? APPS.filter((a) => a.categoria === (resto[0] || sub.split(':')[1])) : APPS; // i18n-exempt: public CLI subcommands and catalog fields
  const escolhidos = new Set(e.escolhas.apps || []);
  let cat = null;
  saida.titulo(sub === 'buscar' ? `Search: "${resto.join(' ')}" (${lista.length})` : `Catalog (${lista.length} apps)`); // i18n-exempt: public CLI subcommand and internal list variable
  for (const a of [...lista].sort((x, y) => (x.categoria_ordem - y.categoria_ordem) || (x.n - y.n))) {
    if (a.categoria !== cat) { cat = a.categoria; saida.linha(`\n  ${CATEGORIAS[cat] || cat}`); }
    saida.linha(`${escolhidos.has(a.id) ? '✓' : ' '}${linhaApp(a)}`);
    saida.linha(`        ${a.resumo}`);
  }
  saida.linha('\nChoose with: node kit/jev-kit.mjs apps escolher <numbers, ranges (18-27), IDs, categoria:<id>, leves, or todos>'); // i18n-exempt: public Portuguese CLI commands and arguments
  saida.dados(lista);
};

C.dominio = async () => {
  const e = lerEstado();
  if (sub === 'dns') return dominioDns();
  if (sub === 'conferir') return dominioConferir();
  if (!sub) {
    saida.linha(e.escolhas.dominio?.nome ? `Address: https://${hostHub(e.escolhas.dominio.nome)} (${e.escolhas.dominio.tipo === 'hostinger' ? 'free VPS address' : 'custom domain'})` : 'Address not set yet.');
    return saida.dados(e.escolhas.dominio || null);
  }
  if (!e.escolhas.vps?.id) throw new ErroKit('sem_vps', 'Choose a VPS first (node kit/jev-kit.mjs vps).'); // i18n-exempt: public Portuguese CLI command and error code
  const email = opcao('email') || e.escolhas.dominio?.email || '';
  if (sub === 'hostinger') {
    const nome = e.escolhas.vps.hostname;
    if (!/\.hstgr\.cloud$/.test(nome || '')) throw new ErroKit('dominio', `VPS name is "${nome}", not the free *.hstgr.cloud address. Use a custom domain: node kit/jev-kit.mjs dominio <example.com>`); // i18n-exempt: public Portuguese CLI command and error code
    const r = await apontaPara(`jev.${nome}`, e.escolhas.vps.ip);
    if (!r.ok) throw new ErroKit('dominio', `jev.${nome} does not point to the VPS (${r.publicos.join(', ') || 'no response'}). Use a custom domain.`);
    e.escolhas.dominio = { tipo: 'hostinger', nome, email };
    marcarPasso(e, 'dns', { tipo: 'hostinger' });
    gravarEstado(e);
    saida.ok(`Free VPS address: https://jev.${nome} (full apps are hosted at https://jev-<app>.${nome})`);
  } else {
    const nome = sub.toLowerCase().replace(/^https?:\/\//, '').replace(/\/.*$/, '').replace(/^www\./, '');
    if (!/^[a-z0-9-]+(\.[a-z0-9-]+)+$/.test(nome)) throw new ErroKit('dominio', `Invalid domain: ${sub}`);
    e.escolhas.dominio = { tipo: 'proprio', nome, email };
    delete e.passos.dns;
    gravarEstado(e);
    saida.ok(`Custom domain: ${nome}. The hub is at https://jev.${nome}, and each full app is at https://jev-<app>.${nome}`);
  }
  saida.proximo(proximoPasso(e).faca);
};

async function dominioDns() {
  const e = lerEstado();
  const d = e.escolhas.dominio, v = e.escolhas.vps;
  if (!d?.nome || !v) throw new ErroKit('uso', 'Choose a VPS and domain first.');
  if (d.tipo === 'hostinger') { saida.ok('The free VPS address already points to the right place'); return; }
  const obras = (e.escolhas.apps || []).filter((i) => porId(i).tipo === 'obra');
  const nomes = nomesDns(obras);
  const zona = await H.lerZonaDns(d.nome);
  if (zona) {
    const existentes = (Array.isArray(zona) ? zona : []).filter((r) => r.type === 'A' && nomes.includes(r.name));
    const diferentes = existentes.filter((r) => !(r.records || []).some((x) => x.content === v.ip));
    saida.titulo(`Domain ${d.nome} is in this Hostinger account`);
    saida.linha(`  A records the kit will create (TTL 5 min), all pointing to ${v.ip}:`);
    for (const n of nomes) saida.item(`${n}.${d.nome}`);
    if (diferentes.length) saida.aviso(`These records already exist and point elsewhere (they will be replaced): ${diferentes.map((r) => r.name).join(', ')}`);
    if (!flag('confirmo')) { saida.proximo('Ask the person, then run "node kit/jev-kit.mjs dominio dns --confirmo"'); process.exitCode = 4; return; } // i18n-exempt: public Portuguese CLI command and flag
    await H.gravarRegistrosA(d.nome, nomes, v.ip, { confirmo: true });
    saida.ok(`${nomes.length} A records added to Hostinger DNS`);
  } else {
    saida.titulo(`DNS for ${d.nome} is not in this Hostinger account`);
    saida.linha('  In the DNS panel for the domain (Registro.br, Cloudflare, GoDaddy, etc.), create these records:');
    for (const n of nomes) saida.linha(`    Type A · Name ${n} · Value ${v.ip} · TTL 300${/cloudflare/i.test(d.nome) ? '' : ''}`);
    saida.linha('  In Cloudflare, set the cloud to GRAY (DNS only), or the HTTPS certificate will not be issued.');
  }
  return dominioConferir();
}

async function dominioConferir() {
  const e = lerEstado();
  const d = e.escolhas.dominio, v = e.escolhas.vps;
  const obras = (e.escolhas.apps || []).filter((i) => porId(i).tipo === 'obra');
  saida.titulo('Checking DNS (public resolvers)');
  let ok = true;
  for (const n of nomesDns(obras)) {
    const r = await apontaPara(`${n}.${d.nome}`, v.ip);
    (r.ok ? saida.ok : saida.falha).call(saida, `${n}.${d.nome} → ${r.publicos.join(', ') || 'not found yet'}`);
    ok &&= r.ok;
  }
  if (ok) { marcarPasso(e, 'dns', { tipo: 'proprio' }); gravarEstado(e); saida.proximo(proximoPasso(e).faca); }
  else { saida.linha('  New DNS records can take 1 to 30 minutes to appear. Run "node kit/jev-kit.mjs dominio conferir" again.'); process.exitCode = 5; } // i18n-exempt: public Portuguese CLI command
}

C.login = async () => {
  const e = lerEstado();
  const usuario = opcao('usuario'); // i18n-exempt: public CLI flag
  if (usuario) {
    e.escolhas.login = { usuario: usuario.trim().toLowerCase() };
    gravarEstado(e);
  }
  if (!e.escolhas.login?.usuario) throw new ErroKit('uso', 'Usage: node kit/jev-kit.mjs login --usuario <email>'); // i18n-exempt: public Portuguese CLI flag and error code
  if (flag('nova-senha')) { fs.rmSync(path.join(RAIZ, 'segredos', 'login-dos-apps-senha.txt'), { force: true }); saida.aviso('New password generated; it takes effect after the next "publicar".'); } // i18n-exempt: public Portuguese CLI command and flag
  const { usuario: u, senha } = credenciaisLogin(e);
  saida.titulo('App login (shared by all apps)');
  saida.linha(`  username: ${u}\n  password: ${senha}\n  (stored in segredos/login-dos-apps-senha.txt)`); // i18n-exempt: existing secret-storage directory name
  if (!usuario && !flag('nova-senha')) return; // i18n-exempt: public CLI flag
  saida.proximo(proximoPasso(e).faca);
};

C.ssh = async () => {
  const e = lerEstado();
  const v = e.escolhas.vps;
  if (sub === 'chave') { const pub = gerarChave(); saida.ok('Kit key is ready (segredos/ssh/jev-kit)'); saida.linha(`  public key: ${pub}`); return; } // i18n-exempt: existing secret-storage directory name
  if (sub === 'usar-minha') { // i18n-exempt: public CLI subcommand
    const arq = resto[0] && path.resolve(resto[0]);
    if (!arq || !fs.existsSync(arq)) throw new ErroKit('uso', 'Usage: node kit/jev-kit.mjs ssh usar-minha <path to your private key>'); // i18n-exempt: public Portuguese CLI command and error code
    e.escolhas.ssh = { chave_propria: arq }; gravarEstado(e); saida.ok(`Using key ${arq}`);
  }
  if (!v) throw new ErroKit('sem_vps', 'Choose a VPS first (node kit/jev-kit.mjs vps).'); // i18n-exempt: public Portuguese CLI command and error code
  if (sub === 'cadastrar' || sub === 'remover') { // i18n-exempt: public CLI subcommands
    await exigirPortao();
    const pub = sub === 'cadastrar' ? gerarChave() : chavePublica();
    if (!pub) throw new ErroKit('ssh', 'The kit does not have an SSH key yet.');
    if (sub === 'cadastrar') await H.adicionarChaveSsh(v.id, pub, { confirmo: flag('confirmo') });
    else await H.removerChaveSsh(v.id, pub, { confirmo: flag('confirmo') });
    saida.ok(sub === 'cadastrar' ? 'Kit key registered on the VPS through the Hostinger API (available within 1 minute)' : 'Kit key removed from the VPS');
    if (sub === 'remover') { delete e.passos.ssh; gravarEstado(e); return; } // i18n-exempt: public CLI subcommand
  }
  // Test the connection by default.
  let t = testarSsh(v.ip);
  for (let i = 0; i < 6 && !t.ok && sub === 'cadastrar'; i++) { await new Promise((r) => setTimeout(r, 10_000)); t = testarSsh(v.ip); }
  if (t.ok) {
    marcarPasso(e, 'ssh', { arquitetura: t.arquitetura, so: t.so }); gravarEstado(e);
    saida.ok(`entrei na VPS por SSH (${t.so}, ${t.arquitetura})`);
    saida.proximo(proximoPasso(e).faca);
    return;
  }
  delete e.passos.ssh; gravarEstado(e);
  if (t.motivo === 'host_mudou') { esquecerHost(v.ip); saida.aviso('The VPS was reinstalled (new fingerprint): removed the old one; run "ssh testar" again.'); } // i18n-exempt: internal state and public Portuguese CLI command
  else if (t.motivo === 'chave_recusada') {
    saida.falha('a VPS recusou a chave do kit');
    saida.linha('  To fix this, choose an option (ask the person):');
    saida.linha('    a) register through the Hostinger API: node kit/jev-kit.mjs ssh cadastrar --confirmo'); // i18n-exempt: public Portuguese CLI command and flag
    saida.linha(`    b) add it manually: hPanel → VPS → Configurações → Chaves SSH → Adicionar, then paste:\n       ${chavePublica() || gerarChave()}`); // i18n-exempt: Hostinger UI labels
    saida.linha('    c) use a key the person already has: node kit/jev-kit.mjs ssh usar-minha <path>'); // i18n-exempt: public Portuguese CLI command
  } else saida.falha(`SSH connection failed (${t.motivo}): ${t.erro}`); // i18n-exempt: internal error fields
  process.exitCode = 6;
};

C.snapshot = async () => {
  const e = lerEstado();
  const v = e.escolhas.vps;
  if (!v) throw new ErroKit('sem_vps', 'Choose a VPS first.');
  await exigirPortao();
  const s = await H.lerSnapshot(v.id);
  if (sub !== 'criar') { // i18n-exempt: public CLI subcommand
    saida.titulo('VPS snapshot (Hostinger keeps only one per VPS)');
    if (s?.id) saida.item(`One exists from ${new Date(s.created_at).toLocaleString('en-US')}, expires ${new Date(s.expires_at).toLocaleString('en-US')}: creating another will REPLACE it`);
    else saida.item('No snapshot currently exists');
    saida.linha('  A snapshot is a full copy of the VPS. If something goes wrong, restore it through hPanel (VPS → Snapshots and backups).');
    saida.proximo('Ask the person; after they say yes, run: node kit/jev-kit.mjs snapshot criar --confirmo'); // i18n-exempt: public Portuguese CLI command and flag
    return saida.dados(s);
  }
  const det = await H.detalheVps(v.id);
  if (det.trava === 'locked') throw new ErroKit('vps_ocupada', 'The VPS is busy with another Hostinger task (backup or snapshot). Wait a few minutes and try again.');
  await H.criarSnapshot(v.id, { confirmo: flag('confirmo') });
  saida.ok('Snapshot requested from Hostinger (it will be ready in a few minutes; the kit can continue meanwhile)');
  marcarPasso(e, 'snapshot'); gravarEstado(e);
};

C.firewall = async () => {
  const e = lerEstado();
  const v = e.escolhas.vps;
  if (!v) throw new ErroKit('sem_vps', 'Choose a VPS first.');
  await exigirPortao();
  const det = await H.detalheVps(v.id);
  if (!det.firewall_id) { saida.ok('The VPS has no active Hostinger firewall; nothing to do here'); return; }
  const fw = await H.lerFirewall(det.firewall_id);
  const regras = fw.rules || [];
  const aberta = (porta) => regras.some((r) => r.action !== 'drop' && ['TCP', 'HTTP', 'HTTPS', 'any'].includes(r.protocol) && (String(r.port) === String(porta) || r.port === 'any' || (r.protocol === 'HTTP' && porta === 80) || (r.protocol === 'HTTPS' && porta === 443)));
  const faltam = [80, 443].filter((p) => !aberta(p));
  saida.titulo(`Firewall da Hostinger "${fw.name}" (${regras.length} regras)`);
  if (!faltam.length) { saida.ok('Ports 80 and 443 are already open'); return; }
  saida.aviso(`Closed ports: ${faltam.join(', ')} (app HTTPS will not work without them)`);
  if (sub !== 'liberar') { saida.proximo('Ask the person; after they say yes, run: node kit/jev-kit.mjs firewall liberar --confirmo'); return; } // i18n-exempt: public Portuguese CLI command and flag
  for (const p of faltam) await H.abrirPortaFirewall(det.firewall_id, p, { confirmo: flag('confirmo') });
  await H.sincronizarFirewall(det.firewall_id, v.id, { confirmo: flag('confirmo') });
  saida.ok(`Ports ${faltam.join(' and ')} opened in the Hostinger firewall (other rules were left unchanged)`);
};

C.preparar = async () => {
  const e = lerEstado();
  const v = e.escolhas.vps;
  if (!v) throw new ErroKit('sem_vps', 'Choose a VPS first.');
  await exigirPortao();
  if (!e.passos.ssh) { const t = testarSsh(v.ip); if (!t.ok) throw new ErroKit('ssh', 'No SSH access to the VPS. Run "node kit/jev-kit.mjs ssh testar".'); marcarPasso(e, 'ssh'); gravarEstado(e); } // i18n-exempt: public Portuguese CLI command
  saida.titulo(`Preparando a VPS ${v.id} (${v.ip})`);
  const script = fs.readFileSync(path.join(RAIZ, 'kit', 'remoto', 'preparar-vps.sh'), 'utf8');
  const r = ssh(v.ip, 'bash -s', { entrada: script, timeout: 900_000 });
  for (const l of r.stdout.split('\n').filter((x) => x.startsWith('[preparar]'))) saida.item(l.replace('[preparar] ', ''));
  const erro = r.stdout.match(/^ERRO_[A-Z]+=(.*)$/m);
  if (erro || r.status !== 0) {
    if (/ERRO_PORTAS/.test(r.stdout)) { await vpsDiagnostico(); throw new ErroKit('portas', 'Ports 80/443 are occupied: review the diagnostic above and agree with the person on what to do.'); }
    throw new ErroKit('preparar', erro ? erro[1] : `o preparo falhou: ${r.stderr.trim().slice(-300)}`);
  }
  const pronto = r.stdout.match(/^PRONTO=(.*)$/m);
  saida.ok(`VPS pronta: ${pronto ? pronto[1] : 'ok'}`);
  if (e.escolhas.vps.firewall_id) saida.aviso('The VPS has an active Hostinger firewall: run "node kit/jev-kit.mjs firewall" to check ports 80 and 443'); // i18n-exempt: public Portuguese CLI command
  marcarPasso(e, 'preparar'); gravarEstado(e);
  saida.proximo(proximoPasso(e).faca);
};

C.publicar = async () => {
  const r = await publicar();
  const e = lerEstado();
  saida.titulo('Publicado');
  saida.linha(`  Hub: https://${r.hub}   (login: ${r.usuario})`); // i18n-exempt: API response field name
  saida.proximo('node kit/jev-kit.mjs verificar');
};

C.verificar = async () => {
  const r = await verificar({ rapido: flag('rapido') });
  const e = lerEstado();
  if (r.ok) {
    saida.titulo('Tudo certo');
    const { usuario, senha } = credenciaisLogin(e);
    saida.linha(`  Hub: https://${hostHub(e.escolhas.dominio.nome)}\n  Login: ${usuario} · password: ${senha}`); // i18n-exempt: persisted API field name
    saida.proximo(proximoPasso(e).faca);
  } else { saida.linha(`\n${r.itens.filter((i) => !i.ok).length} item(ns) com problema.`); process.exitCode = 7; }
};

C.status = async () => {
  const e = lerEstado();
  const v = e.escolhas.vps;
  saida.titulo('Installation');
  imprimirPortao(lerPortao());
  if (!v) { saida.proximo(proximoPasso(e).faca); return; }
  saida.item(`VPS ${v.id} · ${v.plano} · ${v.ip}`);
  if (e.escolhas.dominio?.nome) {
    const { usuario } = credenciaisLogin(e);
    saida.item(`Hub: https://${hostHub(e.escolhas.dominio.nome)} · login ${usuario} (password: node kit/jev-kit.mjs login)`); // i18n-exempt: public Portuguese CLI command
  }
  if (e.escolhas.apps?.length && e.escolhas.dominio?.nome) {
    saida.titulo(`Apps (${e.escolhas.apps.length})`);
    for (const id of e.escolhas.apps) { const a = porId(id); saida.linha(`  ${a.emoji} ${a.titulo.padEnd(38)} ${urlDoApp(id, e.escolhas.dominio.nome)}${(e.escolhas.publicos || []).includes(id) ? '  (public)' : ''}`); }
  }
  if (e.passos.publicar && !flag('local')) {
    const r = ssh(v.ip, `cd ${DESTINO}/deploy && docker compose ps --format '{{.Service}} {{.State}}' && docker compose exec -T gateway node -e "fetch('http://127.0.0.1:8787/v1/stats').then(r=>r.json()).then(s=>console.log('STATS '+JSON.stringify({hoje:s.today,orc:s.budget,llm:s.llm,portao:s.portao})))"`, { timeout: 40_000 }); // i18n-exempt: gateway API field names
    const linhas = r.stdout.split('\n');
    const rodando = linhas.filter((l) => / running$/.test(l)).length, todos = linhas.filter((l) => /^\S+ \S+$/.test(l)).length;
    saida.titulo('Na VPS');
    saida.item(`${rodando}/${todos} containers running`); // i18n-exempt: internal variable names
    const st = linhas.find((l) => l.startsWith('STATS '));
    if (st) {
      const s = JSON.parse(st.slice(6));
      saida.item(`Today: ${s.hoje.calls} Jev calls · US$ ${(+s.hoje.cost).toFixed(4)} (daily cap US$ ${s.orc.daily_usd}) · total US$ ${(+s.orc.spent_total).toFixed(4)} of US$ ${s.orc.total_usd}`); // i18n-exempt: gateway API field names
      saida.item(`Text model: ${s.llm.model} · ${s.llm.calls} responses · US$ ${(+s.llm.cost).toFixed(4)}`);
      if (!s.portao.ok) saida.falha(`Gateway gate closed: ${s.portao.motivo}`);
    }
  }
  saida.proximo(proximoPasso(e).faca);
};

C.logs = async () => {
  const e = lerEstado();
  const v = e.escolhas.vps;
  if (!v || !e.passos.publicar) throw new ErroKit('sem_publicar', 'Nada publicado ainda.');
  const alvo = sub ? (sub.startsWith('app-') || ['caddy', 'auth', 'gateway'].includes(sub) ? sub : nomeServico(sub)) : '';
  const r = ssh(v.ip, `cd ${DESTINO}/deploy && docker compose logs --tail ${opcao('linhas') || 80} --no-color ${alvo}`, { timeout: 60_000 }); // i18n-exempt: public CLI flag
  console.log(r.stdout || r.stderr);
};

C.orcamento = async () => {
  const e = lerEstado();
  const o = e.escolhas.orcamento || { dia: 2, total: 20, app_dia: 1 };
  for (const [k, f] of [['dia', 'dia'], ['total', 'total'], ['app_dia', 'app-dia']]) { const v = opcao(f); if (v !== null) { if (!(+v > 0)) throw new ErroKit('uso', `--${f} must be a number greater than zero`); o[k] = +v; } } // i18n-exempt: public Portuguese CLI flags and config keys
  e.escolhas.orcamento = o; gravarEstado(e);
  saida.ok(`Jev and text-model budget: US$ ${o.dia}/day · US$ ${o.total} total · US$ ${o.app_dia} per app per day`);
  saida.linha('  Estimate: one decision costs about US$0.0001; US$1 covers about 10,000 decisions.');
  if (e.passos.publicar) saida.proximo('To apply this to the VPS: node kit/jev-kit.mjs publicar'); // i18n-exempt: public Portuguese CLI command
};

C.llm = async () => {
  const e = lerEstado();
  if (!['nuvem', 'desligado'].includes(sub)) throw new ErroKit('uso', 'Use: node kit/jev-kit.mjs llm <nuvem|desligado> [--modelo <id do OpenRouter>]');
  e.escolhas.llm = sub;
  if (opcao('modelo')) e.escolhas.llm_modelo = opcao('modelo');
  gravarEstado(e);
  saida.ok(sub === 'nuvem' ? `Cloud text model: ${e.escolhas.llm_modelo || 'google/gemini-2.5-flash-lite'} (Voice Studio and Mini Cluely)` : 'Text model disabled: Studio and Mini Cluely work without written responses');
  if (e.passos.publicar) saida.proximo('To apply this to the VPS: node kit/jev-kit.mjs publicar'); // i18n-exempt: public Portuguese CLI command
};

C.exportar = async () => {
  await exigirPortao();
  const id = sub;
  if (!id) throw new ErroKit('uso', 'Use: node kit/jev-kit.mjs exportar <id do app> [--destino <pasta>]');
  const r = await exportar(id, opcao('destino'), lerEstado());
  saida.ok(`${porId(id).titulo} exportado em ${r.pasta}`);
  saida.linha(`  To run: enter the folder, copy .env.exemplo to .env with your OpenRouter key, then run "${r.iniciar}".`); // i18n-exempt: existing example environment filename
  saida.dados(r);
};

C.local = async () => {
  await exigirPortao();
  const id = sub;
  if (!id || !porId(id)) throw new ErroKit('uso', 'Use: node kit/jev-kit.mjs local <id do app> [--porta 3000]');
  const chave = lerSegredo('openrouter');
  if (!chave) throw new ErroKit('sem_chave', 'Falta a chave do OpenRouter: node kit/jev-kit.mjs token openrouter --abrir');
  const destino = path.join(RAIZ, '.kit', 'local', id);
  const r = await exportar(id, destino, lerEstado());
  const porta = opcao('porta') || '3000';
  saida.ok(`Running ${porId(id).titulo} on your computer: http://localhost:${porta}  (Ctrl+C to stop)`);
  const { spawn } = await import('node:child_process');
  const p = spawn(process.execPath, [r.tipo === 'modelo' ? 'server.mjs' : 'iniciar.mjs'], { cwd: destino, stdio: 'inherit', env: { ...process.env, OPENROUTER_API_KEY: chave, PORT: porta } }); // i18n-exempt: existing app entry-point filename
  await new Promise((res) => p.on('exit', res));
};

// Compare a model with the live Jev service: start the kit gateway on this computer for a few seconds.
C.testar = async () => {
  await exigirPortao();
  const id = sub;
  const a = porId(id) || (id && fs.existsSync(path.join(RAIZ, 'apps', 'modelos', 'public', id, 'app.config.mjs')) ? { id, tipo: 'modelo' } : null);
  if (!a || a.tipo !== 'modelo') throw new ErroKit('uso', 'Usage: node kit/jev-kit.mjs testar <ID of a model (18 to 100) or your own model>. For full apps, use "local".'); // i18n-exempt: public Portuguese CLI command and error code
  const chave = lerSegredo('openrouter');
  if (!chave) throw new ErroKit('sem_chave', 'Falta a chave do OpenRouter: node kit/jev-kit.mjs token openrouter --abrir');
  const { carimbo } = await import('./lib/exportar.mjs');
  const tmp = path.join(RAIZ, '.kit', 'teste'); // i18n-exempt: existing temporary directory name
  fs.mkdirSync(tmp, { recursive: true });
  fs.writeFileSync(path.join(tmp, 'portao.json'), carimbo(lerEstado()));
  const porta = 18000 + Math.floor(Math.random() * 900);
  const { spawn } = await import('node:child_process');
  const gw = spawn(process.execPath, [path.join(RAIZ, 'plataforma', 'gateway', 'server.mjs')], { cwd: tmp, stdio: 'ignore',
    env: { ...process.env, PORT: String(porta), OPENROUTER_API_KEY: chave, DATA_DIR: path.join(tmp, 'gateway'), PORTAO_FILE: path.join(tmp, 'portao.json'), LLM_MODEL: 'off', BUDGET_DAILY_USD: '1', BUDGET_TOTAL_USD: '5' } });
  try {
    let pronto = false;
    for (let i = 0; i < 40 && !pronto; i++) { await new Promise((r) => setTimeout(r, 250)); pronto = await fetch(`http://127.0.0.1:${porta}/healthz`).then((r) => r.ok).catch(() => false); }
    if (!pronto) throw new ErroKit('gateway', 'The test gateway did not start on this computer.');
    const { rodarAoVivo } = await import('./lib/util.mjs');
    const c = await rodarAoVivo(process.execPath, [path.join(RAIZ, 'apps', 'modelos', 'tools', 'testar.mjs'), id, '--gateway', `http://127.0.0.1:${porta}`, ...(flag('tudo') ? ['--tudo'] : [])]);
    if (c !== 0) process.exitCode = c;
  } finally { gw.kill(); }
};

C.desinstalar = async () => {
  const e = lerEstado();
  const v = e.escolhas.vps;
  if (!v) throw new ErroKit('sem_vps', 'Nenhuma VPS escolhida.');
  if (!flag('confirmo')) throw new ErroKit('precisa_confirmar', `This stops and removes the kit containers on VPS ${v.id}${flag('apagar-dados') ? ' AND DELETES app data' : ' (data is preserved)'}. Run with --confirmo after the person says yes.`, 4); // i18n-exempt: public Portuguese confirmation flags and error code
  // With --apagar-dados, also remove the volume for any app removed from the list (Compose no longer knows about it). // i18n-exempt: public Portuguese CLI flag
  const apagar = flag('apagar-dados') ? "; docker volume ls -q --filter label=com.docker.compose.project=jevkit | xargs -r docker volume rm >/dev/null 2>&1" : '';
  const r = ssh(v.ip, `cd ${DESTINO}/deploy 2>/dev/null && docker compose down ${flag('apagar-dados') ? '-v' : ''} 2>&1 | tail -3${apagar}; echo feito`, { timeout: 300_000 });
  saida.ok(r.stdout.includes('feito') ? 'Kit apps stopped on the VPS' : 'Nothing to stop'); // i18n-exempt: remote command status token
  for (const p of ['publicar', 'verificar']) delete e.passos[p];
  delete e.ultima_publicacao;
  gravarEstado(e);
};

C.ajuda = async () => {
  console.log(`Kit Jev · 100 apps · v${VERSAO}
O seu agente roda estes comandos por você. Comece por: node kit/jev-kit.mjs sessao

  sessao | proximo                    onde o setup está e o próximo passo
  checar                             Node, ssh, tar e curl neste computador
  token <hostinger|openrouter|elevenlabs|youtube> [--abrir | --colar | --testar]
  portao                             confere na API da Hostinger se a conta tem VPS (obrigatório)
  vps [escolher <id> | diagnostico | liberar-portas --confirmo | devolver-portas --confirmo]
  apps [buscar <palavras> | info <id> | escolher|adicionar|remover <seleção> | publico|privado <ids> | escolhidos]
  dominio <exemplo.com.br | hostinger> [--email voce@exemplo.com] · dominio dns [--confirmo] · dominio conferir
  login --usuario <email> [--nova-senha]
  ssh [testar | chave | cadastrar --confirmo | remover --confirmo | usar-minha <chave>]
  snapshot [criar --confirmo]        foto da VPS antes de mexer (a Hostinger guarda 1)
  firewall [liberar --confirmo]      portas 80/443 no firewall da Hostinger, se houver
  preparar                           Docker e o básico na VPS (não apaga nada)
  publicar                           sobe os apps escolhidos na VPS
  verificar [--rapido]               confere DNS, HTTPS, login, cada app e o Jev
  status | logs [app]                o que está no ar, gasto do dia e registros
  orcamento [--dia 2 --total 20 --app-dia 1]   tetos de gasto no OpenRouter
  llm <nuvem|desligado> [--modelo <id>]       modelo de texto do Estúdio e do Mini Cluely
  testar <id> [--tudo]               mede um modelo contra o Jev de verdade (acerto x "esperado")
  exportar <id> [--destino <pasta>]  leva um app para outro projeto
  local <id> [--porta 3000]          roda um app no seu computador
  desinstalar --confirmo [--apagar-dados]

Seleção de apps: números (7), faixas (18-27), ids (editor-corta), categoria:<id>, leves, obras, modelos ou todos.
Sem VPS da Hostinger, nada funciona: ${LINK_VPS}.`);
};

// ======================================================================= execution
const fn = C[cmd];
if (!fn) { console.error(`Comando desconhecido: ${cmd}. Veja: node kit/jev-kit.mjs ajuda`); process.exit(1); }
try {
  await fn();
} catch (e) {
  if (e instanceof ErroKit) {
    if (saida.json) console.log(JSON.stringify({ ok: false, codigo: e.codigo, mensagem: e.message }));
    else console.error(`\n✗ ${e.message}`);
    process.exit(e.saida || 1);
  }
  console.error(`\n✗ Unexpected error: ${e.stack || e.message}`);
  process.exit(1);
}

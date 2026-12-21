// Official Hostinger API client (https://developers.hostinger.com), with the kit's safety rules.
//
// The API token is valid for the WHOLE ACCOUNT (there is no read-only token). With it, someone could buy a VPS with the
// registered card, reinstall the system, delete firewall rules, and rewrite DNS. Therefore:
//   • the kit only READS, except for the few writes in the WRITES list (each one small and reversible);
//   • every write requires confirm: true, which the kit only passes when the person said "yes" at that moment (--confirm);
//   • buying, reinstalling, deleting, powering the VPS on/off, changing passwords, and billing are blocked here in code.
import fs from 'node:fs';
import path from 'node:path';
import { lerSegredo, ErroKit, rodar, KIT_DIR, esperar, VERSAO } from './util.mjs';

const BASE = 'https://developers.hostinger.com';
const UA = `jev-kit/${VERSAO}`;

const ESCRITAS = [
  ['POST', /^\/api\/vps\/v1\/virtual-machines\/\d+\/ssh-keys$/, 'register the kit SSH key on the VPS'],
  ['DELETE', /^\/api\/vps\/v1\/virtual-machines\/\d+\/ssh-keys$/, 'remove the kit SSH key from the VPS'],
  ['POST', /^\/api\/vps\/v1\/virtual-machines\/\d+\/snapshot$/, 'create the VPS snapshot (replaces the previous one)'],
  ['POST', /^\/api\/vps\/v1\/firewall\/\d+\/rules$/, 'open a port on the Hostinger firewall'],
  ['POST', /^\/api\/vps\/v1\/firewall\/\d+\/sync\/\d+$/, 'apply the firewall to the VPS'],
  ['PUT', /^\/api\/dns\/v1\/zones\/[a-z0-9.-]+$/, 'create DNS records for your domain'],
  ['POST', /^\/api\/dns\/v1\/zones\/[a-z0-9.-]+\/validate$/, 'validate DNS records (changes nothing)', true],
];

function erroDaApi(status, corpo) {
  const msg = (corpo && (corpo.message || corpo.error)) || '';
  if (status === 401) return new ErroKit('invalid_token', 'Hostinger rejected the token (401). It may have expired, been deleted, or copied only partially.', 2);
  if (status === 403) return new ErroKit('forbidden', `Hostinger denied access (403). ${msg}`.trim(), 2);
  if (status === 404) return Object.assign(new ErroKit('not_found', `Not found on Hostinger (404). ${msg}`.trim()), { status });
  if (status === 422) return new ErroKit('invalid', `Hostinger rejected the request (422): ${JSON.stringify(corpo?.errors || msg).slice(0, 300)}`);
  if (status === 429) return new ErroKit('rate_limit', 'Too many calls in a row to the Hostinger API (429). Wait a minute.');
  return Object.assign(new ErroKit('api', `Hostinger API error ${status}. ${String(msg).slice(0, 200)}`.trim()), { status });
}

// Node fetch; if Hostinger's Cloudflare blocks it (403 "error code: 1010"), try through curl
async function chamar(metodo, caminho, corpo, token) {
  const url = BASE + caminho;
  const headers = { Authorization: `Bearer ${token}`, Accept: 'application/json', 'User-Agent': UA };
  if (corpo !== undefined) headers['Content-Type'] = 'application/json';
  let status, texto;
  try {
    const ctrl = new AbortController();
    const t = setTimeout(() => ctrl.abort(), 30_000);
    const r = await fetch(url, { method: metodo, headers, body: corpo === undefined ? undefined : JSON.stringify(corpo), signal: ctrl.signal });
    clearTimeout(t);
    status = r.status; texto = await r.text();
  } catch (e) {
    status = 0; texto = String(e.message || e);
  }
  if (status === 0 || (status === 403 && /1010|cloudflare/i.test(texto))) {
    const viaCurl = chamarCurl(metodo, url, corpo, token);
    if (viaCurl) ({ status, texto } = viaCurl);
  }
  if (status === 0) throw new ErroKit('no_network', `Could not reach the Hostinger API: ${texto.slice(0, 160)}`);
  let json = null;
  try { json = texto ? JSON.parse(texto) : null; } catch { json = { message: texto.slice(0, 300) }; }
  return { status, json };
}

// The token goes into a temporary header file (it does not appear in the process list)
function chamarCurl(metodo, url, corpo, token) {
  fs.mkdirSync(KIT_DIR, { recursive: true });
  const cab = path.join(KIT_DIR, `.cab-${process.pid}`);
  const dados = path.join(KIT_DIR, `.dados-${process.pid}`);
  fs.writeFileSync(cab, `Authorization: Bearer ${token}\nAccept: application/json\nUser-Agent: ${UA}\nContent-Type: application/json\n`, { mode: 0o600 });
  const args = ['-s', '-X', metodo, '-H', `@${cab}`, '-w', '\n%{http_code}', '--max-time', '30'];
  if (corpo !== undefined) { fs.writeFileSync(dados, JSON.stringify(corpo), { mode: 0o600 }); args.push('--data-binary', `@${dados}`); }
  args.push(url);
  try {
    const r = rodar('curl', args, { timeout: 40_000 });
    if (r.status !== 0) return null;
    const i = r.stdout.lastIndexOf('\n');
    return { status: +r.stdout.slice(i + 1).trim() || 0, texto: r.stdout.slice(0, i) };
  } finally {
    for (const f of [cab, dados]) try { fs.unlinkSync(f); } catch { /* already gone */ }
  }
}

export async function api(metodo, caminho, corpo, { confirm = false, token = lerSegredo('hostinger') } = {}) {
  if (!token) throw new ErroKit('missing_token', 'Missing Hostinger API token (segredos/hostinger-token.txt).', 2);
  if (metodo !== 'GET') {
    const regra = ESCRITAS.find(([m, re]) => m === metodo && re.test(caminho));
    if (!regra) throw new ErroKit('write_forbidden', `The kit does not perform ${metodo} ${caminho} on your Hostinger account (blocked in code).`);
    if (!confirm && !regra[3]) throw new ErroKit('needs_confirmation', `To ${regra[2]}, the person must say "yes" first. Run again with --confirm after their answer.`, 4);
  }
  let { status, json } = await chamar(metodo, caminho, corpo, token);
  if (status === 429) { await esperar(4000); ({ status, json } = await chamar(metodo, caminho, corpo, token)); }
  if (status < 200 || status >= 300) throw erroDaApi(status, json);
  return json;
}

// ---------- VPS ----------
function resumoVps(v) {
  const ip4 = (v.ipv4 || [])[0] || {};
  return {
    id: v.id, plan: v.plan || '', state: v.state, lock: v.actions_lock,
    ram_mb: v.memory, cpus: v.cpus, disk_mb: v.disk,
    ip: ip4.address || null, ip_id: ip4.id || null, ptr: ip4.ptr || null,
    hostname: v.hostname || '', os: (v.template && v.template.name) || '', os_id: v.template && v.template.id,
    firewall_id: v.firewall_group_id ?? null, created_at: v.created_at,
  };
}

export async function listarVps(opts) {
  const lista = await api('GET', '/api/vps/v1/virtual-machines', undefined, opts);
  return (Array.isArray(lista) ? lista : lista?.data || []).map(resumoVps);
}
export async function detalheVps(id) { return resumoVps(await api('GET', `/api/vps/v1/virtual-machines/${+id}`)); }

export async function lerSnapshot(id) {
  try { return await api('GET', `/api/vps/v1/virtual-machines/${+id}/snapshot`); }
  catch (e) { if (e.status === 404 || e.code === 'not_found') return null; throw e; }
}
export async function criarSnapshot(id, { confirm }) { return api('POST', `/api/vps/v1/virtual-machines/${+id}/snapshot`, undefined, { confirm }); }
export async function ultimasAcoes(id) {
  const r = await api('GET', `/api/vps/v1/virtual-machines/${+id}/actions`);
  return Array.isArray(r) ? r : r?.data || [];
}

export async function lerFirewall(id) { return api('GET', `/api/vps/v1/firewall/${+id}`); }
export async function abrirPortaFirewall(fwId, porta, { confirm }) {
  return api('POST', `/api/vps/v1/firewall/${+fwId}/rules`, { protocol: 'TCP', port: String(porta), source: 'any', source_detail: 'any' }, { confirm });
}
export async function sincronizarFirewall(fwId, vmId, { confirm }) { return api('POST', `/api/vps/v1/firewall/${+fwId}/sync/${+vmId}`, undefined, { confirm }); }

export async function chavesSshDaVps(id) {
  const r = await api('GET', `/api/vps/v1/virtual-machines/${+id}/public-keys`);
  return Array.isArray(r) ? r : r?.data || [];
}
export async function adicionarChaveSsh(id, chavePub, { confirm }) {
  return api('POST', `/api/vps/v1/virtual-machines/${+id}/ssh-keys`, { keys: [chavePub.trim()] }, { confirm });
}
export async function removerChaveSsh(id, chavePub, { confirm }) {
  return api('DELETE', `/api/vps/v1/virtual-machines/${+id}/ssh-keys`, { keys: [chavePub.trim()] }, { confirm });
}

// ---------- DNS (only if the domain is in this Hostinger account) ----------
export async function lerZonaDns(dominio) {
  try { return await api('GET', `/api/dns/v1/zones/${encodeURIComponent(dominio)}`); }
  catch (e) { if (['not_found', 'invalid', 'forbidden'].includes(e.code) || e.status === 404) return null; throw e; }
}
export async function gravarRegistrosA(dominio, nomes, ip, { confirm }) {
  const corpo = { overwrite: true, zone: nomes.map((name) => ({ name, type: 'A', ttl: 300, records: [{ content: ip }] })) };
  await api('POST', `/api/dns/v1/zones/${encodeURIComponent(dominio)}/validate`, corpo);
  return api('PUT', `/api/dns/v1/zones/${encodeURIComponent(dominio)}`, corpo, { confirm });
}

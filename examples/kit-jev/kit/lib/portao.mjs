// THE GATE: the kit and the 100 apps only work for people who have a Hostinger VPS.
// The proof is the Hostinger API itself: the person's token must list at least 1 active VPS in their account.
// The result (without the token) is stored in .kit/gate.json, is valid for 7 days, and is refreshed automatically when it expires.
// On the VPS, publish writes the stamp to /etc/jev-kit/gate.json, and the apps' gateway only decides with it present.
import path from 'node:path';
import { KIT_DIR, lerJson, gravarJson, lerSegredo, agora, VERSAO, LINK_VPS, ErroKit, saida } from './util.mjs';
import { listarVps } from './hostinger.mjs';

export const ARQ_PORTAO = path.join(KIT_DIR, 'gate.json');
const VALIDADE_DIAS = 7;
const ESTADOS_MORTOS = new Set(['destroyed', 'destroying', 'suspended', 'suspending', 'error']);

export function mensagemSemVps() {
  return [
    'This kit only works with a Hostinger VPS, and your account does not have an active VPS.',
    '',
    `  1. Order a VPS here: ${LINK_VPS}`,
    '     To start, the KVM 2 (2 vCPU, 8 GB) runs all the light apps with room to spare. Choose the "Ubuntu 24.04" system.',
    '  2. Wait for the VPS to become "Active" in hPanel (about 5 minutes).',
    '  3. Come back here and ask to continue the setup: the gate checks again.',
  ].join('\n');
}

export function lerPortao() { return lerJson(ARQ_PORTAO, null); }

export function portaoValido(p = lerPortao()) {
  if (!p || p.ok !== true || !Array.isArray(p.vps) || !p.vps.length) return false;
  const idade = (Date.now() - Date.parse(p.verified_at)) / 86400e3;
  return idade >= 0 && idade <= VALIDADE_DIAS;
}

// Checks the API now. Returns { ok, reason, vps, ... } and writes the stamp (no secrets).
export async function verificarPortao() {
  const token = lerSegredo('hostinger');
  if (!token) return { ok: false, reason: 'no_token' };
  let vps;
  try { vps = await listarVps({ token }); }
  catch (e) {
    if (e.code === 'invalid_token' || e.code === 'forbidden') return { ok: false, reason: 'invalid_token', detail: e.message };
    return { ok: false, reason: 'api_error', detail: e.message };
  }
  const ativas = vps.filter((v) => !ESTADOS_MORTOS.has(v.state));
  const carimbo = {
    ok: ativas.length > 0,
    reason: ativas.length ? null : (vps.length ? 'vps_inactive' : 'no_vps'),
    verified_at: agora(),
    kit_version: VERSAO,
    n_vps: ativas.length,
    vps: ativas.map((v) => ({ id: v.id, plan: v.plan, state: v.state, ram_mb: v.ram_mb, cpus: v.cpus, disk_mb: v.disk_mb, ip: v.ip, hostname: v.hostname, ptr: v.ptr, os: v.os, firewall_id: v.firewall_id })),
  };
  gravarJson(ARQ_PORTAO, carimbo);
  return carimbo;
}

// For every command that uses the apps: without an open gate, stop here with the explanation.
export async function exigirPortao({ redo = false } = {}) {
  let p = lerPortao();
  if (redo || !portaoValido(p)) {
    if (!lerSegredo('hostinger')) {
      throw new ErroKit('gate_closed', 'Gate closed: the Hostinger API token is missing. Run "node kit/jev-kit.mjs token hostinger" and follow the instructions.', 3);
    }
    p = await verificarPortao();
  }
  if (!p.ok) {
    if (p.reason === 'invalid_token') throw new ErroKit('gate_closed', `Gate closed: ${p.detail || 'invalid Hostinger token.'} Generate a new token in hPanel (Account → API).`, 3);
    if (p.reason === 'api_error') throw new ErroKit('gate_closed', `Gate closed: could not confirm the VPS right now (${p.detail}). Try again in a moment.`, 3);
    throw new ErroKit('gate_closed', mensagemSemVps(), 3);
  }
  return p;
}

export function vpsDoPortao(id, p = lerPortao()) {
  return (p && p.vps || []).find((v) => String(v.id) === String(id)) || null;
}

export function imprimirPortao(p) {
  if (!p) { saida.aviso('gate not checked yet'); return; }
  if (p.ok) saida.ok(`gate open: ${p.n_vps} Hostinger VPS in the account (checked at ${new Date(p.verified_at).toLocaleString('en-US')})`);
  else saida.falha(`gate closed (${p.reason})`);
}

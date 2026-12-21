// SSH access to the VPS with a key used only by the kit (segredos/ssh/jev-kit), without the root password.
// Commands run with the segredos/ssh folder as the current directory and with relative paths: ssh's UserKnownHostsFile
// accepts several space-separated files, so a path with a space ("My Documents") would break.
import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { SEGREDOS, rodar, ErroKit, existeComando, lerEstado } from './util.mjs';

export const DIR_SSH = path.join(SEGREDOS, 'ssh');
const CHAVE = 'jev-kit';

export function chavePublica() {
  try { return fs.readFileSync(path.join(DIR_SSH, CHAVE + '.pub'), 'utf8').trim(); } catch { return null; }
}

export function gerarChave() {
  if (chavePublica()) return chavePublica();
  if (!existeComando('ssh-keygen')) throw new ErroKit('no_ssh', 'Could not find ssh-keygen. On Windows, enable "OpenSSH Client" (Settings → Apps → Optional features).');
  fs.mkdirSync(DIR_SSH, { recursive: true, mode: 0o700 });
  const r = rodar('ssh-keygen', ['-t', 'ed25519', '-N', '', '-C', 'jev-kit', '-f', CHAVE, '-q'], { cwd: DIR_SSH });
  if (r.status !== 0) throw new ErroKit('ssh_key', `ssh-keygen failed: ${r.stderr.trim().slice(0, 200)}`);
  try { fs.chmodSync(path.join(DIR_SSH, CHAVE), 0o600); } catch { /* Windows */ }
  return chavePublica();
}

// The person may use the key they already have on the VPS: node kit/jev-kit.mjs ssh use-mine <path>
function identidade() {
  const e = lerEstado();
  const propria = e.choices?.ssh?.own_key;
  if (propria) return path.resolve(propria);
  return CHAVE;
}

function argsBase(ip, { lote = true } = {}) {
  if (!ip) throw new ErroKit('no_vps', 'No VPS selected yet.');
  fs.mkdirSync(DIR_SSH, { recursive: true, mode: 0o700 });
  return [
    '-i', identidade(), '-o', 'IdentitiesOnly=yes', '-o', 'UserKnownHostsFile=known_hosts', '-o', 'StrictHostKeyChecking=accept-new',
    '-o', 'ConnectTimeout=15', '-o', 'ServerAliveInterval=20', '-o', 'ServerAliveCountMax=6', ...(lote ? ['-o', 'BatchMode=yes'] : []),
    `root@${ip}`,
  ];
}

// Runs a command on the VPS and returns { status, stdout, stderr }. Anything in "entrada" goes through stdin (secrets never go on the command line).
export function ssh(ip, comando, { entrada, timeout = 120_000 } = {}) {
  return rodar('ssh', [...argsBase(ip), comando], { cwd: DIR_SSH, input: entrada, timeout });
}

// Same command, with output shown live (build and container startup)
export function sshAoVivo(ip, comando, { prefixo = '    ' } = {}) {
  return new Promise((resolve) => {
    const p = spawn('ssh', [...argsBase(ip), comando], { cwd: DIR_SSH, stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true });
    let resto = '';
    const escreve = (buf) => { resto += String(buf); const ls = resto.split(/\r?\n/); resto = ls.pop(); for (const l of ls) if (l.trim()) process.stdout.write(prefixo + l + '\n'); };
    p.stdout.on('data', escreve); p.stderr.on('data', escreve);
    p.on('error', () => resolve(-1));
    p.on('close', (c) => { if (resto.trim()) process.stdout.write(prefixo + resto + '\n'); resolve(c ?? -1); });
  });
}

export function testarSsh(ip) {
  const r = ssh(ip, 'echo jev-kit-ok && uname -m && (. /etc/os-release && echo "$ID $VERSION_ID")', { timeout: 30_000 });
  const ok = r.status === 0 && r.stdout.includes('jev-kit-ok');
  const [, arq = '', so = ''] = r.stdout.trim().split('\n');
  let reason = null;
  if (!ok) {
    const e = r.stderr;
    if (/Permission denied/i.test(e)) reason = 'key_rejected';
    else if (/timed out|No route|Connection refused|Could not resolve/i.test(e)) reason = 'no_connection';
    else if (/REMOTE HOST IDENTIFICATION HAS CHANGED/i.test(e)) reason = 'host_changed';
    else reason = 'other';
  }
  return { ok, reason, architecture: arq.trim(), os: so.trim(), error: ok ? '' : r.stderr.trim().split('\n').slice(-2).join(' ').slice(0, 240) };
}

// The VPS was reinstalled (another fingerprint): forget the old one for this IP in the kit's known_hosts
export function esquecerHost(ip) {
  return rodar('ssh-keygen', ['-R', ip, '-f', 'known_hosts'], { cwd: DIR_SSH }).status === 0;
}

// Uploads an entire folder: local tar → ssh → tar on the VPS (works on macOS, Linux, and Windows 10+, without rsync)
export function enviarPasta(ip, pastaLocal, destinoRemoto) {
  return new Promise((resolve, reject) => {
    const tar = spawn('tar', ['-czf', '-', '-C', pastaLocal, '.'], { stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true });
    const destino = destinoRemoto.replace(/'/g, '');
    const remoto = spawn('ssh', [...argsBase(ip), `rm -rf '${destino}.novo' && mkdir -p '${destino}.novo' && tar -xzf - -C '${destino}.novo' && rm -rf '${destino}.velho' && { [ -d '${destino}' ] && mv '${destino}' '${destino}.velho' || true; } && mv '${destino}.novo' '${destino}' && rm -rf '${destino}.velho' && echo uploaded-ok`],
      { cwd: DIR_SSH, stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true });
    let out = '', err = '';
    tar.stdout.pipe(remoto.stdin);
    tar.stderr.on('data', (b) => { err += b; });
    remoto.stdout.on('data', (b) => { out += b; });
    remoto.stderr.on('data', (b) => { err += b; });
    remoto.on('error', reject);
    tar.on('error', reject);
    remoto.on('close', (c) => (c === 0 && out.includes('uploaded-ok') ? resolve() : reject(new ErroKit('upload', `Failed to upload the files to the VPS: ${err.trim().slice(-300)}`))));
  });
}

// Writes a file on the VPS through stdin (for secrets: they never appear on the command line or in the log)
// inPlace: rewrites the file itself (same inode), so a container that bind-mounts it sees the change
export function gravarArquivoRemoto(ip, caminho, conteudo, modo = '600', { noLugar = false } = {}) {
  const dir = path.posix.dirname(caminho);
  const cmd = noLugar
    ? `umask 077 && mkdir -p '${dir}' && cat > '${caminho}' && chmod ${modo} '${caminho}' && echo written-ok`
    : `umask 077 && mkdir -p '${dir}' && cat > '${caminho}.tmp' && chmod ${modo} '${caminho}.tmp' && mv '${caminho}.tmp' '${caminho}' && echo written-ok`;
  const r = ssh(ip, cmd, { entrada: conteudo, timeout: 30_000 });
  if (r.status !== 0 || !r.stdout.includes('written-ok')) throw new ErroKit('remote_write', `Could not write ${caminho} on the VPS: ${r.stderr.trim().slice(-200)}`);
}

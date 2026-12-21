// Checks where a name points. Asks two public resolvers (DNS over HTTPS) in addition to the system:
// the computer's resolver caches "does not exist" for up to 1 hour after the record is created.
import dns from 'node:dns/promises';

async function viaDoh(nome) {
  const fontes = [
    `https://dns.google/resolve?name=${encodeURIComponent(nome)}&type=A`,
    `https://cloudflare-dns.com/dns-query?name=${encodeURIComponent(nome)}&type=A`,
  ];
  const ips = new Set();
  await Promise.all(fontes.map(async (u) => {
    try {
      const ctrl = new AbortController(); const t = setTimeout(() => ctrl.abort(), 8000);
      const r = await fetch(u, { headers: { Accept: 'application/dns-json' }, signal: ctrl.signal });
      clearTimeout(t);
      const j = await r.json();
      for (const a of j.Answer || []) if (a.type === 1) ips.add(a.data);
    } catch { /* one resolver being down does not decide anything */ }
  }));
  return [...ips];
}

export async function resolver(nome) {
  const publicAnswers = await viaDoh(nome);
  let local = [];
  try { local = await dns.resolve4(nome); } catch { /* no local answer */ }
  return { public: publicAnswers, local };
}

export async function apontaPara(nome, ip) {
  const r = await resolver(nome);
  return { ok: r.public.includes(ip), ...r };
}

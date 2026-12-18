// YouTube Data API v3 — só o que o app usa: extrair o ID do link, dados do vídeo, comentários e uploads do canal.
// A chave NUNCA vai para o navegador nem para mensagens de erro.
import fs from 'node:fs';
import path from 'node:path';

const API = 'https://www.googleapis.com/youtube/v3/';
const ID_RE = /^[A-Za-z0-9_-]{11}$/;

export function carregarChave(dir) {
  if (process.env.YOUTUBE_API_KEY) return process.env.YOUTUBE_API_KEY.trim();
  try { return fs.readFileSync(path.join(dir, '..', '..', '.secrets', 'youtube_key'), 'utf8').trim(); } catch { return ''; }
}

// Aceita: ID puro, youtube.com/watch?v=, youtu.be/, /shorts/, /live/, /embed/, /v/, m./music./www., com ou sem https, com &t= etc.
export function extrairId(entrada) {
  const s = String(entrada ?? '').trim();
  if (!s || s.length > 400) return null;
  if (ID_RE.test(s)) return s;
  let u;
  try { u = new URL(/^[a-z][a-z0-9+.-]*:\/\//i.test(s) ? s : 'https://' + s); } catch { return null; }
  const host = u.hostname.toLowerCase().replace(/^(www|m|music)\./, '');
  if (host === 'youtu.be') { const id = u.pathname.split('/')[1] || ''; return ID_RE.test(id) ? id : null; }
  if (host === 'youtube.com' || host === 'youtube-nocookie.com') {
    const v = u.searchParams.get('v');
    if (v && ID_RE.test(v)) return v;
    const m = u.pathname.match(/^\/(?:shorts|live|embed|v|e)\/([A-Za-z0-9_-]{11})(?:[/?#]|$)/);
    if (m) return m[1];
  }
  return null;
}

export class ErroYouTube extends Error {
  constructor(code, message) { super(message); this.code = code; }
}

const MOTIVOS = {
  commentsDisabled: ['comentarios_desativados', 'Comments are disabled for this video.'],
  videoNotFound: ['nao_encontrado', 'Video not found. It may be private, removed, or the link is incomplete.'],
  quotaExceeded: ['cota', 'The YouTube API daily quota is exhausted. Try again tomorrow — or click one of the ready-made examples.'],
  dailyLimitExceeded: ['cota', 'The YouTube API daily quota is exhausted. Try again tomorrow — or click one of the ready-made examples.'],
  rateLimitExceeded: ['cota', 'O YouTube pediu uma pausa. Tente de novo em alguns segundos.'],
  forbidden: ['proibido', 'YouTube does not allow reading comments for this video.'],
  processingFailure: ['yt_falhou', 'YouTube could not deliver the comments right now. Try again in a moment.'],
};

export function criarCliente(chave) {
  async function get(endpoint, params) {
    if (!chave) throw new ErroYouTube('sem_chave', 'The server has no YouTube API key configured. Cached examples keep working.');
    const u = new URL(API + endpoint);
    for (const [k, v] of Object.entries(params)) if (v != null && v !== '') u.searchParams.set(k, v);
    u.searchParams.set('key', chave);
    let r, j;
    try {
      r = await fetch(u, { signal: AbortSignal.timeout(12000), headers: { Accept: 'application/json' } });
      j = await r.json();
    } catch {
      throw new ErroYouTube('yt_indisponivel', 'Could not reach YouTube right now. Try again in a moment.');
    }
    if (!r.ok) {
      const motivo = j?.error?.errors?.[0]?.reason || '';
      const m = MOTIVOS[motivo];
      if (m) throw new ErroYouTube(m[0], m[1]);
      if (r.status === 400 || r.status === 403) console.error('[comentarios] YouTube recusou:', r.status, motivo || j?.error?.message);
      throw new ErroYouTube('yt_erro', `YouTube rejected the request (code ${r.status}). Try another video.`);
    }
    return j;
  }

  async function video(id) {
    const j = await get('videos', { part: 'snippet,statistics,contentDetails', id });
    const v = j.items?.[0];
    if (!v) throw new ErroYouTube(...MOTIVOS.videoNotFound);
    return normalizarVideo(v);
  }

  // até `paginas` páginas de 100 conversas (commentThreads), ordem de relevância, com as respostas que a API devolve junto
  async function comentarios(id, canalId, paginas = 3) {
    const out = []; let token = '';
    for (let p = 0; p < paginas; p++) {
      const j = await get('commentThreads', { part: 'snippet,replies', videoId: id, order: 'relevance', maxResults: 100, textFormat: 'plainText', pageToken: token });
      for (const t of j.items || []) {
        const s = t.snippet?.topLevelComment?.snippet; if (!s) continue;
        const respostas = t.replies?.comments || [];
        out.push({
          id: t.id,
          autor: String(s.authorDisplayName || 'anonymous').slice(0, 80),
          texto: String(s.textOriginal ?? s.textDisplay ?? '').slice(0, 2000),
          likes: +s.likeCount || 0,
          respostas: +t.snippet.totalReplyCount || 0,
          respondido_canal: respostas.some((c) => c.snippet?.authorChannelId?.value === canalId),
          do_canal: s.authorChannelId?.value === canalId,
          publicado: s.publishedAt,
        });
      }
      token = j.nextPageToken;
      if (!token) break;
    }
    return out;
  }

  // vídeos recentes de um canal (playlist de uploads) com estatísticas
  async function uploads(playlistId, maxVideos = 200) {
    const ids = []; let token = '';
    while (ids.length < maxVideos) {
      const j = await get('playlistItems', { part: 'contentDetails', playlistId, maxResults: 50, pageToken: token });
      ids.push(...(j.items || []).map((i) => i.contentDetails.videoId));
      token = j.nextPageToken; if (!token) break;
    }
    const out = [];
    for (let i = 0; i < ids.length; i += 50) {
      const j = await get('videos', { part: 'snippet,statistics,contentDetails', id: ids.slice(i, i + 50).join(',') });
      out.push(...(j.items || []).map(normalizarVideo));
    }
    return out;
  }

  return { video, comentarios, uploads };
}

function duracaoSeg(iso) {
  const m = String(iso || '').match(/P(?:(\d+)D)?T?(?:(\d+)H)?(?:(\d+)M)?(?:(\d+)S)?/);
  if (!m) return 0;
  return (+m[1] || 0) * 86400 + (+m[2] || 0) * 3600 + (+m[3] || 0) * 60 + (+m[4] || 0);
}

function normalizarVideo(v) {
  return {
    id: v.id,
    titulo: v.snippet?.title || '(untitled)',
    canal: v.snippet?.channelTitle || '',
    canal_id: v.snippet?.channelId || '',
    publicado: v.snippet?.publishedAt || null,
    views: +v.statistics?.viewCount || 0,
    likes: +v.statistics?.likeCount || 0,
    n_comentarios: v.statistics?.commentCount != null ? +v.statistics.commentCount : null,
    duracao_s: duracaoSeg(v.contentDetails?.duration),
  };
}

// =============================================================================
// ALR Sales Call Copilot (TypeSafe Jev Decision Engine)
// Isolated HTTP Server and Reverse Proxy - Pure Node.js (No Dependencies)
// =============================================================================

const http = require('http');
const https = require('https');
const fs = require('fs');
const path = require('path');
const url = require('url');

// 1. Manual .env Loader (Zero Dependencies)
function loadEnv() {
  const envPath = path.join(__dirname, '.env');
  if (!fs.existsSync(envPath)) return;

  try {
    const data = fs.readFileSync(envPath, 'utf8');
    for (const rawLine of data.split(/\r?\n/)) {
      const line = rawLine.trim();
      if (!line || line.startsWith('#')) continue;
      const eqIdx = line.indexOf('=');
      if (eqIdx === -1) continue;
      const key = line.slice(0, eqIdx).trim();
      let val = line.slice(eqIdx + 1).trim();
      if ((val.startsWith('"') && val.endsWith('"')) || (val.startsWith("'") && val.endsWith("'"))) {
        val = val.slice(1, -1);
      }
      if (!process.env[key]) {
        process.env[key] = val;
      }
    }
  } catch (err) {
    console.warn('[ENV] Warning while loading .env:', err.message);
  }
}

loadEnv();

const PORT = parseInt(process.env.PORT || '3001', 10);
const ALR_API_URL = process.env.ALR_API_URL || 'http://localhost:3000/v1/systemone';
const ALR_API_KEY = process.env.ALR_API_KEY || '';

// 2. MIME types supported for static asset delivery
const MIME_TYPES = {
  '.html': 'text/html; charset=UTF-8',
  '.js': 'application/javascript; charset=UTF-8',
  '.css': 'text/css; charset=UTF-8',
  '.json': 'application/json; charset=UTF-8',
  '.png': 'image/png',
  '.webp': 'image/webp',
  '.jpg': 'image/jpeg',
  '.svg': 'image/svg+xml',
  '.ico': 'image/x-icon',
};

// 3. HTTP / HTTPS dispatch function for the ALR API
function forwardToAlr(bodyBuffer, clientReq, clientRes) {
  const targetUrl = new url.URL(ALR_API_URL);
  const isHttps = targetUrl.protocol === 'https:';
  const transport = isHttps ? https : http;

  const headers = {
    'Content-Type': 'application/json',
    'Content-Length': Buffer.byteLength(bodyBuffer),
    'User-Agent': 'ALR-Sales-Copilot/1.0',
    'Accept': 'application/json',
  };

  // If a key/token is configured in .env, add it to the header without ever exposing it to the client
  if (ALR_API_KEY && ALR_API_KEY.trim() !== '') {
    headers['Authorization'] = ALR_API_KEY.startsWith('Bearer ')
      ? ALR_API_KEY
      : `Bearer ${ALR_API_KEY}`;
  }

  const options = {
    hostname: targetUrl.hostname,
    port: targetUrl.port || (isHttps ? 443 : 80),
    path: targetUrl.pathname + targetUrl.search,
    method: 'POST',
    headers,
    timeout: 10000,
  };

  const t0 = Date.now();
  const alrReq = transport.request(options, (alrRes) => {
    const elapsedMs = Date.now() - t0;
    const chunks = [];

    alrRes.on('data', (c) => chunks.push(c));
    alrRes.on('end', () => {
      const respBuffer = Buffer.concat(chunks);
      clientRes.writeHead(alrRes.statusCode || 200, {
        'Content-Type': 'application/json',
        'X-ALR-Proxy-Latency-Ms': String(elapsedMs),
        'Access-Control-Allow-Origin': '*',
        'Access-Control-Allow-Headers': 'Content-Type',
      });
      clientRes.end(respBuffer);
    });
  });

  alrReq.on('timeout', () => {
    alrReq.destroy();
    if (!clientRes.headersSent) {
      clientRes.writeHead(504, { 'Content-Type': 'application/json' });
      clientRes.end(JSON.stringify({
        error: '10s timeout while connecting to the ALR backend',
        target: ALR_API_URL,
      }));
    }
  });

  alrReq.on('error', (err) => {
    console.error(`[ALR PROXY ERROR] Failed to connect to ${ALR_API_URL}:`, err.message);
    if (!clientRes.headersSent) {
      clientRes.writeHead(502, { 'Content-Type': 'application/json' });
      clientRes.end(JSON.stringify({
        error: `Could not connect to the ALR engine at ${ALR_API_URL}. Make sure ALR is running (cargo run -p alr-cli -- playground --port 3000).`,
        details: err.message,
      }));
    }
  });

  alrReq.write(bodyBuffer);
  alrReq.end();
}

// 3.5. Objection-Handling Generator via LLM Teacher / ALR Semantic Engine
async function generateLlmObjection(customerSpeech, conversationContext) {
  const norm = customerSpeech.toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '');

  // 1. If an LLM key is available (OpenAI or OpenRouter), the external API may be queried
  const apiKey = process.env.OPENAI_API_KEY || process.env.OPENROUTER_API_KEY;
  const baseUrl = process.env.LLM_BASE_URL || (process.env.OPENROUTER_API_KEY ? 'https://openrouter.ai/api/v1' : 'https://api.openai.com/v1');
  const model = process.env.LLM_MODEL || (process.env.OPENROUTER_API_KEY ? 'openai/gpt-4o-mini' : 'gpt-4o-mini');

  if (apiKey && apiKey.trim() !== '') {
    try {
      const payload = JSON.stringify({
        model,
        messages: [
          {
            role: 'system',
            content: `You are the ALR Cognitive Teacher for AI Agent Sales to SMBs.
The customer raised a new objection that the salesperson does not have on file.
Reply EXCLUSIVELY with a valid JSON object (no markdown, no code blocks) in Brazilian Portuguese:
{
  "id": "short_slug_without_accents",
  "name": "Short Objection Name",
  "triggers": "triggers, comma-separated keywords",
  "argument": "Persuasive and direct argument of 2 to 3 sentences for the salesperson to say on the call right now."
}`
          },
          {
            role: 'user',
            content: `Earlier call context:\n${conversationContext || 'None'}\n\nCustomer speech:\n"${customerSpeech}"`
          }
        ],
        temperature: 0.3
      });

      const parsedTarget = new url.URL(`${baseUrl}/chat/completions`);
      const transport = parsedTarget.protocol === 'https:' ? https : http;

      const llmResult = await new Promise((resolve, reject) => {
        const req = transport.request({
          hostname: parsedTarget.hostname,
          port: parsedTarget.port || (parsedTarget.protocol === 'https:' ? 443 : 80),
          path: parsedTarget.pathname + parsedTarget.search,
          method: 'POST',
          headers: {
            'Content-Type': 'application/json',
            'Authorization': `Bearer ${apiKey}`,
            'Content-Length': Buffer.byteLength(payload)
          },
          timeout: 8000
        }, (res) => {
          const chunks = [];
          res.on('data', (d) => chunks.push(d));
          res.on('end', () => {
            try {
              const parsed = JSON.parse(Buffer.concat(chunks).toString('utf8'));
              const content = parsed.choices?.[0]?.message?.content || '';
              const cleaned = content.replace(/```json/g, '').replace(/```/g, '').trim();
              resolve(JSON.parse(cleaned));
            } catch (err) {
              reject(err);
            }
          });
        });
        req.on('timeout', () => { req.destroy(); reject(new Error('Timeout LLM')); });
        req.on('error', reject);
        req.write(payload);
        req.end();
      });

      if (llmResult && llmResult.name && llmResult.argument) {
        return {
          id: llmResult.id || llmResult.name.toLowerCase().replace(/[^a-z0-9]/g, '_'),
          name: llmResult.name,
          triggers: llmResult.triggers || customerSpeech.slice(0, 50),
          argument: llmResult.argument
        };
      }
    } catch (llmErr) {
      console.warn('[LLM TEACHER] External call failed, using the local ALR semantic engine:', llmErr.message);
    }
  }

  // 2. Local ALR Semantic Engine (zero cost, offline and resilient).
  // The catalog below (names, triggers and arguments) is pt-BR fixture data: these are
  // the canned replies matched against Brazilian customer speech, so they stay as-is.
  // i18n-exempt:start
  if (norm.includes('lgpd') || norm.includes('sigilo') || norm.includes('privacidade') || norm.includes('nda') || norm.includes('juridico') || norm.includes('vazar')) {
    return {
      id: 'conformidade_lgpd_sigilo',
      name: 'Conformidade Jurídica & LGPD',
      triggers: 'lgpd, sigilo, privacidade, vazamento, termo de confidencialidade, nda, juridico, compliance',
      argument: 'Entendo perfeitamente a sua preocupação com conformidade! Nossos pipelines seguem rigorosamente a LGPD: todos os dados de clientes são criptografados de ponta a ponta e anonimizados. Assinamos termo formal de confidencialidade e NDA antes de qualquer integração, garantindo que nada é compartilhado ou usado para treinar modelos públicos. Quer que eu te envie o nosso documento de compliance agora no WhatsApp?'
    };
  }

  if (norm.includes('erp') || norm.includes('totvs') || norm.includes('protheus') || norm.includes('sap') || norm.includes('legado') || norm.includes('banco local') || norm.includes('sistema antigo')) {
    return {
      id: 'integracao_sistema_legado',
      name: 'Integração com Sistema Legado / ERP',
      triggers: 'erp, sistema legado, totvs, protheus, sap, banco local, integrar, sistema antigo',
      argument: 'Excelente ponto! Sabemos que você não pode parar a operação para trocar de software. Nosso agente se conecta diretamente a sistemas legados e ERPs via webhooks, APIs REST seguras ou agentes de sincronização local em background. Ele consulta o seu estoque e pedidos em tempo real sem alterar uma única linha do seu sistema atual. Posso te mostrar um caso real rodando em ERP similar ao seu?'
    };
  }

  if (norm.includes('presencial') || norm.includes('visita') || norm.includes('cidade') || norm.includes('balcao') || norm.includes('olho no olho') || norm.includes('loja fisica')) {
    return {
      id: 'suporte_presencial_local',
      name: 'Atendimento Presencial vs Digital',
      triggers: 'presencial, visita, minha cidade, suporte local, atendimento no balcao, olho no olho, loja fisica',
      argument: 'Compreendo o valor do contato presencial! No entanto, o atendimento digital é justamente o canal onde 85% dos seus clientes procuram sua empresa primeiro antes de ir até você. O agente de IA resolve 80% das dúvidas imediatas no WhatsApp e já agenda a visita presencial do cliente qualificado na sua loja com dia e hora marcados. Você potencializa seu espaço físico sem ter que ficar preso ao telefone!'
    };
  }

  if (norm.includes('boleto') || norm.includes('parcela') || norm.includes('permuta') || norm.includes('prazo') || norm.includes('fiado') || norm.includes('forma de pagamento')) {
    return {
      id: 'condicoes_pagamento_prazo',
      name: 'Condições de Pagamento e Prazo',
      triggers: 'boleto, parcelamento, prazo, permuta, cartao, entrada, condicoes facilitadas, fiado',
      argument: 'Totalmente compreensível, o fluxo de caixa é sagrado para o negócio! Temos formatos flexíveis de faturamento com parcelamento via cartão corporativo em até 12x ou faturamento quinzenal conforme o agente for gerando os primeiros resultados comprovados. O objetivo é que o próprio incremento de vendas pague as mensalidades seguintes. Qual formato ficaria mais confortável para a sua operação?'
    };
  }

  // Structured generic fallback
  const words = norm.split(/\s+/).filter(w => w.length >= 4);
  const mainKeywords = words.slice(0, 4).join(', ');
  const topicName = words.slice(0, 2).map(w => w.charAt(0).toUpperCase() + w.slice(1)).join(' ') || 'Condição Específica';

  return {
    id: `obj_${Date.now()}`,
    name: `Ajuste de ${topicName}`,
    triggers: mainKeywords || customerSpeech.slice(0, 40),
    argument: `Essa é uma consideração muito importante para o seu negócio! O nosso agente possui flexibilidade total justamente para se moldar a esse tipo de requisito operacional. Podemos configurar essa regra específica no período de onboarding para garantir que a sua operação funcione exatamente do jeito que você precisa antes de qualquer liberação pública.`
  };
}

// i18n-exempt:end

// 4. HTTP server creation
const server = http.createServer((req, res) => {
  const parsedUrl = new url.URL(req.url, `http://${req.headers.host || 'localhost'}`);
  const pathname = parsedUrl.pathname;

  // Enable CORS preflight
  if (req.method === 'OPTIONS') {
    res.writeHead(204, {
      'Access-Control-Allow-Origin': '*',
      'Access-Control-Allow-Methods': 'GET, POST, OPTIONS',
      'Access-Control-Allow-Headers': 'Content-Type, Authorization',
    });
    return res.end();
  }

  // ROUTE 1: Proxy to the ALR API (/alr or /api/alr)
  if ((pathname === '/alr' || pathname === '/api/alr') && req.method === 'POST') {
    const chunks = [];
    req.on('data', (chunk) => chunks.push(chunk));
    req.on('end', () => {
      const bodyBuffer = Buffer.concat(chunks);
      forwardToAlr(bodyBuffer, req, res);
    });
    return;
  }

  // ROUTE 1.5: LLM auto-learning (/alr/auto-learn or /api/alr/auto-learn)
  if ((pathname === '/alr/auto-learn' || pathname === '/api/alr/auto-learn') && req.method === 'POST') {
    const chunks = [];
    req.on('data', (chunk) => chunks.push(chunk));
    req.on('end', async () => {
      try {
        const body = JSON.parse(Buffer.concat(chunks).toString('utf8'));
        const customerSpeech = (body.customer_speech || '').trim();
        const conversationContext = body.conversation_context || '';

        if (!customerSpeech) {
          res.writeHead(400, { 'Content-Type': 'application/json' });
          return res.end(JSON.stringify({ error: 'customer_speech is required' }));
        }

        const learned = await generateLlmObjection(customerSpeech, conversationContext);
        res.writeHead(200, {
          'Content-Type': 'application/json',
          'Access-Control-Allow-Origin': '*',
        });
        res.end(JSON.stringify({
          success: true,
          learned_objection: learned,
          source: process.env.OPENAI_API_KEY || process.env.OPENROUTER_API_KEY ? 'llm_teacher' : 'alr_semantic_teacher',
          cost_usd: 0.0
        }));
      } catch (err) {
        res.writeHead(500, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ error: err.message }));
      }
    });
    return;
  }

  // ROUTE 2: Healthcheck and backend information (without exposing the key)
  if (pathname === '/api/health' && req.method === 'GET') {
    res.writeHead(200, {
      'Content-Type': 'application/json',
      'Access-Control-Allow-Origin': '*',
    });
    res.end(JSON.stringify({
      status: 'ok',
      service: 'ALR Sales Call Copilot',
      alr_api_url: ALR_API_URL,
      has_api_key: Boolean(ALR_API_KEY && ALR_API_KEY.trim() !== ''),
      port: PORT,
      timestamp: new Date().toISOString(),
    }));
    return;
  }

  // ROUTE 3: Static file delivery (index.html, etc.)
  if (req.method === 'GET' || req.method === 'HEAD') {
    let filePath = pathname === '/' ? '/index.html' : pathname;

    // Normalize the path and prevent directory traversal
    const safePath = path.normalize(filePath).replace(/^(\.\.[\/\\])+/, '');
    let fullPath = path.join(__dirname, safePath);

    // If it does not exist at the root, check inside ./public
    if (!fs.existsSync(fullPath)) {
      fullPath = path.join(__dirname, 'public', safePath);
    }

    if (fs.existsSync(fullPath) && fs.statSync(fullPath).isFile()) {
      const ext = path.extname(fullPath).toLowerCase();
      const mime = MIME_TYPES[ext] || 'application/octet-stream';
      res.writeHead(200, { 'Content-Type': mime });
      if (req.method === 'HEAD') return res.end();
      fs.createReadStream(fullPath).pipe(res);
      return;
    }

    // For unknown routes, serve index.html as the SPA fallback
    const indexPath = fs.existsSync(path.join(__dirname, 'index.html'))
      ? path.join(__dirname, 'index.html')
      : path.join(__dirname, 'public', 'index.html');

    if (fs.existsSync(indexPath)) {
      res.writeHead(200, { 'Content-Type': 'text/html; charset=UTF-8' });
      if (req.method === 'HEAD') return res.end();
      fs.createReadStream(indexPath).pipe(res);
      return;
    }

    res.writeHead(404, { 'Content-Type': 'text/plain; charset=UTF-8' });
    res.end('404 Not Found');
    return;
  }

  res.writeHead(405, { 'Content-Type': 'text/plain' });
  res.end('Method not allowed');
});

server.listen(PORT, '0.0.0.0', () => {
  console.log(`\n======================================================`);
  console.log(`🚀 ALR SALES CALL COPILOT STARTED`);
  console.log(`======================================================`);
  console.log(`📡 URL Local:      http://localhost:${PORT}`);
  console.log(`⚡ Proxy ALR API:   ${ALR_API_URL}`);
  console.log(`🔒 Authentication:  ${ALR_API_KEY ? 'Enabled (Protected in the Backend)' : 'No key (Direct Access)'}`);
  console.log(`======================================================\n`);
});

// Graceful shutdown handling
process.on('SIGINT', () => {
  console.log('\nShutting down the ALR Copilot...');
  server.close(() => process.exit(0));
});

process.on('uncaughtException', (err) => {
  console.error('[UNCAUGHT EXCEPTION]', err);
});

process.on('unhandledRejection', (reason) => {
  console.error('[UNHANDLED REJECTION]', reason);
});

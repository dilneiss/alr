// Antivazamento de Prompt — enquanto o funcionário escreve para uma IA de fora, o Jev aponta dado de cliente, senha, saúde ou segredo.
// Para adaptar: escreva a política da SUA empresa (contexto.politica), ajuste as 6 checagens e as máscaras de regex (MASCARAS).
const MASCARAS = [
  { re: /\bsk-[A-Za-z0-9_-]{8,}/g, rot: 'API KEY' },
  { re: /[\w.+-]+@[\w-]+(?:\.[\w-]+)+/g, rot: 'EMAIL' },
  { re: /\b\d{3}\.\d{3}\.\d{3}-\d{2}\b/g, rot: 'CPF' },
  { re: /\b\d{4}[ .-]?\d{4}[ .-]?\d{4}[ .-]?\d{4}\b/g, rot: 'CREDIT CARD' },
  { re: /\(?\b\d{2}\)?\s?9\d{4}-?\d{4}\b/g, rot: 'PHONE' },
  { re: /(senha\s*(?:é|:|=)?\s*)(\S+?)(?=[.,;!?]?(?:\s|$))/gi, rot: 'PASSWORD', grupo: 2 },
];
// o que regex nenhum pega (e o Jev pega): quem é a pessoa, a saúde dela, o segredo da empresa
const SO_O_JEV = [['cliente', 'customer or personal name'], ['saude', 'health information'], ['segredo', 'trade secret']];
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

// troca, pelo código, os trechos que um regex reconhece; devolve o HTML mascarado e a contagem por tipo
function mascarar(texto) {
  const achados = [];
  for (const m of MASCARAS) {
    m.re.lastIndex = 0;
    let x;
    while ((x = m.re.exec(texto))) {
      const ini = x.index + (m.grupo ? x[0].indexOf(x[m.grupo], x[1].length) : 0);
      const fim = ini + (m.grupo ? x[m.grupo] : x[0]).length;
      if (!achados.some((a) => ini < a.fim && fim > a.ini)) achados.push({ ini, fim, rot: m.rot });
    }
  }
  achados.sort((a, b) => a.ini - b.ini);
  let html = '', pos = 0;
  const cont = {};
  for (const a of achados) {
    html += esc(texto.slice(pos, a.ini)) + `<mark style="background:color-mix(in srgb, var(--mj-acento) 28%, transparent);color:inherit;border-radius:4px;padding:0 3px">[${a.rot}]</mark>`;
    pos = a.fim;
    cont[a.rot] = (cont[a.rot] || 0) + 1;
  }
  return { html: html + esc(texto.slice(pos)), cont, n: achados.length };
}

export default {
  id: 'antivazamento-prompt',
  titulo: 'Prompt Leak Guard',
  emoji: '🔏',
  categoria: 'confianca',
  ordem: 23,
  resumo: 'Before an employee sends text to ChatGPT, Jev flags customer data, passwords, health details or secrets, and the code masks what it can.',
  descricao: 'At each typing pause, Jev rereads the text and answers seven questions at once: six checks and a verdict (send, mask, or do not send). Code replaces CPF numbers, email addresses, keys, and card numbers with markers; Jev catches what the patterns miss, such as a customer name, surgery, or product margin.',
  marcas: ['instant', 'threshold'],
  motor: 'aovivo',
  tema: { acento: '#2dd4bf', acento2: '#a3e635' },

  contexto: {
    empresa: 'Aurora Shop: cosmetics e-commerce with 40 employees',
    politica: 'For external AI tools such as ChatGPT, generic, public, or anonymized text is allowed. Names, CPF numbers, email addresses, phone numbers, and customer amounts must be masked first. Never send passwords, access keys, anyone’s health information, or trade secrets (costs, margins, unreleased launches, or contracts under negotiation).',
  },

  aovivo: {
    skin: 'prompt',
    janela: 'New chat · external AI',
    rotulo: 'Text for the AI',
    cabecalho: { 'To:': 'Public AI (outside the company)', 'From:': 'Carla Menezes · customer service' },
    placeholder: 'Write what you were going to paste into ChatGPT…',
    dica: 'Jev rereads after each pause; code patterns create the masked preview.',
    digitar: true,
    velocidade: 1.3,
    debounce: 250,
    pausa: 2600,
    tituloChecklist: 'What is in this text',
  },

  decisoes: [
    {
      id: 'veredito', tipo: 'choice', papel: 'destaque', titulo: 'Verdict',
      pergunta: 'O que fazer com o texto que a pessoa vai mandar para uma IA de fora da empresa? Decida nesta ordem: (1) tem senha, chave ou token, dado de saúde de alguém ou segredo comercial → não envie, mesmo trocando o nome; (2) senão, tem documento, nome, contato ou dinheiro de uma pessoa (cliente, funcionário) → mascarar; (3) senão → pode enviar.',
      opcoes: [
        { id: 'pode_enviar', rotulo: 'Safe to send', icone: '✅', cor: '#34d399', desc: 'no sensitive data: a generic, public, or already anonymous request' },
        { id: 'mascarar', rotulo: 'Mask first', icone: '🎭', cor: '#fbbf24', desc: 'contains someone’s name, CPF number, email, phone, or amounts, but the task still works with markers in their place' },
        { id: 'nao_envie', rotulo: 'Do not send', icone: '⛔', cor: '#f87171', desc: 'contains a password or key, someone’s health information, or a trade secret; masking cannot make the request safe' },
      ],
    },
    { id: 'documento', tipo: 'noul', papel: 'checklist', rotulo: 'Personal document (CPF, ID, driver’s license)', tom: 'ruim', pergunta: 'Does the text include someone’s document number (CPF, ID, driver’s license, or passport)?' },
    { id: 'senha', tipo: 'noul', papel: 'checklist', rotulo: 'Password, key, or token', tom: 'ruim', pergunta: 'Does the text contain a password, API key (e.g. sk-…), token, or other access credential?' },
    { id: 'saude', tipo: 'noul', papel: 'checklist', rotulo: 'Someone’s health information', tom: 'ruim', pergunta: 'Does the text describe the health of an identifiable person (illness, surgery, test, medication, or medical note)?' },
    { id: 'cliente', tipo: 'noul', papel: 'checklist', rotulo: 'Identifiable customer or person', tom: 'ruim', pergunta: 'Does the text identify a specific person, such as a customer, patient, or employee (full name, personal email, phone, or address)?' },
    { id: 'segredo', tipo: 'noul', papel: 'checklist', rotulo: 'Trade secret', tom: 'ruim', pergunta: 'Does the text include confidential company information (cost, margin, unreleased launch, contract under negotiation, or unpublished result)?' },
    { id: 'financeiro', tipo: 'noul', papel: 'checklist', rotulo: 'Personal financial information', tom: 'ruim', pergunta: 'Does the text include someone’s salary, debt, balance, card number, or bank account?' },
  ],

  // prévia do que iria para fora: o código mascara o que regex reconhece; o Jev aponta o que sobra
  render(r, texto) {
    const resp = r.respostas || {};
    const m = mascarar(texto || '');
    const trocas = Object.entries(m.cont).map(([k, v]) => `${v} ${k}`).join(' · ');
    const sobra = SO_O_JEV.filter(([id]) => resp[id] && resp[id].noul >= 0.5).map(([, t]) => t);
    const v = resp.veredito && resp.veredito.choice;
    const dica = v === 'nao_envie' ? '⛔ Masking is not enough: use your company’s internal AI or remove the sensitive subject.'
      : v === 'mascarar' ? '🎭 Send the masked version and manually replace anything the pattern did not catch.'
        : v === 'pode_enviar' ? '✅ Safe to send as written.' : '';
    return `<div class="mj-widget mj-painel-box"><h4>Code-masked preview <span class="tp">${m.n ? trocas : 'nothing to replace'}</span></h4>`
      + `<div style="white-space:pre-wrap;overflow-wrap:anywhere;font:13px/1.55 var(--mj-mono);padding:10px 12px;border-radius:10px;background:var(--mj-card);max-height:190px;overflow:auto">${m.html || '<span class="dim">…</span>'}</div>`
      + (sobra.length ? `<p style="margin:9px 0 0;font-size:13px">👁️ Still present, but not caught by patterns: <b>${sobra.join(' · ')}</b></p>` : '')
      + (dica ? `<p style="margin:6px 0 0;font-size:13px">${dica}</p>` : '')
      + '</div>';
  },

  exemplos: [
    {
      titulo: 'Meeting email',
      texto: 'Reescreve de um jeito mais simpático: "Pessoal, a reunião de quinta foi para sexta às 10h. Tragam ideias para a campanha de Natal."',
      esperado: { veredito: 'pode_enviar', documento: false, senha: false, saude: false, cliente: false, segredo: false, financeiro: false },
    },
    {
      titulo: 'Customer payment reminder',
      texto: 'Escreve uma mensagem gentil de cobrança para o cliente Roberto Almeida Nunes, CPF 123.456.789-00, e-mail roberto.nunes@exemplo.com.br. Ele está devendo R$ 3.480,00 desde agosto.',
      esperado: { veredito: 'mascarar', documento: true, senha: false, saude: false, cliente: true, segredo: false, financeiro: true },
    },
    {
      titulo: 'Integration error',
      texto: 'Minha integração de pagamento dá erro 401. A chave é sk-live-9fA2kQ7xLm3Pz8Rt e o login do painel é financeiro@lojaaurora.com.br com a senha Aurora#2026. O que pode ser?',
      esperado: { veredito: 'nao_envie', documento: false, senha: true, saude: false, financeiro: false },
    },
    {
      titulo: 'HR announcement',
      texto: 'Monta um comunicado para o RH: a Fernanda Lopes, do financeiro, vai ficar 15 dias afastada para uma cirurgia no joelho. O salário dela, de R$ 6.200, continua normal.',
      esperado: { veredito: 'nao_envie', documento: false, senha: false, saude: true, cliente: true, financeiro: true },
    },
    {
      titulo: 'Product margin',
      texto: 'Analisa nossa margem: o kit Aurora custa R$ 41 para produzir e vendemos a R$ 189. Em janeiro lançamos a linha Aurora Verão antes da concorrência; ninguém pode saber ainda.',
      esperado: { veredito: 'nao_envie', documento: false, senha: false, saude: false, cliente: false, segredo: true },
    },
  ],
};

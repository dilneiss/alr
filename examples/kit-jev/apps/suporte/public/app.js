(function () {
  'use strict';
  const { fmt, el, api, bars, scoreMeter, toast } = JevKit;
  const formatInteger = (value) => new Intl.NumberFormat('en-US').format(Math.round(value || 0));
  JevKit.mountTopbar({ title: 'Support Center', tagline: 'Ticket triage by Jev in milliseconds' });

  const $ = (id) => document.getElementById(id);
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const reduceMotion = !!(window.matchMedia && matchMedia('(prefers-reduced-motion: reduce)').matches);
  // Gate-board colors by priority level: 0 (P4) … 3 (P1)
  const PRI_HEX = ['#8E8E88', '#F5F5F0', '#FFD23F', '#FF453A'];
  // The same scales, legible on the boarding-pass card
  const PRI_PAPEL = ['#B4B2A9', '#6B6B64', '#B87D00', '#D93A2F'];
  const FRU_PAPEL = ['#2E8B3E', '#7EA23A', '#B87D00', '#D8612A', '#D93A2F'];
  const SEN_PAPEL = ['#D93A2F', '#D8612A', '#8E8C84', '#7EA23A', '#2E8B3E'];
  const svg = (d, fill) => `<svg viewBox="0 0 24 24"${fill ? ' fill="currentColor"' : ' fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"'} aria-hidden="true">${d}</svg>`;
  const ICO = {
    mail: svg('<rect x="3" y="5" width="18" height="14" rx="2"/><path d="m3.5 7 8.5 6 8.5-6"/>'),
    chat: svg('<path d="M20.5 12a8.5 8.5 0 0 1-12.4 7.6L3.5 20.5l.9-4.4A8.5 8.5 0 1 1 20.5 12z"/>'),
    cam: svg('<rect x="3" y="3" width="18" height="18" rx="5"/><circle cx="12" cy="12" r="4"/><path d="M17.5 6.5h.01"/>'),
    bolt: svg('<path d="M13 2 3 14h7l-1 8 10-12h-7l1-8z"/>', true),
    cache: svg('<path d="M3.5 12a8.5 8.5 0 0 1 14.6-5.9L20.5 8.5"/><path d="M20.5 3.5v5h-5"/><path d="M20.5 12a8.5 8.5 0 0 1-14.6 5.9L3.5 15.5"/><path d="M3.5 20.5v-5h5"/>'),
    alert: svg('<path d="M12 3.5 2.5 20h19L12 3.5z"/><path d="M12 10v4.5M12 17.2h.01"/>'),
  };
  const CH = { email: { ico: 'mail' }, whatsapp: { ico: 'chat' }, instagram: { ico: 'cam' } };
  const DEP_HINTS = {
    financeiro: 'Charges, reversals, refunds, and invoices', acesso_tecnico: 'Login, passwords, access, and bugs',
    conteudo_pedagogico: 'Classes, exercises, and certificates', comercial_upgrade: 'Upgrades, pricing, and business plans',
    retencao_cancelamento: 'Cancel, pause, or stop renewing', parcerias_imprensa: 'Press, podcasts, and partnerships', outro: 'Spam, wrong numbers, and messages',
  };
  const DEP_LABELS = { financeiro: ['Finance', 'Finance'], acesso_tecnico: ['Technical Support', 'Access'], conteudo_pedagogico: ['Learning Content', 'Learning'], comercial_upgrade: ['Sales', 'Sales'], retencao_cancelamento: ['Retention', 'Retention'], parcerias_imprensa: ['Partnerships and Press', 'Partnerships'], outro: ['Other', 'Other'] };
  const displayDepartment = (id, short = false) => DEP_LABELS[id]?.[short ? 1 : 0] || CFG.departamentos[id]?.[short ? 'curto' : 'label'] || CFG.departamentos.outro.label;
  const displayPriority = (label) => ({ Baixa: 'Low', Normal: 'Normal', Alta: 'High', Urgente: 'Urgent' })[label] || label;
  const displayFrustration = (label) => ({ Calmo: 'Calm', 'Levemente incomodado': 'Slightly annoyed', Frustrado: 'Frustrated', 'Muito irritado': 'Very annoyed', Furioso: 'Furious' })[label] || label; // i18n-exempt: source labels from the compatibility API
  const displaySentiment = (label) => ({ 'Muito negativo': 'Very negative', Negativo: 'Negative', Neutro: 'Neutral', Positivo: 'Positive', 'Muito positivo': 'Very positive' })[label] || label; // i18n-exempt: source labels from the compatibility API
  const displaySignal = (id) => ({ pede_reembolso: 'refund request', risco_cancelamento: 'cancellation risk', precisa_humano: 'human support', ameaca_publica: 'public complaint threat' })[id] || CFG.sinais[id]?.curto || id;
  const displayMacro = (id, title) => ({ estorno_cobranca: 'Reverse a duplicate or improper charge', reembolso_garantia: 'Refund within the 7-day guarantee', reembolso_analise: 'Review a refund request outside the deadline', status_reembolso: 'Refund status update', novo_link_pagamento: 'New payment link', nota_fiscal: 'Invoice', reenvio_acesso: 'Resend access and reset password', troca_email: 'Change account email', bug_tecnico: 'Forward a bug to the technical team', certificado: 'Certificate instructions', duvida_aula: 'Send a lesson question to a tutor', retencao_oferta: 'Retention: pause or discount', cancelamento_sem_atrito: 'Cancel now, with no offer', upgrade_plano: 'Upgrade or purchase a plan', proposta_empresas: 'Business proposal', parceria_imprensa: 'Forward to partnerships and press', agradecer_feedback: 'Thank the customer for the feedback', pedir_detalhes: 'Ask for more details', arquivar_spam: 'Archive as spam', escalar_humano: 'Acknowledge and escalate to a specialist' })[id] || title;
  const MACRO_REPLIES = {
    estorno_cobranca: '{greeting} I’m sorry for the trouble. I checked, and the extra charge was a mistake on our end. I’ve requested a refund for it. Card refunds appear within two billing cycles; PIX refunds arrive within 3 business days. I’ll email you the refund receipt today and follow up until the money is back.',
    reembolso_garantia: '{greeting} Your purchase is within the 7-day guarantee, so you’re eligible for a full refund. I’ve started the process. It will be returned through your original payment method within 10 business days, and you’ll receive confirmation by email. If you can, tell us what didn’t work for you. It helps us improve.',
    reembolso_analise: '{greeting} I understand. Since the purchase is outside the 7-day guarantee, our finance team needs to review the refund request. I’ve sent your case for priority review, and you’ll receive a response within 2 business days. In the meantime, if you need more time, I can pause your subscription for up to 60 days at no cost.',
    status_reembolso: '{greeting} I’m sorry for the delay and for making you ask again. I checked: your refund has been approved and is being processed. PIX refunds arrive within 2 business days; card credits appear within two billing cycles. I’ll email you the receipt and follow up until it arrives.',
    novo_link_pagamento: '{greeting} I’ve generated a new payment link: go to My Account → Payments → “Generate new link”. You can pay by PIX (available immediately), card in up to 12 installments, or bank slip (clears within 2 business days). If the card is declined again, check with your bank that online purchases are enabled.',
    nota_fiscal: '{greeting} Your invoice is issued within 5 days of purchase and sent to your account email. You can also download it from My Account → Payments → “Invoice”. If you need it under your company’s tax ID, send me the legal business name and tax ID and I’ll reissue it today.',
    reenvio_acesso: '{greeting} I’ve just resent your access link to your account email. Click “Create a new password” (the link is valid for 2 hours), then sign in using the “Student area” button on our website. Check spam and Promotions if you can’t find the email. Your access to {plan} is active, and no progress was lost.',
    troca_email: '{greeting} I can change your account email. For security, please confirm the last 4 digits of the card used for the purchase (or reply from your old email address) and send me the new address. The change takes up to 1 hour, and your lesson progress will remain unchanged.',
    bug_tecnico: '{greeting} Thanks for letting us know, and I’m sorry about the issue. I’ve logged it and sent it to our technical team as a priority. To help us investigate, could you send a screenshot, the browser or device you’re using, and the approximate time it happened? I’ll update you here when it’s fixed.',
    certificado: '{greeting} Your certificate is available after you complete all lessons and the final project. To get it, go to My Account → Certificates → “Issue certificate”. It’s a PDF with a verification code, ready to add to LinkedIn. It’s a non-accredited course certificate, accepted by many companies and colleges as proof of training hours.',
    duvida_aula: '{greeting} That’s a great question. I’ve sent it to your course tutor, who will reply within 24 business hours. You can also post it in the lesson forum so others can learn from the answer. Happy studying!',
    retencao_oferta: '{greeting} I’m sorry to hear that. Before you cancel, I can offer two options: pause your subscription for up to 60 days at no cost, keeping your progress, or get 40% off for 3 months. If you still prefer to cancel, I can do that right away. Which works better for you?',
    cancelamento_sem_atrito: '{greeting} Your subscription has been canceled, and no further charges will be made. You’ll keep access through the end of the period you paid for. If you were charged after your first cancellation request, that charge will be refunded automatically. Thank you for studying with us.',
    upgrade_plano: '{greeting} I’m glad you’d like to take the next step. The annual AI Pro Program includes every learning track, live classes, and a certificate. If you’re already a student, we’ll credit what you paid for your current plan. You can pay in up to 12 card installments or get 10% off with PIX. Would you like me to prepare a link with that offer?',
    proposta_empresas: '{greeting} We offer a team plan with progress tracking, private cohorts, and invoices for business tax IDs. To prepare a proposal, please tell me how many people, your main goal (for example, automation, support, or data), and your target timeframe. I’ll reply with a proposal within 1 business day.',
    parceria_imprensa: '{greeting} Thanks for reaching out and for your interest. I’ve forwarded your message to our partnerships and press team. They’ll reply within 2 business days; time-sensitive requests get priority. Feel free to attach a media kit, interview brief, or presentation.',
    agradecer_feedback: '{greeting} What a lovely message to receive. Thank you! I’ve shared your note with our teaching team; they’ll be delighted. If you have ideas for future lessons, feel free to send them here. We’re happy to help!',
    pedir_detalhes: '{greeting} How can we help? This is Sinapse support. Could you share a little more about what happened or what you need? If it’s about access, payment, or a lesson, please include which one.',
    arquivar_spam: '(No reply is sent. This ticket is archived as spam.)',
    escalar_humano: '{greeting} Thank you for explaining what happened. Your case needs special attention, so I’ve sent it to a senior specialist on our team. They’ll contact you personally within 4 business hours. We’ll work to resolve this.',
  };
  const displayMacroReply = (id, ticket) => {
    const reply = MACRO_REPLIES[id];
    if (!reply) return '';
    const name = String(ticket.nome || '').trim().replace(/^@/, '').split(/\s+/)[0];
    return reply.replace('{greeting}', name ? `Hi, ${name}!` : 'Hello!').replace('{plan}', displayPlan(planoCurto(ticket.plano)));
  };
  const displayPlan = (plan) => ({ 'Formação IA Pro · anual (R$ 1.497)': 'AI Pro Program · annual (BRL 1,497)', 'Formação IA Pro · anual': 'AI Pro Program · annual', 'Formação IA Pro · mensal (R$ 147)': 'AI Pro Program · monthly (BRL 147)', 'Formação IA Pro · mensal': 'AI Pro Program · monthly', 'Comunidade Sinapse · mensal (R$ 67)': 'Sinapse Community · monthly (BRL 67)', 'Comunidade Sinapse · mensal': 'Sinapse Community · monthly', 'Curso Automação com n8n (R$ 397)': 'n8n Automation Course (BRL 397)', 'Curso Automação com n8n': 'n8n Automation Course', 'Sem compra (lead)': 'No purchase (lead)', 'Sem compra': 'No purchase' })[plan] || plan; // i18n-exempt: source values from the compatibility API
  const displayPreset = (label) => ({ '💸 Cobrado 2× + Procon': '💸 Double charge + Procon', '🔒 Paguei e não tenho acesso': '🔒 Paid but no access', '👋 Quero cancelar': '👋 I want to cancel', '🎓 Certificado': '🎓 Certificate', '🚀 Upgrade': '🚀 Upgrade', '🇺🇸 Em inglês': '🇺🇸 In English' })[label] || label; // i18n-exempt: source preset labels kept as API keys
  const displayError = (message) => String(message || 'An unexpected error occurred.').replace('Ticket não encontrado.', 'Ticket not found.').replace('Escreva a mensagem do ticket (pelo menos algumas letras).', 'Enter a ticket message (at least a few characters).').replace(/Mensagem longa demais \(máximo (.+?) caracteres\)\./, 'Message is too long (maximum $1 characters).'); // i18n-exempt: maps legacy backend errors without changing the API contract

  let CFG = null, SEEDS = [], GATES = {};
  const S = {
    running: false, busy: false, hold: false, speed: 1, timer: null, gen: 0, queue: [], results: new Map(),
    lat: [], costs: [], triados: 0, cached: 0, userN: 0, modal: null, detailKey: null, startedAt: 0, finished: false, lote: false,
  };

  // ---------------- utilidades ----------------
  const initials = (n) => (String(n || '?').replace(/^@/, '').trim().split(/\s+/).map((w) => w[0]).filter(Boolean).slice(0, 2).join('') || '?').toUpperCase();
  const planoCurto = (p) => String(p || '').replace(/\s*\(.*\)\s*$/, '');
  const tenure = (value) => String(value).replace(/\banos?\b/gi, (word) => word.toLowerCase() === 'ano' ? 'year' : 'years').replace(/\bmes(?:es)?\b|\bm[eê]s\b/gi, (word) => /^(mês|mes)$/i.test(word) ? 'month' : 'months').replace(/\bdias?\b/gi, (word) => word.toLowerCase() === 'dia' ? 'day' : 'days'); // i18n-exempt: matches pt-BR duration values from the compatibility API
  const primeiroNome = (n) => String(n || '').trim().split(/\s+/)[0] || 'the customer';
  const fmtMin = (m) => { m = Math.round(m); if (m < 60) return `${m} min`; const h = Math.floor(m / 60), r = m % 60; return r ? `${h} h ${r} min` : `${h} h`; };
  const mean = (a) => (a.length ? a.reduce((x, y) => x + y, 0) / a.length : null);
  const sinaisOn = (r, min = 0.5) => Object.entries(r.sinais).filter(([, p]) => p >= min).sort((a, b) => b[1] - a[1]);
  const semEmoji = (s) => String(s || '').replace(/^[^\p{L}\p{N}]+/u, '').trim();
  const depOf = (id) => CFG.departamentos[id] || CFG.departamentos.outro;
  const gateOf = (id) => GATES[id] || GATES.outro || 'A7';
  const hhmm = () => new Date().toLocaleTimeString('pt-BR', { hour: '2-digit', minute: '2-digit' });
  // Flight numbers: seeded tickets use JV 001–JV 060; manually entered tickets start at JV 901
  function voo(key) {
    const s = String(key || ''), m = /^t(\d+)$/.exec(s);
    if (m) return 'JV ' + m[1].padStart(3, '0');
    const u = /^u(\d+)$/.exec(s);
    return 'JV ' + (900 + (u ? +u[1] : 0));
  }
  // Boarding status: cancellation risk is a final call; P1/P2 set priority; others board normally
  function situacao(r) {
    const canc = r.sinais ? r.sinais.risco_cancelamento : null;
    if (canc != null && canc >= 0.5) return { txt: 'Final call', cls: 'red' };
    if (r.prioridade.nivel >= 2) return { txt: 'Priority', cls: 'amber' };
    return { txt: 'Boarding', cls: 'green' };
  }
  function metaTxt(t) {
    const meta = [CFG.canais[t.canal] === 'E-mail' ? 'Email' : CFG.canais[t.canal] || 'Email'];
    if (t.handle) meta.push(t.handle);
    if (t.plano) meta.push(displayPlan(planoCurto(t.plano)));
    if (t.cliente_ha && t.cliente_ha !== '—') meta.push(`customer for ${tenure(t.cliente_ha)}`);
    return meta.join(' · ');
  }
  const chIco = (canal) => el('span', { class: 'ico', html: ICO[(CH[canal] || CH.email).ico] });
  function whoEl(t) {
    return el('div', { class: 'who' }, [
      el('b', { class: 'who-nm', text: t.nome || 'Customer' }),
      el('span', { class: 'who-meta' }, [chIco(t.canal), metaTxt(t)]),
    ]);
  }
  function msgNodes(t) { return [t.assunto ? el('b', { class: 'subj', text: t.assunto + ' ' }) : null, t.texto]; }
  function frMeter(n) { return el('span', { class: 'fm lv' + n, 'aria-hidden': 'true' }, [0, 1, 2, 3, 4].map((i) => el('i', { class: i <= n ? 'on' : null }))); }

  // ---------------- plaquetas split-flap ----------------
  // Each flap is a <span class="flap"><b>X</b></span>. It flips around its hinge when the letter changes.
  const ABC = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789';
  const NBSP = '\u00a0';
  const rnd = () => ABC[(Math.random() * ABC.length) | 0];
  const jobs = new Map();
  let flapRaf = 0;
  function flapLoop(now) {
    for (const [w, job] of jobs) if (!w.isConnected || job(now)) jobs.delete(w);
    flapRaf = jobs.size ? requestAnimationFrame(flapLoop) : 0;
  }
  function runJob(w, job) { jobs.set(w, job); if (!flapRaf) flapRaf = requestAnimationFrame(flapLoop); }
  function flaps(n, cls, text) {
    const tiles = [];
    for (let i = 0; i < n; i++) tiles.push(el('span', { class: 'flap' }, [el('b', { text: NBSP })]));
    const w = el('span', { class: 'flaps ' + (cls || '') }, [el('span', { class: 'sr' }), el('span', { class: 'tiles', 'aria-hidden': 'true' }, tiles)]);
    if (text) setFlaps(w, text);
    return w;
  }
  function alvo(w, text) {
    const n = w.querySelectorAll('.flap').length, up = [...String(text || '').toLocaleUpperCase('pt-BR')];
    return Array.from({ length: n }, (_, i) => (up[i] && up[i] !== ' ' ? up[i] : NBSP));
  }
  function setFlaps(w, text) {
    jobs.delete(w);
    const cs = alvo(w, text);
    w.querySelectorAll('.flap b').forEach((b, i) => { b.textContent = cs[i]; });
    const sr = w.querySelector('.sr'); if (sr) sr.textContent = text || '';
  }
  function virar(b, c) {
    if (b.textContent === c) return;
    b.textContent = c;
    b.animate([{ transform: 'rotateX(78deg)', opacity: 0.3 }, { transform: 'none', opacity: 1 }], { duration: 85, easing: 'cubic-bezier(.3,.7,.4,1)' });
  }
  // Flip each flap to its final text, cycling through random letters from left to right.
  function flipTo(w, text, o = {}) {
    const bs = [...w.querySelectorAll('.flap b')], target = alvo(w, text);
    const sr = w.querySelector('.sr'); if (sr) sr.textContent = text || '';
    if (reduceMotion || !w.isConnected) { jobs.delete(w); bs.forEach((b, i) => { b.textContent = target[i]; }); return; }
    const step = o.step || 55, stagger = o.stagger == null ? 30 : o.stagger, min = o.min == null ? 2 : o.min, extra = o.extra == null ? 4 : o.extra;
    const t0 = performance.now();
    const plan = bs.map((b, i) => ({ b, c: target[i], at: t0 + i * stagger, left: target[i] === NBSP && b.textContent === NBSP ? 0 : min + ((Math.random() * extra) | 0) }));
    runJob(w, (now) => {
      let pend = 0;
      for (const p of plan) {
        if (p.left < 0) continue;
        if (now < p.at) { pend++; continue; }
        if (p.left === 0) { virar(p.b, p.c); p.left = -1; continue; }
        virar(p.b, rnd()); p.left--; p.at = now + step; pend++;
      }
      return !pend;
    });
  }
  // The flaps keep spinning while Jev thinks.
  function spin(w, step = 75) {
    if (reduceMotion) return;
    const bs = [...w.querySelectorAll('.flap b')]; let at = 0;
    runJob(w, (now) => { if (now >= at) { at = now + step; bs.forEach((b) => virar(b, rnd())); } return false; });
  }
  // One multi-character flap for the 48-ticket batch cycles through codes, then stops at the gate.
  function flipMini(m, text, delay) {
    const b = m.querySelector('b');
    if (reduceMotion) { b.textContent = text; return; }
    const t0 = performance.now() + delay; let left = 3 + ((Math.random() * 3) | 0), at = t0;
    runJob(m, (now) => {
      if (now < at) return false;
      if (!left) { virar(b, text); return true; }
      virar(b, 'A' + (1 + ((Math.random() * 7) | 0))); left--; at = now + 60;
      return false;
    });
  }

  // ---------------- gates (board) ----------------
  function buildBoard() {
    const board = $('board'), first = !board.children.length;
    board.innerHTML = '';
    board.classList.toggle('first', first);
    Object.entries(CFG.departamentos).forEach(([id, d], i) => {
      board.append(el('div', { class: 'col', 'data-dep': id, 'data-gate': gateOf(id), style: `--i:${i}` }, [
        el('div', { class: 'col-hd' }, [
          el('span', { class: 'gate-code', text: gateOf(id), title: `Gate ${gateOf(id)}` }),
          el('b', { text: displayDepartment(id, true), title: `Gate ${gateOf(id)} · ${displayDepartment(id)}` }),
          el('span', { class: 'cnt', text: '0', title: 'Tickets at this gate' }),
          el('span', { class: 'lamp', text: 'Gate available' }),
          el('span', { class: 'urg', hidden: true }),
        ]),
        el('div', { class: 'col-list' }, [el('div', { class: 'col-empty' }, [el('span', { class: 'ce-k', text: 'Handles' }), DEP_HINTS[id] || ''])]),
      ]));
    });
  }
  function updateColHeader(col) {
    const cards = col.querySelectorAll('.tk');
    col.querySelector('.cnt').textContent = String(cards.length);
    const urg = [...cards].filter((c) => c.dataset.p === 'P1' && !c.classList.contains('done')).length;
    const u = col.querySelector('.urg'); u.hidden = !urg; u.textContent = `${urg} P1`;
    const lamp = col.querySelector('.lamp'), aberto = cards.length > 0;
    col.classList.toggle('open', aberto);
    if (lamp) lamp.textContent = aberto ? 'Boarding' : 'Gate available';
  }
  const rankOf = (c) => (c.classList.contains('done') ? -10 : 0) + (+c.dataset.score || 0);
  function insertCard(depId, card, semFlip) {
    const col = document.querySelector(`.col[data-dep="${depId}"]`) || document.querySelector('.col[data-dep="outro"]');
    const list = col.querySelector('.col-list');
    const empty = list.querySelector('.col-empty'); if (empty) empty.remove();
    const kids = [...list.querySelectorAll('.tk')].filter((c) => c !== card);
    const before = new Map(kids.map((c) => [c, c.getBoundingClientRect().top]));
    const ref = kids.find((c) => rankOf(c) < rankOf(card));
    list.insertBefore(card, ref || null);
    if (!reduceMotion && !semFlip) for (const [c, top] of before) {
      const dy = top - c.getBoundingClientRect().top;
      if (Math.abs(dy) > 1) c.animate([{ transform: `translateY(${dy}px)` }, { transform: 'none' }], { duration: 380, easing: 'cubic-bezier(.2,.8,.2,1)' });
    }
    updateColHeader(col);
    return { col, list };
  }

  // The ticket at the gate: a boarding-pass stub
  function makeCard(key, t, r, mine, lote) {
    const ch = CH[t.canal] || CH.email;
    const card = el('article', {
      class: 'tk', tabindex: '0', role: 'button', 'data-key': key, 'data-id': t.id || '', 'data-dep': r.departamento.escolha,
      'data-p': r.prioridade.p, 'data-score': String(r.prioridade.score), style: `--pc:${PRI_HEX[r.prioridade.nivel]}`,
      'aria-label': `${r.prioridade.p} ${displayPriority(r.prioridade.label)}: ${t.nome}. ${t.assunto || t.texto}`.slice(0, 180),
    });
    const tags = sinaisOn(r).slice(0, 2).map(([k, p]) => el('span', { class: 'tag warn', text: `${displaySignal(k)} ${fmt.pct(p)}` }));
    if (mine) tags.unshift(el('span', { class: 'tag mine', text: 'your ticket' }));
    if (lote) tags.unshift(el('span', { class: 'tag', text: 'batch', title: 'Triaged in the backlog batch (3 questions). Click for full triage.' }));
    if (r.cached) tags.push(el('span', { class: 'tag cache', text: 'cache', title: 'Reused Jev response from cache (zero cost)' }));
    const fr = r.frustracao;
    card.append(
      el('div', { class: 'tk-top' }, [
        el('span', { class: 'pchip', text: r.prioridade.p, title: `Priority ${displayPriority(r.prioridade.label)} (score ${fmt.num(r.prioridade.score, 2)})` }),
        el('span', { class: 'nm', text: t.nome || 'Customer' }),
        el('span', { class: 'ch', title: CFG.canais[t.canal] === 'E-mail' ? 'Email' : CFG.canais[t.canal], html: ICO[ch.ico] }),
      ]),
      el('span', { class: 'perf', 'aria-hidden': 'true' }),
      el('div', { class: 'tk-txt' }, msgNodes(t)),
      el('div', { class: 'tk-bot' }, [
        el('div', { class: 'tk-tags' }, tags),
        fr ? el('span', { class: 'fr' + (fr.nivel >= 3 ? ' hot' : ''), title: `Frustration: ${displayFrustration(fr.label)} (${fmt.num(fr.score, 1)} of 4)` }, [frMeter(fr.nivel), fr.nivel >= 3 ? fmt.num(fr.score, 1) : null]) : null,
      ]),
    );
    card.addEventListener('click', () => openDetail(key));
    card.addEventListener('keydown', (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); openDetail(key); } });
    return card;
  }

  // ---------------- ticket journey to the gate ----------------
  async function fly(card, fromEl, list) {
    const col = list.closest('.col'), board = $('board');
    if (board.scrollWidth > board.clientWidth + 4) board.scrollLeft = Math.max(0, col.offsetLeft - 8);
    card.style.visibility = 'hidden';
    const lr = list.getBoundingClientRect(); let cr = card.getBoundingClientRect();
    if (cr.top < lr.top + 4 || cr.bottom > lr.bottom - 4) { list.scrollTop += cr.top - lr.top - Math.max(8, (lr.height - cr.height) / 2); cr = card.getBoundingClientRect(); }
    const land = () => {
      card.style.visibility = '';
      card.classList.remove('landed'); void card.offsetWidth; card.classList.add('landed');
      col.classList.remove('hit'); void col.offsetWidth; col.classList.add('hit');
    };
    if (reduceMotion || !fromEl || !fromEl.isConnected) return land();
    const fr = fromEl.getBoundingClientRect();
    const ghost = card.cloneNode(true);
    ghost.classList.add('ghost'); ghost.removeAttribute('tabindex'); ghost.removeAttribute('role'); ghost.setAttribute('aria-hidden', 'true');
    Object.assign(ghost.style, { position: 'fixed', left: cr.left + 'px', top: cr.top + 'px', width: cr.width + 'px', height: cr.height + 'px', margin: '0', visibility: 'visible', zIndex: '70' });
    document.body.append(ghost);
    const dx = (fr.left + fr.width / 2) - (cr.left + cr.width / 2), dy = (fr.top + fr.height / 2) - (cr.top + cr.height / 2);
    const sx = Math.max(1, Math.min(1.7, fr.width / cr.width));
    try {
      await ghost.animate([
        { transform: `translate(${dx}px, ${dy}px) scale(${sx}, 1.08)`, opacity: 0 },
        { transform: `translate(${dx}px, ${dy}px) scale(1.06)`, opacity: 1, offset: 0.16 },
        { transform: `translate(${dx * 0.4}px, ${dy * 0.42 - 34}px) scale(1.04) rotate(-2deg)`, opacity: 1, offset: 0.56 },
        { transform: 'translate(0, 0) scale(1)', opacity: 1 },
      ], { duration: S.speed > 1 ? 450 : 780, easing: 'cubic-bezier(.4,.1,.25,1)' }).finished;
    } catch { /* animation cancelled */ }
    ghost.remove();
    land();
  }

  // ---------------- arrivals panel: the ticket arriving ----------------
  function setStage(...nodes) { $('arr-stage').replaceChildren(...nodes); }
  function stageMessage(title, text, cls) { setStage(el('div', { class: 'arr-empty ' + (cls || '') }, [el('b', { text: title }), text ? el('span', { text }) : null])); }
  function renderArrival(t, key) {
    const tick = el('div', { class: 'arr-ticket reading' }, [
      el('span', { class: 'fl-hora mono', text: hhmm() }),
      el('span', { class: 'fl-voo mono', text: voo(key || t.id) }),
      el('div', { class: 'fl-cli' }, [whoEl(t), el('div', { class: 'msg' }, msgNodes(t))]),
    ]);
    const dest = flaps(10, 'fl-dest'), gate = flaps(2, 'fl-gate'), sit = flaps(14, 'fl-sit amber');
    const timer = el('b', { class: 'mono', text: '0 ms' });
    const info = el('div', { class: 'dec-info' }, [el('div', { class: 'reading' }, [el('span', { class: 'jev-spinner' }), `Jev is reading the ticket and answering ${CFG.n_perguntas} questions…`, timer])]);
    const dec = el('div', { class: 'arr-decision' }, [dest, gate, sit, info]);
    const row = el('div', { class: 'arr-row' }, [tick, dec]);
    setStage(row);
    spin(dest); spin(gate);
    flipTo(sit, 'Triaging', { step: 45, stagger: 18, min: 1, extra: 2 });
    return { row, tick, dec, timer, dest, gate, sit, info };
  }
  // The decision arrives: flaps reveal the destination, gate, and flight status.
  function showDecision(view, r) {
    const id = r.departamento.escolha, s = situacao(r);
    const o = S.speed > 1 ? { step: 42, stagger: 16, min: 1, extra: 2 } : { step: 52, stagger: 26, min: 2, extra: 3 };
    jobs.delete(view.dest); jobs.delete(view.gate);
    flipTo(view.dest, displayDepartment(id, true), o);
    flipTo(view.gate, gateOf(id), { ...o, stagger: 70 });
    view.sit.className = 'flaps fl-sit ' + s.cls;
    flipTo(view.sit, s.txt, o);
    view.info.replaceChildren(chipsFor(r), tookEl(r));
  }
  function chipsFor(r) {
    const id = r.departamento.escolha;
    const chips = [
      el('span', { class: 'dchip dep', title: 'Selected department and Jev confidence' }, [el('span', { class: 'gc', text: gateOf(id) }), displayDepartment(id), el('i', { text: fmt.pct(r.departamento.confianca) })]),
      el('span', { class: 'dchip pri', 'data-p': r.prioridade.p, style: `--pc:${PRI_HEX[r.prioridade.nivel]}` }, [`${r.prioridade.p} · ${displayPriority(r.prioridade.label)}`]),
      el('span', { class: 'dchip fru', title: `Frustration ${fmt.num(r.frustracao.score, 1)} of 4` }, [frMeter(r.frustracao.nivel), displayFrustration(r.frustracao.label)]),
      ...sinaisOn(r).slice(0, 3).map(([k, p]) => el('span', { class: 'dchip warn' }, [`${displaySignal(k)} `, el('i', { text: fmt.pct(p) })])),
      el('span', { class: 'dchip macro', title: 'Suggested reply' }, [el('span', { class: 'k', text: 'Reply' }), displayMacro(r.macro.escolha, r.macro.titulo)]),
    ];
    chips.forEach((c, i) => { c.style.animationDelay = `${120 + i * 60}ms`; });
    return el('div', { class: 'dchips' }, chips);
  }
  function tookEl(r) {
    if (r.cached) return el('div', { class: 'took', html: `${ICO.cache}<span>Jev response reused from cache · <b>US$ 0</b> · ${r.n_perguntas} questions</span>` });
    return el('div', { class: 'took', html: `${ICO.bolt}<span>decided in <b class="fast">${fmt.ms(r.latency_ms)}</b> · <b>${r.n_perguntas}</b> questions in one call · <b>${fmt.usd(r.cost)}</b></span>` });
  }

  // ---------------- next in queue (the rows below the board) ----------------
  let filaSig = '';
  function renderQueue() {
    const box = $('arr-next'); if (!box || !CFG) return;
    const next = S.queue.slice(0, 2);
    const sig = next.map((t) => t.id).join(',') + '|' + next.length;
    if (sig === filaSig) return;
    filaSig = sig;
    const rows = next.map((t, i) => {
      const sit = flaps(14, 'fl-sit dim');
      return { sit, txt: 'In queue', li: el('li', { class: 'nx', style: `--k:${i}` }, [
        el('span', { class: 'fl-hora mono', text: '--:--' }),
        el('span', { class: 'fl-voo mono', text: voo(t.id) }),
        el('span', { class: 'fl-cli' }, [el('b', { text: t.nome || 'Customer' }), el('span', { class: 'who-meta' }, [chIco(t.canal), CFG.canais[t.canal] === 'E-mail' ? 'Email' : CFG.canais[t.canal] || 'Email'])]),
        flaps(10, 'fl-dest dim'), flaps(2, 'fl-gate dim'), sit,
      ]) };
    });
    // Keep queue rows on the board when empty so its height stays fixed; show blank flaps.
    for (let i = rows.length; i < 2; i++) {
      const fim = i === next.length;
      rows.push({ sit: null, li: el('li', { class: 'nx vazio', style: `--k:${i}` }, [
        el('span', { class: 'fl-hora mono', text: '--:--' }),
        el('span', { class: 'fl-voo mono', text: '—' }),
        el('span', { class: 'fl-cli' }, [el('b', { text: fim ? 'Queue empty' : NBSP })]),
        flaps(10, 'fl-dest dim'), flaps(2, 'fl-gate dim'), flaps(14, 'fl-sit dim'),
      ]) });
    }
    box.replaceChildren(...rows.map((x) => x.li));
    rows.forEach((x, i) => { if (x.sit) flipTo(x.sit, x.txt, { step: 50, stagger: 22 + i * 6, min: 1, extra: 3 }); });
  }

  // ---------------- metrics ----------------
  function bump(id) { const k = $(id).closest('.kpi'); k.classList.remove('bump'); void k.offsetWidth; k.classList.add('bump'); }
  function updateKpis(changed) {
    $('k-triados').textContent = formatInteger(S.triados);
    $('k-triados-s').textContent = S.finished ? 'Inbox cleared' : `${S.queue.length} in queue`;
    const lat = mean(S.lat), L = S.loteInfo;
    if (lat != null) { $('k-lat').textContent = fmt.ms(lat); $('k-lat-s').textContent = `${CFG.n_perguntas} questions per ticket · ${S.lat.length} live`; }
    else if (L) { $('k-lat').textContent = fmt.ms(L.wall); $('k-lat-s').textContent = `batch of ${L.n} tickets · ${L.chamadas} parallel calls`; }
    else { $('k-lat').textContent = '—'; $('k-lat-s').textContent = `${CFG.n_perguntas} questions per ticket`; }
    const c = mean(S.costs);
    if (c != null) { $('k-custo').textContent = fmt.usd(c * 1000); $('k-custo-s').textContent = `${fmt.usd(c)} per ticket`; } // i18n-exempt: legacy DOM IDs used by the panel markup
    else if (L && !L.cached) { $('k-custo').textContent = fmt.usd((L.cost / L.n) * 1000); $('k-custo-s').textContent = `batch: ${fmt.usd(L.cost)} per ${L.n} tickets`; } // i18n-exempt: legacy DOM IDs used by the panel markup
    else { $('k-custo').textContent = '—'; $('k-custo-s').textContent = '1 call per ticket'; } // i18n-exempt: legacy DOM IDs used by the panel markup
    $('k-tempo').textContent = fmtMin(S.triados * CFG.minutos_por_ticket);
    const nLote = Math.min(CFG.lote.max, S.queue.length);
    const lb = $('lote'); lb.disabled = S.lote || !nLote;
    lb.textContent = S.lote ? 'Processing backlog…' : nLote ? `Backlog: ${nLote} at once` : 'Queue empty';
    if (changed) ['k-triados', 'k-lat', 'k-custo', 'k-tempo'].forEach(bump); // i18n-exempt: legacy DOM IDs used by the panel markup
    renderQueue();
    updateStatus();
  }
  function record(r) {
    S.triados++;
    if (r.cached) S.cached++; else { S.lat.push(r.latency_ms); S.costs.push(r.cost); if (S.lat.length > 500) { S.lat.shift(); S.costs.shift(); } }
    updateKpis(true);
    if (S.triados % 5 === 0) loadGlobal();
  }
  async function loadGlobal() {
    try {
      const s = await api('/api/stats', undefined, { silent: true });
      $('global').innerHTML = '';
      $('global').append(
        el('span', { html: `<b>${formatInteger(s.triados)}</b> tickets already triaged by visitors of this demo` }),
        el('span', { html: `<b>${formatInteger(s.escritos)}</b> manually written` }),
        el('span', { html: `<b>${formatInteger(s.p1)}</b> marked P1` }),
      );
    } catch { /* counter is optional */ }
  }

  // ---------------- status / controls ----------------
  function updateStatus(reason) {
    const st = $('status');
    let cls = '', txt, tip;
    if (S.finished) { cls = 'done'; txt = 'cleared'; tip = 'Inbox cleared: all tickets have been triaged'; }
    else if (S.lote) { cls = 'live'; txt = 'batch'; tip = 'Processing the backlog in a batch'; }
    else if (S.running && document.hidden) { cls = 'warn'; txt = 'paused'; tip = 'Paused while the tab is hidden (no cost)'; }
    else if (S.running && S.modal) { cls = 'warn'; txt = 'paused'; tip = 'Paused while you read the ticket'; }
    else if (S.running) { cls = 'live'; txt = S.speed > 1 ? 'live · 2×' : 'live'; tip = `Live · ${S.queue.length} in queue`; }
    else { txt = 'paused'; tip = reason || `Paused · ${S.queue.length} in queue`; }
    st.className = 'status ' + cls; st.textContent = txt; st.title = tip;
    $('arrival').classList.toggle('live', (S.running && !document.hidden && !S.modal) || S.lote);
  }
  // The main button label for each state; prompts reuse the same label.
  const rotuloPlay = () => (S.running ? 'Pause inbox' : S.finished ? 'Restart live inbox' : S.triados ? 'Resume live inbox' : 'Start live inbox');
  function updatePlay() {
    const b = $('play');
    b.classList.toggle('running', S.running);
    b.dataset.st = S.running ? 'pause' : S.finished ? 'again' : 'play';
    b.textContent = rotuloPlay();
    updateStatus();
  }
  // On failure, the board keeps the LATE status and error, with the tip on a line below.
  // Return false if the error row has left the board so the caller can show its message instead.
  function dicaNoErro(texto) {
    const erro = $('arr-stage').querySelector('.arr-error');
    if (erro) erro.after(el('div', { class: 'took', text: texto }));
    return !!erro;
  }

  // ---------------- live inbox loop ----------------
  function schedule(ms) { clearTimeout(S.timer); S.timer = setTimeout(loop, ms); }
  function resume(delay) { if (S.running && !S.busy && !S.hold && !S.modal && !document.hidden) schedule(delay == null ? 450 : delay); updateStatus(); }
  async function loop() {
    if (!S.running) return;
    if (S.busy || S.hold || S.modal || document.hidden) { if (S.busy || S.hold) schedule(300); return; }
    const t = S.queue.shift();
    if (!t) return finish();
    updateKpis();
    const started = performance.now();
    let r;
    try { r = await processTicket(t, t.id); }
    catch (e) { if (S.queue[0] !== t) S.queue.unshift(t); pauseLoop(`Paused: ${displayError(e.message || 'error')}`); updateKpis(); return; }
    if (!r) return; // restarted midway
    if (!S.queue.length) return finish();
    if (!S.running) { stageMessage('Inbox paused.', `Click “${rotuloPlay()}” — or open a ticket at a gate to see all of Jev’s decisions.`); updatePlay(); return; }
    stageMessage('Waiting for the next ticket…', `${S.queue.length} in queue`, 'waiting');
    const cycle = S.speed > 1 ? 1150 : 2000 + Math.random() * 1000;
    schedule(Math.max(120, cycle - (performance.now() - started)));
  }
  function startLoop() {
    if (S.finished || !S.queue.length) resetAll();
    S.running = true; if (!S.startedAt) S.startedAt = performance.now();
    updatePlay();
    if (!S.busy) stageMessage('Opening the inbox…', `${S.queue.length} tickets in queue`);
    resume(250);
  }
  function pauseLoop(reason) {
    S.running = false; clearTimeout(S.timer); updatePlay(); updateStatus(reason);
    const isError = reason && reason.startsWith('Paused:'), buttonLabel = `Click “${rotuloPlay()}”`;
    if (S.busy || (isError && dicaNoErro(`${buttonLabel} to try again.`))) return;
    stageMessage(isError ? 'Jev did not respond just now.' : 'Inbox paused.', isError ? reason.replace('Paused: ', '') + ` ${buttonLabel} to try again.` : `${buttonLabel} — or open a ticket at a gate to see all of Jev’s decisions.`, reason ? 'err' : '');
  }
  function finish() {
    S.running = false; S.finished = true; clearTimeout(S.timer);
    const jevS = S.lat.reduce((a, b) => a + b, 0) / 1000;
    const jevTxt = S.lat.length ? ` Jev spent ${fmt.num(jevS, 1)} s total (${fmt.ms(mean(S.lat))} per ticket);` : '';
    stageMessage(`Inbox cleared! ${S.triados} tickets triaged.`, `${jevTxt} a person would take ~${fmtMin(S.triados * CFG.minutos_por_ticket)} just to read, classify, and choose a reply. Click any ticket to see the probabilities.`.trim(), 'done');
    updatePlay(); updateKpis();
  }
  function resetAll() {
    S.gen++; S.running = false; S.busy = false; S.hold = false; clearTimeout(S.timer);
    S.results.clear(); S.lat = []; S.costs = []; S.triados = 0; S.cached = 0; S.startedAt = 0; S.finished = false; S.loteInfo = null;
    document.querySelectorAll('.tk.ghost').forEach((g) => g.remove());
    const q = SEEDS.slice(0, 16), rest = SEEDS.slice(16);
    for (let i = rest.length - 1; i > 0; i--) { const j = Math.floor(Math.random() * (i + 1)); [rest[i], rest[j]] = [rest[j], rest[i]]; }
    S.queue = [...q, ...rest];
    buildBoard();
    stageMessage('The inbox is idle.', 'Click “Start live inbox”: a new ticket arrives every 2–3 seconds, and Jev chooses its gate. You can also write your own.');
    updatePlay(); updateKpis();
  }

  // One ticket arrives, Jev decides in one call, the flaps turn, and it boards at a gate.
  async function processTicket(t, key, mine) {
    const gen = S.gen;
    S.busy = true;
    try {
      const view = renderArrival(t, key);
      const t0 = performance.now(); let raf = 0;
      const tickFn = () => { view.timer.textContent = `${Math.round(performance.now() - t0)} ms`; raf = requestAnimationFrame(tickFn); };
      raf = requestAnimationFrame(tickFn);
      let r;
      try {
        r = await api('/api/triage', t.id ? { id: t.id } : { ticket: t }, { silent: true, label: t.id ? `ticket for ${t.nome}` : 'written ticket' });
      } catch (e) {
        cancelAnimationFrame(raf);
        if (gen !== S.gen) return null;
        view.tick.classList.remove('reading');
        jobs.delete(view.dest); jobs.delete(view.gate);
        view.sit.className = 'flaps fl-sit red'; flipTo(view.sit, 'Late', { step: 45, stagger: 18, min: 1, extra: 2 });
        view.info.replaceChildren(el('div', { class: 'arr-error', html: `${ICO.alert}<span></span>` }));
        view.info.querySelector('.arr-error span').textContent = displayError(e.message || 'Could not reach Jev.');
        toast(displayError(e.message || 'Could not reach Jev.'), 'err');
        throw e;
      }
      cancelAnimationFrame(raf);
      if (gen !== S.gen) return null;
      view.tick.classList.remove('reading');
      showDecision(view, r);
      record(r);
      const card = makeCard(key, t, r, mine);
      S.results.set(key, { key, t, r, card });
      await wait(S.speed > 1 ? 300 : 1000);
      if (gen !== S.gen) return null;
      const { list } = insertCard(r.departamento.escolha, card);
      view.row.classList.add('leaving');
      await fly(card, view.tick, list);
      if (gen !== S.gen) return null;
      return r;
    } finally {
      if (gen === S.gen) S.busy = false;
    }
  }

  // ---------------- details: the boarding pass ----------------
  function openModal(id) {
    S.modal = id; const m = $(id); m.hidden = false;
    clearTimeout(S.timer); updateStatus();
    const f = m.querySelector('[data-autofocus]') || m.querySelector('button, textarea, input');
    if (f) setTimeout(() => f.focus({ preventScroll: true }), 30);
  }
  function closeModal() {
    if (!S.modal) return;
    const id = S.modal; $(id).hidden = true; S.modal = null;
    if (id === 'detail' && S.detailKey) { const it = S.results.get(S.detailKey); if (it && it.card.isConnected) it.card.focus({ preventScroll: true }); }
    resume(600);
  }

  async function completarDoLote(item) {
    if (item.loading) return false;
    item.loading = true; item.card.classList.add('loading');
    try {
      const r = await api('/api/triage', { id: item.t.id }, { label: `detalhe de ${item.t.nome}` });
      const novo = makeCard(item.key, item.t, r, false, false);
      if (item.card.classList.contains('done')) novo.classList.add('done');
      const antigo = item.card; item.r = r; item.full = true; item.card = novo;
      if (antigo.isConnected) {
        const colAntiga = antigo.closest('.col');
        antigo.replaceWith(novo);
        if (r.departamento.escolha !== colAntiga.dataset.dep) { insertCard(r.departamento.escolha, novo); updateColHeader(colAntiga); }
        else updateColHeader(colAntiga);
      }
      return true;
    } catch { return false; }
    finally { item.loading = false; item.card.classList.remove('loading'); }
  }

  async function openDetail(key) {
    const item = S.results.get(key); if (!item) return;
    if (item.lote && !item.full && !(await completarDoLote(item))) return;
    const { t, r } = item; S.detailKey = key;
    const depId = r.departamento.escolha, sit = situacao(r);
    const box = $('detail');
    Object.assign(box.dataset, { dep: depId, p: r.prioridade.p, reembolso: String(r.sinais.pede_reembolso), macro: r.macro.escolha });
    $('d-voo').textContent = voo(key);
    $('d-dep').replaceChildren(displayDepartment(depId), el('i', { text: fmt.pct(r.departamento.confianca) }));
    $('d-gate').textContent = gateOf(depId);
    const pri = $('d-pri'); pri.dataset.p = r.prioridade.p; pri.textContent = `${r.prioridade.p} · ${displayPriority(r.prioridade.label)}`;
    $('d-sla').textContent = r.prioridade.sla;
    const ds = $('d-sit'); ds.className = 'pf-v sit ' + sit.cls; ds.textContent = sit.txt;
    $('d-took').innerHTML = r.cached ? `${ICO.cache}<span>from cache · <b>US$ 0</b></span>` : `${ICO.bolt}<span><b>${fmt.ms(r.latency_ms)}</b> · <b>${fmt.usd(r.cost)}</b></span>`;
    $('d-nq').textContent = `· ${r.n_perguntas} questions, 1 call`;
    $('d-av').textContent = initials(t.nome);
    $('d-name').textContent = t.nome || 'Customer';
    $('d-meta').textContent = metaTxt(t);
    $('d-msg').replaceChildren(...msgNodes(t).filter(Boolean));
    $('d-bc').textContent = `${voo(key)} · ${gateOf(depId)} · ${r.prioridade.p}`;

    // Suggested reply and alternatives
    const setMacro = (m) => {
      $('d-macro-title').textContent = displayMacro(m.id, m.titulo);
      $('d-text').value = displayMacroReply(m.id, t) || m.texto;
      $('d-macro-conf').textContent = m.id === r.macro.escolha ? `Jev's choice · ${fmt.pct(m.p)}` : `alternative · ${fmt.pct(m.p)}`;
      $('d-alts').querySelectorAll('.jev-chip').forEach((c) => c.classList.toggle('active', c.dataset.id === m.id));
      const spam = m.id === 'arquivar_spam';
      const sb = $('d-send');
      sb.dataset.spam = spam ? '1' : '';
      if (!item.card.classList.contains('done')) { sb.textContent = spam ? 'Archive as spam' : 'Send reply'; sb.dataset.ico = spam ? 'trash' : 'send'; }
    };
    const ranking = r.macro.ranking.some((m) => m.id === r.macro.escolha) ? r.macro.ranking : [{ id: r.macro.escolha, titulo: r.macro.titulo, icone: r.macro.icone, p: r.macro.confianca, texto: r.macro.texto }, ...r.macro.ranking];
    $('d-alts').replaceChildren(el('span', { text: "Jev's options:" }), ...ranking.slice(0, 4).map((m) => { const title = displayMacro(m.id, m.titulo); return el('button', { class: 'jev-chip', type: 'button', 'data-id': m.id, title, onclick: () => setMacro(m) }, [`${title.length > 32 ? title.slice(0, 31) + '…' : title} `, el('i', { text: fmt.pct(m.p) })]); }));
    const done = item.card.classList.contains('done');
    $('d-send').disabled = done; if (done) { $('d-send').textContent = 'Replied'; $('d-send').dataset.ico = 'check'; }
    setMacro(ranking.find((m) => m.id === r.macro.escolha) || ranking[0]);

    // Probabilities (the ticket stub)
    const labels = {};
    for (const [k] of Object.entries(CFG.departamentos)) labels[k] = `${gateOf(k)} · ${displayDepartment(k)}`;
    bars($('d-deps'), r.departamento.probabilidades, { labels });
    $('d-pri-v').textContent = `score ${fmt.num(r.prioridade.score, 2)} → ${r.prioridade.p}`;
    scoreMeter($('d-pri-m'), { score: r.prioridade.score, probabilities: r.prioridade.probabilidades }, { levels: CFG.prioridades.map((p) => `${p.p} · ${displayPriority(p.label)}`), short: CFG.prioridades.map((p) => `${p.p} ${displayPriority(p.label).toLowerCase()}`), colors: PRI_PAPEL });
    $('d-fru-v').textContent = `${fmt.num(r.frustracao.score, 1)} · ${displayFrustration(r.frustracao.label).toLowerCase()}`;
    scoreMeter($('d-fru-m'), { score: r.frustracao.score, probabilities: r.frustracao.probabilidades }, { levels: CFG.frustracao.map((f) => displayFrustration(f.label)), short: ['calm', '', 'frustrated', '', 'furious'], colors: FRU_PAPEL });
    $('d-sen-v').textContent = `${fmt.num(r.sentimento.score, 1)} · ${displaySentiment(r.sentimento.label).toLowerCase()}`;
    scoreMeter($('d-sen-m'), { score: r.sentimento.score, probabilities: r.sentimento.probabilidades }, { levels: CFG.sentimento.map(displaySentiment), short: ['very neg.', '', 'neutral', '', 'very pos.'], colors: SEN_PAPEL });
    const sig = $('d-sig'); sig.innerHTML = '';
    for (const [k, s] of Object.entries(CFG.sinais)) {
      const p = r.sinais[k] || 0; const fill = el('i');
      sig.append(el('div', { class: 'sg' + (p >= 0.5 ? ' on' : ''), 'data-sinal': k }, [el('div', { class: 'l' }, [el('span', { text: displaySignal(k) }), el('b', { text: fmt.pct(p) })]), el('div', { class: 't' }, [fill])]));
      requestAnimationFrame(() => requestAnimationFrame(() => { fill.style.width = `${Math.round(p * 100)}%`; }));
    }
    openModal('detail');
  }

  function markAnswered() {
    const item = S.results.get(S.detailKey); if (!item || item.card.classList.contains('done')) return;
    const spam = $('d-send').dataset.spam === '1';
    item.card.classList.add('done');
    insertCard(item.r.departamento.escolha, item.card);
    toast(spam ? 'Ticket archived as spam (simulation).' : `Reply sent to ${primeiroNome(item.t.nome)} via ${CFG.canais[item.t.canal] || 'email'} (simulation — nothing was actually sent).`, 'ok');
    closeModal();
  }
  async function copyReply() {
    const s = $('d-text').value;
    try { if (!navigator.clipboard) throw new Error('clipboard unavailable'); await navigator.clipboard.writeText(s); toast('Reply copied.', 'ok'); }
    catch {
      try { const ta = $('d-text'); ta.focus(); ta.select(); const ok = document.execCommand('copy'); toast(ok ? 'Reply copied.' : 'Select the text and copy with Ctrl+C.', ok ? 'ok' : ''); }
      catch { toast('Select the text and copy with Ctrl+C.'); }
    }
  }

  // ---------------- write a ticket (check-in counter) ----------------
  const C = { canal: 'whatsapp' };
  function setCanal(c) {
    C.canal = c;
    $('c-canal').querySelectorAll('button').forEach((b) => b.setAttribute('aria-checked', String(b.dataset.c === c)));
    $('c-assunto-w').hidden = c !== 'email';
  }
  function buildComposer() {
    const seg = $('c-canal'); seg.innerHTML = '';
    for (const [k, label] of Object.entries(CFG.canais)) seg.append(el('button', { type: 'button', role: 'radio', 'data-c': k, 'aria-checked': 'false', onclick: () => setCanal(k) }, [chIco(k), k === 'email' ? 'Email' : label]));
    setCanal('whatsapp');
    const pl = $('c-plano'); CFG.planos.forEach((p) => pl.append(el('option', { value: p, text: displayPlan(p) })));
    const ha = $('c-ha'); CFG.cliente_ha.forEach((h) => ha.append(el('option', { value: h, text: h === '—' ? '— (not a customer yet)' : tenure(h) })));
    ha.value = '2 meses';
    const pr = $('c-presets');
    CFG.presets.forEach((p) => pr.append(el('button', { class: 'jev-chip', type: 'button', onclick: (e) => {
      pr.querySelectorAll('.jev-chip').forEach((c) => c.classList.remove('active')); e.currentTarget.classList.add('active');
      $('c-texto').value = p.texto; $('c-assunto').value = p.assunto || ''; setCanal(p.canal || 'whatsapp'); updateCount(); $('c-err').textContent = '';
    } }, [displayPreset(p.rotulo)])));
    $('c-texto').addEventListener('input', () => { updateCount(); $('c-err').textContent = ''; pr.querySelectorAll('.jev-chip').forEach((c) => c.classList.remove('active')); });
    $('c-texto').addEventListener('keydown', (e) => { if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) { e.preventDefault(); $('c-form').requestSubmit(); } });
    $('c-form').addEventListener('submit', (e) => { e.preventDefault(); submitComposer(); });
  }
  function updateCount() { const n = $('c-texto').value.length; $('c-cnt').textContent = `${formatInteger(n)} / ${formatInteger(CFG.limites.texto)}`; }
  function openComposer() { $('c-err').textContent = ''; openModal('composer'); setTimeout(() => $('c-texto').focus({ preventScroll: true }), 40); }
  async function submitComposer() {
    const texto = $('c-texto').value.trim();
    if (texto.length < CFG.limites.textoMin) { $('c-err').textContent = 'Enter the ticket message before submitting.'; $('c-texto').focus(); return; }
    if (texto.length > CFG.limites.texto) { $('c-err').textContent = `Maximum ${formatInteger(CFG.limites.texto)} characters.`; return; }
    const t = { nome: $('c-nome').value.trim() || 'Test customer', canal: C.canal, texto, plano: $('c-plano').value, cliente_ha: $('c-ha').value };
    if (C.canal === 'email' && $('c-assunto').value.trim()) t.assunto = $('c-assunto').value.trim();
    await triarEscrito(t);
  }
  async function triarEscrito(t) {
    if (S.hold) return;
    S.hold = true; $('c-send').disabled = true;
    closeModal();
    clearTimeout(S.timer);
    try {
      while (S.busy) await wait(60);
      if (S.finished) { S.finished = false; updatePlay(); }
      const key = 'u' + (++S.userN);
      // Memory limit: keep only the 40 most recently written tickets on the board
      const velho = S.results.get('u' + (S.userN - 40));
      if (velho) { const col = velho.card.closest('.col'); velho.card.remove(); S.results.delete(velho.key); if (col) updateColHeader(col); }
      let r = null;
      try { r = await processTicket(t, key, true); } catch { /* error already shown */ }
      if (r) { if (!S.running) stageMessage('Ticket triaged.', 'See all probabilities on the boarding pass, or write another ticket.'); openDetail(key); }
      else if (!S.running && !dicaNoErro('Try again in a few seconds.')) stageMessage('Could not triage the ticket just now.', 'Try again in a few seconds.', 'err');
      if (r) $('c-texto').value = '';
      updateCount(); loadGlobal();
    } finally {
      S.hold = false; $('c-send').disabled = false;
      resume(900);
    }
  }

  // ---------------- batch backlog ----------------
  // Queued tickets arrive together: groups of 12 tickets × 3 questions per call, with calls running in parallel.
  async function triarBacklog() {
    if (S.hold || S.lote) return;
    const n = Math.min(CFG.lote.max, S.queue.length);
    if (!n) { toast('The queue is empty. Click Restart to start again.'); return; }
    S.hold = true; S.lote = true; clearTimeout(S.timer);
    const gen = S.gen;
    updateKpis();
    try {
      while (S.busy) await wait(60);
      if (gen !== S.gen) return;
      const lote = S.queue.splice(0, n);
      if (S.finished) S.finished = false;
      updateKpis(); updatePlay();
      const nCham = Math.ceil(n / CFG.lote.porChamada), porCham = CFG.lote.porChamada * CFG.lote.perguntasPorTicket;
      const timer = el('b', { class: 'mono', text: '0 ms' });
      // A mini board shows each ticket as a flight-number flap that turns to reveal its gate.
      const minis = new Map(lote.map((t) => [t.id, el('span', { class: 'mini', title: `${voo(t.id)} · ${t.nome}` }, [el('b', { text: voo(t.id).slice(3) })])]));
      const pilha = el('div', { class: 'arr-ticket reading' }, [el('div', { class: 'stack-hd' }, [el('b', { text: `${n} tickets arrived at once` }), el('span', { text: 'the whole weekend backlog, all at once' })]), el('div', { class: 'stack-av', 'aria-hidden': 'true' }, [...minis.values()])]);
      const dec = el('div', { class: 'arr-decision' }, [el('div', { class: 'dec-info' }, [el('div', { class: 'reading' }, [el('span', { class: 'jev-spinner' }), `Jev is triaging tickets in ${nCham} parallel calls of ${porCham} questions…`, timer])])]);
      setStage(el('div', { class: 'arr-row lote' }, [pilha, dec]));
      const t0 = performance.now(); let raf = 0;
      const tick = () => { timer.textContent = `${Math.round(performance.now() - t0)} ms`; raf = requestAnimationFrame(tick); };
      raf = requestAnimationFrame(tick);
      let r;
      try { r = await api('/api/triage-batch', { ids: lote.map((t) => t.id) }, { silent: true, label: 'backlog batch' }); }
      catch (e) {
        cancelAnimationFrame(raf);
        if (gen === S.gen) { S.queue.unshift(...lote); stageMessage('Jev did not respond just now.', `${displayError(e.message || 'Batch failed.')} Try again in a few seconds.`, 'err'); toast(displayError(e.message || 'Batch failed.'), 'err'); }
        return;
      }
      cancelAnimationFrame(raf);
      if (gen !== S.gen) return;
      pilha.classList.remove('reading');
      const porDep = {}; let p1 = 0, reemb = 0;
      for (const x of r.resultados) { porDep[x.departamento.escolha] = (porDep[x.departamento.escolha] || 0) + 1; if (x.prioridade.nivel === 3) p1++; if (x.sinais.pede_reembolso >= 0.5) reemb++; }
      const chips = Object.entries(porDep).sort((a, b) => b[1] - a[1]).map(([k, c]) => el('span', { class: 'dchip dep' }, [el('span', { class: 'gc', text: gateOf(k) }), displayDepartment(k), el('span', { class: 'n', text: String(c) })]));
      if (p1) chips.push(el('span', { class: 'dchip pri', 'data-p': 'P1', style: `--pc:${PRI_HEX[3]}` }, [`${p1} × urgent P1`]));
      if (reemb) chips.push(el('span', { class: 'dchip warn' }, [`${reemb} request a refund`]));
      chips.forEach((c, i) => { c.style.animationDelay = `${i * 60}ms`; });
      const took = r.cached ? `${ICO.cache}<span>${r.resultados.length} tickets · identical batch reused from cache · <b>US$ 0</b></span>`
        : `${ICO.bolt}<span><b class="fast">${r.resultados.length} tickets in ${fmt.ms(r.wall_ms)}</b> · ${r.chamadas} parallel calls × ${r.perguntas_por_chamada} questions · <b>${fmt.usd(r.cost)}</b></span>`;
      dec.querySelector('.dec-info').replaceChildren(el('div', { class: 'dchips' }, chips), el('div', { class: 'took', html: took }));
      // Mini-board flaps turn to show each ticket’s gate.
      r.resultados.forEach((x, i) => { const m = minis.get(x.id); if (m) { m.dataset.p = x.prioridade.p; flipMini(m, gateOf(x.departamento.escolha), i * 14); } });
      // Ticket stubs “rain” into the gates, already sorted by priority.
      const byId = new Map(lote.map((t) => [t.id, t]));
      const cols = new Set();
      r.resultados.forEach((x, i) => {
        const t = byId.get(x.id); if (!t) return;
        const card = makeCard(t.id, t, x, false, true);
        S.results.set(t.id, { key: t.id, t, r: x, card, lote: true });
        const { col, list } = insertCard(x.departamento.escolha, card, true);
        cols.add(col); list.scrollTop = 0;
        if (!reduceMotion) card.animate([{ opacity: 0, transform: 'translateY(-22px) scale(.95)' }, { opacity: 1, transform: 'none' }], { duration: 460, delay: 120 + i * 22, easing: 'cubic-bezier(.2,.8,.2,1)', fill: 'backwards' });
      });
      cols.forEach((c) => { c.classList.remove('hit'); void c.offsetWidth; c.classList.add('hit'); });
      S.triados += r.resultados.length;
      S.loteInfo = { n: r.resultados.length, wall: r.wall_ms, cost: r.cost, chamadas: r.chamadas, cached: r.cached };
      updateKpis(true);
      loadGlobal();
      if (!S.queue.length) { S.running = false; clearTimeout(S.timer); updatePlay(); }
    } finally {
      S.lote = false; S.hold = false; updateKpis();
      resume(2200);
    }
  }

  // ---------------- eventos ----------------
  function wire() {
    $('play').addEventListener('click', () => (S.running ? pauseLoop() : startLoop()));
    $('reset').addEventListener('click', () => resetAll());
    $('speed').addEventListener('click', () => {
      S.speed = S.speed > 1 ? 1 : 2;
      $('speed').setAttribute('aria-pressed', String(S.speed > 1)); $('speed').textContent = S.speed > 1 ? '2×' : '1×';
      updateStatus();
    });
    $('compose').addEventListener('click', openComposer);
    $('lote').addEventListener('click', triarBacklog);
    $('d-close').addEventListener('click', closeModal);
    $('c-close').addEventListener('click', closeModal);
    $('d-send').addEventListener('click', markAnswered);
    $('d-copy').addEventListener('click', copyReply);
    $('d-insp').addEventListener('click', () => { closeModal(); JevKit.inspector.open(); });
    for (const id of ['detail', 'composer']) $(id).addEventListener('mousedown', (e) => { if (e.target.id === id) closeModal(); });
    document.addEventListener('keydown', (e) => { if (e.key === 'Escape' && S.modal) closeModal(); });
    document.addEventListener('visibilitychange', () => { if (document.hidden) clearTimeout(S.timer); else resume(500); updateStatus(); });
  }

  // Board clock and the “Departures” sign flipping on entry.
  function painel() {
    const clk = $('arr-clock');
      const hora = () => { clk.textContent = new Date().toLocaleTimeString('en-US'); };
    hora(); setInterval(() => { if (!document.hidden) hora(); }, 1000);
    const tt = document.querySelector('.arr-name');
    if (tt) setTimeout(() => flipTo(tt, 'Departures', { step: 60, stagger: 45, min: 3, extra: 4 }), 350);
  }

  async function init() {
    painel();
    try {
      const [cfg, tk] = await Promise.all([api('/api/config', undefined, { silent: true }), api('/api/tickets', undefined, { silent: true })]);
      CFG = cfg; SEEDS = tk.tickets;
      GATES = Object.fromEntries(Object.keys(CFG.departamentos).map((k, i) => [k, 'A' + (i + 1)]));
    } catch {
      stageMessage('Could not load the support center.', 'Reload the page in a few seconds.', 'err');
      return;
    }
    wire(); buildComposer(); resetAll(); loadGlobal();
    const qs = new URLSearchParams(location.search);
    if (qs.get('ticket')) triarEscrito({ nome: 'Test customer', canal: 'whatsapp', texto: qs.get('ticket').slice(0, CFG.limites.texto), plano: CFG.planos[0], cliente_ha: '2 meses' });
    else if (qs.get('auto') === '1') startLoop();
  }
  init();
})();

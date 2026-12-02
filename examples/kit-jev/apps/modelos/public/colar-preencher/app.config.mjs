// Paste and Fill — paste an email signature, a WhatsApp order or a business card: every line goes to the right field.
// To adapt: replace the fields (options of the "campo" decision) with your own record fields and, if you want, the cleanup for each field in LIMPA.

const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

const CAMPOS = [
  { id: 'nome', rotulo: 'Name', icone: '👤', desc: 'a person name ("Renata Albuquerque", "my name is Carlos")' },
  { id: 'cargo', rotulo: 'Role', icone: '💼', desc: 'role, function or profession ("Purchasing Manager", "Architect")' },
  { id: 'empresa', rotulo: 'Company', icone: '🏢', desc: 'company, store or brand name ("Vale Verde Distributors Ltd.")' },
  { id: 'telefone', rotulo: 'Phone', icone: '📞', desc: 'phone, mobile or WhatsApp number' },
  { id: 'email', rotulo: 'Email', icone: '✉️', desc: 'email address (has @ and a domain)' },
  { id: 'site', rotulo: 'Site', icone: '🌐', desc: 'site address (www, .com), without @' },
  { id: 'endereco', rotulo: 'Address', icone: '📍', desc: 'street, avenue, number, district, city or ZIP code' },
  { id: 'cnpj', rotulo: 'Company ID', icone: '🧾', desc: 'company registration number (00.000.000/0000-00)' },
  { id: 'ignorar', rotulo: 'Ignore', icone: '🚫', desc: 'greeting, sign-off, order, chat, legal notice, opening hours, social handle: anything that is not contact data' },
];

// Jev only points at the field; the value comes from the line text itself (here we only strip labels such as "Tel:" and "my name is")
const LIMPA = {
  nome: (s) => s.replace(/^(?:meu nome é|me chamo|aqui é (?:o|a)|sou (?:o|a)|contato\s*:|att\.?,?|atenciosamente,?)\s*/i, '').replace(/^(?:sr|sra|dr|dra)\.?\s+/i, '').replace(/\s*\(.*?\)\s*$/, ''),
  cargo: (s) => s.replace(/^(?:cargo|função)\s*:\s*/i, ''),
  empresa: (s) => s.replace(/^(?:fornecedor|empresa|razão social|cliente)\s*:\s*/i, ''),
  telefone: (s) => { const m = s.match(/(?:\+?55\s*)?\(?\d{2}\)?\s*9?\s?\d{4}[-\s.]?\d{4}/g); return m ? m.join(' · ') : s; },
  email: (s) => (s.match(/[\w.+-]+@[\w-]+(?:\.[\w-]+)+/) || [s])[0],
  site: (s) => (s.match(/(?:https?:\/\/)?(?:www\.)?[\w-]+(?:\.[\w-]+)+(?:\/\S*)?/i) || [s])[0],
  endereco: (s) => s.replace(/^(?:entrega(?:r)?\s+(?:na|no|em)|endereço\s*:?|end\.\s*|moro\s+(?:na|no)|fica\s+(?:na|no))\s*/i, ''),
  cnpj: (s) => (s.match(/\d{2}\.?\d{3}\.?\d{3}\/?\d{4}-?\d{2}/) || [s])[0],
};

const iniciais = (n) => n.split(/\s+/).filter((w) => /^\p{Lu}/u.test(w)).slice(0, 2).map((w) => w[0]).join('') || '?';

export default {
  id: 'colar-preencher',
  titulo: 'Paste and Fill',
  emoji: '📋',
  categoria: 'imediata',
  ordem: 3,
  resumo: 'Paste an email signature, a WhatsApp order or a business card, and every line lands in the right field of the form.',
  descricao: 'The pasted text becomes one question per line, all in the same call: Jev points at the field for each one (or "ignore") and the value comes from the text itself, with nothing rewritten. A closed list of fields, a response in under a second, for whatever format the person pastes.',
  marcas: ['imediato', 'lista fechada'],
  motor: 'aovivo',
  tema: { acento: '#a3e635', acento2: '#2dd4bf' },
  origem: 'community: CSV column mapping (Vercel) and "forms that vanish" (a16z)',

  contexto: {
    sistema: 'contact records in the CRM of a small company',
    regra: 'each pasted line goes to one field only; the field value is the line text itself',
  },

  aovivo: {
    skin: 'colar',
    janela: 'New contact · paste and fill',
    rotulo: 'Pasted text',
    placeholder: 'Paste an email signature, a WhatsApp order or a business card here…',
    dica: 'One question per line: Jev points at the field, the value comes from the text.',
    digitar: false,
    pausa: 6500,
    tituloLinhas: 'Line by line',
    rotuloLinha: 'Line',
  },

  decisoes: [
    {
      id: 'campo', tipo: 'choice', porLinha: true, titulo: 'Campo',
      pergunta: 'Which contact record field does this line of the pasted text go to? Read the whole text to understand the role of the line. If a line holds two pieces of data (e.g. role and company), choose the first one that appears. Greeting, sign-off, order, chat, legal notice, opening hours and social handles go to ignore.',
      opcoes: CAMPOS,
    },
  ],

  render(r) {
    const linhas = r.linhas || [];
    if (!linhas.length) return '';
    const valores = {}, extras = {}, origem = {};
    let ignoradas = 0;
    linhas.forEach((l, i) => {
      const a = l.respostas && l.respostas.campo;
      if (!a) return;
      if (a.choice === 'ignorar') { ignoradas++; return; }
      if (valores[a.choice] == null) {
        valores[a.choice] = (LIMPA[a.choice] || ((s) => s))(l.texto).trim();
        origem[a.choice] = { linha: i + 1, conf: (a.probabilities || {})[a.choice] ?? 0 };
      } else extras[a.choice] = (extras[a.choice] || 0) + 1;   // a 1ª linha de cada campo vence
    });
    const campos = ['nome', 'cargo', 'empresa', 'telefone', 'email', 'site', 'cnpj', 'endereco'].map((id) => CAMPOS.find((c) => c.id === id));
    const preenchidos = campos.filter((c) => valores[c.id]).length;
    const titulo = valores.nome || valores.empresa || 'New contact';
    const sub = [valores.cargo, valores.nome ? valores.empresa : ''].filter(Boolean).join(' · ');
    const caixa = (c) => {
      const v = valores[c.id];
      const o = origem[c.id];
      const largo = ['endereco', 'email'].includes(c.id) ? 'grid-column:1/-1;' : '';
      return `<div style="${largo}min-width:0">
        <div style="display:flex;flex-wrap:wrap;justify-content:space-between;gap:4px 6px;font:650 10.5px/1 var(--mj-mono);letter-spacing:.06em;text-transform:uppercase;color:var(--mj-dim);margin-bottom:5px"><span>${c.icone} ${c.rotulo}</span>${o ? `<span style="text-transform:none;letter-spacing:0">linha ${o.linha} · ${Math.round(o.conf * 100)}%${extras[c.id] ? ` · +${extras[c.id]}` : ''}</span>` : ''}</div>
        <div style="padding:9px 11px;border-radius:10px;font-size:14px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;${v ? 'background:color-mix(in srgb,var(--mj-acento) 9%,var(--mj-bg2));border:1px solid color-mix(in srgb,var(--mj-acento) 45%,transparent);color:var(--mj-texto);animation:mj-entra .35s var(--mj-ease)' : 'background:var(--mj-bg2);border:1px dashed var(--mj-borda2);color:var(--mj-dim)'}" title="${esc(v || '')}">${v ? esc(v) : '—'}</div></div>`;
    };
    return `<div class="mj-widget mj-painel-box" style="padding:16px">
      <div style="display:flex;align-items:center;gap:12px;margin-bottom:14px">
        <span style="flex:none;width:48px;height:48px;border-radius:50%;display:grid;place-items:center;font:800 17px/1 var(--mj-f);color:#0b0c10;background:linear-gradient(135deg,var(--mj-acento),var(--mj-acento2))">${esc(valores.nome ? iniciais(valores.nome) : '🏢')}</span>
        <div style="min-width:0"><div style="font:750 18px/1.25 var(--mj-f);white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${esc(titulo)}</div><div style="font-size:13px;color:var(--mj-mudo);white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${esc(sub) || 'contact record'}</div></div>
      </div>
      <div style="display:grid;grid-template-columns:repeat(auto-fit,minmax(190px,1fr));grid-auto-flow:dense;gap:10px">${campos.map(caixa).join('')}</div>
      <div style="display:flex;gap:6px;flex-wrap:wrap;margin-top:14px"><span class="mj-chip bom">✓ ${preenchidos} of ${campos.length} fields filled</span>${ignoradas ? `<span class="mj-chip">🚫 ${ignoradas} ${ignoradas === 1 ? 'line ignored' : 'lines ignored'}</span>` : ''}<span class="mj-chip">nothing was rewritten: the value is the pasted text</span></div>
    </div>`;
  },

  exemplos: [
    {
      titulo: 'Email signature',
      texto: 'Abraços,\nRenata Albuquerque\nGerente de Compras\nDistribuidora Vale Verde Ltda.\n(31) 3456-7890 | (31) 99876-5432\nrenata.albuquerque@valeverde.com.br\nwww.valeverde.com.br\nRua dos Inconfidentes, 1200 — Funcionários, Belo Horizonte/MG\nCNPJ 12.345.678/0001-90\nAntes de imprimir, pense no meio ambiente.',
      esperadoLinhas: [{ campo: 'ignorar' }, { campo: 'nome' }, { campo: 'cargo' }, { campo: 'empresa' }, { campo: 'telefone' }, { campo: 'email' }, { campo: 'site' }, { campo: 'endereco' }, { campo: 'cnpj' }, { campo: 'ignorar' }],
    },
    {
      titulo: 'WhatsApp order',
      texto: 'Oi, boa noite! Quero 2 bolos de pote de ninho e 1 de maracujá 😋\nMeu nome é Carlos Eduardo Mendes\nEntrega na Av. Brasil, 455, apto 32 — Jardim América, Ribeirão Preto\nMeu zap é 16 98123-4567\nPago no Pix quando chegar, pode ser?',
      esperadoLinhas: [{ campo: 'ignorar' }, { campo: 'nome' }, { campo: 'endereco' }, { campo: 'telefone' }, { campo: 'ignorar' }],
    },
    {
      titulo: 'Business card',
      texto: 'ESTÚDIO GIRASSOL ARQUITETURA\nMariana Tavares Ribeiro\nArquiteta e Urbanista · CAU A123456-7\n+55 (41) 3022-1188\ncontato@estudiogirassol.arq.br\nestudiogirassol.arq.br\nAl. Dr. Carlos de Carvalho, 555 — sala 1203 — Curitiba/PR\n@estudiogirassol',
      esperadoLinhas: [{ campo: 'empresa' }, { campo: 'nome' }, { campo: 'cargo' }, { campo: 'telefone' }, { campo: 'email' }, { campo: 'site' }, { campo: 'endereco' }, { campo: 'ignorar' }],
    },
    {
      titulo: 'Supplier data',
      texto: 'Fornecedor: Gráfica Pontual Impressos Ltda.\nCNPJ: 98.765.432/0001-10\nContato: Osvaldo Nunes (comercial)\nFone/Fax: (11) 2233-4455\nosvaldo@graficapontual.com.br\nRua Voluntários da Pátria, 3100 — Santana, São Paulo/SP — CEP 02401-000\nHorário: seg. a sex., das 8h às 18h',
      esperadoLinhas: [{ campo: 'empresa' }, { campo: 'cnpj' }, { campo: 'nome' }, { campo: 'telefone' }, { campo: 'email' }, { campo: 'endereco' }, { campo: 'ignorar' }],
    },
  ],
};

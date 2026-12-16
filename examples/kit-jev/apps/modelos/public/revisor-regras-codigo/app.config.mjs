// Code Rule Reviewer — every team rule becomes a yes-or-no question about the PR, and Jev answers them all at once.
// To adapt: replace REGRAS with the rules of YOUR team (each one with a yes-or-no question) and paste your own diffs into the examples.
const REGRAS = [
  { id: 'console_log', rotulo: 'console.log instead of the logger', curta: 'console.log in production code', regra: 'Use the team logger (logger.info, logger.error); no console.log in production code.', pergunta: 'Does any ADDED line (starts with +) call console.log, console.error or console.warn in production code (outside a test file)?' },
  { id: 'segredo', rotulo: 'Password, token or key in the code', curta: 'password, token or key written in the code', regra: 'No password, token or API key written in the code: read it from an environment variable.', pergunta: 'Does any ADDED line write a password, a token or an API key straight into the code (a secret string in quotes), instead of reading it from an environment variable?' },
  { id: 'migracao_sem_nota', rotulo: 'Migration without a note in the PR', curta: 'database migration without a migration note in the description', regra: 'Every database migration needs a "Migration note" in the PR description.', pergunta: 'Does the PR create or change a database migration AND the PR description has NO "Migration note"? If there is no migration, answer no.' },
  { id: 'funcao_sem_teste', rotulo: 'New function without a test', curta: 'new function without a test', regra: 'A new function needs a new test in the same PR (migrations do not count).', pergunta: 'Does the diff create a new exported function (outside a migration) and NOT add any test file for it in the same PR? If there is no new function, answer no.' },
  { id: 'erro_sem_tratamento', rotulo: 'External call without error handling', curta: 'external call without error handling or with an empty catch', regra: 'An external call (network, database, file) needs error handling; an empty catch does not count.', pergunta: 'Does any ADDED line make an external call (fetch, API, database, file) with no error handling around it, or has an empty catch that swallows the error?' },
  { id: 'texto_sem_t', rotulo: 'Screen text without t()', curta: 'screen text without the t() function', regra: 'Text shown on screen goes through the translation function t().', pergunta: 'Does any ADDED line show the user a text written straight in quotes or between tags (button, notice, title), without going through the t() function?' },
  { id: 'todo_sem_dono', rotulo: 'TODO with no owner and no issue', curta: 'TODO or FIXME without an owner and an issue', regra: 'A TODO or FIXME needs an owner and an issue, e.g. TODO(@ana, #123).', pergunta: 'Does any ADDED line have a TODO or FIXME without an owner and without an issue number (the right way is TODO(@ana, #123))?' },
  { id: 'dado_pessoal_log', rotulo: 'Personal data in logs', curta: 'ID number, email, phone or card written to a log', regra: 'Never write personal data to a log: ID number, email, phone or card.', pergunta: 'Does any ADDED line write customer personal data to a log (logger or console): ID number, email, phone or card number?' },
];

const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

export default {
  id: 'revisor-regras-codigo',
  titulo: 'Code Rule Reviewer',
  emoji: '📏',
  categoria: 'construtores',
  ordem: 58,
  resumo: 'Paste the PR diff: every team rule becomes a yes-or-no question, and Jev answers them all together in under a second.',
  descricao: 'Lint already handles style; the hard part is the common-sense rules of the team: use the logger, no key left in the code, migration with a note, screen text translated. Here every rule is a question to Jev about the diff, all in a single call, and the verdict points out which rules the PR broke.',
  marcas: ['volume', 'lista fechada'],
  motor: 'aovivo',
  tema: { acento: '#c879f2', acento2: '#60a5fa' },
  origem: 'community: "Jev Code Check" (YouTube), 370 rules in under 2 s',

  contexto: {
    time: 'product team at Loja Pomar (fictional): a web app in TypeScript and React',
    regras: REGRAS.map((r, i) => `${i + 1}. ${r.regra}`),
  },

  aovivo: {
    skin: 'codigo',
    campo: 'pr',
    janela: 'PR review · loja-web',
    rotulo: 'PR description and diff',
    placeholder: 'Paste the PR description and diff here (lines with + and -)…',
    dica: `Jev checks all ${REGRAS.length} team rules at once, whenever the text changes.`,
    digitar: false,
    mono: true,
    pausa: 7000,
    tituloChecklist: 'Team rules (! = the PR broke it)',
  },

  decisoes: [
    {
      id: 'veredito', tipo: 'choice', papel: 'destaque', titulo: 'Verdict',
      pergunta: `Given the team rules (contexto.regras), can this PR be approved? Request changes if the ADDED lines have any of these problems: ${REGRAS.map((r, i) => `(${i + 1}) ${r.curta}`).join('; ')}. With none of them, approve.`,
      opcoes: [
        { id: 'pedir_ajustes', rotulo: 'Request changes', icone: '✋', cor: '#fbbf24', desc: 'the PR breaks at least one of the team rules' },
        { id: 'aprovar', rotulo: 'Approve', icone: '✅', cor: '#34d399', desc: 'no team rule broken in the added lines' },
        { id: 'revisao_humana', rotulo: 'Needs a person', icone: '🙋', cor: '#60a5fa', desc: 'cannot be judged by the rules alone: an incomplete or truncated diff, or a large architecture change' },
      ],
    },
    ...REGRAS.map((r) => ({ id: r.id, tipo: 'noul', papel: 'checklist', rotulo: r.rotulo, tom: 'ruim', pergunta: r.pergunta })),
  ],

  // top panel: how many rules the PR broke and how long Jev took to check them all
  render(r) {
    const resp = (r && r.respostas) || {};
    const quebradas = REGRAS.filter((x) => resp[x.id] && resp[x.id].noul >= 0.5);
    const chips = quebradas.length
      ? quebradas.map((x) => `<span class="mj-chip ruim">${esc(x.rotulo)}</span>`).join('')
      : '<span class="mj-chip bom">✓ within the team rules</span>';
    const ms = r && r.latencia_ms != null ? `${Math.round(r.latencia_ms)} ms` : '—';
    return `<div class="mj-widget mj-painel-box"><h4>Review summary</h4><div class="mj-contadores">`
      + `<div class="mj-contador"><b style="color:${quebradas.length ? 'var(--mj-ruim)' : 'var(--mj-bom)'}">${quebradas.length}</b><span>of ${REGRAS.length} rules broken</span></div>`
      + `<div class="mj-contador"><b>${ms}</b><span>${REGRAS.length + 1} questions in one call</span></div></div>`
      + `<div style="display:flex;flex-wrap:wrap;gap:6px;margin-top:10px">${chips}</div></div>`;
  },

  exemplos: [
    {
      titulo: 'Coupon in the cart',
      texto: `PR #318 · Cupom no carrinho
Descrição: aplica o cupom digitado no total do carrinho.

--- a/src/carrinho/cupom.ts
+++ b/src/carrinho/cupom.ts
@@ -1,4 +1,20 @@
 import { logger } from '@/log';
+import { buscarCupom } from '@/api/cupons';
+
+export function aplicarCupom(total: number, percentual: number): number {
+  const desconto = Math.min(percentual, 15);
+  console.log('aplicando cupom', desconto);
+  return total * (1 - desconto / 100);
+}
+
+export async function validarCupom(codigo: string) {
+  try {
+    const cupom = await buscarCupom(codigo);
+    return cupom.ativo;
+  } catch (erro) {
+    logger.error('falha ao validar cupom', { codigo, erro });
+    return false;
+  }
+}
--- a/src/carrinho/ResumoCarrinho.tsx
+++ b/src/carrinho/ResumoCarrinho.tsx
@@ -14,6 +14,8 @@
     <div className="resumo">
       <span>{t('carrinho.total')}</span>
+      <button onClick={aplicar}>Aplicar cupom</button>
+      <p className="aviso">Cupom aplicado com sucesso!</p>
     </div>`,
      esperado: { veredito: 'pedir_ajustes', console_log: true, segredo: false, migracao_sem_nota: false, funcao_sem_teste: true, erro_sem_tratamento: false, texto_sem_t: true, todo_sem_dono: false, dado_pessoal_log: false },
    },
    {
      titulo: 'Carrier shipping',
      texto: `PR #322 · Frete pela transportadora Rota Sul
Descrição: calcula o frete chamando a API da transportadora.

--- a/src/frete/rotaSul.ts
+++ b/src/frete/rotaSul.ts
@@ -0,0 +1,13 @@
+import { logger } from '@/log';
+
+const TOKEN_ROTA_SUL = 'rs_prod_7Hq2xV9kLm4Pz8Rw';
+
+export async function cotarFrete(cep: string, pesoKg: number, cliente: Cliente) {
+  // TODO: ver isso depois
+  const resposta = await fetch(\`https://api.rotasul.exemplo/cotacao?cep=\${cep}&peso=\${pesoKg}\`, {
+    headers: { Authorization: \`Bearer \${TOKEN_ROTA_SUL}\` },
+  });
+  const dados = await resposta.json();
+  logger.info('frete cotado', { cpf: cliente.cpf, email: cliente.email, valor: dados.valor });
+  return dados.valor;
+}
--- a/src/frete/rotaSul.test.ts
+++ b/src/frete/rotaSul.test.ts
@@ -0,0 +1,7 @@
+import { cotarFrete } from '@/frete/rotaSul';
+
+test('cota o frete para um CEP de São Paulo', async () => {
+  simularFetch({ valor: 24.9 });
+  const valor = await cotarFrete('01001-000', 2, clienteDeTeste);
+  expect(valor).toBe(24.9);
+});`,
      esperado: { veredito: 'pedir_ajustes', console_log: false, segredo: true, migracao_sem_nota: false, funcao_sem_teste: false, erro_sem_tratamento: true, texto_sem_t: false, todo_sem_dono: true, dado_pessoal_log: true },
    },
    {
      titulo: 'Nickname in the record',
      texto: `PR #327 · Apelido no cadastro
Descrição: adiciona o campo "apelido" ao cadastro do cliente.
Nota de migração: cria a coluna apelido (texto, opcional) em clientes; os cadastros antigos ficam sem apelido e o down desfaz.

--- a/migracoes/20261020_apelido_cliente.ts
+++ b/migracoes/20261020_apelido_cliente.ts
@@ -0,0 +1,3 @@
+export async function up(db: Banco) {
+  await db.schema.alterTable('clientes', (tabela) => tabela.string('apelido').nullable());
+}
--- a/src/cadastro/salvarApelido.ts
+++ b/src/cadastro/salvarApelido.ts
@@ -0,0 +1,10 @@
+export async function salvarApelido(id: string, apelido: string) {
+  try {
+    await api.atualizarCliente(id, { apelido: apelido.trim() });
+    logger.info('apelido salvo', { clienteId: id });
+  } catch (erro) {
+    logger.error('falha ao salvar apelido', { clienteId: id, erro });
+    throw erro;
+  }
+  // TODO(@marina, #412): limitar o apelido a 30 caracteres
+}
--- a/src/cadastro/salvarApelido.test.ts
+++ b/src/cadastro/salvarApelido.test.ts
@@ -0,0 +1,4 @@
+test('salva o apelido sem espaços nas pontas', async () => {
+  await salvarApelido('c-42', '  Nanda ');
+  expect(api.atualizarCliente).toHaveBeenCalledWith('c-42', { apelido: 'Nanda' });
+});
--- a/src/cadastro/FormCadastro.tsx
+++ b/src/cadastro/FormCadastro.tsx
@@ -22,3 +22,4 @@
       <Campo nome="email" rotulo={t('cadastro.email')} />
+      <Campo nome="apelido" rotulo={t('cadastro.apelido')} ajuda={t('cadastro.apelido_ajuda')} />`,
      esperado: { veredito: 'aprovar', console_log: false, segredo: false, migracao_sem_nota: false, funcao_sem_teste: false, erro_sem_tratamento: false, texto_sem_t: false, todo_sem_dono: false, dado_pessoal_log: false },
    },
    {
      titulo: 'Picking status',
      texto: `PR #331 · Status "em separação" nos pedidos
Descrição: mostra quando o pedido está sendo separado no estoque.

--- a/migracoes/20261021_status_separacao.ts
+++ b/migracoes/20261021_status_separacao.ts
@@ -0,0 +1,3 @@
+export async function up(db: Banco) {
+  await db.schema.alterTable('pedidos', (tabela) => tabela.string('status_separacao').defaultTo('pendente'));
+}
--- a/src/pedidos/atualizarSeparacao.ts
+++ b/src/pedidos/atualizarSeparacao.ts
@@ -0,0 +1,6 @@
+export async function atualizarSeparacao(pedidoId: string, status: string) {
+  try {
+    await api.atualizarPedido(pedidoId, { status_separacao: status });
+    logger.info('separação atualizada', { pedidoId, status });
+  } catch (erro) {}
+}
--- a/src/pedidos/atualizarSeparacao.test.ts
+++ b/src/pedidos/atualizarSeparacao.test.ts
@@ -0,0 +1,4 @@
+test('atualiza o status de separação', async () => {
+  await atualizarSeparacao('p-77', 'separando');
+  expect(api.atualizarPedido).toHaveBeenCalled();
+});
--- a/src/pedidos/StatusPedido.tsx
+++ b/src/pedidos/StatusPedido.tsx
@@ -8,2 +8,3 @@
   <Etiqueta texto={t('pedido.status.' + pedido.status)} />
+  <Etiqueta texto={t('pedido.separacao.' + pedido.status_separacao)} />`,
      esperado: { veredito: 'pedir_ajustes', console_log: false, segredo: false, migracao_sem_nota: true, funcao_sem_teste: false, erro_sem_tratamento: true, texto_sem_t: false, todo_sem_dono: false, dado_pessoal_log: false },
    },
  ],
};

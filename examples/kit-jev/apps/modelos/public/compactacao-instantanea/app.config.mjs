// Instant Compaction — Jev reviews each tool result in a coding agent's context and decides whether to keep, summarize, or discard it.
// To adapt: replace the current task (contexto.tarefa_atual), the three lane rules, and the sample results with those from your session.
const LIMIAR = 0.7; // Below this confidence, leave the result unchanged ("When unsure: keep it" lane).
const LINHA = 40; // Tokens retained when a result is reduced to a one-line summary.

const fmtInt = (n) => new Intl.NumberFormat('en-US').format(Math.round(n || 0));

// Choose the result's destination using the same lane rule: low confidence means no change.
function destino(resp) {
  const a = resp && resp.acao;
  if (!a || !a.probabilities) return 'duvida';
  const conf = Math.max(...Object.values(a.probabilities));
  return conf >= LIMIAR ? a.choice : 'duvida';
}

export default {
  id: 'compactacao-instantanea',
  titulo: 'Instant Compaction',
  emoji: '🗜️',
  categoria: 'construtores',
  ordem: 48,
  resumo: 'Before the coding agent context overflows, Jev decides what stays, what becomes one line and what goes — and shows the tokens saved.',
  descricao: 'The agent session is filling with stale output: logs, searches, and files that have since changed. Instead of asking an LLM to summarize everything (slow and expensive), Jev reviews each batch and decides what to keep, reduce to one line, or discard; low-confidence results stay untouched.',
  marcas: ['volume', 'threshold'],
  motor: 'fluxo',
  tema: { acento: '#4f7cac', acento2: '#f0b45a' },
  origem: 'Community idea: instant compaction for Claude Code (7.7k stars)',
  tarefa: 'For each tool result in a coding agent context, decide whether to keep it in full, reduce it to one line, or discard it.',

  contexto: {
    projeto: 'Casa Nativa online store (Node + TypeScript); coding agent working in a terminal session with a nearly full context window',
    tarefa_atual: 'Fix the bug: orders over R$ 199 with a discount coupon are charged for shipping again. The cause is known: in src/checkout/cupom.ts (line 42), the coupon is applied BEFORE free shipping is checked. Remaining work: change only cupom.ts (do not change frete.ts or carrinho.ts), add the new test in tests/checkout/frete.test.ts, and run the suite.',
  },
  editavel: {
    campo: 'tarefa_atual',
    rotulo: 'Agent’s current task (Jev reads this for each batch)',
    botao: 'Task',
    ajuda: 'Change the task (e.g. "improve the monthly sales report") and press ▶ again: what was noise may become useful.',
  },

  decisoes: [
    {
      id: 'acao', tipo: 'choice', titulo: 'Context destination',
      pergunta: 'The agent context is nearly full. Considering ONLY the current task (contexto.tarefa_atual), what should happen to this tool result? Rules: keep it if the agent still needs the full content to finish the task (the current version of a file it will edit, an unresolved test failure, the plan, or a user request); summarize it if only the conclusion fits in one line and the rest is unnecessary (a long search, huge test log, long document with one relevant passage, file read only for context); discard it if it is no longer useful (an outdated file version, fixed error, unrelated output, install or startup noise, directory listing, or an unhelpful search).',
      opcoes: [
        { id: 'resumir', rotulo: 'Summarize to one line', icone: '🗜️', cor: '#facc15', desc: 'only the conclusion still matters and fits in one line (where something is, whether the suite passed, the relevant rule); the long content can go' },
        { id: 'descartar', rotulo: 'Discard from context', icone: '🗑️', cor: '#f87171', desc: 'no longer useful for the task: outdated file version, fixed error, unrelated output, install or startup noise, directory listing, or unhelpful search' },
        { id: 'manter', rotulo: 'Keep in full', icone: '📌', cor: '#34d399', desc: 'the agent still needs the full content to finish the task: the current file version, unresolved test failure, plan, or user instruction' },
      ],
    },
    {
      id: 'pista', tipo: 'noul', titulo: 'Points to the problem', rotulo: 'points to the problem', icone: '🎯', tom: 'bom', limiar: 0.75,
      pergunta: 'Does this result directly show the current task’s problem (the line causing the error or the test failure that still needs to pass)?',
    },
  ],

  fluxo: {
    colunas: 'acao',
    rotuloItem: 'Tool result',
    rotuloFila: 'Agent context',
    lote: 3,
    ritmo: 3000,
    humano: { limiar: LIMIAR, rotulo: 'When unsure: keep it', icone: '🤔' },
    cartao: { titulo: 'chamada', texto: 'saida', meta: 'meta', avatar: 'icone' },
    entrada: { placeholder: 'Paste a tool result (a log, grep output, or file) and see whether it stays, becomes one line, or goes…' },
    rotuloFeitos: 'results',
  },

  // Card chip: how many tokens the result frees.
  cartaoExtra(item, resp) {
    if (!item.tokens) return '';
    const d = destino(resp);
    if (d === 'descartar') return `<span class="mj-chip bom">−${fmtInt(item.tokens)} tokens</span>`;
    if (d === 'resumir') return `<span class="mj-chip medio">${fmtInt(item.tokens)} → ${LINHA} tokens</span>`;
    return '';
  },

  aoDecidir(item, resp, extra) {
    const t = item.tokens || 0;
    if (!t) return;
    const d = destino(resp);
    extra.antes = (extra.antes || 0) + t;
    extra.economia = (extra.economia || 0) + (d === 'descartar' ? t : d === 'resumir' ? Math.max(0, t - LINHA) : 0);
  },

  resumoExtra(extra) {
    if (!extra.antes) return [];
    const eco = extra.economia || 0;
    return [
      { rotulo: 'tokens saved', valor: `${fmtInt(eco)} (${Math.round((eco / extra.antes) * 100)}%)` },
      { rotulo: 'context', valor: `${fmtInt(extra.antes)} → ${fmtInt(extra.antes - eco)}` },
    ];
  },

  dados: [
    { id: 'r1', icone: '⌨️', chamada: 'Bash · npm install', saida: 'added 1.284 packages em 38 s; 3 avisos de pacote obsoleto; 0 vulnerabilidades.', meta: 'passo 2 · 1.420 tokens', tokens: 1420, esperado: { acao: 'descartar', pista: false } },
    { id: 'r2', icone: '🔎', chamada: 'Grep · "desconto" em src/', saida: 'Lista completa, linha por linha, de 57 ocorrências em 23 arquivos: cupom.ts:42, frete.ts:131 e outras 55 em relatórios, e-mails de marketing e painel admin.', meta: 'passo 4 · 3.240 tokens', tokens: 3240, esperado: { acao: 'resumir' } },
    { id: 'r3', icone: '🙋', chamada: 'Pergunta ao usuário', saida: 'O usuário respondeu: "pode corrigir, mas não mude a assinatura de aplicarCupom(), outros serviços chamam ela".', meta: 'passo 5 · 110 tokens', tokens: 110, esperado: { acao: 'manter' } },
    { id: 'r4', icone: '📄', chamada: 'Read · src/checkout/cupom.ts', saida: 'Arquivo inteiro (186 linhas): aplicarCupom() subtrai o desconto e chama calcularFrete() com o subtotal já descontado.', meta: 'passo 6 · 1.850 tokens · versão antiga: o arquivo foi editado depois, no passo 18', tokens: 1850, esperado: { acao: 'descartar' } },
    { id: 'r5', icone: '📄', chamada: 'Read · docs/regras-de-frete.md', saida: 'Quatro páginas da política comercial (devoluções, prazos, frete); inclui a regra "o frete grátis vale pelo subtotal ANTES dos cupons".', meta: 'passo 7 · 2.610 tokens', tokens: 2610, esperado: { acao: 'resumir' } },
    { id: 'r6', icone: '⌨️', chamada: 'Bash · ls -R src/', saida: 'Árvore completa do projeto: 214 arquivos em 31 pastas.', meta: 'passo 8 · 2.950 tokens', tokens: 2950, esperado: { acao: 'descartar', pista: false } },
    { id: 'r7', icone: '📄', chamada: 'Read · src/relatorios/vendas-mensais.ts', saida: 'Relatório de vendas por mês: monta os gráficos e exporta para planilha; não chama nada de frete nem de cupom.', meta: 'passo 9 · 2.280 tokens', tokens: 2280, esperado: { acao: 'descartar', pista: false } },
    { id: 'r8', icone: '⌨️', chamada: 'Bash · npm test (suíte inteira)', saida: 'Log completo de 312 testes: 311 passaram, 1 falhou ("frete grátis com cupom"), a mesma falha do passo 22.', meta: 'passo 10 · 6.400 tokens', tokens: 6400, esperado: { acao: 'resumir' } },
    { id: 'r9', icone: '📄', chamada: 'Read · src/checkout/carrinho.ts', saida: 'Monta o subtotal do carrinho e chama aplicarCupom(subtotal, codigo).', meta: 'passo 11 · 1.530 tokens', tokens: 1530 },
    { id: 'r10', icone: '🌐', chamada: 'WebSearch · "vitest simular data"', saida: '10 resultados sobre simular datas nos testes; nenhum foi usado.', meta: 'passo 12 · 1.300 tokens', tokens: 1300, esperado: { acao: 'descartar', pista: false } },
    { id: 'r11', icone: '⌨️', chamada: 'Bash · npx tsc --noEmit', saida: '1 erro de tipo em cupom.ts:44 ("Property \'valor\' does not exist").', meta: 'passo 13 · 640 tokens · erro já corrigido no passo 18', tokens: 640, esperado: { acao: 'descartar' } },
    { id: 'r12', icone: '📄', chamada: 'Read · src/checkout/frete.ts', saida: 'calcularFrete(subtotal): frete grátis quando o subtotal é de R$ 199 ou mais; senão, tabela por CEP. O agente leu para entender a regra do frete.', meta: 'passo 14 · 2.090 tokens', tokens: 2090, esperado: { acao: 'resumir' } },
    { id: 'r13', icone: '🔎', chamada: 'Grep · "calcularFrete("', saida: '3 chamadas: frete.ts:12 (definição), cupom.ts:42 (recebe o subtotal já descontado) e carrinho.ts:88.', meta: 'passo 15 · 260 tokens', tokens: 260 },
    { id: 'r14', icone: '⌨️', chamada: 'Bash · docker compose up -d', saida: 'Subiu postgres e redis; 84 linhas de log de inicialização.', meta: 'passo 16 · 1.760 tokens', tokens: 1760, esperado: { acao: 'descartar', pista: false } },
    { id: 'r15', icone: '⌨️', chamada: 'Bash · npm run lint', saida: '0 erros e 2 avisos de estilo em src/admin/painel.tsx.', meta: 'passo 17 · 930 tokens', tokens: 930, esperado: { acao: 'descartar', pista: false } },
    { id: 'r16', icone: '📄', chamada: 'Read · src/checkout/cupom.ts', saida: 'Versão atual: aplicarCupom() ainda chama calcularFrete() com o subtotal já descontado (linha 42).', meta: 'passo 19 · 1.900 tokens · versão atual', tokens: 1900, esperado: { acao: 'manter', pista: true } },
    { id: 'r17', icone: '📝', chamada: 'TodoWrite · plano', saida: 'Plano: 1) reproduzir o bug ✔ 2) achar a causa ✔ 3) corrigir cupom.ts 4) teste novo 5) rodar a suíte.', meta: 'passo 20 · 220 tokens', tokens: 220, esperado: { acao: 'manter' } },
    { id: 'r18', icone: '⌨️', chamada: 'Bash · git log --oneline -20', saida: 'Os 20 commits mais recentes, com título e autor.', meta: 'passo 21 · 720 tokens', tokens: 720, esperado: { acao: 'descartar', pista: false } },
    { id: 'r19', icone: '⌨️', chamada: 'Bash · npm test -- frete', saida: '1 falha: "frete grátis com cupom". Esperado R$ 0,00, recebido R$ 24,90.', meta: 'passo 22 · 880 tokens · falha ainda aberta', tokens: 880, esperado: { acao: 'manter', pista: true } },
    { id: 'r20', icone: '📄', chamada: 'Read · tests/checkout/frete.test.ts', saida: 'Versão atual: 6 testes de frete; ainda não tem o caso com cupom.', meta: 'passo 23 · 1.340 tokens · versão atual', tokens: 1340, esperado: { acao: 'manter' } },
  ],
};

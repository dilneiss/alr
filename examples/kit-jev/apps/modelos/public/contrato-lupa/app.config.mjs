// Contrato com Lupa — cláusula por cláusula, o Jev separa o que pode seguir, o que merece atenção e o que vai para o advogado.
// Para adaptar: cole o SEU contrato em cláusulas (dados), diga quem assina (contexto) e ajuste os tipos de cláusula. O Jev sinaliza; quem opina é o advogado.
const LIMIAR = 0.7;

export default {
  id: 'contrato-lupa',
  titulo: "Contract Under a Magnifier",
  emoji: '🔍',
  categoria: 'juridico',
  ordem: 80,
  resumo: "Before you sign, Jev reads the contract clause by clause and sorts it: fine to proceed, needs a look, or take it to a lawyer.",
  descricao: "Each clause is reviewed on its own. Jev sorts it by subject (penalties, renewal, jurisdiction, exclusivity, or data) and by how much risk it creates for the client. Jev does not give legal advice: he flags clauses that a lawyer should review, and uncertain clauses go to the lawyer.",
  marcas: ["volume", "threshold"],
  motor: 'fluxo',
  tema: { acento: '#a16207', acento2: '#1d4ed8', modo: 'claro', fonte: 'serif' },
  origem: "caveat measured by the community: in LegalBench Jev was bad at interpreting, so here he just signals",

  contexto: {
    contrato: "Contract for the provision of digital marketing services between Agência Faro Digital Ltda. (SERVICE PROVIDER, headquartered in Manaus/AM) and Doceria Flor de Laranjeira ME (CLIENT, in Campinas/SP)",
    quem_le: "the owner of the candy shop, who will sign as CLIENT and wants to know what to take to the lawyer",
    limite: "Jev does not give a legal opinion: he only separates the clauses for reading",
  },

  decisoes: [
    {
      id: 'nivel', tipo: 'choice', titulo: "Review tier",
      pergunta: "For the candy shop signing as the CLIENT, which review tier should this clause go in? Do not give legal advice; only sort clauses for a lawyer to review.",
      opcoes: [
        { id: 'ok', rotulo: "Safe to proceed", icone: '✅', cor: '#15803d', tom: 'bom', desc: "common and balanced clause: purpose of social networks, clear monthly price in bill, annual adjustment by IPCA, late payment with 2% fine and 1% interest, compliance with LGPD with data deleted at the end, prior approval in 48 hours, mutual secrecy of 2 years, copyright of the arts and texts to the client after payment" },
        { id: 'atencao', rotulo: "Attention", icone: '🟡', cor: '#b45309', tom: 'medio', desc: "common, but worth noting or negotiating: term with automatic renewal for equal periods unless either party gives 30 days? notice, breach of contract with a bilateral fine of 10% of the annual value for both parties, notice period for non-renewal between 90 and 60 days by registered letter" },
        { id: 'advogado', rotulo: "Take it to the lawyer", icone: '🧑‍⚖️', cor: '#b91c1c', tom: 'ruim', desc: "poses a serious risk to the client or creates an abusive risk: termination with a fine of 100% of the missing monthly payments, service provider termination at any time without a 5-day fine, exclusivity for 24 months after the end without hiring a competitor, use of the customer list for partners without consent, extraordinary adjustment without limit by simple email, exemption from liability for damages and leaks, jurisdiction far from the client's headquarters" },
      ],
    },
    {
      id: 'tipo', tipo: 'choice', titulo: "Subject",
      pergunta: "What is the main subject of this clause?",
      opcoes: [
        { id: 'multa', rotulo: "Fine", icone: '💸', cor: '#b45309', desc: "late payment fine (2% and interest) or 10% fine for non-compliance with clause" },
        { id: 'renovacao_automatica', rotulo: "Automatic renewal", icone: '🔁', cor: '#7c3aed', desc: "validity period of 12 months and automatic renewal for equal periods unless 30 days notice or registered letter not to renew" },
        { id: 'foro', rotulo: "Jurisdiction", icone: '🏛️', cor: '#334155', desc: "election of jurisdiction for the client's headquarters to resolve legal disputes" },
        { id: 'exclusividade', rotulo: "Exclusivity", icone: '🔒', cor: '#be123c', desc: "prohibition on hiring another agency or digital marketing professional during and after the end" },
        { id: 'lgpd', rotulo: "Data (LGPD)", icone: '🛡️', cor: '#0f766e', desc: "use of the customer list with names, phones and emails or protection and compliance with LGPD with deleted data" },
        { id: 'reajuste', rotulo: "Readjustment", icone: '📈', cor: '#1d4ed8', desc: "annual adjustment based on the IPCA variation or extraordinary adjustment at any time without limit" },
        { id: 'rescisao', rotulo: "Termination", icone: '🚪', cor: '#9a3412', desc: "early termination and closure before the end paying a 100% fine or termination at any time without penalty with 5 days' notice" },
        { id: 'outro', rotulo: "Other", icone: '📄', cor: '#57534e', desc: "object of social media management with 12 publications, monthly fee paid by bank slip, approval of publication 48 hours in advance, copyright of arts and texts, secrecy for 2 years, exemption from liability for damages" },
      ],
    },
    {
      id: 'desequilibrada', tipo: 'noul', titulo: "One-sided", rotulo: "One-sided against the candy shop", icone: '⚖️', tom: 'ruim', limiar: 0.5,
      pergunta: "Does the clause give a right or an advantage only to the agency, without the same for the candy shop, or does it impose an obligation or a risk only for the candy shop?",
      criterios: {
        true: "abusive, unbalanced or dangerous clause: 100% fine for candy shop leaving before the end, agency being able to leave at any time without fine with 5 days' notice, extraordinary adjustment without limit via email, exclusivity for 24 months after the end, use of customer list without consent, exemption from liability for damage or leakage, jurisdiction far from the candy shop",
        false: "balanced, bilateral or standard clause: object of social networks, monthly amount in invoice, annual adjustment based on the official IPCA index, standard late fine of 2%, compliance with the LGPD, approval within 48 hours, bilateral fine for non-compliance of 10%, copyright of the artwork paid, secrecy of 2 years, contract valid for 12 months automatically renewed for equal periods"
      },
    },
  ],

  fluxo: {
    colunas: 'nivel',
    rotuloItem: "Clause",
    lote: 4,
    ritmo: 5000,
    humano: { limiar: LIMIAR, rotulo: "When in doubt, lawyer", icone: '❓' },
    cartao: { titulo: 'titulo', texto: 'texto', avatar: 'avatar' },
    entrada: { placeholder: "Paste a clause from your contract and see which review tier it goes in…", botao: "Read clause" },
    rotuloFeitos: "clauses",
  },

  aoDecidir(item, resp, extra) {
    const a = resp.nivel;
    if (a && (a.choice === 'advogado' || (a.probabilities?.[a.choice] ?? 0) < LIMIAR)) extra.advogado = (extra.advogado || 0) + 1;
    if (resp.desequilibrada && resp.desequilibrada.noul >= 0.5) extra.deseq = (extra.deseq || 0) + 1;
  },
  resumoExtra(extra, estado) {
    return [
      { rotulo: "for the lawyer to read", valor: `${extra.advogado || 0} of ${estado.feitos}` },
      { rotulo: "One-sided against the candy shop", valor: String(extra.deseq || 0) },
    ];
  },

  dados: [
    { id: 'c1', avatar: '📄', titulo: 'Cláusula 1ª — Objeto', texto: 'A CONTRATADA fará a gestão das redes sociais da CONTRATANTE (Instagram e Facebook), com 12 publicações por mês e um relatório mensal de resultados.', esperado: { nivel: 'ok', tipo: 'outro', desequilibrada: false } },
    { id: 'c2', avatar: '📄', titulo: 'Cláusula 2ª — Prazo', texto: 'Este contrato vale por 12 meses e será renovado automaticamente por iguais períodos, salvo aviso contrário de qualquer das partes com 30 dias de antecedência.', esperado: { nivel: 'atencao', tipo: 'renovacao_automatica', desequilibrada: false } },
    { id: 'c3', avatar: '📄', titulo: 'Cláusula 3ª — Preço', texto: 'A CONTRATANTE pagará R$ 2.800,00 por mês, por boleto, com vencimento todo dia 10.', esperado: { nivel: 'ok', tipo: 'outro', desequilibrada: false } },
    { id: 'c4', avatar: '📄', titulo: 'Cláusula 4ª — Reajuste', texto: 'O valor mensal será reajustado a cada 12 meses pela variação do IPCA.', esperado: { nivel: 'ok', tipo: 'reajuste', desequilibrada: false } },
    { id: 'c5', avatar: '📄', titulo: 'Cláusula 5ª — Reajuste extraordinário', texto: 'A CONTRATADA poderá reajustar o valor a qualquer momento, por simples aviso por e-mail, sem limite de percentual.', esperado: { nivel: 'advogado', tipo: 'reajuste', desequilibrada: true } },
    { id: 'c6', avatar: '📄', titulo: 'Cláusula 6ª — Atraso', texto: 'O atraso no pagamento gera multa de 2% e juros de 1% ao mês sobre o valor devido.', esperado: { nivel: 'ok', tipo: 'multa' } },
    { id: 'c7', avatar: '📄', titulo: 'Cláusula 7ª — Rescisão pela CONTRATANTE', texto: 'Se a CONTRATANTE encerrar o contrato antes do fim do prazo, pagará multa de 100% das mensalidades que faltarem.', esperado: { nivel: 'advogado', tipo: 'rescisao', desequilibrada: true } },
    { id: 'c8', avatar: '📄', titulo: 'Cláusula 8ª — Rescisão pela CONTRATADA', texto: 'A CONTRATADA poderá encerrar o contrato a qualquer tempo, sem multa, com aviso de 5 dias.', esperado: { nivel: 'advogado', tipo: 'rescisao', desequilibrada: true } },
    { id: 'c9', avatar: '📄', titulo: 'Cláusula 9ª — Exclusividade', texto: 'Durante o contrato e por 24 meses após o fim, a CONTRATANTE não poderá contratar outra agência ou profissional de marketing digital.', esperado: { nivel: 'advogado', tipo: 'exclusividade', desequilibrada: true } },
    { id: 'c10', avatar: '📄', titulo: 'Cláusula 10ª — Uso de dados', texto: 'A CONTRATADA poderá usar a lista de clientes da CONTRATANTE (nomes, telefones e e-mails) em campanhas próprias e de parceiros, sem pedir novo consentimento.', esperado: { nivel: 'advogado', tipo: 'lgpd', desequilibrada: true } },
    { id: 'c11', avatar: '📄', titulo: 'Cláusula 11ª — Proteção de dados', texto: 'As partes cumprirão a LGPD; os dados de clientes serão usados só para executar este contrato e apagados ao final.', esperado: { nivel: 'ok', tipo: 'lgpd', desequilibrada: false } },
    { id: 'c12', avatar: '📄', titulo: 'Cláusula 12ª — Foro', texto: 'Fica eleito o foro de Manaus/AM, sede da CONTRATADA, para resolver qualquer questão deste contrato, com renúncia a qualquer outro.', esperado: { nivel: ['atencao', 'advogado'], tipo: 'foro', desequilibrada: true } },
    { id: 'c13', avatar: '📄', titulo: 'Cláusula 13ª — Responsabilidade', texto: 'A CONTRATADA não responde por nenhum dano, inclusive vazamento de dados ou perda de seguidores, mesmo que causado por culpa dela.', esperado: { nivel: 'advogado', desequilibrada: true } },
    { id: 'c14', avatar: '📄', titulo: 'Cláusula 14ª — Aprovação', texto: 'Cada publicação será enviada à CONTRATANTE para aprovação com 48 horas de antecedência.', esperado: { nivel: 'ok', tipo: 'outro', desequilibrada: false } },
    { id: 'c15', avatar: '📄', titulo: 'Cláusula 15ª — Descumprimento', texto: 'A parte que descumprir qualquer cláusula pagará à outra multa de 10% do valor anual do contrato.', esperado: { nivel: 'atencao', tipo: 'multa', desequilibrada: false } },
    { id: 'c16', avatar: '📄', titulo: 'Cláusula 16ª — Direitos autorais', texto: 'As artes e os textos criados passam a ser da CONTRATANTE depois de pagos.', esperado: { nivel: 'ok', tipo: 'outro', desequilibrada: false } },
    { id: 'c17', avatar: '📄', titulo: 'Cláusula 17ª — Aviso de não renovação', texto: 'O aviso para não renovar só valerá se enviado por carta registrada entre 90 e 60 dias antes do fim do prazo.', esperado: { nivel: ['atencao', 'advogado'], tipo: 'renovacao_automatica' } },
    { id: 'c18', avatar: '📄', titulo: 'Cláusula 18ª — Sigilo', texto: 'As partes manterão em sigilo as informações trocadas, durante o contrato e por 2 anos depois.', esperado: { nivel: 'ok', tipo: 'outro', desequilibrada: false } },
  ],
};

// File Organizer — each file in Downloads goes to the right folder based on its name AND contents; junk is flagged.
// To adapt: replace the folders and provide each file's name, size, and a short content excerpt.
const ARQUIVOS = [
  { id: 'f1', nome: 'nf_servico_000482.pdf', tamanho: '182 KB', mb: 0.18, data: '14/10/2026', trecho: 'NFS-e nº 000482 · Tomador: Padaria Pão Dourado · ensaio fotográfico de produtos · R$ 1.800,00', esperado: { pasta: 'financeiro', pode_apagar: false } },
  { id: 'f2', nome: 'Contrato_casamento_Luana_e_Rafael_ASSINADO.pdf', tamanho: '1,2 MB', mb: 1.2, data: '02/09/2026', trecho: 'CONTRATO DE PRESTAÇÃO DE SERVIÇOS FOTOGRÁFICOS · Cláusula 4ª — entrega das fotos em até 30 dias após o evento…', esperado: { pasta: 'contratos', pode_apagar: false } },
  { id: 'f3', nome: 'IMG_20261003_142311.jpg', tamanho: '4,8 MB', mb: 4.8, data: '03/10/2026', trecho: 'foto: fachada da Doceria Carla com o letreiro novo, feita para o catálogo da loja', esperado: { pasta: 'projetos', pode_apagar: false } },
  { id: 'f4', nome: 'IMG_8812.HEIC', tamanho: '3,1 MB', mb: 3.1, data: '22/08/2026', trecho: 'foto: aniversário de 80 anos da vó Teresa, a família reunida em volta da mesa', esperado: { pasta: 'fotos', pode_apagar: false } },
  { id: 'f5', nome: 'Setup_EditorPro_v3.2.dmg', tamanho: '1,4 GB', mb: 1430, data: '10/06/2026', trecho: 'instalador do programa de edição de fotos (o programa já está instalado no computador)', esperado: { pasta: 'lixo', pode_apagar: true } },
  { id: 'f6', nome: 'RG_frente_verso.pdf', tamanho: '640 KB', mb: 0.64, data: '15/01/2026', trecho: 'REGISTRO GERAL · Nome: Marina Couto · Data de expedição: 03/02/2015', esperado: { pasta: 'documentos_pessoais', pode_apagar: false } },
  { id: 'f7', nome: 'Aula 3 - Iluminação de estúdio (anotações).docx', tamanho: '96 KB', mb: 0.1, data: '18/09/2026', trecho: 'Curso de fotografia de produto · luz principal a 45 graus, rebatedor do lado oposto, fundo infinito…', esperado: { pasta: 'estudos', pode_apagar: false } },
  { id: 'f8', nome: 'extrato_setembro_2026.pdf', tamanho: '210 KB', mb: 0.21, data: '01/10/2026', trecho: 'Extrato de conta corrente · saldo anterior R$ 8.210,00 · PIX RECEBIDO PADARIA PAO DOURADO 1.800,00…', esperado: { pasta: 'financeiro', pode_apagar: false } },
  { id: 'f9', nome: 'Contrato_casamento_Luana_e_Rafael_ASSINADO (1).pdf', tamanho: '1,2 MB', mb: 1.2, data: '02/09/2026', trecho: 'cópia idêntica do contrato assinado, baixada de novo', esperado: { pasta: 'lixo', pode_apagar: true } },
  { id: 'f10', nome: 'Proposta_Café_Serra_Alta_v4_FINAL.pdf', tamanho: '2,3 MB', mb: 2.3, data: '11/10/2026', trecho: 'Proposta para o Café Serra Alta: ensaio de 40 produtos para a loja virtual · prazo de 15 dias · R$ 4.800,00', esperado: { pasta: 'projetos', pode_apagar: false } },
  { id: 'f11', nome: 'CNH_digital.pdf', tamanho: '300 KB', mb: 0.3, data: '20/03/2026', trecho: 'CARTEIRA NACIONAL DE HABILITAÇÃO · MARINA COUTO · validade 2031', esperado: { pasta: 'documentos_pessoais', pode_apagar: false } },
  { id: 'f12', nome: 'boleto_DAS_set2026.pdf', tamanho: '90 KB', mb: 0.09, data: '14/10/2026', trecho: 'Documento de Arrecadação do Simples Nacional · vencimento 20/10/2026 · R$ 76,60', esperado: { pasta: 'financeiro', pode_apagar: false } },
  { id: 'f13', nome: 'Ebook - 50 poses para retrato.pdf', tamanho: '18 MB', mb: 18, data: '05/05/2026', trecho: 'material de estudo sobre poses e direção de modelo em ensaios de retrato', esperado: { pasta: 'estudos', pode_apagar: false } },
  { id: 'f14', nome: 'briefing_EcoPack_catalogo2027.docx', tamanho: '120 KB', mb: 0.12, data: '16/10/2026', trecho: 'Briefing: 60 embalagens em fundo branco, entrega das fotos tratadas até 30/11', esperado: { pasta: 'projetos', pode_apagar: false } },
  { id: 'f15', nome: 'IMG_7710.jpg', tamanho: '5,2 MB', mb: 5.2, data: '12/01/2026', trecho: 'foto: pôr do sol na praia de Ubatuba, nas férias de janeiro', esperado: { pasta: 'fotos', pode_apagar: false } },
  { id: 'f16', nome: 'download (3).crdownload', tamanho: '0 KB', mb: 0, data: '19/10/2026', trecho: 'download incompleto, arquivo vazio', esperado: { pasta: 'lixo', pode_apagar: true } },
  { id: 'f17', nome: 'Distrato_aluguel_estudio_antigo.pdf', tamanho: '410 KB', mb: 0.41, data: '30/06/2026', trecho: 'DISTRATO · as partes encerram o contrato de locação da sala 12 a partir de 01/07/2026…', esperado: { pasta: 'contratos', pode_apagar: false } },
  { id: 'f18', nome: 'Black Friday Lentes - 70% OFF.html', tamanho: '2,1 MB', mb: 2.1, data: '15/10/2026', trecho: 'página de propaganda de uma loja de lentes, salva sem querer', esperado: { pasta: 'lixo', pode_apagar: true } },
  { id: 'f19', nome: 'recibo_aluguel_estudio_out2026.pdf', tamanho: '150 KB', mb: 0.15, data: '05/10/2026', trecho: 'Recebi de Marina Couto a quantia de R$ 1.500,00 referente ao aluguel do estúdio em outubro/2026', esperado: { pasta: 'financeiro', pode_apagar: false } },
  { id: 'f20', nome: 'Documento sem título.docx', tamanho: '14 KB', mb: 0.01, data: '17/10/2026', trecho: 'lista: comprar fita crepe, ligar para a Luana, pagar o DAS, renovar a CNH, estudar luz de recorte', esperado: { pode_apagar: false } },
];

const ICONE = { pdf: '📄', jpg: '🖼️', heic: '🖼️', png: '🖼️', dmg: '📦', docx: '📝', html: '🌐', crdownload: '⏳' };
const tamanho = (mb) => (mb >= 1024 ? `${(mb / 1024).toFixed(1).replace('.', ',')} GB` : `${Math.round(mb)} MB`);

export default {
  id: 'organizador-arquivos',
  titulo: 'File Organizer',
  emoji: '🗂️',
  categoria: 'dados',
  ordem: 44,
  resumo: 'Every file in the Downloads folder goes to the right folder by what it IS, not by its extension, and junk is marked for deletion.',
  descricao: 'Two .jpg photos can belong in different places: a storefront photo taken for a client goes to Projects, while a family birthday photo goes to Personal Photos. Jev reads each file name and excerpt, chooses a folder from a fixed list, and flags items that can go to the trash. Uncertain items wait for your decision.',
  marcas: ['volume', 'closed set'],
  motor: 'fluxo',
  tema: { acento: '#e8b10c', acento2: '#60a5fa' },

  contexto: {
    pessoa: 'Marina Couto, freelance photographer (Studio Couto, fictional)',
    pasta: 'Downloads folder with two years of mixed work and personal files',
  },

  decisoes: [
    {
      id: 'pasta', tipo: 'choice', titulo: 'Folder',
      pergunta: 'Which folder should contain this file? Read its name and content excerpt, not just its extension. Rules: contract, amendment, or termination agreement → contracts, even for a client; work photo taken for a client → projects; personal or family photo → personal photos; client proposal, brief, or schedule → projects; invoice, bill, statement, receipt, or tax document → finance; previously used installer, duplicate copy “(1)”, incomplete download, or advertisement → trash.',
      opcoes: [
        { id: 'financeiro', rotulo: 'Finance', icone: '💰', cor: '#10b981', desc: 'invoice, bill, bank statement, receipt, proof of payment, tax form' },
        { id: 'contratos', rotulo: 'Contracts', icone: '📜', cor: '#a78bfa', desc: 'contract, amendment, termination agreement, signed form' },
        { id: 'projetos', rotulo: 'Client projects', icone: '🛠️', cor: '#f59e0b', desc: 'brief, proposal, client quote, schedule, photos and files from client work (signed contracts go in Contracts)' },
        { id: 'documentos_pessoais', rotulo: 'Personal documents', icone: '🪪', cor: '#60a5fa', desc: 'identity card, driver’s license, tax ID, passport, certificate, proof of address' },
        { id: 'fotos', rotulo: 'Personal photos', icone: '🖼️', cor: '#f472b6', desc: 'family, travel, party, friends, and pet photos' },
        { id: 'estudos', rotulo: 'Study materials', icone: '📚', cor: '#22d3ee', desc: 'workbook, class notes, course notes, e-book, learning article' },
        { id: 'lixo', rotulo: 'Trash', icone: '🗑️', cor: '#64748b', desc: 'used installer, duplicate copy named “(1)”, incomplete download, temporary file, advertisement' },
      ],
    },
    {
      id: 'pode_apagar', tipo: 'noul', titulo: 'Safe to delete', rotulo: 'safe to delete', icone: '🗑️', tom: 'ruim', limiar: 0.6,
      pergunta: 'Can this file go to the trash without losing anything? Yes for a used installer, a duplicate copy of an existing file (name includes “(1)”; even a duplicate contract is safe because the original remains), incomplete download, temporary file, or advertisement. No for original documents, contracts, invoices, client work, or personal photos.',
    },
  ],

  fluxo: {
    colunas: 'pasta',
    rotuloItem: 'File',
    lote: 4,
    ritmo: 5500,
    humano: { limiar: 0.7, rotulo: 'You decide', icone: '🙋' },
    cartao: { titulo: 'nome', subtitulo: 'tamanho', texto: 'trecho', meta: 'data', avatar: 'avatar' },
    entrada: { placeholder: 'Enter a file name and what it contains (e.g. “scan001.pdf — school bill”) to see its folder…', botao: 'Organize' },
    rotuloFeitos: 'files',
  },

  // Input to Jev: file name, size, date, and a content excerpt.
  textoItem: (f) => `Arquivo "${f.nome}" (${f.tamanho}, de ${f.data}) — conteúdo: ${f.trecho}`,

  // Code-calculated totals: space freed by trash items and folders in use.
  aoDecidir(item, resp, extra) {
    const p = resp.pasta && resp.pasta.choice;
    if (p) (extra.pastas ||= {})[p] = true;
    if (typeof item.mb === 'number' && resp.pode_apagar && resp.pode_apagar.noul >= 0.6) { extra.mb = (extra.mb || 0) + item.mb; extra.apagar = (extra.apagar || 0) + 1; }
  },
  resumoExtra: (extra) => [
    { rotulo: 'moved to trash', valor: `${extra.apagar || 0} files` },
    { rotulo: 'space freed', valor: tamanho(extra.mb || 0) },
    { rotulo: 'folders used', valor: String(Object.keys(extra.pastas || {}).length) },
  ],

  dados: ARQUIVOS.map((f) => ({ ...f, avatar: ICONE[f.nome.split('.').pop().toLowerCase()] || '📄' })),
};

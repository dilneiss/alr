// Classificador de Catálogo — cada título bagunçado de produto vai para a categoria certa da loja, com o público e o aviso de título ruim.
// Para adaptar: troque as opções de "categoria" pelas categorias da sua loja (até 7), as regras na pergunta e cole os títulos do seu fornecedor em "dados".
const CATEGORIAS = [
  { id: 'casa_cozinha', rotulo: 'Home and kitchen', icone: '🍳', cor: '#f59e0b', desc: 'cookware, utensils, bedding, tableware, bath items, organization, and decor' },
  { id: 'eletronicos', rotulo: 'Electronics', icone: '🎧', cor: '#60a5fa', desc: 'headphones, chargers, cables, speakers, smartwatches, phone and computer accessories' },
  { id: 'moda', rotulo: 'Fashion', icone: '👗', cor: '#f472b6', desc: 'clothing, shoes, bags, and wearable accessories, including sportswear, children’s and baby items' },
  { id: 'beleza', rotulo: 'Beauty', icone: '💄', cor: '#e879f9', desc: 'makeup, skincare, fragrance, hair care, shaving, and personal-care devices such as dryers and flat irons' },
  { id: 'esporte', rotulo: 'Sports and outdoors', icone: '🏋️', cor: '#34d399', desc: 'gym, yoga, cycling, hiking, and camping equipment, excluding clothing and shoes' },
  { id: 'pet', rotulo: 'Pet', icone: '🐾', cor: '#fb923c', desc: 'tudo para cães, gatos e outros animais: ração, coleira, cama, arranhador, brinquedo de pet' },
  { id: 'outro', rotulo: 'Other', icone: '❓', cor: '#94a3b8', desc: 'another product type (tools, stationery, school supplies, automotive) or a title with no clue about the item (e.g. "new item batch 45")' },
];
const LIMIAR_REVISAO = 0.7;

export default {
  id: 'classificador-catalogo',
  titulo: 'Catalog Classifier',
  emoji: '🏷️',
  categoria: 'vendas',
  ordem: 28,
  resumo: 'The supplier spreadsheet arrives a mess and every product lands in the right category, with an audience and a warning about a bad title.',
  descricao: 'Jev reads each product title exactly as it came from the supplier and chooses the store category, intended audience, and whether the title needs rewriting before it goes to the marketplace. Thousands of items per minute, always assigned to an existing category; uncertain cases go to review instead of landing in the wrong category.',
  marcas: ['volume', 'closed list', 'threshold'],
  motor: 'fluxo',
  tema: { acento: '#65a30d', acento2: '#2dd4bf' },

  contexto: {
    loja: 'Bazar Estrela — a variety store that sells on its own website and on marketplaces',
    tarefa: 'process the supplier’s new spreadsheet: every product needs a category, an audience, and a clean title',
  },

  decisoes: [
    {
      id: 'categoria', tipo: 'choice', titulo: 'Categoria',
      pergunta: 'Which store category should this product be assigned to? Rules: clothing and shoes, including sportswear and children’s items → fashion; electronic devices, including sports devices such as smartwatches and headphones → electronics; personal-care devices such as hair dryers, shavers, and flat irons → beauty; exercise, hiking, or camping equipment → sports and outdoors; anything for animals → pet; tools, stationery, school supplies, automotive items, or a title with no clue about the product → other. A messy title (uppercase or abbreviations) does not change the category.',
      opcoes: CATEGORIAS,
    },
    {
      id: 'publico', tipo: 'choice', titulo: 'Audience',
      pergunta: 'Who is this product for? Rules: if the title names a gender in English or Portuguese ("women’s", "women", "feminino", "fem", "men’s", "men", "masculino", "masc", "Father’s Day", "Dia dos Pais") → that audience; a child or baby → children; if the title gives no gender or age (home, electronics, pet, sports equipment) → everyone.',
      opcoes: [
        { id: 'todos', rotulo: 'Everyone', icone: '🧑‍🤝‍🧑', tom: 'info', desc: 'no gender or age specified: for anyone or the whole household' },
        { id: 'feminino', rotulo: 'Women', icone: '👩', tom: 'acento', desc: 'product for women' },
        { id: 'masculino', rotulo: 'Men', icone: '👨', tom: 'acento', desc: 'product for men' },
        { id: 'infantil', rotulo: 'Children', icone: '🧒', tom: 'acento', desc: 'product for children or babies' },
      ],
    },
    {
      id: 'titulo_ruim', tipo: 'noul', titulo: 'Poor title', rotulo: 'rewrite title', icone: '✏️', tom: 'ruim', alerta: true,
      pergunta: 'Does this title need to be rewritten before it goes to the marketplace? Answer yes if it is ALL UPPERCASE or all lowercase; contains promotional wording such as the Portuguese fixture terms "promoção", "barato", "envio imediato", or "original", or "!!!"; uses abbreviations such as the Portuguese "c/", "p/", "pç", "fem", or "masc"; or does not clearly say what the product is.',
    },
  ],

  fluxo: {
    colunas: 'categoria',
    rotuloItem: 'Product title',
    lote: 4,
    ritmo: 3600,
    humano: { limiar: LIMIAR_REVISAO, rotulo: 'Review category', icone: '🙋' },
    cartao: { titulo: 'titulo', subtitulo: 'fornecedor', meta: 'sku', valor: 'preco' },
    avatar: '📦',
    entrada: { placeholder: 'Paste a product title exactly as it came from the supplier…', botao: 'Classify' },
    rotuloFeitos: 'products',
    rotuloFila: 'Supplier spreadsheet',
  },
  textoItem: (p) => p.titulo,

  aoDecidir(item, resp, extra) {
    extra.ruins = (extra.ruins || 0) + (resp.titulo_ruim && resp.titulo_ruim.noul >= 0.5 ? 1 : 0);
    extra.total = (extra.total || 0) + 1;
    const c = resp.categoria;
    if (c && (c.probabilities[c.choice] || 0) < LIMIAR_REVISAO) extra.revisar = (extra.revisar || 0) + 1;
  },
  resumoExtra(extra) {
    if (!extra.total) return [];
    return [
      { rotulo: 'titles to rewrite', valor: `${extra.ruins || 0} of ${extra.total}` },
      { rotulo: 'categories to review', valor: String(extra.revisar || 0) },
    ];
  },

  dados: [
    { id: 'p1', titulo: 'KIT 3 PANELAS ANTIADERENTE INDUÇÃO C/ TAMPA VIDRO 20/24/28CM PROMOÇÃO!!!', fornecedor: 'Distribuidora Norte Sul', sku: 'NS-4410', preco: 189.9, esperado: { categoria: 'casa_cozinha', publico: 'todos', titulo_ruim: true } },
    { id: 'p2', titulo: 'Fone de Ouvido Bluetooth sem Fio com Estojo Carregador, Bateria de 30 h, Preto', fornecedor: 'Imporlar Eletrônicos', sku: 'IM-0921', preco: 89.9, esperado: { categoria: 'eletronicos', publico: 'todos', titulo_ruim: false } },
    { id: 'p3', titulo: 'tenis masc corrida amortecedor ar n 39 ao 44 envio imediato', fornecedor: 'Calçados Passo Firme', sku: 'PF-3302', preco: 159.9, esperado: { categoria: 'moda', publico: 'masculino', titulo_ruim: true } },
    { id: 'p4', titulo: 'Camiseta Infantil de Algodão Estampa Dinossauro, 4 a 10 Anos', fornecedor: 'Malharia Arco-Íris', sku: 'MA-1187', preco: 39.9, esperado: { categoria: 'moda', publico: 'infantil', titulo_ruim: false } },
    { id: 'p5', titulo: 'Coleira Peitoral Ajustável para Cães de Pequeno Porte, Azul', fornecedor: 'PetMundo Atacado', sku: 'PM-0045', preco: 34.9, esperado: { categoria: 'pet', publico: 'todos', titulo_ruim: false } },
    { id: 'p6', titulo: 'Sérum Facial Vitamina C 30 ml para Pele Oleosa e Mista', fornecedor: 'Cosméticos Lumi', sku: 'CL-7720', preco: 64.9, esperado: { categoria: 'beleza', publico: ['todos', 'feminino'], titulo_ruim: false } },
    { id: 'p7', titulo: 'Smartwatch Fitness com Monitor Cardíaco, à Prova d’Água, Android e iOS', fornecedor: 'Imporlar Eletrônicos', sku: 'IM-1350', preco: 219.0, esperado: { categoria: 'eletronicos', publico: 'todos', titulo_ruim: false } },
    { id: 'p8', titulo: 'HALTER EMBORRACHADO 5KG PAR ACADEMIA EM CASA SUPER BARATO', fornecedor: 'Fit Atacado', sku: 'FA-0508', preco: 119.9, esperado: { categoria: 'esporte', publico: 'todos', titulo_ruim: true } },
    { id: 'p9', titulo: 'Vestido Midi Feminino Floral com Manga Bufante, Tamanhos P ao GG', fornecedor: 'Ateliê Flor de Lis', sku: 'FL-2231', preco: 129.9, esperado: { categoria: 'moda', publico: 'feminino', titulo_ruim: false } },
    { id: 'p10', titulo: 'Kit Barbear com Navalha, Pincel e Espuma — Presente Dia dos Pais', fornecedor: 'Cosméticos Lumi', sku: 'CL-8104', preco: 79.9, esperado: { categoria: 'beleza', publico: 'masculino', titulo_ruim: false } },
    { id: 'p11', titulo: 'Arranhador p/ Gato c/ Toca e Bolinha 3 andares', fornecedor: 'PetMundo Atacado', sku: 'PM-0312', preco: 149.9, esperado: { categoria: 'pet', publico: 'todos', titulo_ruim: true } },
    { id: 'p12', titulo: 'jogo de cama casal 4 pç 180 fios microfibra cinza', fornecedor: 'Têxtil Bom Sono', sku: 'BS-0670', preco: 99.9, esperado: { categoria: 'casa_cozinha', publico: 'todos', titulo_ruim: true } },
    { id: 'p13', titulo: 'Mochila Escolar Infantil Unicórnio com Rodinhas', fornecedor: 'Papelaria Central', sku: 'PC-5501', preco: 169.9, esperado: { categoria: ['moda', 'outro'], publico: 'infantil', titulo_ruim: false } },
    { id: 'p14', titulo: 'Carregador Turbo USB-C 20 W, Compatível com Android e iOS', fornecedor: 'Imporlar Eletrônicos', sku: 'IM-0230', preco: 59.9, esperado: { categoria: 'eletronicos', publico: 'todos', titulo_ruim: false } },
    { id: 'p15', titulo: 'Tapete de Ioga e Pilates 6 mm Antiderrapante com Alça', fornecedor: 'Fit Atacado', sku: 'FA-1120', preco: 74.9, esperado: { categoria: 'esporte', publico: 'todos', titulo_ruim: false } },
    { id: 'p16', titulo: 'Furadeira de Impacto 650 W 220 V com Maleta e 13 Brocas', fornecedor: 'Ferragens Aliança', sku: 'FE-0098', preco: 249.9, esperado: { categoria: 'outro', publico: 'todos', titulo_ruim: false } },
    { id: 'p17', titulo: 'BOLSA FEM COURO LEGITIMO TRANSVERSAL PEQ ORIGINAL BARATISSIMA', fornecedor: 'Ateliê Flor de Lis', sku: 'FL-0919', preco: 139.9, esperado: { categoria: 'moda', publico: 'feminino', titulo_ruim: true } },
    { id: 'p18', titulo: 'Garrafa Térmica Inox 1 Litro para Academia e Trilha', fornecedor: 'Fit Atacado', sku: 'FA-0777', preco: 69.9, esperado: { categoria: ['esporte', 'casa_cozinha'], publico: 'todos', titulo_ruim: false } },
    { id: 'p19', titulo: 'Ração Premium para Gatos Adultos Castrados, Sabor Frango, 3 kg', fornecedor: 'PetMundo Atacado', sku: 'PM-1001', preco: 84.9, esperado: { categoria: 'pet', publico: 'todos', titulo_ruim: false } },
    { id: 'p20', titulo: 'xxx ITEM NOVO LOTE 45 VER FOTO', fornecedor: 'Distribuidora Norte Sul', sku: 'NS-9999', preco: 25.0, esperado: { categoria: 'outro', titulo_ruim: true } },
    { id: 'p21', titulo: 'Secador de Cabelo 2000 W com Íons, Bivolt, Rosa', fornecedor: 'Imporlar Eletrônicos', sku: 'IM-2002', preco: 179.9, esperado: { categoria: 'beleza', publico: ['feminino', 'todos'], titulo_ruim: false } },
    { id: 'p22', titulo: 'Body Bebê Manga Longa, Kit com 5 Peças de Algodão, RN a 9 Meses', fornecedor: 'Malharia Arco-Íris', sku: 'MA-0503', preco: 89.9, esperado: { categoria: 'moda', publico: 'infantil', titulo_ruim: false } },
  ],
};

// Same Product? — before comparing the price with the competitor, Jev checks whether both listings sell the SAME product, in the same variation.
// To adapt: put your listings (side 'a') and the competitor ones (side 'b'), and the candidate pairs your code finds by name similarity.
export default {
  id: 'mesmo-produto',
  titulo: 'Same Product?',
  emoji: '⚖️',
  categoria: 'vendas',
  ordem: 29,
  resumo: 'It checks whether the competitor listing is the same product before comparing prices: it catches 110 V versus 220 V, 128 versus 256 GB, color and bundle.',
  descricao: 'Comparing the price of different products leads to cutting prices for nothing. For every candidate pair, Jev decides whether it is the same product in the same variation and what the difference is. Only pairs above 70% certainty enter the price comparison (green row); if a data point is missing, such as the voltage, certainty drops and the pair stays out.',
  marcas: ['volume', 'threshold', 'closed list'],
  motor: 'pares',
  tema: { acento: '#7c3aed', acento2: '#22d3ee' },

  contexto: {
    tarefa: 'monitor the competitor price: only compare the price when both listings sell the same product in the same variation',
    lojas: 'A = our store (Casa Maré); B = competitor (MegaShop)',
  },

  decisoes: [
    {
      id: 'mesmo', tipo: 'noul', titulo: 'Same product', limiar: 0.7,
      pergunta: 'Do listings A and B sell EXACTLY the same product, in the same variation (same model, color, voltage, capacity and quantity)? A difference in spelling, word order or abbreviation does not count. If the color changes, the voltage (110 V × 220 V), the capacity (128 GB × 256 GB), the model (e.g. "Pro"), kit × single piece, or if one is an accessory of the other, answer no.',
    },
    {
      id: 'diferenca', tipo: 'choice', titulo: 'Main difference',
      pergunta: 'What is the main difference between the product in listing A and the one in listing B? Rules: 110 V × 220 V or dual voltage → voltage; different GB, liters or ml → capacity; different color → color; different version or model ("Pro", "Max", another generation) → model; kit or set × single piece → kit × unit; one is an accessory of the other, or they have a different function → another product; only the spelling changes → none.',
      opcoes: [
        { id: 'voltagem', rotulo: 'voltage', icone: '⚡', tom: 'ruim', desc: 'different voltage: 110 V × 220 V, or dual voltage × a single voltage' },
        { id: 'capacidade', rotulo: 'capacity', icone: '💾', tom: 'ruim', desc: 'different capacity: 128 GB × 256 GB, 3 L × 2 L' },
        { id: 'cor', rotulo: 'color', icone: '🎨', tom: 'ruim', desc: 'same model in another color: white × black' },
        { id: 'modelo', rotulo: 'model', icone: '🔖', tom: 'ruim', desc: 'another model or version: Pro, Max, Lite, another generation' },
        { id: 'kit_vs_unidade', rotulo: 'kit × unit', icone: '📦', tom: 'ruim', desc: 'one is a kit or set with several pieces and the other is a single piece' },
        { id: 'outro_produto', rotulo: 'another product', icone: '🔀', tom: 'ruim', desc: 'one is an accessory of the other (case, sleeve, replacement part) or they have a different function' },
        { id: 'nenhuma', rotulo: 'no difference', icone: '✅', tom: 'bom', desc: 'same product and same variation: only the spelling, the word order or the abbreviation changes' },
      ],
    },
  ],

  pares: {
    decisao: 'mesmo',
    limiar: 0.7,
    lote: 1,
    ritmo: 1900,
    rotuloA: 'Listing A (our store)',
    rotuloB: 'Listing B (competitor)',
    rotuloSim: 'same product',
    rotuloNao: 'different products',
    rotuloSimCurto: 'compare price',
    rotuloNaoCurto: 'do not compare',
    tituloPlacar: 'Pairs checked',
    tituloLista: 'Pairs evaluated (compare price only above 70%)',
    cartao: { titulo: 'listing', subtitulo: 'price', texto: 'details' },
  },
  textoItem: (p) => `${p.anuncio} — ${p.ficha}`,

  dados: [
    { id: 'a1', lado: 'a', anuncio: 'Liquidificador Vortex Turbo Power 900 W, 3 L, Preto', ficha: 'Voltagem: 110 V · jarra de acrílico · 12 velocidades', preco: 'R$ 189,90' },
    { id: 'a2', lado: 'a', anuncio: 'Smartphone Nebula X5 128 GB, 6 GB de RAM, Azul', ficha: 'Tela de 6,5" · câmera de 50 MP · dois chips', preco: 'R$ 1.499,00' },
    { id: 'a3', lado: 'a', anuncio: 'Air Fryer Fritamax Digital 4,2 L', ficha: 'Voltagem: 220 V · cesto antiaderente · timer de 60 min', preco: 'R$ 399,90' },
    { id: 'a4', lado: 'a', anuncio: 'Fone Bluetooth Sonora Buds 2, Branco', ficha: 'Bateria de 30 h · estojo carregador · Bluetooth 5.3', preco: 'R$ 249,90' },
    { id: 'a5', lado: 'a', anuncio: 'Kit 3 Panelas Antiaderentes Culinária Leve 20, 24 e 28 cm', ficha: '3 panelas com tampa de vidro · servem em fogão de indução', preco: 'R$ 279,90' },
    { id: 'a6', lado: 'a', anuncio: 'Cafeteira Elétrica Aroma Plus 30 Xícaras, Inox', ficha: 'Voltagem: 110 V · jarra de vidro · corta-pingos', preco: 'R$ 159,90' },
    { id: 'b1', lado: 'b', anuncio: 'Liquidificador Vortex Turbo Power 900W 3 Litros Preto', ficha: 'Voltagem: 220 V · 12 velocidades', preco: 'R$ 174,90' },
    { id: 'b2', lado: 'b', anuncio: 'liquidif. vortex turbopower 900w 3lts preto', ficha: '110v · jarra acrilico · 12 vel.', preco: 'R$ 182,00' },
    { id: 'b3', lado: 'b', anuncio: 'Celular Nebula X5 6GB RAM 256GB Azul', ficha: 'Tela 6,5" · dual chip · câmera 50MP', preco: 'R$ 1.699,00' },
    { id: 'b4', lado: 'b', anuncio: 'Smartphone Nebula X5 Pro 128GB Azul', ficha: 'Tela 6,7" · câmera 108MP · dual chip', preco: 'R$ 1.899,00' },
    { id: 'b5', lado: 'b', anuncio: 'Fritadeira Elétrica Sem Óleo Fritamax Digital 4.2L', ficha: '220v · cesto antiaderente · timer', preco: 'R$ 369,90' },
    { id: 'b6', lado: 'b', anuncio: 'Sonora Buds 2 Fone de Ouvido sem Fio — Preto', ficha: 'Bateria 30h · Bluetooth 5.3 · estojo carregador', preco: 'R$ 229,90' },
    { id: 'b7', lado: 'b', anuncio: 'Estojo de Silicone para Sonora Buds 2, Branco', ficha: 'Capa protetora com mosquetão · não acompanha o fone', preco: 'R$ 39,90' },
    { id: 'b8', lado: 'b', anuncio: 'Panela Antiaderente Culinária Leve 24 cm com Tampa', ficha: '1 peça · tampa de vidro · indução', preco: 'R$ 109,90' },
    { id: 'b9', lado: 'b', anuncio: 'Jogo de Panelas Culinária Leve Antiaderente 3 Peças (20/24/28 cm)', ficha: 'Tampas de vidro · indução', preco: 'R$ 264,90' },
    { id: 'b10', lado: 'b', anuncio: 'Cafeteira Aroma Plus Inox 30 Cafés', ficha: 'jarra de vidro · corta pingo', preco: 'R$ 149,90' },
  ],

  // candidate pairs (your code finds them by similar name); the 3rd element is the expectation, used in the test
  paresDemo: [
    ['a1', 'b1', { mesmo: false, diferenca: 'voltagem' }],
    ['a1', 'b2', { mesmo: true, diferenca: 'nenhuma' }],
    ['a2', 'b3', { mesmo: false, diferenca: 'capacidade' }],
    ['a3', 'b5', { mesmo: true, diferenca: 'nenhuma' }],
    ['a2', 'b4', { mesmo: false, diferenca: 'modelo' }],
    ['a4', 'b6', { mesmo: false, diferenca: 'cor' }],
    ['a4', 'b7', { mesmo: false, diferenca: 'outro_produto' }],
    ['a5', 'b9', { mesmo: true, diferenca: 'nenhuma' }],
    ['a5', 'b8', { mesmo: false, diferenca: 'kit_vs_unidade' }],
    ['a6', 'b10', { diferenca: ['nenhuma', 'voltagem'] }],   // B does not state the voltage: when in doubt, do not compare
  ],
};

// WhatsApp Waiter — it takes the pizza order in conversation: Jev understands flavour, size, drink and note; the code counts and adds up.
// To adapt: replace the menu below (flavours, prices by size, drinks, crust, delivery) and the reply texts.
const PIZZAS = {
  calabresa: { nome: 'Calabresa', desc: 'sliced calabresa sausage, onion and olive', precos: { broto: 32, media: 46, grande: 58 } },
  margherita: { nome: 'Margherita', desc: 'mozzarella, tomato and basil', precos: { broto: 30, media: 44, grande: 56 } },
  quatro_queijos: { nome: 'Four cheese', desc: 'mozzarella, provolone, parmesan and gorgonzola', precos: { broto: 36, media: 52, grande: 66 } },
  frango_catupiry: { nome: 'Chicken with catupiry', desc: 'shredded chicken with catupiry', precos: { broto: 34, media: 49, grande: 62 } },
  portuguesa: { nome: 'Portuguese', desc: 'ham, egg, onion, pea and olive', precos: { broto: 35, media: 50, grande: 64 } },
  chocolate_morango: { nome: 'Chocolate with strawberry', desc: 'sweet milk chocolate pizza with strawberry', precos: { broto: 33, media: 47, grande: 59 } },
};
const BEBIDAS = {
  refri_lata: { nome: 'Canned soda', desc: '350 ml can of soda: coke, guaraná, can', preco: 7 },
  refri_2l: { nome: '2-liter soda', desc: '2-liter soda: coke 2 L, guaraná 2 L, large bottle', preco: 15 },
  suco: { nome: 'Fresh juice', desc: '500 ml fresh juice: orange, grape or passion fruit', preco: 12 },
  agua: { nome: 'Still water', desc: 'bottle of mineral water', preco: 5 },
};
const TAMANHOS = { broto: 'small', media: 'medium', grande: 'large' };
const OBS = { sem_cebola: 'no onion', borda_recheada: 'stuffed crust', bem_passada: 'well baked' };
const BORDA = 10; // stuffed crust: + R$ 10 per pizza
const ENTREGA = 6;

const brl = (v) => new Intl.NumberFormat('en-US', { style: 'currency', currency: 'BRL' }).format(v || 0);
const semAcento = (s) => String(s).toLowerCase().normalize('NFD').replace(/[̀-ͯ]/g, '');
const NUMEROS = { um: 1, uma: 1, one: 1, dois: 2, duas: 2, two: 2, tres: 3, three: 3, quatro: 4, four: 4, cinco: 5, five: 5 };
const CHAVES_PIZZA = ['pizza', 'broto', 'small', 'media', 'medium', 'grande', 'large', 'calabres', 'margher', 'marguer', 'queijo', 'cheese', 'frango', 'chicken', 'portugues', 'portuguese', 'chocolate', 'strawberry', 'doce', 'sweet', 'dessa', 'essa', 'this one', 'that one'];
const CHAVES_BEBIDA = ['coca', 'coke', 'refri', 'soda', 'guarana', 'suco', 'juice', 'agua', 'water', 'lata', 'latinha', 'can', 'garrafa', 'bottle'];
const ENDERECO = /\b(rua|r\.|av\.?|avenida|alameda|travessa|estrada|praça|street|st\.|road|rd\.|avenue|ave\.|lane|drive|way)\s/i;

// the quantity belongs to code: the number written right before the word ("2 calabresas", "duas latinhas"); with no number, 1
function quantidade(texto, chaves) {
  const pal = semAcento(texto).replace(/\b\d+([.,]\d+)?\s*(liters?|litros?|l|ml)\b/g, ' ').match(/[a-z0-9]+/g) || [];
  for (let i = 0; i < pal.length; i++) {
    if (!chaves.some((c) => pal[i].startsWith(c))) continue;
    for (let j = i - 1; j >= Math.max(0, i - 3); j--) {
      if (/^\d+$/.test(pal[j]) && +pal[j] > 0 && +pal[j] < 20) return +pal[j];
      if (NUMEROS[pal[j]]) return NUMEROS[pal[j]];
    }
  }
  return 1;
}
const valor = (it) => (it.tipo === 'pizza' ? it.qtd * (PIZZAS[it.sabor].precos[it.tamanho] + (it.obs === 'borda_recheada' ? BORDA : 0)) : it.qtd * BEBIDAS[it.bebida].preco);
const linha = (it) => (it.tipo === 'pizza'
  ? `${it.qtd}× ${PIZZAS[it.sabor].nome} ${TAMANHOS[it.tamanho]}${it.obs ? `, ${OBS[it.obs]}` : ''} (${brl(valor(it))})`
  : `${it.qtd}× ${BEBIDAS[it.bebida].nome} (${brl(valor(it))})`);
const soma = (ped) => ped.reduce((t, it) => t + valor(it), 0);
const anotado = (novos, ped) => ({ texto: `Noted! ✅ ${novos.map(linha).join(' + ')}. So far: ${brl(soma(ped))}`, marca: 'code sum' });
const sabores = () => Object.values(PIZZAS).map((p) => p.nome).join(', ');

export default {
  id: 'garcom-whatsapp',
  titulo: 'WhatsApp Waiter',
  emoji: '🍕',
  categoria: 'atendimento',
  ordem: 18,
  resumo: 'It takes a pizza order in conversation: understands "2 large calabresas without onion", asks for what is missing and closes the right bill.',
  descricao: 'On every message Jev picks, only among what exists in the menu, the flavour, the size, the drink, the note and the intent. The quantity comes from a simple rule in code ("2", "two", "one") and so does the bill: Jev never adds up, nor invents a flavour or a price.',
  marcas: ['instant', 'closed list'],
  motor: 'conversa',
  tema: { acento: '#e63946', acento2: '#2a9d8f' },

  contexto: {
    pizzaria: 'Forno da Vila — pizzeria with delivery in São Paulo',
    cardapio: {
      pizzas: Object.values(PIZZAS).map((p) => `${p.nome} (${p.desc}): small R$ ${p.precos.broto} · medium R$ ${p.precos.media} · large R$ ${p.precos.grande}`),
      bebidas: Object.values(BEBIDAS).map((b) => `${b.nome} (${b.desc}): R$ ${b.preco}`),
      adicionais: `stuffed crust with catupiry or cheddar: + R$ ${BORDA} per pizza`,
      entrega: `R$ ${ENTREGA}, arrives in about 40 minutes`,
    },
  },

  decisoes: [
    {
      id: 'intencao', tipo: 'choice', papel: 'destaque', titulo: 'Intent',
      pergunta: 'What does the customer want with the current message? Wants to add a pizza or a drink to the order → pedir. Asks the price, whether there is a flavour or a drink, or which sizes exist, without ordering yet → perguntar_preco. Only sends the delivery address → endereco. Says that is all, asks to close or confirm → finalizar (even if the address comes along). Greeting or another subject → outro.',
      opcoes: [
        { id: 'pedir', rotulo: 'Order', icone: '🍕', desc: 'wants to add a pizza or a drink to the order ("I want", "send", "give me", "done, one…")' },
        { id: 'perguntar_preco', rotulo: 'Ask', icone: '💬', desc: 'asks the price, whether there is a flavour or a drink ("do you have… pizza?", "do you have juice?") or which sizes exist, without ordering yet' },
        { id: 'endereco', rotulo: 'Address', icone: '📍', desc: 'sends only the delivery address: street, number, neighbourhood' },
        { id: 'finalizar', rotulo: 'Close the order', icone: '✅', desc: '"that is all", "close the order", "go ahead": ends or confirms the order' },
        { id: 'outro', rotulo: 'Other', icone: '👋', desc: 'greeting, thanks or another subject' },
      ],
    },
    {
      id: 'sabor', tipo: 'choice', titulo: 'Flavour',
      pergunta: 'Which pizza flavour from the menu does the current message order or ask about? If it refers to a pizza mentioned just before ("send this one", "I want one too", "that one"), it is that flavour. If the current message does not talk about pizza (only drink, address, size or closing the order) or orders a flavour that is not in the menu → nenhum.',
      opcoes: () => [
        ...Object.entries(PIZZAS).map(([id, p]) => ({ id, rotulo: p.nome, icone: '🍕', desc: `${p.nome}: ${p.desc}` })),
        { id: 'nenhum', rotulo: 'None', icone: '•', desc: 'the message does not order or ask about pizza, or orders a flavour that does not exist in the menu' },
      ],
    },
    {
      id: 'tamanho', tipo: 'choice', titulo: 'Size',
      pergunta: 'Which pizza size does the current message say? If the current message does not say the size → nao_disse.',
      opcoes: [
        { id: 'broto', rotulo: 'Small', icone: '◔', desc: 'broto, small, 4 slices' },
        { id: 'media', rotulo: 'Medium', icone: '◑', desc: 'medium, 6 slices' },
        { id: 'grande', rotulo: 'Large', icone: '●', desc: 'large, family, 8 slices' },
        { id: 'nao_disse', rotulo: 'Not said', icone: '•', desc: 'the current message does not say the size' },
      ],
    },
    {
      id: 'bebida', tipo: 'choice', titulo: 'Drink',
      pergunta: 'Which drink from the menu does the current message order or ask about? If the message does not talk about a drink → nenhuma.',
      opcoes: () => [
        ...Object.entries(BEBIDAS).map(([id, b]) => ({ id, rotulo: b.nome, icone: '🥤', desc: `${b.nome}: ${b.desc}` })),
        { id: 'nenhuma', rotulo: 'None', icone: '•', desc: 'the message does not order or ask about a drink' },
      ],
    },
    {
      id: 'observacao', tipo: 'choice', titulo: 'Note',
      pergunta: 'Does the current message ask for any of these notes for the pizza? If it asks for none → nenhuma.',
      opcoes: [
        { id: 'sem_cebola', rotulo: 'No onion', icone: '🧅', desc: 'remove the onion' },
        { id: 'borda_recheada', rotulo: 'Stuffed crust', icone: '🧀', desc: 'stuffed crust with catupiry or cheddar (+ R$ 10)' },
        { id: 'bem_passada', rotulo: 'Well baked', icone: '🔥', desc: 'well baked, more crispy' },
        { id: 'nenhuma', rotulo: 'None', icone: '•', desc: 'no note' },
      ],
    },
  ],

  conversa: {
    skin: 'whatsapp',
    titulo: 'Forno da Vila 🍕',
    subtitulo: 'pizzeria · orders on WhatsApp',
    avatar: '🍕',
    participantes: {
      cliente: { nome: 'Customer', avatar: '🙂', lado: 'esq' },
      bot: { nome: 'Forno da Vila', avatar: '🍕', lado: 'dir' },
    },
    analisar: ['cliente'],
    voce: 'cliente',
    placeholder: 'Order as a customer (e.g., "I want a medium margherita and 2 cans")',
    abertura: 'Jev understands flavour, size, drink and note; whoever counts and adds up is the code, with the menu prices.',
    tituloAnalise: 'Jev read every customer message',
    // the order is built by CODE in estado.pedido; Jev only picked the menu options
    responder(resp, fala, ctx, estado) {
      const ped = (estado.pedido ||= []);
      const ch = (id) => resp[id] && resp[id].choice;
      const intencao = ch('intencao');
      const sabor = PIZZAS[ch('sabor')] ? ch('sabor') : null;
      const tam = TAMANHOS[ch('tamanho')] ? ch('tamanho') : null;
      const beb = BEBIDAS[ch('bebida')] ? ch('bebida') : null;
      const obs = OBS[ch('observacao')] ? ch('observacao') : null;

      // reply to the pending "which size?" question
      if (estado.pendente && tam && !['perguntar_preco', 'finalizar', 'endereco'].includes(intencao)) {
        const it = { ...estado.pendente, tamanho: tam };
        estado.pendente = null; ped.push(it);
        return anotado([it], ped);
      }
      if (intencao === 'perguntar_preco') {
        const partes = [];
        if (sabor) {
          const p = PIZZAS[sabor]; estado.ultima = { sabor, tamanho: tam };
          partes.push(tam ? `${p.nome} ${TAMANHOS[tam]}: ${brl(p.precos[tam])}.` : `${p.nome}: small ${brl(p.precos.broto)} · medium ${brl(p.precos.media)} · large ${brl(p.precos.grande)}.`);
        }
        if (beb) partes.push(`Yes we have it: ${BEBIDAS[beb].nome}, ${brl(BEBIDAS[beb].preco)}.`);
        if (!partes.length) return `We do not have that flavour 😕 Ours are: ${sabores()}.`;
        return `${partes.join(' ')} Want to order? 🍕`;
      }
      if (intencao === 'pedir') {
        const novos = [];
        if (sabor) {
          // "send this one": the size comes from the pizza the customer just asked about
          const t = tam || (estado.ultima && estado.ultima.sabor === sabor ? estado.ultima.tamanho : null);
          const it = { tipo: 'pizza', sabor, qtd: quantidade(fala.texto, CHAVES_PIZZA), obs };
          if (t) { it.tamanho = t; ped.push(it); novos.push(it); } else estado.pendente = it;
        } else if (obs) {
          const ult = [...ped].reverse().find((x) => x.tipo === 'pizza');
          if (ult) { ult.obs = obs; novos.push(ult); }
        }
        if (beb) { const it = { tipo: 'bebida', bebida: beb, qtd: quantidade(fala.texto, CHAVES_BEBIDA) }; ped.push(it); novos.push(it); }
        const falta = estado.pendente ? `Which size of the ${PIZZAS[estado.pendente.sabor].nome}: small, medium or large?` : '';
        if (!novos.length) return falta || `What will it be? The flavours are: ${sabores()}.`;
        return falta ? [anotado(novos, ped), falta] : anotado(novos, ped);
      }
      if (intencao === 'endereco') {
        estado.endereco = fala.texto;
        return `Address noted 📍 ${ped.length ? 'Shall I close the order?' : 'What will it be today?'}`;
      }
      if (intencao === 'finalizar') {
        if (!ped.length) return 'Your order is still empty 🙂 What will it be today?';
        if (ENDERECO.test(fala.texto)) estado.endereco = fala.texto;
        const total = soma(ped) + ENTREGA;
        const conta = { texto: `🧾 ${ped.map(linha).join(' · ')} · delivery (${brl(ENTREGA)})`, marca: 'bill computed by code' };
        return estado.endereco
          ? [conta, `Total: ${brl(total)} ✅ Order confirmed! It arrives in about 40 minutes 🛵`]
          : [conta, `Total: ${brl(total)}. Just send me the delivery address 📍`];
      }
      return 'Hi! 🍕 This is Forno da Vila. You can order right here: flavour, size and drink.';
    },
  },

  roteiros: [
    {
      titulo: 'Complete order',
      falas: [
        { quem: 'cliente', texto: 'good evening! I want 2 large calabresas, no onion', esperado: { intencao: 'pedir', sabor: 'calabresa', tamanho: 'grande', bebida: 'nenhuma', observacao: 'sem_cebola' } },
        { quem: 'cliente', texto: 'and a 2-liter coke', esperado: { intencao: 'pedir', sabor: 'nenhum', bebida: 'refri_2l', observacao: 'nenhuma' } },
        { quem: 'cliente', texto: 'how much is a medium four cheese?', esperado: { intencao: 'perguntar_preco', sabor: 'quatro_queijos', tamanho: 'media', bebida: 'nenhuma' } },
        { quem: 'cliente', texto: 'send one too, with stuffed crust', esperado: { intencao: 'pedir', sabor: 'quatro_queijos', tamanho: ['nao_disse', 'media'], observacao: 'borda_recheada' } },
        { quem: 'cliente', texto: '120 Acacias Street, apt 32, Vila Mariana', esperado: { intencao: 'endereco', sabor: 'nenhum', bebida: 'nenhuma' } },
        { quem: 'cliente', texto: 'close it! I will pay by pix', esperado: { intencao: 'finalizar' } },
      ],
    },
    {
      titulo: 'Price question',
      falas: [
        { quem: 'cliente', texto: 'hi! how much is the portuguesa?', esperado: { intencao: 'perguntar_preco', sabor: 'portuguesa', tamanho: 'nao_disse' } },
        { quem: 'cliente', texto: 'hmm, then send a large one, well baked', esperado: { intencao: 'pedir', sabor: 'portuguesa', tamanho: 'grande', observacao: 'bem_passada' } },
        { quem: 'cliente', texto: 'and one chicken with catupiry', esperado: { intencao: 'pedir', sabor: 'frango_catupiry', tamanho: 'nao_disse', bebida: 'nenhuma' } },
        { quem: 'cliente', texto: 'medium', esperado: { tamanho: 'media' } },
        { quem: 'cliente', texto: 'do you have fresh juice?', esperado: { intencao: 'perguntar_preco', sabor: 'nenhum', bebida: 'suco' } },
        { quem: 'cliente', texto: 'then 2 orange juices', esperado: { intencao: 'pedir', sabor: 'nenhum', bebida: 'suco' } },
        { quem: 'cliente', texto: 'that is all, please send to 455 Brasil Avenue, house 2', esperado: { intencao: 'finalizar' } },
      ],
    },
    {
      titulo: 'Flavour that does not exist',
      falas: [
        { quem: 'cliente', texto: 'good evening, do you have stroganoff pizza?', esperado: { intencao: 'perguntar_preco', sabor: 'nenhum' } },
        { quem: 'cliente', texto: 'and chicken?', esperado: { intencao: 'perguntar_preco', sabor: 'frango_catupiry' } },
        { quem: 'cliente', texto: 'done, I want a small chicken and a can of guaraná', esperado: { intencao: 'pedir', sabor: 'frango_catupiry', tamanho: 'broto', bebida: 'refri_lata' } },
        { quem: 'cliente', texto: '88 Tupi Street, Downtown', esperado: { intencao: 'endereco' } },
        { quem: 'cliente', texto: 'you can close it', esperado: { intencao: 'finalizar' } },
      ],
    },
  ],
};

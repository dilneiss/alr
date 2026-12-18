// Networking Matchmaker — at an event, compares "what I am looking for" with "what I offer" and suggests introductions with real business potential.
// To adapt: update the lists (side 'a' = what they seek; 'b' = what they offer) and candidate pairs pre-filtered by your code.
export default {
  id: 'casamenteiro-networking',
  titulo: 'Networking Matchmaker',
  emoji: '🤝',
  categoria: 'vendas',
  ordem: 35,
  resumo: 'It crosses what each attendee wants with what the others offer and suggests the introductions with a real chance of business.',
  descricao: '"I need compostable packaging" and "I sell garden compost" share similar words but have no business fit; "refrigerated shipping" and "dairy products with expensive shipping" share no words but are a great match. Jev judges each pair by meaning, explains the reason (customer, supplier, partnership, or mentorship), and only pairs above 70% become introductions.',
  marcas: ['volume', 'threshold'],
  motor: 'pares',
  tema: { acento: '#b83dba', acento2: '#818cf8' },

  contexto: {
    evento: 'Fictional Campinas Entrepreneurs Meetup: 300 attendees, each described what they seek and offer',
    objetivo: 'suggest one-to-one introductions with a real chance of becoming business',
  },

  decisoes: [
    {
      id: 'bom_par', tipo: 'noul', titulo: 'Bom par',
      pergunta: 'Does what B offers meet what A IS SEEKING (written by A), enough to make an introduction worthwhile at the event? Similar words are not enough: there must be real business potential.',
    },
    {
      id: 'motivo', tipo: 'choice', titulo: 'Motivo',
      pergunta: 'What kind of business could come from this pair, based on what A is seeking? Choose "none" if what B offers does not meet A’s needs.',
      opcoes: [
        { id: 'cliente', rotulo: 'B becomes a customer', icone: '🛒', tom: 'bom', desc: 'B is likely to BUY what A sells (A is looking for customers and B has that need)' },
        { id: 'fornecedor', rotulo: 'B becomes a supplier', icone: '📦', tom: 'info', desc: 'B SELLS the product or service A wants to buy' },
        { id: 'parceria', rotulo: 'Partnership', icone: '🤝', tom: 'acento', desc: 'A and B serve the same audience and could exchange referrals or sell together, without buying from each other' },
        { id: 'mentoria', rotulo: 'Mentorship', icone: '🧭', tom: 'medio', desc: 'B has experience or capital to advise or invest in A (mentor, investor, advisor)' },
        { id: 'nenhum', rotulo: 'No fit', icone: '🚫', tom: 'ruim', desc: 'what B offers does not meet what A is seeking' },
      ],
    },
  ],

  pares: {
    decisao: 'bom_par',
    limiar: 0.7,
    lote: 2,
    ritmo: 3800,
    rotuloA: 'Seeking',
    rotuloB: 'Offering',
    rotuloSim: 'introductions',
    rotuloNao: 'no fit',
    rotuloSimCurto: 'introduce',
    rotuloNaoCurto: 'do not introduce',
    tituloPlacar: 'Networking round',
    tituloLista: 'Pairs reviewed (introduce only above 70%)',
    cartao: { titulo: 'nome', subtitulo: 'empresa', texto: 'texto', avatar: 'avatar' },
  },

  dados: [
    { id: 'a1', lado: 'a', avatar: '🥗', nome: 'Renata Okada', empresa: 'Pote Verde Marmitas', texto: 'Busco fornecedor de embalagem compostável para 6 mil marmitas por mês, com entrega em Campinas.' },
    { id: 'a2', lado: 'a', avatar: '📱', nome: 'Caio Mendonça', empresa: 'AgendaFit, app de agendamento', texto: 'Busco clientes: academias e estúdios de pilates que ainda marcam aula pelo WhatsApp.' },
    { id: 'a3', lado: 'a', avatar: '👗', nome: 'Luana Freitas', empresa: 'Ateliê Luana, moda autoral', texto: 'Busco mentoria para abrir a primeira loja física sem quebrar o caixa.' },
    { id: 'a4', lado: 'a', avatar: '📷', nome: 'Marina Couto', empresa: 'Studio Couto, foto de produto', texto: 'Busco parceiros que atendam lojas virtuais e indiquem meu serviço de foto de produto; pago comissão por indicação.' },
    { id: 'a5', lado: 'a', avatar: '☕', nome: 'Paulo Siqueira', empresa: 'Café Serra Alta, torrefação', texto: 'Busco cafeterias e restaurantes que comprem café especial em grão no atacado.' },
    { id: 'a6', lado: 'a', avatar: '🧾', nome: 'Júlia Andrade', empresa: 'Rota Fiscal, software de nota fiscal', texto: 'Busco investidor-anjo ou mentor que já tenha captado uma rodada seed.' },
    { id: 'a7', lado: 'a', avatar: '🚚', nome: 'Rodrigo Leal', empresa: 'Leal Transportes', texto: 'Busco empresas que precisem de frete refrigerado entre São Paulo e o Sul.' },
    { id: 'b1', lado: 'b', avatar: '📦', nome: 'Helena Brito', empresa: 'EcoPack Embalagens', texto: 'Fábrica de embalagens compostáveis de bagaço de cana; pedido mínimo de 2 mil unidades; entregamos em todo o interior de SP.' },
    { id: 'b2', lado: 'b', avatar: '🏋️', nome: 'Fábio Nunes', empresa: 'Rede Movimento Academias', texto: 'Tenho 12 academias em SP e quero tirar o agendamento das aulas do WhatsApp; estou testando ferramentas.' },
    { id: 'b3', lado: 'b', avatar: '🧵', nome: 'Sandra Melo', empresa: 'ex-fundadora da Loja Trama', texto: 'Abri e fechei 9 lojas físicas de moda em 10 anos; hoje oriento marcas pequenas na passagem do online para a loja física.' },
    { id: 'b4', lado: 'b', avatar: '🛍️', nome: 'Tiago Rocha', empresa: 'Agência Vitrine Digital', texto: 'Montamos lojas virtuais para 60 marcas e indicamos fornecedores de foto, frete e conteúdo aos nossos clientes.' },
    { id: 'b5', lado: 'b', avatar: '🍰', nome: 'Bruno Tavares', empresa: 'Grupo Sabor da Praça', texto: 'Tenho 5 cafeterias em Campinas e quero trocar o fornecedor de café por um especial com bom preço.' },
    { id: 'b6', lado: 'b', avatar: '💼', nome: 'Patrícia Lemos', empresa: 'investidora-anjo', texto: 'Investi em 14 startups de software para empresas; acompanho fundadores na primeira captação.' },
    { id: 'b7', lado: 'b', avatar: '🧀', nome: 'Gustavo Prado', empresa: 'FrioSul Laticínios', texto: 'Enviamos 20 toneladas de queijo e iogurte por mês de SP para Curitiba e Porto Alegre; o frete atual é caro e atrasa.' },
    { id: 'b8', lado: 'b', avatar: '👟', nome: 'Roberto Dias', empresa: 'Loja Dias Calçados', texto: 'Tenho uma loja de calçados no centro há 3 anos; topo trocar experiências com quem está começando.' },
    { id: 'b9', lado: 'b', avatar: '🌱', nome: 'Fabiana Reis', empresa: 'Horta Viva', texto: 'Vendo adubo orgânico e composto para hortas, em sacos de 5 kg.' },
  ],

  // Candidate pairs (your code can find them by industry, city, or keyword); the third element is the expected result.
  paresDemo: [
    ['a1', 'b1', { bom_par: true, motivo: 'fornecedor' }],
    ['a1', 'b9', { bom_par: false, motivo: 'nenhum' }],
    ['a2', 'b2', { bom_par: true, motivo: 'cliente' }],
    ['a7', 'b7', { bom_par: true, motivo: 'cliente' }],
    ['a3', 'b1', { bom_par: false, motivo: 'nenhum' }],
    ['a3', 'b3', { bom_par: true, motivo: 'mentoria' }],
    ['a4', 'b4', { bom_par: true, motivo: 'parceria' }],
    ['a2', 'b5', { bom_par: false, motivo: 'nenhum' }],
    ['a5', 'b5', { bom_par: true, motivo: 'cliente' }],
    ['a6', 'b8', { bom_par: false, motivo: 'nenhum' }],
    ['a6', 'b6', { bom_par: true, motivo: 'mentoria' }],
    ['a3', 'b8'], // talvez: tem alguma experiência de loja física, mas pouca — fica abaixo dos 70% (sem esperado: é dúvida de verdade)
    ['a5', 'b6', { bom_par: false, motivo: 'nenhum' }],
    ['a7', 'b3', { bom_par: false, motivo: 'nenhum' }],
  ],
};

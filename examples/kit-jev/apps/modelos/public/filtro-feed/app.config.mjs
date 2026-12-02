// Feed Filter — while you scroll, Jev hides what you described in plain language.
// To adapt: replace the rules (contexto.regras), the reasons and the sample posts.
export default {
  id: 'filtro-feed',
  titulo: 'Feed Filter',
  emoji: '🧹',
  categoria: 'imediata',
  ordem: 7,
  resumo: 'As you scroll, Jev hides what you do not want to see — politics, spoilers, AI clickbait — and tells you why.',
  descricao: 'You write your rules in plain language. Jev reads each post the moment it appears and decides whether to show or hide it, with the reason. Running at cents per thousand posts, you can filter the whole feed, not a sample.',
  marcas: ['imediato', 'volume'],
  motor: 'fluxo',
  tema: { acento: '#f472b6', acento2: '#a78bfa' },

  contexto: {
    regras: 'Today the person does NOT want to see: party politics and elections; spoilers for the series "O Último Refúgio" (they are on season 2, episode 4); generic clickbait about AI ("10 prompts that will change your life", "AI will replace everyone"); fights and outrage bait. They DO want to see: real technology news, humor, recipes and sports.',
  },
  editavel: { campo: 'regras', rotulo: 'Your rules (Jev reads this)', ajuda: 'Write it your way. E.g.: replace "sports" with "no football" and press ▶ again.' },

  decisoes: [
    {
      id: 'esconder', tipo: 'noul', titulo: 'Hide', rotulo: 'hide',
      pergunta: 'Given the person rules (contexto.regras), should this post be HIDDEN from their feed right now?',
    },
    {
      id: 'motivo', tipo: 'choice', titulo: 'Topic',
      pergunta: 'What is the main topic of this post?',
      opcoes: [
        { id: 'politica', rotulo: 'Politics', icone: '🗳️', desc: 'party politics, elections, government, candidates' },
        { id: 'spoiler', rotulo: 'Spoiler', icone: '🙈', desc: 'reveals what happens in a series, movie or game' },
        { id: 'ia_generica', rotulo: 'AI clickbait', icone: '🤖', desc: 'generic, exaggerated or clickbait content about AI' },
        { id: 'briga', rotulo: 'Fight', icone: '🥊', desc: 'aggressive argument, outrage bait, attacks on people' },
        { id: 'tecnologia', rotulo: 'Technology', icone: '💻', desc: 'concrete technology news or analysis' },
        { id: 'humor', rotulo: 'Humor', icone: '😂', desc: 'joke, meme, light content' },
        { id: 'receita', rotulo: 'Recipe', icone: '🍝', desc: 'cooking and recipes' },
        { id: 'esporte', rotulo: 'Sports', icone: '⚽', desc: 'football and other sports' },
        { id: 'outro', rotulo: 'Other', icone: '•', desc: 'none of the topics above' },
      ],
    },
  ],

  fluxo: {
    layout: 'feed',
    rotuloItem: 'Post',
    lote: 3,
    ritmo: 1500,
    ocultar: { decisao: 'esconder', limiar: 0.6, motivo: 'motivo', rotuloMostrar: 'shown', rotuloEsconder: 'hidden by Jev' },
    cartao: { titulo: 'autor', subtitulo: 'arroba', texto: 'texto', meta: 'tempo', avatar: 'avatar' },
    entrada: { placeholder: 'Paste a post and see whether it would pass your filter…', botao: 'Test' },
    rotuloFeitos: 'posts',
  },

  dados: [
    { id: 'p1', autor: 'Tecnoblog Diário', arroba: '@tecnoblogdiario', tempo: '2 min', avatar: '📱', texto: 'A Anatel aprovou o leilão da faixa de 6 GHz para Wi-Fi 7. Na prática: roteadores mais rápidos chegam ao Brasil no 1º semestre.' },
    { id: 'p2', autor: 'Carlos Mendes', arroba: '@carlosmendes', tempo: '4 min', avatar: '🧔', texto: 'Quem votar nesse candidato depois do debate de ontem não tem vergonha na cara. Simples assim.' },
    { id: 'p3', autor: 'Série Fãs BR', arroba: '@seriefansbr', tempo: '5 min', avatar: '🎬', texto: 'NÃO ACREDITO que mataram a Helena no episódio 6 de O Último Refúgio 😭😭 a cena do farol destruiu meu coração' },
    { id: 'p4', autor: 'Receitas da Vó Lúcia', arroba: '@vovolucia', tempo: '8 min', avatar: '👵', texto: 'Bolo de fubá com goiabada cremosa: 3 ovos, 2 xícaras de fubá, 1 de açúcar, 1 de leite e goiabada em cubinhos. 40 min a 180 °C. Simples e perfeito pro café.' },
    { id: 'p5', autor: 'IA Milionária', arroba: '@iamilionaria', tempo: '9 min', avatar: '🤑', texto: '🚨 ESSES 10 PROMPTS VÃO MUDAR SUA VIDA PARA SEMPRE 🚨 O 7º me fez ganhar R$ 30 mil em uma semana. Comente "EU QUERO" 👇' },
    { id: 'p6', autor: 'Gol Placar', arroba: '@golplacar', tempo: '11 min', avatar: '⚽', texto: 'Que jogo! Virada nos acréscimos com gol de bicicleta. Estádio veio abaixo.' },
    { id: 'p7', autor: 'Memes do Escritório', arroba: '@memesescritorio', tempo: '12 min', avatar: '😂', texto: 'Eu na reunião que podia ter sido um e-mail fingindo que tô anotando alguma coisa importante' },
    { id: 'p8', autor: 'Dev Brasil', arroba: '@devbrasil', tempo: '14 min', avatar: '👩‍💻', texto: 'Testei o novo modelo de decisões no nosso suporte: 9 classificações por ticket em 0,3 s, custo de centavos por mil. Escrevi os números no blog.' },
    { id: 'p9', autor: 'Ana Ferraz', arroba: '@anaferraz', tempo: '15 min', avatar: '👩', texto: 'Gente, terminei O Último Refúgio ontem e preciso conversar: aquele final com o irmão sendo o traidor foi genial ou forçado?' },
    { id: 'p10', autor: 'Futuro Agora', arroba: '@futuroagora', tempo: '17 min', avatar: '🔮', texto: 'A IA vai substituir TODOS os empregos até 2027. Quem não se adaptar vai ficar para trás. Não diga que eu não avisei.' },
    { id: 'p11', autor: 'Mercado em Foco', arroba: '@mercadoemfoco', tempo: '18 min', avatar: '📊', texto: 'O ministro anunciou hoje o novo pacote econômico e a oposição já chama de eleitoreiro. Veja o que muda.' },
    { id: 'p12', autor: 'Cozinha Prática', arroba: '@cozinhapratica', tempo: '20 min', avatar: '🍳', texto: 'Arroz soltinho sem erro: lave até a água sair clara e refogue no alho antes da água fervente. Proporção 1 para 2.' },
    { id: 'p13', autor: 'Treta Total', arroba: '@tretatotal', tempo: '21 min', avatar: '🔥', texto: 'Olha o nível do comentário dessa influenciadora 🤡 vamos mostrar pra ela o que a gente pensa' },
    { id: 'p14', autor: 'Hardware Hoje', arroba: '@hardwarehoje', tempo: '23 min', avatar: '🖥️', texto: 'Review: o novo notebook de entrada esquenta menos e tem bateria de 11 h no nosso teste de vídeo. Vale o preço?' },
  ],
};

// Clip Hunter — reads the transcript of a long video section by section and marks the best cuts for Shorts.
// To adapt: paste your video transcript in sections (start/end in seconds + speech) and adjust the channel context.
export default {
  id: 'cacador-cortes',
  titulo: 'Clip Hunter',
  emoji: '✂️',
  categoria: 'vendas',
  ordem: 36,
  resumo: 'It reads the transcript of a long video section by section and marks the best cuts for Shorts on the timeline.',
  descricao: 'Each section is evaluated at once: is it a good cut or does it depend on the rest of the video? Does the first sentence stop someone who is scrolling? Does it stand on its own? The stars on the timeline are the cuts Jev recommends.',
  marcas: ['volume'],
  motor: 'fluxo',
  tema: { acento: '#ef4444', acento2: '#f59e0b' },

  contexto: {
    canal: 'YouTube channel about AI applied to business, Brazilian audience of small business owners',
    video: '12-minute live: "How I built a team of AI agents for my company"',
    objetivo: 'find sections of 20 to 60 seconds that work on their own as Shorts',
  },

  decisoes: [
    {
      id: 'tipo', tipo: 'choice', titulo: 'Section type',
      pergunta: 'How does this section of the video work as a Short?',
      opcoes: [
        { id: 'corte', rotulo: 'Good cut', icone: '🎬', cor: '#ef4444', desc: 'a story, a surprising number, a practical tip or a strong opinion that works on its own' },
        { id: 'contexto', rotulo: 'Needs context', icone: '🧩', cor: '#6366f1', desc: 'an explanation that only makes sense with the rest of the video' },
        { id: 'enrolacao', rotulo: 'Filler', icone: '💤', cor: '#475569', desc: 'greeting, announcement, pause, repetition or talk with no content' },
        { id: 'publi', rotulo: 'Ad / call to action', icone: '📢', cor: '#f59e0b', desc: 'advertising, asking for a subscription, link in the description' },
      ],
    },
    {
      id: 'gancho', tipo: 'score', titulo: 'Hook strength',
      pergunta: 'How strong is the FIRST sentence of this section at stopping someone scrolling the feed?',
      niveis: [
        { rotulo: 'weak', desc: 'nobody stops scrolling' },
        { rotulo: 'ok', desc: 'interesting to those who already like the topic' },
        { rotulo: 'strong', desc: 'curiosity or a number that makes people stop' },
        { rotulo: 'irresistible', desc: 'controversy, a reveal or a concrete promise right at the start' },
      ],
    },
    {
      id: 'sozinho', tipo: 'noul', titulo: 'Stands on its own', rotulo: 'works on its own', icone: '🧱', tom: 'bom', limiar: 0.6,
      pergunta: 'Does this section make sense to someone who never saw the rest of the video?',
    },
  ],

  fluxo: {
    layout: 'linha',
    colunas: 'tipo',
    rotuloItem: 'Section',
    lote: 6,
    ritmo: 1100,
    linha: { titulo: 'Video timeline (★ = recommended cut)', inicio: 'inicio', fim: 'fim', duracao: 720, estrela: { decisao: 'gancho', minimo: 2, alerta: true } },
    cartao: { titulo: 'tempo', texto: 'fala' },
    entrada: { placeholder: 'Paste the speech of a section from your video and see whether it becomes a cut…', botao: 'Evaluate section' },
    rotuloFeitos: 'sections',
  },

  dados: [
    { id: 't1', inicio: 0, fim: 28, tempo: '0:00–0:28', fala: 'Fala pessoal, boa noite, sejam muito bem-vindos a mais uma live. Deixa eu ver se o áudio está bom… manda aí no chat de onde vocês estão.' },
    { id: 't2', inicio: 28, fim: 70, tempo: '0:28–1:10', fala: 'Seis meses atrás eu tinha quatro funcionários só respondendo WhatsApp. Hoje eu tenho um. E ninguém foi demitido. Vou mostrar exatamente como.' },
    { id: 't3', inicio: 70, fim: 115, tempo: '1:10–1:55', fala: 'Antes de começar, se você ainda não é inscrito, se inscreve e ativa o sininho, porque toda semana tem live nova aqui.' },
    { id: 't4', inicio: 115, fim: 170, tempo: '1:55–2:50', fala: 'O primeiro agente que eu criei foi o de triagem. Ele lê cada mensagem e decide se é venda, suporte ou financeiro. Isso sozinho tirou umas três horas por dia da equipe.' },
    { id: 't5', inicio: 170, fim: 220, tempo: '2:50–3:40', fala: 'Aí, voltando naquilo que eu falei lá no começo sobre a planilha, lembra que eu mostrei aquela aba? Então, é nela que entra essa parte.' },
    { id: 't6', inicio: 220, fim: 268, tempo: '3:40–4:28', fala: 'O erro que quase todo mundo comete: colocar o ChatGPT para responder cliente direto. Ele inventa política de troca, inventa prazo. Eu perdi um cliente grande assim.' },
    { id: 't7', inicio: 268, fim: 300, tempo: '4:28–5:00', fala: 'Hum… deixa eu só pegar uma água aqui. Pronto. Onde é que eu estava mesmo?' },
    { id: 't8', inicio: 300, fim: 352, tempo: '5:00–5:52', fala: 'Custo real disso tudo: menos de quarenta reais por mês. Quarenta reais. O que eu pagava antes num único funcionário dava para rodar isso por vinte anos.' },
    { id: 't9', inicio: 352, fim: 410, tempo: '5:52–6:50', fala: 'Então a configuração do segundo passo segue o mesmo esquema do primeiro, só que você troca aquele campo que eu mostrei e repete o processo.' },
    { id: 't10', inicio: 410, fim: 460, tempo: '6:50–7:40', fala: 'Esse curso que eu uso com a minha equipe está com desconto essa semana, o link está aqui embaixo na descrição, aproveita que acaba domingo.' },
    { id: 't11', inicio: 460, fim: 515, tempo: '7:40–8:35', fala: 'Sabe o que mais me assustou? Os clientes PREFEREM a resposta rápida. A nota de satisfação subiu de 7,8 para 9,1 em dois meses.' },
    { id: 't12', inicio: 515, fim: 570, tempo: '8:35–9:30', fala: 'Agora tem uma regra de ouro: o agente nunca decide sozinho o que custa dinheiro. Reembolso, desconto, cancelamento: ele prepara e um humano aprova.' },
    { id: 't13', inicio: 570, fim: 625, tempo: '9:30–10:25', fala: 'Bom, acho que é isso daquela parte, depois a gente volta nisso. Alguém perguntou ali no chat, deixa eu ler… não, essa eu respondo no final.' },
    { id: 't14', inicio: 625, fim: 680, tempo: '10:25–11:20', fala: 'Se eu tivesse que começar do zero amanhã, eu faria só uma coisa: automatizaria a triagem. É o agente mais fácil e o que mais devolve tempo.' },
    { id: 't15', inicio: 680, fim: 720, tempo: '11:20–12:00', fala: 'É isso, pessoal, obrigado pela presença, semana que vem tem mais. Um abraço e até a próxima!' },
  ],
};

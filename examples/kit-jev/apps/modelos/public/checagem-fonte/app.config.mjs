// Checagem com Fonte ao Vivo — na palestra, cada afirmação é comparada com a base de fatos verificados; erro claro vira cartão com a fonte.
// Para adaptar: troque FONTES pelos fatos do seu produto ou da sua aula (frase + fonte). O texto do cartão sai daqui, nunca do Jev.
const FONTES = [
  { id: 'bateria', tema: 'bateria', tema_en: 'battery life', frase: 'A bateria do X2 dura até 30 horas com o cancelamento de ruído desligado e 24 horas com ele ligado.', frase_en: 'The X2 battery lasts up to 30 hours with noise cancellation off and 24 hours with it on.', fonte: 'ficha técnica do X2, versão 3, p. 2', fonte_en: 'X2 spec sheet, version 3, p. 2' },
  { id: 'agua', tema: 'resistência à água', tema_en: 'water resistance', frase: 'O X2 tem certificação IPX4: aguenta suor e respingos, mas não pode ser mergulhado nem usado para nadar.', frase_en: 'The X2 is IPX4-rated: it can handle sweat and splashes, but must not be submerged or used for swimming.', fonte: 'ficha técnica do X2, versão 3, p. 3', fonte_en: 'X2 spec sheet, version 3, p. 3' },
  { id: 'carga_rapida', tema: 'carga rápida', tema_en: 'fast charging', frase: 'Com 10 minutos na tomada, o X2 toca por até 3 horas.', frase_en: 'With 10 minutes plugged in, the X2 plays for up to 3 hours.', fonte: 'ficha técnica do X2, versão 3, p. 2', fonte_en: 'X2 spec sheet, version 3, p. 2' },
  { id: 'conexao', tema: 'conexão', tema_en: 'connectivity', frase: 'O X2 conecta em até dois aparelhos ao mesmo tempo (multiponto).', frase_en: 'The X2 connects to up to two devices at once (multipoint).', fonte: 'ficha técnica do X2, versão 3, p. 4', fonte_en: 'X2 spec sheet, version 3, p. 4' },
  { id: 'cores', tema: 'cores', tema_en: 'colors', frase: 'O X2 vem em três cores: grafite, areia e verde-musgo.', frase_en: 'The X2 comes in three colors: graphite, sand, and moss green.', fonte: 'catálogo de lançamento 2026, p. 6', fonte_en: '2026 launch catalog, p. 6' },
  { id: 'preco', tema: 'preço', tema_en: 'price', frase: 'O preço de lançamento é R$ 499, na pré-venda até 30/11.', frase_en: 'The launch price is R$ 499, during pre-order through 30 November.', fonte: 'tabela comercial de outubro de 2026', fonte_en: 'October 2026 sales price list' },
  { id: 'garantia', tema: 'garantia', tema_en: 'warranty', frase: 'A garantia é de 12 meses, direto com a Lumi.', frase_en: 'The warranty is 12 months, handled directly by Lumi.', fonte: 'termo de garantia, cláusula 2', fonte_en: 'Warranty terms, clause 2' },
  { id: 'fabricacao', tema: 'fabricação', tema_en: 'manufacturing', frase: 'O X2 é montado em Manaus (AM).', frase_en: 'The X2 is assembled in Manaus, Amazonas, Brazil.', fonte: 'release oficial de 14/10/2026', fonte_en: 'Official release, 14 October 2026' },
];
const LIMIAR_ERRO = 0.6;
const sistema = (texto) => ({ texto, quem: '__sistema', classe: 'sistema' });
const temErro = (resp) => !!(resp.erro_claro && resp.erro_claro.noul >= LIMIAR_ERRO);
const fatoDe = (resp) => FONTES.find((f) => f.id === (resp.fato && resp.fato.choice));

export default {
  id: 'checagem-fonte',
  titulo: 'Live Fact Check with Sources',
  emoji: '🔎',
  categoria: 'voz',
  ordem: 67,
  resumo: 'In a talk or a sales call, when someone claims something that contradicts the spec sheet, a card with the right figure and the source appears right away.',
  descricao: 'For each statement, Jev identifies the verified fact it refers to from a closed list and estimates the chance that the statement contradicts it. The warning card appears only above 60%, showing the fact and its source. Opinions, questions, and minor rounding do not trigger it.',
  marcas: ['instant', 'threshold', 'closed list'],
  motor: 'conversa',
  tema: { acento: '#0ea5a4', acento2: '#f59e0b' },
  origem: 'Jev Voice (live claim checking, measured at 34 of 34)',

  contexto: {
    evento: 'press and reseller launch event for the Lumi X2 headphones by fictional Lumi Audio',
    fontes: FONTES.map((f) => `${f.tema}: ${f.frase} (fonte: ${f.fonte})`),
  },

  decisoes: [
    {
      id: 'erro_claro', tipo: 'noul', papel: 'contador', titulo: 'Contradictions caught', rotuloSim: 'contradicts', rotuloNao: 'consistent', tom: 'ruim', alerta: true, limiar: LIMIAR_ERRO,
      pergunta: 'Does the current statement clearly CONTRADICT one of the verified facts in contexto.fontes (a different number, deadline, feature, or condition)? Answer YES only for a clear contradiction. Answer NO when the statement agrees with the fact, even if phrased differently or rounded slightly, and when it is an opinion, question, vague promise, or about something outside the facts.',
    },
    {
      id: 'fato', tipo: 'choice', papel: 'destaque', titulo: 'Fact in question',
      pergunta: 'Which verified fact does the current statement make a claim about, whether true or false? Choose "none" if it makes no claim about them, such as an opinion, a question, or a topic outside the list.',
      opcoes: () => [
        ...FONTES.map((f) => ({ id: f.id, rotulo: f.tema_en.charAt(0).toUpperCase() + f.tema_en.slice(1), icone: '📄', desc: `${f.tema_en}: ${f.frase_en}` })),
        { id: 'nenhum', rotulo: 'None', icone: '·', desc: 'the statement makes no claim about the listed facts (opinion, question, or another topic)' },
      ],
    },
  ],

  conversa: {
    skin: 'aula',
    titulo: 'Lumi X2 launch',
    subtitulo: 'live presentation for press and resellers',
    avatar: '🎧',
    abertura: '🔎 Fact check is on: every claim is compared with the spec sheet, sales price list, and warranty terms',
    participantes: {
      palestrante: { nome: 'Marcelo · product manager', avatar: '🧑🏻‍💼', lado: 'esq' },
      plateia: { nome: 'Lívia · audience', avatar: '🙋🏽‍♀️', lado: 'esq' },
    },
    analisar: ['palestrante', 'plateia'],
    voce: 'palestrante',
    escolherQuem: true,
    placeholder: 'Make a claim about the X2 (e.g. "the warranty lasts three years")',
    tituloPlacar: 'Live fact check',
    selo(resp) {
      if (temErro(resp)) return { texto: 'contradicts the source', tom: 'ruim', icone: '⚠️' };
      return fatoDe(resp) ? { texto: 'consistent with source', tom: 'bom', icone: '✓' } : null;
    },
    responder(resp) {
      if (!temErro(resp)) return null;
      const f = fatoDe(resp);
      if (!f) return sistema('⚠️ Fact check: this does not match the verified facts. Check it before repeating the claim.');
      return sistema(`⚠️ Fact check: ${f.frase_en} Source: ${f.fonte_en}.`);
    },
  },

  roteiros: [
    {
      titulo: 'Presentation',
      falas: [
        { quem: 'palestrante', texto: 'Boa noite, gente! Esse é o Lumi X2, e a bateria dura até 30 horas.', esperado: { fato: 'bateria', erro_claro: false } },
        { quem: 'palestrante', texto: "E ele é à prova d'água de verdade: dá pra nadar com ele na piscina.", esperado: { fato: 'agua', erro_claro: true } },
        { quem: 'palestrante', texto: 'Com dez minutinhos na tomada, você ganha três horas de música.', esperado: { fato: 'carga_rapida', erro_claro: false } },
        { quem: 'palestrante', texto: 'Ele conecta no notebook e no celular ao mesmo tempo.', esperado: { fato: 'conexao', erro_claro: false } },
        { quem: 'palestrante', texto: 'E vem em cinco cores, pra combinar com tudo.', esperado: { fato: 'cores', erro_claro: true } },
      ],
    },
    {
      titulo: 'Audience questions',
      falas: [
        { quem: 'plateia', texto: 'Quanto vai custar?', esperado: { fato: ['preco', 'nenhum'], erro_claro: false } },
        { quem: 'palestrante', texto: 'Na pré-venda, sai por 499 reais.', esperado: { fato: 'preco', erro_claro: false } },
        { quem: 'plateia', texto: 'E a garantia, como fica?', esperado: { fato: ['garantia', 'nenhum'], erro_claro: false } },
        { quem: 'palestrante', texto: 'Garantia de dois anos, direto com a gente.', esperado: { fato: 'garantia', erro_claro: true } },
        { quem: 'palestrante', texto: 'E todo X2 é montado aqui no Brasil, em Manaus.', esperado: { fato: 'fabricacao', erro_claro: false } },
      ],
    },
    {
      titulo: 'Fine print',
      falas: [
        { quem: 'palestrante', texto: 'Eu acho que é o fone mais bonito que a gente já fez.', esperado: { fato: 'nenhum', erro_claro: false } },
        { quem: 'palestrante', texto: 'Com o cancelamento de ruído ligado, a bateria segura as mesmas 30 horas.', esperado: { fato: 'bateria', erro_claro: true } },
        { quem: 'plateia', texto: 'Dá pra usar na academia, suando?', esperado: { fato: ['agua', 'nenhum'], erro_claro: false } },
        { quem: 'palestrante', texto: 'Pode sim: suor e respingo ele aguenta tranquilo.', esperado: { fato: 'agua', erro_claro: false } },
      ],
    },
  ],
};

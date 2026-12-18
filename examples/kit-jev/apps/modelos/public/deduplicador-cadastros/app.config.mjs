// Record Deduplicator — "is this the same person?" across two lists, even with a nickname, a typo and a different format.
// To adapt: put the two lists (side 'a' and 'b') and the candidate pairs (paresDemo) that your code finds by
// simple similarity (same city, same area code, same initials). Jev decides the cases no rule can settle.
export default {
  id: 'deduplicador-cadastros',
  titulo: 'Record Deduplicator',
  emoji: '🧬',
  categoria: 'dados',
  ordem: 43,
  resumo: 'It merges duplicate records across two lists, even with nicknames, typos and a different email address.',
  descricao: '"Zé Carlos Lima" and "José C. de Lima" are the same person? Text rules cannot settle it. Jev compares every candidate pair and returns the probability that they are the same person; green rows link the ones it should merge, and anything in doubt is not merged on its own.',
  marcas: ['volume', 'threshold'],
  motor: 'pares',
  tema: { acento: '#14b8a6', acento2: '#60a5fa' },

  contexto: { tarefa: 'merge the October event list into the old CRM without creating a duplicate contact' },

  decisoes: [
    {
      id: 'mesmo', tipo: 'noul', titulo: 'Mesma pessoa',
      pergunta: 'Are records A and B the SAME person, despite differences in nickname, abbreviation, accent, phone format or a new email address?',
    },
    {
      id: 'diferenca', tipo: 'choice', titulo: 'Main difference',
      pergunta: 'What is the main difference between the two records?',
      opcoes: [
        { id: 'apelido', rotulo: 'nickname/abbreviation', icone: '🏷️', desc: 'name written another way (nickname, abbreviation, missing surname)' },
        { id: 'digitacao', rotulo: 'typo', icone: '⌨️', desc: 'swapped letters, missing accent' },
        { id: 'contato', rotulo: 'new contact info', icone: '📇', desc: 'email or phone changed' },
        { id: 'outra_pessoa', rotulo: 'different person', icone: '👥', desc: 'looks alike, but they are different people' },
        { id: 'nenhuma', rotulo: 'practically identical', icone: '🟰', desc: 'almost nothing changes' },
      ],
    },
  ],

  pares: {
    decisao: 'mesmo',
    limiar: 0.7,
    lote: 5,
    ritmo: 1300,
    rotuloA: 'Old CRM',
    rotuloB: 'October event list',
    rotuloSim: 'same person',
    rotuloNao: 'different people',
    rotuloSimCurto: 'merge',
    rotuloNaoCurto: 'keep separate',
    tituloLista: 'Pairs evaluated (merge only above 70%)',
    cartao: { titulo: 'nome', subtitulo: 'contato', texto: 'extra' },
  },

  dados: [
    { id: 'a1', lado: 'a', nome: 'José Carlos de Lima', contato: 'jose.lima@gmail.com · (31) 99876-1122', extra: 'Belo Horizonte · cliente desde 2021' },
    { id: 'a2', lado: 'a', nome: 'Mariana Albuquerque', contato: 'mari.albuq@hotmail.com · (11) 98123-4455', extra: 'São Paulo · comprou o curso de Excel' },
    { id: 'a3', lado: 'a', nome: 'Fernanda Rocha Martins', contato: 'fernanda@rochamartins.adv.br · (21) 3344-9988', extra: 'Rio de Janeiro · escritório de advocacia' },
    { id: 'a4', lado: 'a', nome: 'Ricardo Teixeira', contato: 'ricardo.teixeira@empresa.com · (41) 99911-0000', extra: 'Curitiba · gerente comercial' },
    { id: 'a5', lado: 'a', nome: 'Ana Paula Souza', contato: 'anapaula.souza@gmail.com · (31) 98888-1212', extra: 'Contagem · professora' },
    { id: 'a6', lado: 'a', nome: 'Luiz Henrique Prado', contato: 'lhprado@uol.com.br · (19) 99700-3030', extra: 'Campinas · dono de padaria' },
    { id: 'a7', lado: 'a', nome: 'Beatriz Nogueira', contato: 'bia.nogueira@gmail.com · (85) 98111-2323', extra: 'Fortaleza · designer' },
    { id: 'b1', lado: 'b', nome: 'Zé Carlos Lima', contato: 'zecarlos.lima@outlook.com · 31 99876 1122', extra: 'BH · veio pelo Instagram' },
    { id: 'b2', lado: 'b', nome: 'José Lima', contato: 'jlima.contabil@gmail.com · (62) 99123-8877', extra: 'Goiânia · contador' },
    { id: 'b3', lado: 'b', nome: 'Mariana Albuquerqe', contato: 'mari.albuq@hotmail.com · (11) 98123-4455', extra: 'SP · participou do workshop' },
    { id: 'b4', lado: 'b', nome: 'Dra. Fernanda R. Martins', contato: 'contato@rochamartins.adv.br · (21) 3344-9988', extra: 'RJ · advogada' },
    { id: 'b5', lado: 'b', nome: 'Ricardo Teixeira Filho', contato: 'ricardinho.tx@gmail.com · (41) 98444-5656', extra: 'Curitiba · estudante de 19 anos' },
    { id: 'b6', lado: 'b', nome: 'Ana P. Souza', contato: 'anapaula.souza@gmail.com · (31) 98888-1212', extra: 'Contagem/MG' },
    { id: 'b7', lado: 'b', nome: 'Luis Henrique Prado', contato: 'padaria.prado@gmail.com · (19) 99700-3030', extra: 'Campinas · Padaria Prado' },
    { id: 'b8', lado: 'b', nome: 'Beatriz Nogueira Lopes', contato: 'beatriz.lopes@studio.com · (11) 97777-1010', extra: 'São Paulo · fotógrafa' },
  ],

  paresDemo: [
    ['a1', 'b1'], ['a1', 'b2'], ['a2', 'b3'], ['a3', 'b4'], ['a4', 'b5'],
    ['a5', 'b6'], ['a6', 'b7'], ['a7', 'b8'], ['a2', 'b6'], ['a4', 'b1'],
  ],
};

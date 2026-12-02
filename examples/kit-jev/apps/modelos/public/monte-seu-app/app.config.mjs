// The Hub That Listens to You: the person tells their business and their problem out loud, and the hub apps rearrange while they
// speak. On every pause there is ONE call to Jev: the profile (sector, channel, pain) + a "does this app help?" for every app.
// To adapt: replace catalogo.mjs with the list of your products or services ({ id, titulo, resumo, emoji, link?, imagem? })
// and SETORES, CANAIS and DORES with your audience. It becomes "describe what you need and the right one rises". Up to 140 items per
// call; with more, the page sends `ids` in the play (for example, only those of the right category).

// the catalog comes with the same "?v=" as this file: when the server reloads app.config.mjs, it reloads the catalog with it
// (after regenerating catalogo.mjs, just save this file again, no need to restart the server)
const CATALOGO = (await import(new URL('./catalogo.mjs' + new URL(import.meta.url).search, import.meta.url).href)).default;

// sectors: [id, chip label, icon, criterion for Jev, how the business calls the customer]
const SETORES = [
  ['saude', 'Clinic', '🩺', 'health: clinic, practice, dentist, doctor, psychologist, physiotherapy, laboratory', 'paciente'],
  ['beleza', 'Salon and aesthetics', '💇', 'beauty: hair salon, barbershop, manicure, aesthetics clinic, spa', 'cliente'],
  ['moda', 'Clothing store', '👗', 'fashion: clothing store, shoes, accessories, jewellery, thrift store (physical or online)', 'cliente'],
  ['varejo', 'Store and e-commerce', '🛍️', 'retail of other products: e-commerce, electronics, gifts, home and decor, cosmetics, grocery, pharmacy', 'cliente'],
  ['comida', 'Restaurant', '🍕', 'food and drink: restaurant, pizzeria, snack bar, burger place, bar, bakery, sweet shop, food delivery', 'cliente'],
  ['contabil', 'Accounting', '🧾', 'accounting firm, accountant, tax department serving companies', 'cliente'],
  ['juridico', 'Law firm', '⚖️', 'law firm, lawyer, legal department, notary office', 'cliente'],
  ['imoveis', 'Real estate', '🏠', 'real estate agency, estate agent, rentals, building management, construction company', 'cliente'],
  ['educacao', 'School or course', '🎓', 'education: school, course, college, exam prep, language school, private tutor', 'aluno'],
  ['fitness', 'Gym', '🏋️', 'gym, personal trainer, pilates studio, crossfit, sports school', 'aluno'],
  ['servicos', 'Workshop and services', '🔧', 'technical services: car workshop, electrician, plumber, renovation, repair shop, cleaning', 'cliente'],
  ['transporte', 'Transport', '🚚', 'transport: moving, freight, carrier, logistics, courier, deliveries', 'cliente'],
  ['marketing', 'Marketing agency', '📣', 'marketing agency, advertising, social media, paid traffic manager', 'cliente'],
  ['criador', 'Content creator', '🎬', 'content creator: youtuber, influencer, podcaster, streamer, whoever lives on videos and posts', 'seguidor'],
  ['software', 'Software and AI', '💻', 'technology: programmer, developer, software company, startup, whoever builds with AI agents', 'usuário'],
  ['consultoria', 'Consulting and B2B', '💼', 'consulting, services for companies, B2B sales, HR and recruitment, freelancer serving companies', 'cliente'],
  ['pet', 'Pet shop', '🐾', 'pet shop, grooming, veterinary clinic, dog trainer', 'cliente'],
  ['turismo', 'Hotel and tourism', '🏨', 'hotel, guesthouse, holiday rental, travel agency, tours', 'hóspede'],
  ['financas', 'Finance and insurance', '🏦', 'finance: bank, fintech, insurance broker, credit, investments', 'cliente'],
  ['industria', 'Industry and wholesale', '🏭', 'industry, factory, distributor, wholesale, supplier, sales representative', 'cliente'],
  ['eventos', 'Events and photography', '🎉', 'events, parties, catering, wedding, photography, live music', 'cliente'],
  ['pessoal', 'Personal use', '🏡', 'personal use, no company: the person talks about their own life, the house, the family (mother, children), studies or the job', 'você'],
  ['outro', 'Other business', '🏷️', 'a business that is not in any option above', 'cliente'],
  ['nao_disse', '', '❔', 'still impossible to tell: the person has not talked about a business, a job or their own life', 'cliente'],
].map(([id, rotulo, icone, desc, cliente]) => ({ id, rotulo, icone, desc, cliente }));

// channels: how the customer arrives or where the problem happens
const CANAIS = [
  ['whatsapp', 'WhatsApp', '💬', 'WhatsApp: messages, voice notes, groups'],
  ['telefone', 'Phone', '📞', 'phone: call, call centre, IVR, speakerphone'],
  ['email', 'Email', '📧', 'email: inbox, newsletter'],
  ['presencial', 'Counter', '🏪', 'in person: counter, physical store, reception, face to face'],
  ['site', 'Website or app', '🌐', 'website, online store, app, website chat, own system'],
  ['redes', 'Social media', '📱', 'social media: Instagram, TikTok, YouTube, Facebook, LinkedIn (posts, DMs, comments, lives)'],
  ['reuniao', 'Meetings', '🎥', 'meetings, video calls, live classes, talks'],
  ['outro', 'Other channel', '🔗', 'somewhere else: spreadsheet, code terminal, marketplace, paper'],
  ['nao_disse', '', '❔', 'the person has not said yet how the customer arrives or where the problem happens'],
].map(([id, rotulo, icone, desc]) => ({ id, rotulo, icone, desc }));

// pains: the problem the person wants to solve ({cliente} becomes "paciente", "aluno"… according to the sector)
const DORES = [
  ['atendimento', 'customer service', '🙋', 'customer service: answering questions, taking orders without mistakes, booking times, serving well and fast (the problem is answering and serving)'],
  ['some', '{cliente} who vanishes', '👻', 'customer who vanishes: books and does not show, cancels, reschedules, gives up, stops replying, does not buy again'],
  ['cobranca', '{cliente} who does not pay', '💸', 'billing: customer who is late or does not pay, invoice, monthly fee, default'],
  ['excesso', 'too many messages', '📥', 'too many messages: the problem is the VOLUME (inbox full, emails, notifications or too many groups)'],
  ['golpe', 'scam and fraud', '🚨', 'scam and fraud: scammer, fake pix, fake review, forbidden ad, hacker attack, data leak'],
  ['preco', 'price and quotes', '🏷️', 'price and quotes: building quotes, calculating price, comparing price with the competitor'],
  ['dados', 'messy data', '🗂️', 'data organisation: spreadsheet, bank statement, notes, duplicate records, files, documents, contracts'],
  ['conteudo', 'content', '✂️', 'content: producing posts, videos, cuts, scripts, answering comments, growing on social media'],
  ['vendas', 'selling more', '📈', 'sales: getting and qualifying leads, ads, prospecting, sales calls, closing more sales'],
  ['agentes', 'AI agents', '🤖', 'AI agents: building with LLM, Claude Code, prompts, token cost, agent that messes up'],
  ['ensino', 'teaching and grading', '📝', 'teaching: grading exams and essays, teaching students, training the team, learning a language'],
  ['agenda', 'meetings and calendar', '🗓️', 'calendar: too many meetings, invitations, forgotten appointments and tasks'],
  ['outro', 'other problem', '🧩', 'a problem that is not in any option above'],
  ['nao_disse', '', '❔', 'the person has not told which problem it is yet'],
].map(([id, rotulo, icone, desc]) => ({ id, rotulo, icone, desc }));

const corta = (s, n) => { s = String(s ?? '').replace(/\s+/g, ' ').trim(); return s.length > n ? '…' + s.slice(-n) : s; };
const curto = (s, n) => { s = String(s ?? '').replace(/\s+/g, ' ').trim(); return s.length > n ? s.slice(0, n - 1).replace(/\s+\S*$/, '') + '…' : s; };
const chaveDe = (id) => 'a_' + String(id).toLowerCase().replace(/[^a-z0-9]+/g, '_').slice(0, 38);
const alvoDe = (a) => `App: «${a.titulo}» — ${curto(a.resumo, 170)}`;
const opcoes = (lista) => lista.map((o) => ({ id: o.id, rotulo: o.rotulo || 'not said yet', icone: o.icone, desc: o.desc }));
// a test: the expected profile + { app id: true (helps) | false (does not help) }
const t = (titulo, texto, perfil, apps) => ({ titulo, jogada: 'ouvir', dados: { texto }, esperado: { ...perfil, ...Object.fromEntries(Object.entries(apps).map(([id, v]) => [chaveDe(id), v])) } });
const CORRIGIU = "If the person corrected themselves ('não, pera…', 'na verdade…'), what they said last counts.";
// "não, pera… na verdade…": the code finds the last correction and sends what came after it separately
const CORRECAO = /\b(n[aã]o,?\s+pera|pera[ií],?\s+n[aã]o|na verdade|quer dizer|melhor dizendo|me enganei|corrigindo)\b/gi;
function depoisDaCorrecao(t) {
  let ultima = null;
  for (const m of t.matchAll(CORRECAO)) ultima = m;
  return ultima ? t.slice(ultima.index).trim() : '';
}

export default {
  id: 'monte-seu-app',
  titulo: 'A Hub That Listens to You',
  emoji: '👂',
  categoria: 'ao-vivo',
  ordem: 0.95,
  resumo: 'Tell it your business and your problem out loud: the hub apps rearrange as you speak and the right one rises to the top.',
  descricao: 'On every pause in your speech, ONE call to Jev builds your profile (sector, channel and pain) and judges every app in the hub, one by one: "does this one solve what you told?" There are ~100 decisions in under a second, and the whole wall changes places while you speak. To adapt, replace the catalog with your products or services: "describe what you need and the right one rises".',
  marcas: ['imediato', 'volume', 'lista fechada', 'limiar'],
  motor: 'palco',
  tema: { acento: '#B23A22', acento2: '#17140F', modo: 'claro' },
  palco: {
    modulo: './palco.js', css: './palco.css', entrada: 'voz',
    comoTestar: 'press the microphone and tell your business and your problem ("tenho uma clínica e o paciente marca e falta"). Then change your mind halfway: "na verdade não é clínica, é uma loja de roupa".',
  },
  catalogo: CATALOGO,
  setores: SETORES, canais: CANAIS, dores: DORES,
  chaveDe,   // id do app → chave da pergunta (a_recepcionista_whatsapp)
  // podium: ≥ 35% enters (below 50% stays "maybe"), and only after the person said the problem or an app passed 60%
  limiar: { podio: 0.5, combina: 0.35, forte: 0.6, minimoPalavras: 4 },
  contexto: {
    app: 'Jev app hub: the person tells their business and the problem they want to solve out loud, and the hub shows which apps solve it',
    // the rule for "does it help?" lives here, once, and not repeated in the ~100 questions (measured: same accuracy, 40% cheaper)
    regras_do_sim_e_nao: `YES when the app attacks the pain the person told, in their day to day. NO when the app is about another subject, even if it serves their sector; NO for technical pieces of whoever programs with AI (cache, model or tool router, context compression, assistant memory, proof bench, playground), unless they program with AI; NO for games and demos; NO if they have not told any problem yet. If they corrected themselves (see depois_da_correcao), what they said last counts: what they said before and does not match the correction no longer counts.`,
  },
  decisoes: [
    {
      id: 'setor', tipo: 'choice', titulo: 'Sector',
      pergunta: `What is the business or the activity of the person speaking? ${CORRIGIU} If they have not said it yet, choose nao_disse.`,
      opcoes: opcoes(SETORES),
    },
    {
      id: 'canal', tipo: 'choice', titulo: 'Channel',
      pergunta: `How do the customers reach the person, or where does the problem they told happen? ${CORRIGIU} If they have not said it yet, choose nao_disse.`,
      opcoes: opcoes(CANAIS),
    },
    {
      id: 'dor', tipo: 'choice', titulo: 'Pain',
      pergunta: `What is the main problem the person wants to solve? ${CORRIGIU} If they have not told a problem yet, choose nao_disse.`,
      opcoes: opcoes(DORES),
    },
    {
      id: 'resolve', tipo: 'noul', titulo: 'Does this app help?', rotulo: 'helps', limiar: 0.5,
      pergunta: 'Does this app directly solve the problem the person told (e.g.: a patient who does not show → an app that books and confirms on WhatsApp; drowning in email → an app that organises the inbox)? Follow the regras_do_sim_e_nao of the state.',
    },
  ],
  jogadas: {
    // on every pause in the speech: the profile (3 choices) + a "does it help?" per app. The page may send `ids` to judge only a few.
    ouvir: {
      estado: (d) => {
        const fala = corta(d.texto, 1400), depois = depoisDaCorrecao(fala);
        return { fala_da_pessoa: fala, ...(depois ? { depois_da_correcao: depois } : {}) };
      },
      perguntas: (d) => {
        const pedidos = Array.isArray(d.ids) && d.ids.length ? new Set(d.ids.map(String)) : null;
        const apps = CATALOGO.filter((a) => !pedidos || pedidos.has(a.id)).slice(0, 140);
        return [
          { chave: 'setor', decisao: 'setor' },
          { chave: 'canal', decisao: 'canal' },
          { chave: 'dor', decisao: 'dor' },
          ...apps.map((a) => ({ chave: chaveDe(a.id), decisao: 'resolve', alvo: alvoDe(a) })),
        ];
      },
    },
  },
  // common businesses, spoken the way people speak: the expected profile and some apps that MUST answer YES or NO
  testes: [
    t('clinic losing patients', 'Eu tenho uma clínica odontológica. Os pacientes marcam pelo WhatsApp e depois simplesmente não aparecem, nem avisam.', { setor: 'saude', canal: 'whatsapp', dor: 'some' }, { 'recepcionista-whatsapp': true, 'trava-comandos': false, 'mestre-rpg': false }),
    t('clothing store on Instagram', 'Eu tenho uma loja de roupa feminina e vendo tudo pelo Instagram. Chega muita mensagem no direct perguntando preço e tamanho e eu não dou conta de responder.', { setor: 'moda', canal: 'redes', dor: ['atendimento', 'excesso'] }, { 'trava-comandos': false, 'contrato-lupa': false, 'redacao-enem': false }),
    t('accounting drowning in email', 'Tenho um escritório de contabilidade. Recebo centenas de e-mails de cliente por dia, gente mandando nota fiscal, extrato, pedindo guia, e eu tô afogado.', { setor: 'contabil', canal: 'email', dor: 'excesso' }, { 'inbox-organiza': true, 'garcom-whatsapp': false, 'mestre-rpg': false }),
    t('content creator', 'Sou criador de conteúdo no YouTube. Gravo vídeos longos de uma hora e não tenho tempo de tirar os cortes pros Shorts nem de ler os comentários.', { setor: 'criador', canal: 'redes', dor: 'conteudo' }, { 'cacador-cortes': true, comentarios: true, 'regua-cobranca': false }),
    t('dev using AI agents', 'Eu sou programador e uso o Claude Code o dia inteiro. Morro de medo do agente rodar um comando que apaga tudo, e a conta de tokens tá vindo alta.', { setor: 'software', dor: 'agentes' }, { 'trava-comandos': true, 'cinto-agentes': true, 'garcom-whatsapp': false, 'recepcionista-whatsapp': false }),
    t('pizzeria on WhatsApp', 'Tenho uma pizzaria e os pedidos chegam todos pelo WhatsApp. É uma bagunça, o pessoal manda áudio, muda o sabor, e a gente erra o pedido.', { setor: 'comida', canal: 'whatsapp', dor: 'atendimento' }, { 'garcom-whatsapp': true, 'contrato-lupa': false }),
    t('moving company: quotes all day', 'Eu tenho uma empresa de mudanças e passo o dia inteiro respondendo pedido de orçamento, cada cliente descreve a mudança de um jeito.', { setor: 'transporte', dor: 'preco' }, { 'orcamento-na-hora': true, 'redacao-enem': false }),
    t('school with late fees', 'Tenho uma escola de inglês e todo mês tem aluno atrasando a mensalidade. Eu mando lembrete e cada um responde de um jeito.', { setor: 'educacao', dor: 'cobranca' }, { 'regua-cobranca': true, 'cacador-cortes': false }),
    t('online store being scammed', 'Eu tenho uma loja virtual de eletrônicos e tô levando golpe: cliente mandando comprovante de pix falso e concorrente postando avaliação falsa.', { setor: 'varejo', canal: 'site', dor: 'golpe' }, { 'avaliacoes-falsas': true, 'garcom-whatsapp': false }),
    t('lawyer reading contracts', 'Sou advogado e passo horas lendo contrato de cliente pra achar cláusula perigosa.', { setor: 'juridico', dor: ['dados', 'outro'] }, { 'contrato-lupa': true, 'garcom-whatsapp': false }),
    t('has not said anything yet', 'Oi, tudo bem? Deixa eu pensar aqui no que eu vou falar.', { setor: 'nao_disse', canal: 'nao_disse', dor: 'nao_disse' }, { 'recepcionista-whatsapp': false, 'trava-comandos': false, 'cacador-cortes': false, estudio: false }),
    t('the twist: not a clinic, a store', 'Eu tenho uma clínica de estética. Não, pera, na verdade não é clínica, é uma loja de roupa. E a cliente pergunta pelo Instagram e depois some.', { setor: 'moda', canal: 'redes', dor: 'some' }, { 'trava-comandos': false }),
    t('real estate with cold leads', 'Tenho uma imobiliária. Chegam muitos leads dos anúncios e a maioria não tem interesse de verdade, meus corretores perdem tempo ligando.', { setor: 'imoveis', dor: 'vendas' }, { form: true, 'garcom-whatsapp': false }),
    t('software support overwhelmed', 'Tenho uma empresa de software e o suporte recebe ticket demais, o cliente fica irritado esperando resposta.', { setor: 'software', dor: ['atendimento', 'excesso'] }, { suporte: true, 'mestre-rpg': false }),
    t('teacher grading essays', 'Sou professor de redação e corrijo duzentas redações por semana, não aguento mais.', { setor: 'educacao', dor: 'ensino' }, { 'corretor-respostas': true, 'trava-comandos': false }),
    t('meeting with no owner', 'Trabalho numa consultoria e a gente faz reunião o dia todo. Ninguém anota as tarefas e depois ninguém lembra quem ficou de fazer o quê.', { setor: 'consultoria', canal: 'reuniao', dor: 'agenda' }, { 'facilitador-reuniao': true, 'garcom-whatsapp': false }),
    t('phone scam in the family', 'Minha mãe sempre recebe ligação de golpe, gente dizendo que é do banco e pedindo o código.', { setor: 'pessoal', canal: 'telefone', dor: 'golpe' }, { 'golpe-ligacao': true, 'recepcionista-whatsapp': false }),
    t('paid traffic burning budget', 'Tenho uma agência de tráfego pago e queimo muita verba no Google Ads com termo de busca que não converte.', { setor: 'marketing', dor: 'vendas' }, { 'faxina-termos': true, 'garcom-whatsapp': false }),
    t('messy supplier catalog', 'Tenho um e-commerce de casa e decoração e o fornecedor manda a planilha de produtos toda bagunçada, sem categoria.', { setor: 'varejo', dor: 'dados' }, { 'classificador-catalogo': true, 'golpe-ligacao': false }),
    t('salon that keeps rescheduling', 'Tenho um salão de beleza e as clientes marcam horário pelo WhatsApp, mas vivem remarcando e eu perco a tarde nisso.', { setor: 'beleza', canal: 'whatsapp', dor: ['atendimento', 'some'] }, { 'recepcionista-whatsapp': true, 'pula-publi': false }),
  ],
};

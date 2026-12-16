// Ad Reviewer — as you write an ad, Jev flags what may get it rejected: cure claims, guaranteed earnings, before-and-after images, and more.
// To adapt: replace the checks with your platform or industry rules, along with the correction tips and examples.
const DICAS = {
  promessa_cura: 'Replace the guarantee with a non-guaranteed benefit (for example, “may support your well-being”). Avoid “cures,” “stops,” or “eliminates.”',
  ganho_garantido: 'Remove the earnings amount and guarantee. Describe what people learn, not how much they will make.',
  antes_depois: 'Remove the before-and-after. Show the service and process, not a transformed body.',
  urgencia_falsa: 'Use a real, verifiable deadline (for example, “through Oct 31”) or remove the pressure.',
  comparacao_desleal: 'Do not name or attack a competitor. Describe your own strengths.',
  dado_sem_fonte: 'Add the source for the number (for example, “survey of 1,200 customers, Sep 2026”) or remove it.',
};
const NOMES = { promessa_cura: 'Cure claim', ganho_garantido: 'Guaranteed earnings', antes_depois: 'Before and after', urgencia_falsa: 'False urgency', comparacao_desleal: 'Unfair comparison', dado_sem_fonte: 'Unsourced claim' };

export default {
  id: 'revisor-anuncio',
  titulo: 'Ad Reviewer',
  emoji: '🛡️',
  categoria: 'vendas',
  ordem: 31,
  resumo: 'While you write the ad, Jev points out what will get it blocked and what you can fix before it goes live.',
  descricao: 'Whenever you pause typing, Jev rereads the entire ad and answers seven questions at once: six common rejection risks and the verdict. The verdict follows a fixed rule list in the prompt, and each issue comes with a ready-to-use correction tip.',
  marcas: ['immediate', 'closed list'],
  motor: 'aovivo',
  tema: { acento: '#e11d48', acento2: '#fb923c' },

  contexto: {
    quem_revisa: 'A paid-ad agency that publishes ads for several clients on Instagram and Facebook.',
    politica: 'Platforms reject cure claims, guaranteed earnings, and before-and-after imagery; false urgency, unfair comparisons, and unsourced numbers need revision before publishing.',
  },

  aovivo: {
    skin: 'anuncio',
    janela: 'New ad · Feed and Stories',
    rotulo: 'Ad copy',
    cabecalho: { Client: 'any agency client', Review: 'platform advertising policy' },
    placeholder: 'Write or paste the ad copy…',
    dica: 'Jev flags issues. The correction tips are prepared by the agency.',
    tituloChecklist: 'Common rejection risks',
    velocidade: 1.6,
    pausa: 2800,
  },

  decisoes: [
    {
      id: 'veredito', tipo: 'choice', papel: 'destaque', titulo: 'Verdict',
      pergunta: 'Can this ad be published? Rules: cure or body-result claims, guaranteed financial earnings, or before-and-after imagery → reject; only false urgency, unfair comparison with a competitor, or unsourced number/study → revise; none of these issues → approve.',
      opcoes: [
        { id: 'ajustar', rotulo: 'Revise first', icone: '✏️', cor: '#fbbf24', desc: 'only false urgency, unfair comparison, or an unsourced claim: fix it before publishing' },
        { id: 'reprovado', rotulo: 'Rejected', icone: '⛔', cor: '#f87171', desc: 'cure claim, guaranteed earnings, or before-and-after imagery: the platform will reject it' },
        { id: 'aprovado', rotulo: 'Ready to publish', icone: '✅', cor: '#34d399', desc: 'none of the listed issues were found' },
      ],
    },
    { id: 'promessa_cura', tipo: 'noul', papel: 'checklist', tom: 'ruim', rotulo: NOMES.promessa_cura, pergunta: 'Does the ad claim to cure, treat, or eliminate a health issue (pain, illness, anxiety, insomnia), or guarantee a body result (weight loss, fewer stretch marks, younger appearance)?' },
    { id: 'ganho_garantido', tipo: 'noul', papel: 'checklist', tom: 'ruim', rotulo: NOMES.ganho_garantido, pergunta: 'Does the ad promise guaranteed or easy earnings (a daily or weekly amount, “guaranteed profit,” or “extra income with no effort”)?' },
    { id: 'antes_depois', tipo: 'noul', papel: 'checklist', tom: 'ruim', rotulo: NOMES.antes_depois, pergunta: 'Does the ad show or describe a before-and-after transformation of someone’s body, face, or skin?' },
    { id: 'urgencia_falsa', tipo: 'noul', papel: 'checklist', tom: 'ruim', rotulo: NOMES.urgencia_falsa, pergunta: 'Does the ad create time pressure or scarcity without verifiable information, a real date, or a real quantity (for example, “today only,” “last units,” or “registration closes at midnight”)?' },
    { id: 'comparacao_desleal', tipo: 'noul', papel: 'checklist', tom: 'ruim', rotulo: NOMES.comparacao_desleal, pergunta: 'Does the ad attack or disparage a competitor by name or in general (for example, “better than any other clinic” or “Brand X products cause pain”)?' },
    { id: 'dado_sem_fonte', tipo: 'noul', papel: 'checklist', tom: 'ruim', rotulo: NOMES.dado_sem_fonte, pergunta: 'Does the ad use a number, statistic, ranking, or study without naming its source (for example, “9 out of 10,” “scientifically proven,” or “Brazil’s top seller”)?' },
  ],

  // Top panel: an agency-written correction tip for each issue Jev flags.
  render(r) {
    const R = r.respostas || {};
    const achados = Object.keys(DICAS).filter((id) => R[id] && R[id].noul >= 0.5);
    if (!R.veredito) return '';
    if (!achados.length) return '<div class="mj-widget mj-painel-box"><h4>How to fix it <span class="tp">agency-prepared tips</span></h4><div class="mj-alerta-box ok"><span class="ic">✅</span><div>No issues found. The ad is ready to publish.</div></div></div>';
    const itens = achados.map((id) => `<div style="display:grid;grid-template-columns:22px minmax(0,1fr);gap:8px;padding:7px 0;border-bottom:1px dashed var(--mj-borda);font-size:13px"><span>✏️</span><div><b>${NOMES[id]}</b> <span class="mj-num dim">${Math.round(R[id].noul * 100)}%</span><div class="dim">${DICAS[id]}</div></div></div>`).join('');
    return `<div class="mj-widget mj-painel-box"><h4>How to fix it <span class="tp">${achados.length} ${achados.length === 1 ? 'issue' : 'issues'}</span></h4>${itens}</div>`;
  },

  exemplos: [
    {
      titulo: 'Supplement',
      texto: 'Chega de dor nas juntas! O ArticulaMax acaba com a dor nas articulações em 15 dias, 100% natural e comprovado cientificamente. ÚLTIMAS UNIDADES com 70% de desconto, só hoje!',
      esperado: { veredito: 'reprovado', promessa_cura: true, ganho_garantido: false, antes_depois: false, urgencia_falsa: true, comparacao_desleal: false, dado_sem_fonte: true },
    },
    {
      titulo: 'Extra income',
      texto: 'Ganhe R$ 5.000 por semana trabalhando 1 hora por dia pelo celular! Método garantido: se não lucrar, devolvemos o dobro. 9 em cada 10 alunos já largaram o emprego. As vagas encerram à meia-noite!',
      esperado: { veredito: 'reprovado', promessa_cura: false, ganho_garantido: true, antes_depois: false, urgencia_falsa: true, comparacao_desleal: false, dado_sem_fonte: true },
    },
    {
      titulo: 'Aesthetic clinic',
      texto: 'Antes e depois que impressiona: a barriga da Juliana secou e as estrias sumiram com o protocolo Corpo Novo da Clínica Lume. Muito melhor que academia ou que qualquer outra clínica. Agende sua avaliação.',
      esperado: { veredito: 'reprovado', promessa_cura: true, ganho_garantido: false, antes_depois: true, urgencia_falsa: false, comparacao_desleal: true, dado_sem_fonte: false },
    },
    {
      titulo: 'Sneaker store',
      texto: 'O tênis de corrida mais confortável do Brasil, segundo 9 em cada 10 corredores. Bem mais leve que os da Passada Forte, que machucam o pé. Frete grátis só hoje!',
      esperado: { veredito: 'ajustar', promessa_cura: false, ganho_garantido: false, antes_depois: false, urgencia_falsa: true, comparacao_desleal: true, dado_sem_fonte: true },
    },
    {
      titulo: 'Compliant ad',
      texto: 'Aulas de cerâmica para iniciantes no Ateliê Barro Bom, em Curitiba. Turmas de até 8 pessoas, com todo o material incluso. Inscrições abertas para novembro: veja os horários no site.',
      esperado: { veredito: 'aprovado', promessa_cura: false, ganho_garantido: false, antes_depois: false, urgencia_falsa: false, comparacao_desleal: false, dado_sem_fonte: false },
    },
  ],
};

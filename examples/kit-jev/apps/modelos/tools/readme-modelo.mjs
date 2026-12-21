// README for a model exported by Kit Jev (node kit/jev-kit.mjs export <id>).
import { listaOpcoesNode } from './util-node.mjs';

export function readmeDoModelo(spec) {
  const decs = (spec.decisoes || []).map((d) => {
    let det = '';
    if (d.tipo === 'choice') det = listaOpcoesNode(d, spec).map((o) => `\`${o.id}\``).join(', ');
    if (d.tipo === 'score') det = (d.niveis || []).map((n) => (typeof n === 'string' ? n : n.rotulo)).join(' → ');
    if (d.tipo === 'noul') det = `yes or no (threshold ${d.limiar ?? 0.5})`;
    return `| \`${d.id}\` | ${d.tipo} | ${String(d.pergunta).replace(/\|/g, '/').replace(/\n/g, ' ')} | ${det} |`;
  }).join('\n');
  const data = { fluxo: '`dados` (the sample items)', pares: '`dados` and `paresDemo`', aovivo: '`exemplos` (the demo texts)', conversa: '`roteiros` (the sample conversations)', agente: '`roteiros` (the agent scenarios)', provas: '`provas.exemplos`', laboratorio: '`laboratorio.presets`', palco: '`jogadas` (what the screen sends to Jev and which questions it answers) and the data at the top of the file' }[spec.motor] || 'the sample data';
  const stage = spec.motor === 'palco'
    ? `\n## Live: microphone, camera, and game\n- This app's screen lives in \`public/${(spec.palco?.modulo || 'palco.js').replace(/^\.\//, '')}\`.\n- Microphone and camera only work over \`https\` or at \`http://localhost\`. The browser asks for permission the first time.\n${spec.palco?.comoTestar ? `- How to test: ${spec.palco.comoTestar}\n` : ''}`
    : '';
  return `# ${spec.emoji} ${spec.titulo}

${spec.resumo}

${spec.descricao}

Exported by **Kit Jev**. Built with **Jev** (TypeSafe's decision model) through OpenRouter: it does not write text,
it receives data and questions and returns probabilities in a single pass, in ~0.3 s and for ~US$ 0.0001 per call.

## How to run
1. Install **Node.js 22** or newer (https://nodejs.org).
2. Copy \`.env.example\` to \`.env\` and paste your OpenRouter key: \`OPENROUTER_API_KEY=sk-or-...\`
3. In this folder: \`node server.mjs\` and open http://localhost:3000. Click **▶ See it working**.

\`gate.json\` is the kit stamp (your verified Hostinger VPS). Without it, the server does not start.

## How Jev decides here
| Decision | Type | Question | Options |
|---|---|---|---|
${decs || '| — | — | (this app builds its questions on screen) | — |'}

## How to adapt it to your case
Everything is in a single file: **\`public/app.config.mjs\`**.
- **\`contexto\`**: the rules and fixed data that Jev reads on every decision.
- **\`decisoes\`**: the questions Jev answers. The question text and each option's description **are your rule**.
- ${data}: replace them with yours.

Ask your agent: "adapt this app.config.mjs for my clinic / store / office".
${stage}
## What works (measured)
- describe each option concretely, with examples, without overlap;
- if there is a business rule, write the rule in the question;
- always offer an exit ("other", "none", "ask");
- math, dates, and value comparisons stay in your code (Jev is not a calculator);
- long text becomes short chunks; test with labeled examples before automating.

## To take it to production
- The key stays only on the server (\`.env\`); the browser never sees it.
- Replace the sample data with your source: email, WhatsApp, spreadsheet, database.
- Set the confidence threshold: above it the system acts on its own; below it a person decides.
- TypeSafe terms: do not use Jev responses to train another model.

## Files
- \`server.mjs\`: server (Node 22, no dependencies).
- \`decidir.mjs\`: builds Jev questions from \`app.config.mjs\`.
- \`public/app.config.mjs\`: the whole app (context, decisions, data).
- \`public/motor/\`: the interface (screens, animations, "What Jev sees" inspector).
`;
}

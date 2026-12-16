# Model demo translation review inventory

This list tracks content review by demo directory. Portuguese examples, evaluation inputs, spoken phrases, and stable IDs are intentionally preserved where the demo depends on them.

Reviewed: 25 of 83 demos. In progress: 1. Pending: 57.

| Demo | Review status |
| --- | --- |
| `agente-voz-turnos` | Reviewed; interface translated, sample dialogue retained |
| `ajudante-conceitos` | Reviewed; interface translated, sample dialogue retained |
| `alarme-crise-marca` | Reviewed; interface translated, test mentions retained |
| `antes-de-enviar` | Reviewed; interface translated, test emails retained |
| `antivazamento-prompt` | Reviewed; interface translated, test prompts retained |
| `assistente-voz-age` | Reviewed; English UI and decision guidance, Portuguese utterance examples retained for intent classification |
| `auditor-despesas` | Reviewed; English interface and policy, 18 Portuguese reimbursement fixtures retained with explicit audit exemptions; stable decision and data keys preserved |
| `auditor-ligacoes` | Reviewed; English interface, guidance, and call summary; 12 Portuguese dialogue turns retained as evaluation fixtures; speaker routing IDs unchanged |
| `avaliacoes-falsas` | Reviewed; interface translated, Portuguese review samples retained |
| `banco-de-provas` | Reviewed; English interface retained, Portuguese evaluation examples retained |
| `barra-comando` | Reviewed; interface translated, Portuguese command examples and data retained |
| `cacador-compromissos` | Reviewed; interface translated, Portuguese conversation samples retained |
| `cacador-cortes` | Reviewed; English interface, Portuguese transcript samples retained |
| `cache-semantico` | Reviewed; English UI, Portuguese cache questions retained as functional fixtures |
| `caixa-ferramenta` | Reviewed; interface translated, Portuguese command examples retained for parser behavior |
| `caixa-que-escuta` | Reviewed; interface translated, Portuguese dialogue retained for recognition tests |
| `casa-indiretas` | Reviewed; interface translated, Portuguese voice examples retained for recognition tests |
| `casamenteiro-networking` | Reviewed; interface translated, Portuguese attendee profiles retained as evaluation data |
| `cena-nasce` | In progress; scoped audit finds 27 files / 1,489 prose candidates. Separate English labels now resolve by stable catalog ID for 176 of 1,748 entries; the remaining 1,572 labels still fall back to Portuguese. Portuguese names and aliases remain untouched for speech recognition; `mochilinha` still resolves to ID `mochila`. Story and script dialogue remain Portuguese evaluation data. |
| `checagem-fonte` | Reviewed; English instructions, labels, alerts, and displayed source facts; Portuguese fact corpus and spoken evaluation scripts retained |
| `cinto-agentes` | Reviewed; English decision labels and fact captions; Portuguese customer requests and stable action IDs retained |
| `classificador-catalogo` | Reviewed; English category labels, decision guidance, and workflow text; Portuguese supplier-title fixtures and IDs retained |
| `colar-preencher` | Reviewed; English field and result labels; Portuguese parsing patterns and sample records retained for extraction behavior |
| `compactacao-instantanea` | Pending content review |
| `contrato-lupa` | Pending content review |
| `convenca-porteiro` | Pending content review |
| `conversacao-ingles` | Pending content review |
| `copiloto-live-commerce` | Pending content review |
| `corretor-respostas` | Pending content review |
| `deduplicador-cadastros` | Pending content review |
| `detector-falacias` | Pending content review |
| `editor-corta` | Reviewed in this pass |
| `extrato-categoriza` | Pending content review |
| `facilitador-reuniao` | Pending content review |
| `faq-nao-inventa` | Pending content review |
| `faxina-termos` | Pending content review |
| `filtro-feed` | Pending content review |
| `fonte-diz-isso` | Pending content review |
| `garcom-whatsapp` | Pending content review |
| `golpe-ligacao` | Pending content review |
| `inbox-organiza` | Pending content review |
| `jev-adivinha` | Reviewed; included as item 19 in the local Kit Jev catalog; 197 guess IDs are unique within each generated question, and the catalog description count was corrected from 196 |
| `jogo-le-voce` | Reviewed in this pass |
| `jornal-so-seu` | Pending content review |
| `memoria-escolhe` | Pending content review |
| `mesmo-produto` | Pending content review |
| `mestre-rpg` | Pending content review |
| `moderacao-marketplace` | Pending content review |
| `moderador-grupo` | Pending content review |
| `monitor-chatbot` | Pending content review |
| `monte-seu-app` | Pending content review |
| `narrador-futebol` | Pending content review |
| `navegador-hibrido` | Pending content review |
| `nlu-sem-treino` | Pending content review |
| `orcamento-na-hora` | Pending content review |
| `organizador-arquivos` | Pending content review |
| `painel-portugues` | Pending content review |
| `pegadinhas-checkout` | Pending content review |
| `pesquisa-temas` | Pending content review |
| `plateia-ao-vivo` | Pending content review |
| `playground` | Pending content review |
| `porteiro-notificacoes` | Pending content review |
| `projetos-freelancer` | Pending content review |
| `pula-publi` | Pending content review |
| `radar-noticias` | Pending content review |
| `raio-x-anuncios` | Pending content review |
| `recepcionista-whatsapp` | Pending content review |
| `redacao-enem` | Pending content review |
| `regua-cobranca` | Pending content review |
| `responde-com-fonte` | Pending content review |
| `revisor-anuncio` | Pending content review |
| `revisor-regras-codigo` | Pending content review |
| `roteador-ferramentas` | Pending content review |
| `roteador-modelos` | Pending content review |
| `secretaria-agenda` | Pending content review |
| `sinais-compra` | Pending content review |
| `slides-seguem` | Pending content review |
| `termometro-prompt` | Pending content review |
| `trava-comandos` | Pending content review |
| `treino-atendimento` | Pending content review |
| `tutor-equivoco` | Pending content review |
| `ura-que-entende` | Pending content review |
| `vitrine-rosto` | Pending content review |

The four demos above were imported from their actual config modules and checked for English UI fields, unchanged decision/data IDs, and retained Portuguese fixtures. `checagem-fonte` response labels and English fact display were exercised; `colar-preencher` rendered its Portuguese sample signature into the expected English-labeled fields.

## Local public-page script checks

Ran the actual page scripts in an isolated jsdom environment with API calls stubbed to fictional/local data. These are DOM checks, not a real-browser run. Each page rendered and one safe local interaction changed state:

| Page | Interaction verified |
| --- | --- |
| `busca` | Keyword tab updates the layout tab state |
| `carro` | 2× speed control updates its pressed state |
| `chat` | Log filter updates the selected filter |
| `cidade` | Typing a fictional event updates the character count |
| `estudio` | Real ES module validates short input and focuses the command field |
| `modelos` | Inline module renders the catalog and its link responds to a local click |

All six checks passed with no jsdom script errors. CSS and external calls were disabled/stubbed in the isolated harness; no browser navigation or external submission was performed.

## Repository audit snapshot

The latest full `node scripts/translate_audit.mjs --check --json` reports 684 files and 17,724 candidate lines, and exits 1 because candidates remain. The scoped `cena-nasce` check reports 27 files / 1,489 candidate lines; these totals include Portuguese evaluation material and still need content-by-content review.

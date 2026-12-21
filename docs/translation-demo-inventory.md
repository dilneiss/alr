# Model demo translation review inventory

This list tracks content review by demo directory. Portuguese examples, evaluation inputs, spoken phrases, and stable IDs are intentionally preserved where the demo depends on them.

Reviewed: 83 of 83 demos. In progress: 0. Pending: 0.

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
| `casa-indiretas` | Reviewed; interface and voice examples translated to English; local compatibility rules recognize English and Portuguese hints |
| `casamenteiro-networking` | Reviewed; interface translated, Portuguese attendee profiles retained as evaluation data |
| `cena-nasce` | Reviewed; checked the English display interface and all 1,748 catalog records (779 characters, 969 objects) by category, including ambiguous, literal, and repeated labels. The display resolver returns a nonempty name for every record; 95 use unchanged English/international terms or proper/culture-specific names. A normalized collision check found no repeated English label for distinct Portuguese source names. `nomeExibicao` feeds stage tags and event/status messages. Recognition names, aliases, catalog IDs, and Portuguese speech/story fixtures remain unchanged. |
| `checagem-fonte` | Reviewed; English instructions, labels, alerts, and displayed source facts; Portuguese fact corpus and spoken evaluation scripts retained |
| `cinto-agentes` | Reviewed; English decision labels and fact captions; Portuguese customer requests and stable action IDs retained |
| `classificador-catalogo` | Reviewed; English category labels, decision guidance, and workflow text; Portuguese supplier-title fixtures and IDs retained |
| `colar-preencher` | Reviewed; English field and result labels; Portuguese parsing patterns and sample records retained for extraction behavior |
| `compactacao-instantanea` | Reviewed; translated interface and decision guidance, switched visible integer formatting to English, retained Portuguese tool-result fixtures; decision IDs and fixtures compare unchanged to `HEAD`, and token summary behavior passed a local check |
| `contrato-lupa` | Reviewed; translated the interface and clause-sorting guidance, corrected legal party terms to client/service provider, preserved all 18 Portuguese contract fixtures; decision and option IDs remained unchanged and the summary interaction passed |
| `convenca-porteiro` | Reviewed; English interface and model guidance, Portuguese recorded dialogue retained as voice/evaluation data; local check confirmed unique voice-line and tactic IDs |
| `conversacao-ingles` | Reviewed; translated the remaining visible error title to “Main mistake”; English exercise scripts, decision IDs, and fixtures remained unchanged; local response-flow check passed |
| `copiloto-live-commerce` | Reviewed; translated visible guidance, chat controls, host alerts, product-card counts, and script titles; Portuguese product and chat fixtures retained; stable decision IDs and dialogue fixtures match `HEAD`, local response checks passed |
| `corretor-respostas` | Reviewed; translated grading prompts, point labels, review queue, and summary cards; Portuguese student answers retained; decision IDs and sample records match `HEAD`, local card checks passed |
| `deduplicador-cadastros` | Reviewed; interface and merge guidance were already English; Portuguese CRM records retained; pair IDs and records match `HEAD` |
| `detector-falacias` | Reviewed; translated fallacy labels, strength scale, debate controls, and scenario titles; Portuguese debate lines retained; IDs and dialogue fixtures match `HEAD`, local badge check passed |
| `editor-corta` | Reviewed in this pass |
| `extrato-categoriza` | Reviewed; translated the remaining category label and debit prompt; Brazilian-real formatting and Portuguese bank statement fixtures retained; category IDs and records match `HEAD`, local prompt check passed |
| `facilitador-reuniao` | Reviewed; translated statement types, meeting controls, follow-up messages, and scenario titles; Portuguese meeting dialogue retained; IDs and dialogue fixtures match `HEAD`, local task-response check passed |
| `faq-nao-inventa` | Reviewed; translated the description, decision guidance, chat labels, and handoff responses. Portuguese FAQ entries and conversation scripts remain evaluation data; stable decision and fixture IDs preserved. |
| `faxina-termos` | Reviewed; translated the decision guidance, action and intent labels, search controls, summary text, and configuration comments. Portuguese search terms remain evaluation data; decision and fixture IDs preserved. |
| `filtro-feed` | Reviewed; visible interface and guidance are English; Portuguese sample posts retained as evaluation fixtures. |
| `fonte-diz-isso` | Reviewed; translated the decision guidance, verdict/overstatement labels, card and queue text, placeholder, and summary labels. Portuguese claim/source pairs remain evaluation data; decision and fixture IDs preserved. |
| `garcom-whatsapp` | Reviewed; visible interface is English; Portuguese menu names, customer utterances, parser vocabulary, and scripted order fixtures retained. |
| `golpe-ligacao` | Reviewed; translated the call-warning interface and decision guidance; Portuguese caller transcripts retained as evaluation fixtures |
| `inbox-organiza` | Reviewed; translated inbox categories, urgency, reply-risk guidance, and controls; Portuguese email records retained as evaluation fixtures |
| `jev-adivinha` | Reviewed; included as item 19 in the local Kit Jev catalog; 197 guess IDs are unique within each generated question, and the catalog description count was corrected from 196 |
| `jogo-le-voce` | Reviewed in this pass |
| `jornal-so-seu` | Reviewed; translated topic guidance and feed labels; Portuguese interest profile and article corpus retained as evaluation fixtures |
| `memoria-escolhe` | Reviewed; translated memory categories, rules, and conversation labels; Portuguese scripts retained as evaluation fixtures |
| `mesmo-produto` | Reviewed; translated product-match guidance, difference labels, and pair controls; Portuguese product listings and pair IDs retained as evaluation fixtures |
| `mestre-rpg` | Reviewed; translated generated scenes, NPC reactions, narration, impossible-action messages, visible controls, and 11 player dialogue fixtures to English; scene and impossible-action matching supports English and Portuguese; skill/decision IDs unchanged |
| `moderacao-marketplace` | Reviewed; interface, decision prompts, policy, flow labels, and display summaries translated; Portuguese listings and stable IDs retained |
| `moderador-grupo` | Reviewed; interface, rules, prompts, FAQ labels, and moderation responses translated; Portuguese FAQ answers, group messages, and scripts retained as demo content |
| `monitor-chatbot` | Reviewed; policy, decision guidance, workflow labels, and summaries translated; Portuguese customer logs retained as evaluation data |
| `monte-seu-app` | Reviewed; translated customer-role labels, demo metadata, and comments; Portuguese correction examples and business utterances retained; evaluation fixtures and sector IDs match `HEAD` |
| `narrador-futebol` | Reviewed; translated match HUD, event feed, stats, voice controls, and event summaries; Portuguese commentary fixtures and stable event/zone/decision IDs retained |
| `navegador-hibrido` | Reviewed; translated element labels, descriptions, decision copy, route titles, and results panel; Portuguese page text and task inputs retained; route fixtures and decision IDs match `HEAD` |
| `nlu-sem-treino` | Reviewed; translated intent labels, descriptions, chatbot replies, confidence notes, human handoff, and instructions; Portuguese utterance fixtures, intent IDs, and decision IDs preserved |
| `orcamento-na-hora` | Reviewed; translated service labels, quote instructions, checklist, confidence messages, and estimate panel; Portuguese customer requests and expected results, pricing data, and decision IDs preserved |
| `organizador-arquivos` | Reviewed; translated folder taxonomy, safe-delete guidance, flow labels, and summary; Portuguese file names/content snippets, expected folders, and IDs preserved |
| `painel-portugues` | Reviewed; translated dashboard options, guidance, chart labels, unavailable-metric message, and number formatting; Portuguese query examples, data keys, and decision IDs retained |
| `pegadinhas-checkout` | Reviewed; translated trap categories, checkout instructions, verdict labels, recurring-charge warning, and report; Portuguese checkout page fixtures and decision IDs preserved |
| `pesquisa-temas` | Reviewed; translated themes, sentiment scale, churn-risk wording, survey flow, and summary labels; Portuguese survey answers and expected results, sample IDs, and decision IDs preserved |
| `plateia-ao-vivo` | Reviewed; visible reaction labels, sentence types, scoring guidance, controls, and report copy are English; Portuguese audience profiles and example/test speeches remain functional evaluation data |
| `playground` | Reviewed; translated preset titles and decision guidance; Portuguese sample messages and states plus question keys preserved |
| `porteiro-notificacoes` | Reviewed; translated scenario guidance, notification controls, urgency choices, and summary labels; all Portuguese notification records, expected decisions, and stable IDs preserved |
| `projetos-freelancer` | Reviewed; translated profile guidance, scam and budget decisions, card warnings, and summary; Portuguese listings, expected outcomes, and IDs retained |
| `pula-publi` | Reviewed; translated ad categories, instructions, timeline labels, and summary; Portuguese transcript segments, expected classifications, and stable IDs retained |
| `radar-noticias` | Reviewed; translated headline levels, freshness guidance, alert labels, and summaries; Portuguese headline fixtures, expected levels, and IDs retained |
| `raio-x-anuncios` | Reviewed; checked English ad-angle and hook copy, polished a phrase, and aligned spelling; Portuguese competitor-ad fixtures and IDs retained |
| `recepcionista-whatsapp` | Reviewed; translated appointment choices, slot labels, clinic response templates, and scenario titles; Portuguese patient utterances, sample records, and stable slot/decision IDs preserved |
| `redacao-enem` | Reviewed; translated rubric, five intervention elements, directions, and results; Portuguese student essays and expected scores preserved |
| `regua-cobranca` | Reviewed; translated reply categories, message templates, warnings, and summary; Portuguese customer replies and IDs preserved |
| `responde-com-fonte` | Reviewed; translated manual controls and fallback replies; Portuguese source passages and customer queries preserved as retrieval fixtures |
| `revisor-anuncio` | Reviewed; translated policy checks, correction tips, and result panels; Portuguese ad examples and expected verdicts preserved |
| `revisor-regras-codigo` | Reviewed; verified the interface is already English and made the rule-count hint derive from the rule list; Portuguese PR diff examples and expected results preserved |
| `roteador-ferramentas` | Reviewed; translated tool names/descriptions and router guidance; Portuguese sample requests, expected choices, and stable decision IDs preserved |
| `roteador-modelos` | Reviewed; translated the remaining visible choice label and metadata; Portuguese request scripts and model/effort IDs preserved |
| `secretaria-agenda` | Reviewed; translated calendar rules, invitation labels, conflict state, and decision guidance; Portuguese invitation fixtures and expected decisions preserved |
| `sinais-compra` | Reviewed; translated buying-signal categories, guidance, alert, and summary; Portuguese target-company posts and expected classifications preserved |
| `slides-seguem` | Reviewed; translated slide content and presentation guidance; Portuguese speech and request test fixtures, deck/decision IDs preserved |
| `termometro-prompt` | Reviewed; interface and coaching tips already in English; Portuguese prompt examples retained as instructional examples |
| `trava-comandos` | Reviewed; translated tags and safety-fact labels/values; command requests, paths, expected verdicts, and decision IDs preserved |
| `treino-atendimento` | Reviewed; translated coaching, policy labels, and response guidance; Portuguese simulated customer and trainee dialogues preserved |
| `tutor-equivoco` | Reviewed; translated misconception choices, guidance, exercise labels, and class summary; Portuguese student answers and expected decisions preserved |
| `ura-que-entende` | Reviewed; translated department labels, routing guidance, IVR responses, and conversation controls; Portuguese scripted caller dialogue retained as test data |
| `vitrine-rosto` | Reviewed; translated camera instructions and decision guidance; fictional product data and Portuguese generated-signal test cases preserved |

The six configs reviewed in the previous pass were imported from their actual modules. Stable IDs and evaluation fixtures were compared with `HEAD` for `copiloto-live-commerce`, `corretor-respostas`, `deduplicador-cadastros`, `detector-falacias`, `extrato-categoriza`, and `facilitador-reuniao`; local checks exercised their response/card, deduplication-pair, badge, debit-prompt, and task-output behavior. The interfaces in `cena-nasce`, `faq-nao-inventa`, `faxina-termos`, `filtro-feed`, `fonte-diz-isso`, and `garcom-whatsapp` were also reviewed; Portuguese story/speech data, FAQ examples, search terms, posts, source/claim pairs, menu terms, and utterances remain intentional fixtures. This pass translated the remaining visible text in `golpe-ligacao`, `inbox-organiza`, `jornal-so-seu`, `memoria-escolhe`, and `mesmo-produto`, plus generated RPG narration and controls in `mestre-rpg`. Portuguese calls, emails, article and product-pair examples, RPG dialogue, and IDs remain unchanged. Fixture/dialogue comparison with `HEAD` passed for all six new demos and the FAQ, cleanup, and source-check data; syntax checks passed and local smoke checks covered warnings, memory masking, savings labels, article rendering, and blocked/rolled RPG actions. Earlier checks for `checagem-fonte`, `colar-preencher`, `compactacao-instantanea`, `conversacao-ingles`, `contrato-lupa`, and `convenca-porteiro` remain recorded above.

This pass reviewed `moderacao-marketplace`, `moderador-grupo`, `monitor-chatbot`, `monte-seu-app`, `narrador-futebol`, and `navegador-hibrido`. Syntax checks passed for their edited configs and `narrador-futebol/palco.js`; `git diff --check` passed. Local config-level checks compared Portuguese fixtures and decision/route IDs with `HEAD` for `monte-seu-app`, `narrador-futebol`, and `navegador-hibrido`; they exercised app-role labels, event-summary generation, goal state, and the browser decision panel. The actual `narrador-futebol` stage was not browser-rendered in this pass. Portuguese match calls, business examples, page text, FAQ answers, and group chat logs remain intentional demo content.

This pass reviewed `nlu-sem-treino`, `orcamento-na-hora`, `organizador-arquivos`, `pegadinhas-checkout`, and `pesquisa-temas`. It translated interface labels, model guidance, dynamic report text, and comments while retaining Portuguese intent utterances, customer requests, file excerpts, checkout pages, survey answers, all expected labels, and stable IDs. Module checks compared fixtures and IDs against `HEAD`; local synthetic results exercised intent output, folder totals, checkout fee reporting, survey summary labels, and price-range calculation. The five configs passed `node --check`; `git diff --check` passed for all five.

This pass also reviewed `playground`, `roteador-modelos`, and `trava-comandos`. Preset names and decision guidance are in English; sample messages, router requests, and command inputs remain unchanged. Fixture, question, and decision keys were compared against `HEAD`; local checks exercised the translated preset copy, model-routing savings output, and command-safety facts. All three configs passed `node --check`.

This pass reviewed `porteiro-notificacoes` and `recepcionista-whatsapp`. Their decision and option/slot IDs were compared with `HEAD`; all Portuguese notification records, expected decisions, and patient dialogue fixtures were preserved. Local checks exercised the interruption summary, appointment booking response, and urgent handoff. Both configs and the external validation script passed `node --check`, and the ten-demo validation helper passed.

This pass reviewed `painel-portugues` and `pula-publi`. Stable decision and option IDs were compared with `HEAD`; Portuguese natural-language query examples and transcript fixtures with their expected results were unchanged. Local checks exercised dashboard rendering for a revenue chart and an unavailable metric, plus ad and skippable-time totals. Both configs passed `node --check`, and the twelve-demo validation helper passed.

This pass also reviewed `projetos-freelancer` and `radar-noticias`. Stable decision/option IDs and Portuguese project/headline evaluation fixtures were compared with `HEAD` and preserved. Local checks exercised minimum-budget and apply alerts, scam statistics, fresh-news alerting, and recycled-story suppression. Both configs passed `node --check`, and the fourteen-demo validation helper passed. `git diff --check` passed for all fourteen configs reviewed in the latest pass plus this inventory.

This pass reviewed `raio-x-anuncios`, `revisor-anuncio`, and `revisor-regras-codigo`. Their decision IDs and Portuguese advertisement and PR-diff fixtures were compared with `HEAD` and preserved. Local checks exercised angle/hook summaries, compliant and flagged ad panels, and the eight-rule review summary. All three configs and the external validation helper passed `node --check`; the seventeen-demo validation helper passed.

This pass also reviewed `redacao-enem`, `regua-cobranca`, and `responde-com-fonte`. Decision IDs, Portuguese student/customer utterances, grading outcomes, payment replies, and the source-manual text were compared with `HEAD` and preserved. Local checks exercised the essay score panel, prepared payment responses and pause/handoff states, and source quotes with not-found fallback. All three configs and the external validation helper passed `node --check`; the twenty-demo validation helper passed.

This pass completed the remaining 10 model demos: `plateia-ao-vivo`, `roteador-ferramentas`, `secretaria-agenda`, `sinais-compra`, `slides-seguem`, `termometro-prompt`, `treino-atendimento`, `tutor-equivoco`, `ura-que-entende`, and `vitrine-rosto`. All 10 config files passed syntax checks. An external local validation script compared demo IDs, decision/option IDs and their evaluation fixtures with `HEAD`; it exercised each demo's model-state and question generation, the IVR's high/low-confidence and frustrated-caller paths, and the tutoring exercise and class summary. `secretaria-agenda` retained all invitation and expected-decision inputs while its computed dates/conflict display changed to English. The audience demo's Portuguese persona profiles and sample/test speeches were reviewed as functional evaluation inputs and left unchanged; the prompt thermometer was already English apart from its Portuguese teaching examples, which are the example prompts themselves. `tutor-equivoco`'s visible next-exercise cards and `vitrine-rosto`'s sample product category/specification copy were also translated; Portuguese student answers, product names/prices, and signal-test fixtures remain intact. No browser-level tests were run for this last group.

## All-demo structural validation

Imported and structurally validated all 83 current demo configs with the shared model validator; every config ID matched its folder (83 valid, 0 invalid). This checks config shape and IDs without calling the live JEV gateway. The existing focused validators also exercised 30 demos (10 plus 20) with local model-state/question generation and preserved fixture IDs. Those 30 behavioral checks are not a claim of live gateway or browser coverage for all 83 demos.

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

The live official node scripts/translate_audit.mjs --check --json scan (Node v24.21.0, auditor SHA-256 86cb19d64a05ef5ee0095ca89efc697d78caeaa2f95b3eaa2ca169ad9065834, allowlist SHA-256 39aacd91a9a0ec4c65d7ec6791063151dff96d67ed80895eadc3b3cd10b30cc0) reports 497 files / 10,750 candidate lines and exits 1. Portuguese remains in the repository, so the audit gate is not clean. This is a lexical candidate total, not a count of untranslated interface strings. By area: examples 341 files / 5,168 lines; crates 79 / 5,168; tests 14 / 226; docs 62 / 155; static 1 / 33. Scripts have no remaining candidate lines after external ZapMax UI labels, document paths, CSS selectors, and stable app IDs were marked with i18n-exempt. No untracked root scan outputs remain; temporary local scan helpers were removed.

Remaining candidate lines are intentional Portuguese fixtures and demo data, stable IDs and schema keys, CSS classes and selectors, placeholder assets, external ZapMax UI labels, or Portuguese language-processing data and evaluation fixtures in runtime crates, including crates/alr-models/src/jev_playground.rs. Remaining Portuguese comments and UI strings in the previously parallel-owned QA, site, comentarios, and estudio files were translated. The official auditor was not changed.

### Non-demo interface review and concrete remaining work

Earlier passes translated visible labels in examples/kit-jev/apps/comentarios/public/app.js, examples/kit-jev/apps/qa/public/app.js, and examples/kit-jev/apps/vendas/public/app.js. The sales copilot now maps objection and stage IDs to English display labels and localizes sentiment, controls, and captions while retaining its Portuguese speech example and script data. CSV/API values, decision IDs, and Portuguese evaluation dialogue were preserved.

This pass translated remaining visible decision titles in six model configs (avaliacoes-falsas, cacador-compromissos, cache-semantico, casamenteiro-networking, classificador-catalogo, deduplicador-cadastros) and replaced the remaining Portuguese phrase in examples/kit-jev/docs/CREATING-AN-APP.md with its English term. It also marked remaining external labels and document fixtures in legacy ZapMax automation scripts as i18n-exempt. Syntax checks passed for the edited configs and scripts, PowerShell parsing passed for all 58 scripts, and git diff --check passed. No browser view was performed.

Visible UI strings in examples/kit-jev/apps/carro/public/app.js and examples/kit-jev/apps/cluely/public/js/app.js are English. Concrete non-demo interface work still remains in examples/kit-jev/apps/site/public/jev.js and examples/kit-jev/apps/estudio/public/js/app.mjs; these files are parallel-owned and were not edited, so the repository is not fully translated.

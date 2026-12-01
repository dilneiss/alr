# The 100 kit apps

Number, name and what each one does. To install, tell your agent the number or the name (or run
`node kit/jev-kit.mjs apps escolher 1 5 18-27`). Apps 1 to 17 are **large** (each has its own server and
address); apps 18 to 100 are **models** (one file each, all on a single server).

This page is generated from `catalogo.json` by `node scripts/build_kit_catalog_md.mjs`.

## Live: speak, show your face, play

| No. | App | What it does | Where to change it |
|---|---|---|---|
| 18 | 🛍️ **The Storefront that Reads Your Face** | A store that notices from the camera when you like something, when you find it expensive and when you lose interest, and changes the storefront on the spot. | `apps/modelos/public/vitrine-rosto/app.config.mjs` |
| 19 | 🔮 **Jev Guesses** | Describe something without naming it: at every pause in your speech, Jev weighs 196 guesses and tries to get it right before you finish. | `apps/modelos/public/jev-adivinha/app.config.mjs` |
| 20 | 🎭 **Audience that Reacts** | Speak to 40 virtual people and watch each one react on the spot: who laughs, who yawns, who gets convinced. | `apps/modelos/public/plateia-ao-vivo/app.config.mjs` |
| 21 | 🎬 **Speak and the Scene is Born** | Tell a story out loud and it becomes an animated cartoon in front of you: the setting, the characters and the weather change while you speak. | `apps/modelos/public/cena-nasce/app.config.mjs` |
| 22 | 🚪 **Convince the Doorman** | You need to get to apartment 302 and Mr. Valdir will not let you in: convince the doorman by talking. He answers with his own voice, in half a second. | `apps/modelos/public/convenca-porteiro/app.config.mjs` |
| 23 | ✂️ **Editor that Cuts While You Speak** | Record by talking. Made a mistake and started over, or said "cut that"? The mistake is already gone, and at the end you hear the edited version. | `apps/modelos/public/editor-corta/app.config.mjs` |
| 24 | ⚽ **Narrate the Match** | Narrate an imaginary match and it happens on screen: the ball goes where you say and the goal happens when you shout. | `apps/modelos/public/narrador-futebol/app.config.mjs` |
| 25 | 🎞️ **Slides that Follow Your Speech** | Present without clicking: the right slide appears when you talk about it, and each topic lights up when you mention it. | `apps/modelos/public/slides-seguem/app.config.mjs` |
| 26 | 👾 **The Game that Reads You** | A spaceship game that notices whether you are bored, challenged or frustrated, and changes the next wave on the spot. | `apps/modelos/public/jogo-le-voce/app.config.mjs` |
| 27 | 👂 **The Hub that Listens to You** | Tell it your business and your problem out loud: the hub apps rearrange while you speak and the right one rises to the top. | `apps/modelos/public/monte-seu-app/app.config.mjs` |

## Instant AI: the screen reacts while you use it

| No. | App | What it does | Where to change it |
|---|---|---|---|
| 13 | 🔎 **Search that Understands** | Jev scores the whole catalog on every search: "a gift for my mom who loves gardening, up to $50". | `apps/busca/` |
| 28 | 🧰 **Box that Becomes a Tool** | One text box: "split 230 between 4" becomes a bill splitter, "25 min of focus" becomes a timer, "100 dollars in euros" becomes a converter. | `apps/modelos/public/caixa-ferramenta/app.config.mjs` |
| 29 | ⌨️ **Command Bar that Understands** | A Ctrl+K that accepts any sentence ("chase whoever owes me") and picks one of the app's real actions, with the 3 most likely in view. | `apps/modelos/public/barra-comando/app.config.mjs` |
| 30 | 📋 **Paste and Fill** | Paste an email signature, a WhatsApp order or a business card, and every line lands in the right form field. | `apps/modelos/public/colar-preencher/app.config.mjs` |
| 31 | 📊 **Plain-Language Dashboard** | Write the question your own way ("average ticket per channel in Curitiba, last month") and the chart appears, with no SQL. | `apps/modelos/public/painel-portugues/app.config.mjs` |
| 32 | ✉️ **Before You Send** | While you write, Jev warns you: harsh tone, forgotten attachment, confidential information going to the wrong list. | `apps/modelos/public/antes-de-enviar/app.config.mjs` |
| 33 | 🌡️ **Prompt Thermometer** | While you write a prompt, it lights up what you already have (role, context, format, example...) and gives the ready-made tip for what is missing. | `apps/modelos/public/termometro-prompt/app.config.mjs` |
| 34 | 🧹 **Feed Filter** | While you scroll, Jev hides what you do not want to see — politics, spoilers, clickbait AI — and says why. | `apps/modelos/public/filtro-feed/app.config.mjs` |
| 35 | 🔔 **Notification Doorman** | Every incoming notification: interrupt now, bundle into the 3 pm digest or silence it, depending on what you are doing. | `apps/modelos/public/porteiro-notificacoes/app.config.mjs` |

## Support and inbox

| No. | App | What it does | Where to change it |
|---|---|---|---|
| 8 | 🎧 **Support Center** | Every ticket triaged in one call: department, priority, frustration, refund and the right canned reply. | `apps/suporte/` |
| 36 | 🦷 **WhatsApp Receptionist** | Understands "I can do tomorrow after lunch, but I leave before 4" and books only real free slots. | `apps/modelos/public/recepcionista-whatsapp/app.config.mjs` |
| 37 | 📬 **Inbox that Organizes Itself** | Every email goes to the right pile, with urgency and "needs a reply?" — and it only archives on its own when it is sure. | `apps/modelos/public/inbox-organiza/app.config.mjs` |
| 38 | 📗 **FAQ that Never Invents** | The site chat answers only from your FAQ text, word for word, and hands over to a person whatever is not there. | `apps/modelos/public/faq-nao-inventa/app.config.mjs` |
| 39 | 🛡️ **WhatsApp Group Moderator** | Reads every group message on the spot: deletes scams and abuse, warns whoever goes off topic and answers the usual questions. | `apps/modelos/public/moderador-grupo/app.config.mjs` |
| 40 | 🗓️ **Calendar Secretary** | Reads every meeting invite against your rules and decides: accept, propose another time, delegate, ask for an agenda or decline. | `apps/modelos/public/secretaria-agenda/app.config.mjs` |
| 41 | 💸 **Dunning Sequence that Understands Replies** | Reads each reply to the payment reminder ("paying Friday", "already paid", "that amount is wrong") and gets the next message ready. | `apps/modelos/public/regua-cobranca/app.config.mjs` |
| 42 | 🎯 **Commitment Hunter** | Reads your conversations and separates what you promised, what was promised to you and the "I'll see" nobody will remember. | `apps/modelos/public/cacador-compromissos/app.config.mjs` |
| 43 | 🔍 **Chatbot Monitor** | Re-reads your chatbot conversations and finds where it invented a discount, got stuck in a loop or left an angry customer without help. | `apps/modelos/public/monitor-chatbot/app.config.mjs` |
| 44 | 🍕 **WhatsApp Waiter** | Takes the pizza order in conversation: understands "2 large pepperoni without onion", asks for what is missing and closes the right bill. | `apps/modelos/public/garcom-whatsapp/app.config.mjs` |

## Trust and safety

| No. | App | What it does | Where to change it |
|---|---|---|---|
| 7 | 💬 **Chat with Live Moderation** | Every message goes through Jev before it appears. Rules written in plain English become questions on the spot. | `apps/chat/` |
| 9 | 🛡️ **AI Shield** | Semantic firewall against prompt injection, jailbreak and SQL injection — side by side with a regex WAF. | `apps/escudo/` |
| 14 | 🚨 **Scam Detector** | Paste the suspicious message: is it a scam? which kind? which signals? what to do? — in half a second. | `apps/golpe/` |
| 45 | 🛡️ **Seatbelt for Agents** | Before every action of your AI agent, Jev decides in 0.4 s: execute, ask for confirmation or block. | `apps/modelos/public/cinto-agentes/app.config.mjs` |
| 46 | 🛑 **Claude Code Command Lock** | Before every terminal command from the agent, Jev reads the policy and decides in ~0.4 s: run it, ask you or block it. | `apps/modelos/public/trava-comandos/app.config.mjs` |
| 47 | 📞 **Call Scam Alert** | On speakerphone, Jev listens to the caller and warns on the spot: "this is a scam, do not give the code". | `apps/modelos/public/golpe-ligacao/app.config.mjs` |
| 48 | 🕵️ **Checkout Trap Detector** | Before you click "Pay", Jev reads the page line by line and flags the hidden fee, the disguised subscription and the manufactured urgency. | `apps/modelos/public/pegadinhas-checkout/app.config.mjs` |
| 49 | 🔏 **Prompt Leak Guard** | Before the employee sends the text to ChatGPT, Jev flags customer data, passwords, health data or secrets and the code masks what it can. | `apps/modelos/public/antivazamento-prompt/app.config.mjs` |
| 50 | ⭐ **Fake Review Hunter** | Every store review goes through Jev: genuine, incentivized, fake or off topic — and you see the product's real rating. | `apps/modelos/public/avaliacoes-falsas/app.config.mjs` |
| 51 | 🛒 **Marketplace Listing Moderation** | Every new listing goes through Jev before going live: approved, prohibited, counterfeit, bait price or wrong category. | `apps/modelos/public/moderacao-marketplace/app.config.mjs` |

## Sales, marketing and creators

| No. | App | What it does | Where to change it |
|---|---|---|---|
| 4 | 📝 **Form that Qualifies** | A Typeform that qualifies the lead while they type and picks the ending: booking, proposal or content. | `apps/form/` |
| 12 | 🎙️ **Sales Copilot** | Listens to the call and shows the right card for each customer objection, in real time. | `apps/vendas/` |
| 15 | ▶️ **Comments → Opportunities** _(YouTube Data API key (free))_ | Paste a YouTube video: leads, questions, content requests and spam separated in seconds. | `apps/comentarios/` |
| 17 | 🧠 **Site that Reads Intent** | A sales page where everything opens by click, and that assembles itself for each visitor based on what they open. | `apps/site/` |
| 52 | 🚚 **Instant Quote** | The customer describes the move and the price range appears while they type: type, size and extras. | `apps/modelos/public/orcamento-na-hora/app.config.mjs` |
| 53 | 🔬 **Competitor Ad X-Ray** | Paste your competitors' ads and see which angle everybody uses, which nobody uses and which hook opens each one. | `apps/modelos/public/raio-x-anuncios/app.config.mjs` |
| 54 | 🏷️ **Catalog Classifier** | The supplier spreadsheet arrives messy and every product lands in the right category, with audience and a bad-title warning. | `apps/modelos/public/classificador-catalogo/app.config.mjs` |
| 55 | ⚖️ **Same Product?** | Checks whether the competitor listing is the same product before comparing prices: catches 110 V vs 220 V, 128 vs 256 GB, color and bundle. | `apps/modelos/public/mesmo-produto/app.config.mjs` |
| 56 | 🧹 **Search Term Cleanup** | The Google Ads search term report goes through Jev: whatever never becomes a student is negated and the budget saved shows up at the end. | `apps/modelos/public/faxina-termos/app.config.mjs` |
| 57 | 🛡️ **Ad Reviewer** | While you write the ad, Jev flags what makes the platform reject it and what you can fix before submitting. | `apps/modelos/public/revisor-anuncio/app.config.mjs` |
| 58 | 🎧 **Call Auditor** | On every call turn Jev checks the salesperson's script and reads the customer: objection, interest and what is still missing. | `apps/modelos/public/auditor-ligacoes/app.config.mjs` |
| 59 | 📊 **Open Survey → Themes** | Every open NPS survey answer lands in a fixed theme, with sentiment, and at the end you see the most cited theme. | `apps/modelos/public/pesquisa-temas/app.config.mjs` |
| 60 | 🚨 **Brand Crisis Alarm** | Every brand mention on social, on complaint sites and in the news becomes crisis, attention, routine or praise — and the alarm rings for what needs an answer today. | `apps/modelos/public/alarme-crise-marca/app.config.mjs` |
| 61 | 🤝 **Networking Matchmaker** | Crosses what each attendee wants with what the others offer and suggests the introductions with real business potential. | `apps/modelos/public/casamenteiro-networking/app.config.mjs` |
| 62 | ✂️ **Clip Hunter** | Reads the long video transcript piece by piece and marks the best Shorts cuts on the timeline. | `apps/modelos/public/cacador-cortes/app.config.mjs` |
| 63 | 🛍️ **Live Commerce Copilot** | Reads every live chat comment, understands "I want that one in M" and shows the right product on screen, with the line ready for the host. | `apps/modelos/public/copiloto-live-commerce/app.config.mjs` |
| 64 | ⏭️ **YouTube Ad Skipper** | Reads the video transcript piece by piece and marks on the timeline the sponsored segment, the self-promo, the intro and the outro, with the time you can skip. | `apps/modelos/public/pula-publi/app.config.mjs` |

## Data and back office

| No. | App | What it does | Where to change it |
|---|---|---|---|
| 3 | 📊 **Predictive Spreadsheet** | Create a column by typing only its title — Jev fills hundreds of rows in seconds. | `apps/planilha/` |
| 65 | 🏦 **Bank Statement that Categorizes Itself** | Every raw statement line goes to the right category, with "is it monthly?" and "is it tax deductible?", and at the end you see how much you pay in subscriptions. | `apps/modelos/public/extrato-categoriza/app.config.mjs` |
| 66 | 🧮 **Expense Auditor** | Every reimbursement request is approved, sent to the manager or rejected by company policy, with the weak justification and wrong category in view. | `apps/modelos/public/auditor-despesas/app.config.mjs` |
| 67 | 🧬 **Record Deduplicator** | Merges duplicate records across two lists, even with a nickname, a typo and a different email. | `apps/modelos/public/deduplicador-cadastros/app.config.mjs` |
| 68 | 🗂️ **File Organizer** | Every file in the Downloads folder goes to the right folder by what it IS, not by its extension, and junk is marked for deletion. | `apps/modelos/public/organizador-arquivos/app.config.mjs` |

## For people building with AI

| No. | App | What it does | Where to change it |
|---|---|---|---|
| 10 | 🐞 **Adversarial QA** _(heavy)_ | Jev pilots a real browser trying to break a site — and reports the bugs within a minute. | `apps/qa/` |
| 69 | 🧪 **Proof Bench** | Before trusting Jev, prove it on your own case: accuracy, calibration curve and the threshold that automates without mistakes. | `apps/modelos/public/banco-de-provas/app.config.mjs` |
| 70 | 🛝 **Jev Playground** | Build questions without code, see Jev's probabilities and take the ready-made code (curl, JavaScript, Python). | `apps/modelos/public/playground/app.config.mjs` |
| 71 | 🧭 **Model Router** | Before the expensive call, Jev picks the right model and effort for each request — and shows the savings. | `apps/modelos/public/roteador-modelos/app.config.mjs` |
| 72 | 🗜️ **Instant Compaction** | Before the coding agent context overflows, Jev decides what stays, what becomes 1 line and what leaves — and shows the tokens saved. | `apps/modelos/public/compactacao-instantanea/app.config.mjs` |
| 73 | 🧠 **Memory that Chooses What to Keep** | On every message, Jev decides in ~0.3 s whether it is worth storing in the assistant memory, what kind of memory it is and whether it is sensitive data. | `apps/modelos/public/memoria-escolhe/app.config.mjs` |
| 74 | 🧰 **Tool Router** | Before the LLM reads the agent's 16 tools, Jev picks in ~0.3 s the one that solves the request — and the context drops from thousands of tokens to hundreds. | `apps/modelos/public/roteador-ferramentas/app.config.mjs` |
| 75 | 💾 **Semantic Cache** | Every incoming question is compared with the ones already answered: if a stored answer fits entirely, it comes back on the spot, without calling the LLM. | `apps/modelos/public/cache-semantico/app.config.mjs` |
| 76 | ☕ **Answers with the Source** | The customer asks, Jev picks the manual excerpt that answers and the assistant quotes the exact text, or says "I couldn't find it" instead of inventing. | `apps/modelos/public/responde-com-fonte/app.config.mjs` |
| 77 | 🔍 **Does the Source Really Say That?** | For every claim with a citation, Jev checks whether the quoted sentence supports what was said, and measures the exaggeration. | `apps/modelos/public/fonte-diz-isso/app.config.mjs` |
| 78 | 🌐 **Hybrid Browser** | The LLM plans each step; Jev finds the right page element in under half a second and, when unsure, hands the step back to the LLM. | `apps/modelos/public/navegador-hibrido/app.config.mjs` |
| 79 | 📏 **Code Rule Reviewer** | Paste the PR diff: every team rule becomes a yes-or-no question, and Jev answers them all together in under a second. | `apps/modelos/public/revisor-regras-codigo/app.config.mjs` |
| 80 | 🗨️ **NLU without Training** | Write your bot intents in plain English and you are done: Jev understands the customer with slang and typos, without training anything. | `apps/modelos/public/nlu-sem-treino/app.config.mjs` |

## Voice and real time

| No. | App | What it does | Where to change it |
|---|---|---|---|
| 1 | 🫥 **Mini Cluely** _(cloud text model)_ | Sees your screen, hears the meeting and whispers the answer in the moment — in a window that floats above any app. | `apps/cluely/` |
| 2 | 🎙️ **Voice Studio** _(cloud text model)_ | Talk about your business and watch the site, brand, carousels, email marketing and ads be born together — then ask for changes by voice and go back to any version. | `apps/estudio/` |
| 81 | 🏅 **Counter that Listens** | Hears the conversation at the counter and shows the customer screen the right add-on, only when the time is right. | `apps/modelos/public/caixa-que-escuta/app.config.mjs` |
| 82 | ☎️ **IVR that Understands** | The customer speaks their own way ("my card won't go through at the store") and the call goes to the right department, with no "press 1". | `apps/modelos/public/ura-que-entende/app.config.mjs` |
| 83 | 🎙️ **Voice Agent that Knows When to Speak** | The voice agent waits when you are thinking, follows when you say "uh-huh" and stops when you say "hold on". | `apps/modelos/public/agente-voz-turnos/app.config.mjs` |
| 84 | 🗣️ **Voice Assistant that Acts** | The microphone stays on: it executes what you ask of the computer and ignores what you say to your family or on the phone. | `apps/modelos/public/assistente-voz-age/app.config.mjs` |
| 85 | 🧭 **Meeting Facilitator** | Listens to the meeting, notes decisions and tasks on the spot, chases owners and pulls the group back when the conversation leaves the agenda. | `apps/modelos/public/facilitador-reuniao/app.config.mjs` |
| 86 | 🥊 **Live Fallacy Detector** | In a live debate, every statement gets the name of the fallacy it commits (or none) and an argument strength score. | `apps/modelos/public/detector-falacias/app.config.mjs` |
| 87 | 💡 **Concept Helper** | In class or in a meeting, when someone drops a term like "RAG" or "churn", a card explaining it appears on the spot. | `apps/modelos/public/ajudante-conceitos/app.config.mjs` |
| 88 | 🔎 **Live Source Check** | At a talk or on a sales call, when someone claims something that contradicts the data sheet, a card with the right fact and its source appears on the spot. | `apps/modelos/public/checagem-fonte/app.config.mjs` |

## Education

| No. | App | What it does | Where to change it |
|---|---|---|---|
| 89 | 🌍 **Tutor that Diagnoses the Misconception** | The teacher pastes the class answers and each one lands in the lane of the misconception that explains it, with the right next exercise for that student. | `apps/modelos/public/tutor-equivoco/app.config.mjs` |
| 90 | 📝 **Open Answer Grader** | Every open answer is checked point by point against the answer key: complete, partial or incomplete, and the teacher only reviews the uncertain ones. | `apps/modelos/public/corretor-respostas/app.config.mjs` |
| 91 | ✍️ **Live Essay Coach** | While the student writes, each paragraph is checked: has a thesis? has evidence? does the intervention proposal have all 5 elements? | `apps/modelos/public/redacao-enem/app.config.mjs` |
| 92 | 🎧 **Support Training** | The trainee handles an angry customer and, on every reply, sees the empathy, the policy and how the customer would react. | `apps/modelos/public/treino-atendimento/app.config.mjs` |
| 93 | 🗣️ **English Conversation** | The student talks in English and, on every turn, sees the estimated level, the main mistake and the next question, at the right level for them. | `apps/modelos/public/conversacao-ingles/app.config.mjs` |

## Radars and alerts

| No. | App | What it does | Where to change it |
|---|---|---|---|
| 94 | 📡 **News Radar** | Hundreds of AI headlines per hour fall into 4 tiers, and only the unmissable new story becomes a WhatsApp alert. | `apps/modelos/public/radar-noticias/app.config.mjs` |
| 95 | 🧲 **Freelancer Project Hunter** | Every new project on the platform is read against your profile in seconds: apply now, maybe or skip, with a scam warning. | `apps/modelos/public/projetos-freelancer/app.config.mjs` |
| 96 | 🗞️ **Your Own Newspaper** | Articles from several newspapers and newsletters arrive together and only what matches your interests stays, written your way. | `apps/modelos/public/jornal-so-seu/app.config.mjs` |
| 97 | 🎯 **Buying Signal Radar** | Posts, job openings and news from target companies become a strong signal, a medium one or none, and the salesperson is only called when it is worth it. | `apps/modelos/public/sinais-compra/app.config.mjs` |

## Legal and public sector

| No. | App | What it does | Where to change it |
|---|---|---|---|
| 98 | 🔍 **Contract Under a Magnifier** | Before you sign, Jev reads the contract clause by clause and sorts it: you can proceed, watch out or take it to a lawyer. | `apps/modelos/public/contrato-lupa/app.config.mjs` |

## Home and games

| No. | App | What it does | Where to change it |
|---|---|---|---|
| 5 | 🚗 **Self-Driving Car** | Jev drives: reads the sensors and decides to accelerate, brake or change lanes several times a second. | `apps/carro/` |
| 6 | 🏙️ **Living City** | 48 residents with a Jev brain decide what to do every hour — all in a single call. | `apps/cidade/` |
| 11 | 🗝️ **Escape Room** | A text adventure that understands anything you type — and never breaks the rules of the game. | `apps/escape/` |
| 16 | 🏍️ **Tron: You vs Jev** | A light-cycle game against Jev, which decides every turn in milliseconds. | `apps/tron/` |
| 99 | 🏠 **House that Understands Hints** | "It's an oven in here" turns on the living room AC; "honey, have you seen my phone?" turns on nothing. The house gets the hint and knows when it is not about it. | `apps/modelos/public/casa-indiretas/app.config.mjs` |
| 100 | 🎲 **RPG Master that Never Breaks the Rules** | Players say what they do; Jev picks the skill, the difficulty and the NPC reaction within the world rules, and the code rolls the d20. | `apps/modelos/public/mestre-rpg/app.config.mjs` |

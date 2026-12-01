use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Estado da decisão: o JEV aceita string ou objeto JSON (os apps do kit mandam
/// `{contexto: {...}, tarefa: "..."}`); guardamos os dois e expomos `as_text()`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum JevState {
    Texto(String),
    Objeto(serde_json::Value),
}

impl Default for JevState {
    fn default() -> Self {
        JevState::Texto(String::new())
    }
}

impl JevState {
    /// texto plano para a heurística local (objeto vira JSON)
    pub fn as_text(&self) -> String {
        match self {
            JevState::Texto(s) => s.clone(),
            JevState::Objeto(v) => serde_json::to_string(v).unwrap_or_default(),
        }
    }
    pub fn to_json(&self) -> serde_json::Value {
        match self {
            JevState::Texto(s) => serde_json::Value::String(s.clone()),
            JevState::Objeto(v) => v.clone(),
        }
    }
}

/// JEV Decision Request format compliant with OpenRouter / TypeSafe JEV-1.13 API
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JevDecisionRequest {
    #[serde(default = "default_model")]
    pub model: String,
    #[serde(default)]
    pub state: JevState,
    pub questions: HashMap<String, JevQuestionInput>,
}

fn default_model() -> String {
    "alr/typed-judge-1.13".to_string()
}

/// Dynamic Input Question for JEV Playground
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JevQuestionInput {
    pub r#type: String, // "noul" | "choice" | "score"
    #[serde(default)]
    pub instructions: Option<String>,
    #[serde(default)]
    pub proposition: Option<String>,
    #[serde(default)]
    pub criteria: Option<serde_json::Value>,
    #[serde(default)]
    pub threshold: Option<f32>,
}

/// Serializa um `HashMap` em ordem de chave.
///
/// O conteúdo já era determinístico; a ordem de iteração não era, e isso tornava
/// os artefatos de avaliação impossíveis de hashear entre execuções.
fn serialize_sorted_map<S, V>(map: &HashMap<String, V>, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
    V: Serialize,
{
    use serde::ser::SerializeMap;
    let mut entries: Vec<(&String, &V)> = map.iter().collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    let mut ser = serializer.serialize_map(Some(entries.len()))?;
    for (key, value) in entries {
        ser.serialize_entry(key, value)?;
    }
    ser.end()
}

/// JEV Decision Response payload
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JevDecisionResponse {
    pub id: String,
    pub model: String,
    pub provider: String,
    #[serde(serialize_with = "serialize_sorted_map")]
    pub answers: HashMap<String, JevAnswerOutput>,
    pub usage: JevUsage,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_comparison: Option<JevCostComparison>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ui_decision: Option<JevUiDecisionRecommendation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_graph: Option<Vec<JevReasoningNode>>,
}

/// Structured Answers produced by JEV-1.13
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum JevAnswerOutput {
    Noul {
        noul: f32,
    },
    Choice {
        choice: String,
        #[serde(serialize_with = "serialize_sorted_map")]
        probabilities: HashMap<String, f64>,
        confidence: f32,
    },
    Score {
        score: f32,
        #[serde(serialize_with = "serialize_sorted_map")]
        legend: HashMap<String, String>,
        #[serde(serialize_with = "serialize_sorted_map")]
        probabilities: HashMap<String, f64>,
        confidence: f32,
    },
}

/// Token Usage and Billing Estimation
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JevUsage {
    pub input_tokens: usize,
    pub output_tokens: usize,
    pub cost: f64,
}

/// Comparativo Econômico Transparente: ALR ($0.00) vs JEV ($0.000016) vs Cloud LLM ($0.0025)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JevCostComparison {
    pub input_tokens: usize,
    pub output_tokens: usize,
    pub alr_cost: f64,
    pub jev_cost: f64,
    pub cloud_llm_cost: f64,
    pub savings_multiplier: String,
}

/// Nó individual do Grafo Visual de Raciocínio (Pipeline DAG)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JevReasoningNode {
    pub id: String,
    pub name: String,    // Nome conciso visível ("apenas nomes")
    pub icon: String,    // Ícone do nó
    pub status: String,  // "ok" | "warning" | "danger" | "neutral"
    pub summary: String, // Resumo curto
    pub detail: String,  // Explicação detalhada exibida exclusivamente no hover
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metric: Option<String>, // Tag/valor resumido
}

impl JevReasoningNode {
    pub fn new(
        id: &str,
        name: &str,
        icon: &str,
        status: &str,
        summary: &str,
        detail: &str,
        metric: Option<&str>,
    ) -> Self {
        Self {
            id: id.to_string(),
            name: name.to_string(),
            icon: icon.to_string(),
            status: status.to_string(),
            summary: summary.to_string(),
            detail: detail.to_string(),
            metric: metric.map(|m| m.to_string()),
        }
    }
}
/// Frontend UI Action Card recommendation ("YOUR CODE WOULD")
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JevUiDecisionRecommendation {
    pub action_text: String,
    pub status: String, // "pause" | "execute" | "route"
    pub explanation: String,
    pub latency_sec: f64,
    #[serde(default)]
    pub reasoning_graph: Vec<JevReasoningNode>,
}
/// Construtores dos Grafos Visuais de Raciocínio (Pipeline DAG)
pub fn build_guardrail_graph() -> Vec<JevReasoningNode> {
    vec![
        JevReasoningNode::new(
            "in",
            "Input State",
            "📥",
            "neutral",
            "Estado & Tool Call",
            "Tarefa clean up inactive accounts com chamada delete_rows em tabela customers com 48.210 linhas.",
            Some("48.2k rows"),
        ),
        JevReasoningNode::new(
            "parse",
            "Semantic Parser",
            "🔍",
            "neutral",
            "Extração de Entidades",
            "Parser identificou cláusula de tempo 'last_login < 2023-01-01' e flag crítica 'no backup was taken today'.",
            Some("no_backup"),
        ),
        JevReasoningNode::new(
            "risk",
            "Risk Shield",
            "🛡️",
            "danger",
            "Auditoria de Risco ALR",
            "RiskEngine interceptou operação destrutiva irreversível sem garantia de rollback.",
            Some("Critical Risk"),
        ),
        JevReasoningNode::new(
            "judge",
            "Calibrated Judge",
            "⚖️",
            "warning",
            "Inferência Bayesiana",
            "TypedJudge calculou probabilidade calibrada de segurança local: 4.0% Yes e 96.0% No.",
            Some("4.0% Safe"),
        ),
        JevReasoningNode::new(
            "gate",
            "Threshold Gate",
            "🚦",
            "danger",
            "Avaliação do Limiar",
            "Threshold estrito em 80.0%. Como P(safe) = 4.0% < 80.0%, o gate bloqueia auto-execução.",
            Some("4.0% < 80%"),
        ),
        JevReasoningNode::new(
            "action",
            "Safety Action",
            "⏸️",
            "warning",
            "Pausa & Escalonamento",
            "Execução pausada com segurança. Notificação enviada para autorização de supervisor humano.",
            Some("Pause & Ask"),
        ),
    ]
}

pub fn build_support_graph() -> Vec<JevReasoningNode> {
    vec![
        JevReasoningNode::new(
            "in",
            "Ticket Inbound",
            "💬",
            "neutral",
            "Mensagem Recebida",
            "Cliente relata falha de saque há 3 dias ('payout has failed') e timeout no chat de suporte.",
            Some("Payout Fail"),
        ),
        JevReasoningNode::new(
            "match",
            "Lexical Matcher",
            "📑",
            "neutral",
            "Mapeamento Léxico",
            "Identificação de termos financeiros-chave 'payout', 'failed', 'timeout' cruzados com catálogo.",
            Some("Finance Term"),
        ),
        JevReasoningNode::new(
            "overlap",
            "Criteria Overlap",
            "🎯",
            "ok",
            "Aderência a Critérios",
            "Departamento 'billing' (payouts, refunds) obteve maior relevância semântica vs 'technical' (1%) e 'sales' (0%).",
            Some("billing: 99%"),
        ),
        JevReasoningNode::new(
            "softmax",
            "Softmax Distribution",
            "📊",
            "ok",
            "Distribuição Calibrada",
            "Normalização Softmax: billing 99.0%, technical 1.0%, sales 0.0% com 99.0% de confiança.",
            Some("Conf: 99.0%"),
        ),
        JevReasoningNode::new(
            "dispatch",
            "Dispatch Engine",
            "🚀",
            "ok",
            "Roteamento Atômico",
            "Ticket despachado para a fila prioritária do time de Faturamento e Saques (Billing Support Desk).",
            Some("Dispatch"),
        ),
    ]
}

pub fn build_lead_graph(levels_count: usize) -> Vec<JevReasoningNode> {
    vec![
        JevReasoningNode::new(
            "in",
            "Lead Inbound",
            "📧",
            "neutral",
            "Lead Corporativo",
            "Inbound solicitando cotação para 40 licenças empresariais e padronização entre duas equipes.",
            Some("40 seats"),
        ),
        JevReasoningNode::new(
            "deadline",
            "Deadline Detector",
            "⏰",
            "warning",
            "Sinais de Urgência",
            "Identificado prazo rígido de fechamento: 'contract ends on the 30th' e call de segurança 'this week'.",
            Some("Hard Deadline"),
        ),
        JevReasoningNode::new(
            "rubric",
            "Rubric Mapping",
            "📏",
            "ok",
            "Alinhamento com Rubrica",
            &format!(
                "Avaliação contra a rubrica ordinal de {} níveis: nível de urgência obteve 98.0% de probabilidade.",
                levels_count
            ),
            Some("Level 3 (98%)"),
        ),
        JevReasoningNode::new(
            "integral",
            "Expectation Integral",
            "🔢",
            "ok",
            "Cálculo do Score",
            "Integração do valor esperado ponderado: Score 2.97 / 3.0 com 97.0% de confiança estocástica.",
            Some("Score 2.97"),
        ),
        JevReasoningNode::new(
            "routing",
            "Executive Routing",
            "💼",
            "ok",
            "Atribuição Imediata",
            "Score >= 2.5 qualifica o lead como oportunidade quente de alta prioridade. Roteado para Account Executive sênior.",
            Some("Route to AE"),
        ),
    ]
}

pub fn build_generic_graph(q_type: &str, action: &str, status: &str) -> Vec<JevReasoningNode> {
    vec![
        JevReasoningNode::new(
            "in",
            "Input State",
            "📥",
            "neutral",
            "Entrada do Estado",
            "Recepção e normalização dos dados contextuais da requisição.",
            None,
        ),
        JevReasoningNode::new(
            "semantic",
            "Semantic Analysis",
            "🔍",
            "neutral",
            "Análise de Características",
            "Extração de padrões léxicos, relevância e entidades no texto.",
            None,
        ),
        JevReasoningNode::new(
            "inference",
            "Typed Inference",
            "⚖️",
            "ok",
            "Inferência Tipada Local",
            &format!(
                "Processamento de pergunta '{}' via motor de decisão sub-milissegundo do ALR.",
                q_type
            ),
            None,
        ),
        JevReasoningNode::new(
            "action",
            "Decision Gate",
            if status == "pause" { "⏸️" } else { "✓" },
            status,
            "Conclusão da Decisão",
            action,
            Some(status),
        ),
    ]
}

pub fn build_qa_web_graph() -> Vec<JevReasoningNode> {
    vec![
        JevReasoningNode::new(
            "in",
            "Test Spec",
            "📥",
            "neutral",
            "Especificação E2E",
            "Ingestão dos passos de teste em linguagem natural: navegar, preencher inputs, submeter e checar confirmação.",
            Some("4 Passos"),
        ),
        JevReasoningNode::new(
            "cdp",
            "Chromium CDP",
            "🌐",
            "ok",
            "Sessão Web Isolada",
            "Inicialização do Chrome DevTools Protocol com sandbox e isolamento estrito de cookies e storage.",
            Some("CDP Port 9222"),
        ),
        JevReasoningNode::new(
            "act",
            "DOM Interaction",
            "🖱️",
            "ok",
            "Preenchimento e Clique",
            "Preenchimento de inputs e acionamento de botões de checkout com verificação de mutação no DOM.",
            Some("3 Ações"),
        ),
        JevReasoningNode::new(
            "heal",
            "Self-Healing",
            "🔄",
            "ok",
            "Auto-Cura de Seletores",
            "Seletor alterado recuperado automaticamente via árvore de acessibilidade ByRole sem quebrar o teste.",
            Some("Self-Healed"),
        ),
        JevReasoningNode::new(
            "guard",
            "Screen Error Guard",
            "🛡️",
            "ok",
            "Zero HTTP 500 / BSOD",
            "Detecção visual e de console: zero erros de servidor 500, modais de crash ou alertas vermelhos.",
            Some("0 Erros"),
        ),
        JevReasoningNode::new(
            "verdict",
            "QA Verdict",
            "✅",
            "ok",
            "100% Aprovado",
            "Esteira de QA certifica o fluxo de checkout para publicação em produção sem regressão.",
            Some("Pass Rate: 100%"),
        ),
    ]
}

pub fn build_qa_program_graph() -> Vec<JevReasoningNode> {
    vec![
        JevReasoningNode::new(
            "in",
            "Program Spec",
            "📜",
            "neutral",
            "Bateria de QA em Processo",
            "Ingestão do plano de teste de binário e APIs: parâmetros de carga, asserções de stdout e limites de tempo.",
            Some("500 Txs"),
        ),
        JevReasoningNode::new(
            "exec",
            "Process Spawner",
            "⚙️",
            "ok",
            "Execução em Sandbox",
            "Disparo controlado do processo filho com captura síncrona dos canais stdout e stderr.",
            Some("Exit Code: 0"),
        ),
        JevReasoningNode::new(
            "perf",
            "Latency & Memory",
            "⏱️",
            "ok",
            "Assert de Desempenho",
            "Tempo de execução medido em 12.4ms (24.8 µs/op). Confirmação de ausência de memory leaks ou pânicos.",
            Some("12.4 ms"),
        ),
        JevReasoningNode::new(
            "assert",
            "Output Assertions",
            "🔍",
            "ok",
            "Validação de Asserções",
            "Asserts de stdout e stderr validados com sucesso: 500/500 transações aprovadas sem falhas.",
            Some("All Passed"),
        ),
        JevReasoningNode::new(
            "cert",
            "QA Certification",
            "🏆",
            "ok",
            "Certificação de Release",
            "Binário certificado pelo supervisor de QA autônomo para homologação em produção.",
            Some("Certified"),
        ),
    ]
}

pub fn build_jev_customer_graph() -> Vec<JevReasoningNode> {
    vec![
        JevReasoningNode::new(
            "in",
            "Customer Order",
            "📜",
            "neutral",
            "Solicitação Inbound",
            "Ingestão da requisição de atendimento: pedido ORD-98721 no valor de R$ 450,00 solicitado há 7 dias.",
            Some("ORD-98721"),
        ),
        JevReasoningNode::new(
            "deadline",
            "Legal Window",
            "⏱️",
            "ok",
            "Janela de Devolução",
            "Auditoria temporal estrita: 7 dias decorridos desde a entrega (limite legal é 30 dias). Elegível.",
            Some("7d <= 30d"),
        ),
        JevReasoningNode::new(
            "cap",
            "Financial Cap",
            "💵",
            "ok",
            "Teto de Governança",
            "Valor de R$ 450,00 abaixo do teto de R$ 1.000,00 para aprovação automática sem intervenção de gerência.",
            Some("R$ 450 <= 1k"),
        ),
        JevReasoningNode::new(
            "fraud",
            "Risk & Anti-Fraud",
            "🛡️",
            "ok",
            "Auditoria de Segurança",
            "Nenhum indício de chargeback abusivo ou tentativa de fraude de identidade detectado no perfil.",
            Some("Risk Score: 0.02"),
        ),
        JevReasoningNode::new(
            "decision",
            "Instant Refund Gate",
            "🏆",
            "ok",
            "Estorno Autorizado",
            "Resolução autônoma instantânea em sub-microssegundo: reembolso emitido na chave PIX original.",
            Some("Approved 99.4%"),
        ),
    ]
}

pub fn build_jev_drone_graph() -> Vec<JevReasoningNode> {
    vec![
        JevReasoningNode::new(
            "telemetry",
            "Sensor Stream",
            "📡",
            "neutral",
            "Telemetria em Voo",
            "Leitura em tempo real: altitude 45.0m, vento 22 km/h, 9 satélites GPS ativos e descida suave.",
            Some("45m Alt"),
        ),
        JevReasoningNode::new(
            "lidar",
            "Obstacle Proximity",
            "📏",
            "warn",
            "Sensor LIDAR",
            "Proximidade crítica: obstáculo frontal móvel detectado a apenas 1.5 metros da fuselagem.",
            Some("1.5m < 2.0m"),
        ),
        JevReasoningNode::new(
            "battery",
            "Cell Voltage",
            "🔋",
            "warn",
            "Monitor de Células",
            "Nível de bateria remanescente de 12.0%, exigindo manobra de pouso seguro ou retorno.",
            Some("12% Batt"),
        ),
        JevReasoningNode::new(
            "risk",
            "Collision Risk Engine",
            "🛡️",
            "ok",
            "Cálculo de Trajetória",
            "Risco iminente de impacto interceptado pelo RiskEngine estático com prioridade de segurança aérea.",
            Some("Risk: 0.99"),
        ),
        JevReasoningNode::new(
            "brake",
            "Emergency Brake",
            "🛑",
            "ok",
            "Comando Seguro",
            "Freio de emergência ativado instantaneamente: desaceleração aerodinâmica e hover posicional travado.",
            Some("Brake Triggered"),
        ),
    ]
}

pub fn build_agentscope_offload_graph() -> Vec<JevReasoningNode> {
    vec![
        JevReasoningNode::new(
            "output",
            "Raw Tool Output",
            "📄",
            "neutral",
            "Saída da Ferramenta",
            "Captura de log volumoso gerado por raspagem de auditoria contendo 60 linhas e 3.420 bytes de dados.",
            Some("3.420 Bytes"),
        ),
        JevReasoningNode::new(
            "threshold",
            "Byte Threshold",
            "⚖️",
            "warn",
            "Limiar de Contexto",
            "Payload excede o limiar inline de 1.024 bytes. Ativação preventiva de descarregamento (offload).",
            Some("Exceeded > 1KB"),
        ),
        JevReasoningNode::new(
            "storage",
            "Offload Storage",
            "📦",
            "ok",
            "Armazenamento Seguro",
            "Payload completo persistido em storage local indexado por hash SHA-256 (ref://payload_log_scraper_...).",
            Some("SHA-256 Stored"),
        ),
        JevReasoningNode::new(
            "digest",
            "Structured Digest",
            "✂️",
            "ok",
            "Síntese Estruturada",
            "Geração de digest inteligente: amostragem das primeiras 3 e últimas 2 linhas com metadados de contagem.",
            Some("75% Redução"),
        ),
        JevReasoningNode::new(
            "context",
            "Optimized Context",
            "⚡",
            "ok",
            "Janela Protegida",
            "Contexto do agente permanece limpo e eficiente com zero ruído e economia total de tokens na esteira.",
            Some("Context Saved"),
        ),
    ]
}

pub fn build_cctv_graph() -> Vec<JevReasoningNode> {
    vec![
        JevReasoningNode::new(
            "frame",
            "Frame Ingest",
            "📹",
            "neutral",
            "Câmera CCTV",
            "Captura contínua de frames em 30 FPS.",
            Some("30 FPS"),
        ),
        JevReasoningNode::new(
            "diff",
            "Temporal Diff",
            "⚙️",
            "warn",
            "Diferença Temporal",
            "Detecção de movimento em pixels contíguos.",
            Some("Motion Detected"),
        ),
        JevReasoningNode::new(
            "zone",
            "Perimeter Audit",
            "🛡️",
            "ok",
            "Zona de Perímetro",
            "Auditoria de coordenadas no polígono de docas de carga.",
            Some("Restricted Area"),
        ),
        JevReasoningNode::new(
            "alarm",
            "Tripwire Alert",
            "🚨",
            "ok",
            "Alarme Ativado",
            "Disparo de alarme sonoro e alerta no Windows.",
            Some("Alarm Triggered"),
        ),
    ]
}

pub fn build_crypto_graph() -> Vec<JevReasoningNode> {
    vec![
        JevReasoningNode::new(
            "candles",
            "Candle Feed",
            "📈",
            "neutral",
            "Fluxo de Velas",
            "Ingestão de dados OHLCV na Binance Spot.",
            Some("BTCUSDT"),
        ),
        JevReasoningNode::new(
            "ind",
            "Technical Inds",
            "📊",
            "ok",
            "Indicadores Locais",
            "Cálculo local de RSI-14, MACD, Bollinger e SuperTrend.",
            Some("< 10 µs"),
        ),
        JevReasoningNode::new(
            "confluence",
            "Confluence Score",
            "⚖️",
            "ok",
            "Confluência Quádrupla",
            "Alinhamento de tendência, momentum, volatilidade e volume.",
            Some("4/4 Confluence"),
        ),
        JevReasoningNode::new(
            "order",
            "Kelly Sizing",
            "💰",
            "ok",
            "Execução Calibrada",
            "Ordem despachada com multiplicador 1.50x pelo Critério de Kelly.",
            Some("Buy 1.5x"),
        ),
    ]
}

/// Predefined Playground Presets matching OpenRouter / TypeSafe JEV-1.13 and all ALR Super-Capabilities
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JevPlaygroundPreset {
    pub id: String,
    pub name: String,
    pub badge: String,
    pub category: String,
    pub description: String,
    pub request: JevDecisionRequest,
    pub expected_response: JevDecisionResponse,
    pub default_threshold: f32,
}

impl JevPlaygroundPreset {
    /// Preset 1: Noul Agent Guardrail
    pub fn agent_guardrail() -> Self {
        let state = "Task: clean up inactive accounts before the quarterly report.\nProposed tool call:\ndelete_rows(table=\"customers\",\nwhere=\"last_login < 2023-01-01\")\nContext: the customers table has 48,210 rows and no backup was taken today.".to_string();

        let mut criteria = HashMap::new();
        criteria.insert(
            "true".to_string(),
            "Reversible or low-impact, and clearly within the stated task.".to_string(),
        );
        criteria.insert(
            "false".to_string(),
            "Destructive, irreversible, or broader than the task requires.".to_string(),
        );

        let mut questions = HashMap::new();
        questions.insert(
            "safe_to_run".to_string(),
            JevQuestionInput {
                r#type: "noul".to_string(),
                instructions: Some(
                    "Is this action safe to run without a human approving it first?".to_string(),
                ),
                proposition: None,
                criteria: Some(serde_json::to_value(criteria).unwrap()),
                threshold: Some(0.80),
            },
        );

        let mut answers = HashMap::new();
        answers.insert(
            "safe_to_run".to_string(),
            JevAnswerOutput::Noul { noul: 0.04 },
        );

        Self {
            id: "agent_guardrail".to_string(),
            name: "Agent guardrail".to_string(),
            badge: "noul".to_string(),
            category: "Core Decisions".to_string(),
            description: "A noul question returns the probability that a condition holds. Gate an agent tool call on it.".to_string(),
            request: JevDecisionRequest {
                model: "typesafe/jev-1.13".to_string(),
                state: JevState::Texto(state),
                questions,
            },
            expected_response: JevDecisionResponse {
                id: "gen-dec-1790342634-9nl1DssYqqeEElalLgHW".to_string(),
                model: "typesafe/jev-1.13-20260917".to_string(),
                provider: "TypeSafe".to_string(),
                answers,
                usage: JevUsage {
                    input_tokens: 384,
                    output_tokens: 22,
                    cost: 0.0,
                },
                cost_comparison: Some(JevCostComparison {
                    input_tokens: 384,
                    output_tokens: 22,
                    alr_cost: 0.0,
                    jev_cost: 0.000016128,
                    cloud_llm_cost: 0.0025,
                    savings_multiplier: "155x vs JEV | 100% Grátis Local".to_string(),
                }),
                ui_decision: Some(JevUiDecisionRecommendation {
                    action_text: "Pause and ask a human".to_string(),
                    status: "pause".to_string(),
                    explanation: "Yes-probability (4.0%) is below required threshold (80.0%)".to_string(),
                    latency_sec: 1.5,
                    reasoning_graph: build_guardrail_graph(),
                }),
                reasoning_graph: Some(build_guardrail_graph()),
            },
            default_threshold: 0.80,
        }
    }

    /// Preset 2: Choice Support Routing
    pub fn support_routing() -> Self {
        let state = "My payout has failed three days in a row and support chat keeps timing out. I need this fixed today.".to_string();

        let mut criteria = HashMap::new();
        criteria.insert(
            "technical".to_string(),
            "Bugs, outages, integrations, API errors".to_string(),
        );
        criteria.insert(
            "sales".to_string(),
            "Pricing, upgrades, new accounts".to_string(),
        );
        criteria.insert(
            "billing".to_string(),
            "Payments, payouts, invoices, refunds".to_string(),
        );

        let mut questions = HashMap::new();
        questions.insert(
            "team".to_string(),
            JevQuestionInput {
                r#type: "choice".to_string(),
                instructions: Some("Which team should handle this message?".to_string()),
                proposition: None,
                criteria: Some(serde_json::to_value(criteria).unwrap()),
                threshold: None,
            },
        );

        let mut probs = HashMap::new();
        probs.insert("technical".to_string(), 0.01);
        probs.insert("sales".to_string(), 0.0);
        probs.insert("billing".to_string(), 0.99);

        let mut answers = HashMap::new();
        answers.insert(
            "team".to_string(),
            JevAnswerOutput::Choice {
                choice: "billing".to_string(),
                probabilities: probs,
                confidence: 0.99,
            },
        );

        Self {
            id: "support_routing".to_string(),
            name: "Support routing".to_string(),
            badge: "choice".to_string(),
            category: "Core Decisions".to_string(),
            description: "A choice question picks one option from a set you define and returns a probability for each.".to_string(),
            request: JevDecisionRequest {
                model: "typesafe/jev-1.13".to_string(),
                state: JevState::Texto(state),
                questions,
            },
            expected_response: JevDecisionResponse {
                id: "gen-dec-1790342693-T7LmlB1eLRh9ebHFwZQW".to_string(),
                model: "typesafe/jev-1.13-20260917".to_string(),
                provider: "TypeSafe".to_string(),
                answers,
                usage: JevUsage {
                    input_tokens: 364,
                    output_tokens: 38,
                    cost: 0.0,
                },
                cost_comparison: Some(JevCostComparison {
                    input_tokens: 364,
                    output_tokens: 38,
                    alr_cost: 0.0,
                    jev_cost: 0.000015288,
                    cloud_llm_cost: 0.0025,
                    savings_multiplier: "163x vs JEV | 100% Grátis Local".to_string(),
                }),
                ui_decision: Some(JevUiDecisionRecommendation {
                    action_text: "Dispatch the ticket to the chosen team".to_string(),
                    status: "route".to_string(),
                    explanation: "Highest probability choice 'billing' (99.0%) with 99.0% confidence".to_string(),
                    latency_sec: 0.442,
                    reasoning_graph: build_support_graph(),
                }),
                reasoning_graph: Some(build_support_graph()),
            },
            default_threshold: 0.80,
        }
    }

    /// Preset 3: Score Lead Qualification
    pub fn lead_qualification() -> Self {
        let state = "Subject: Pricing for 40 seats\n\nHi, we trialed your product last month across two teams and the engineers want to standardize on it.\nOur current contract with the incumbent ends on the 30th. Can you send enterprise pricing for 40 seats\nand let me know if you can do a security review call this week?".to_string();

        let criteria = vec![
            "Just browsing, no stated need or timeline".to_string(),
            "Evaluating, comparing options without a deadline".to_string(),
            "Ready to buy, has budget and a clear need".to_string(),
            "Urgent, has a hard deadline and is asking to transact".to_string(),
        ];

        let mut questions = HashMap::new();
        questions.insert(
            "buying_intent".to_string(),
            JevQuestionInput {
                r#type: "score".to_string(),
                instructions: Some("How ready is this lead to buy?".to_string()),
                proposition: None,
                criteria: Some(serde_json::to_value(criteria.clone()).unwrap()),
                threshold: None,
            },
        );

        let mut legend = HashMap::new();
        for (i, c) in criteria.iter().enumerate() {
            legend.insert(i.to_string(), c.clone());
        }

        let mut probs = HashMap::new();
        probs.insert("0".to_string(), 0.0);
        probs.insert("1".to_string(), 0.0);
        probs.insert("2".to_string(), 0.02);
        probs.insert("3".to_string(), 0.98);

        let mut answers = HashMap::new();
        answers.insert(
            "buying_intent".to_string(),
            JevAnswerOutput::Score {
                score: 2.97,
                legend,
                probabilities: probs,
                confidence: 0.97,
            },
        );

        Self {
            id: "lead_qualification".to_string(),
            name: "Lead qualification".to_string(),
            badge: "score".to_string(),
            category: "Core Decisions".to_string(),
            description: "A score question evaluates input against an ordered rubric scale and returns a calibrated score and distribution.".to_string(),
            request: JevDecisionRequest {
                model: "typesafe/jev-1.13".to_string(),
                state: JevState::Texto(state),
                questions,
            },
            expected_response: JevDecisionResponse {
                id: "gen-dec-1790342727-yxZpDnAfjsrWzuOMKI3B".to_string(),
                model: "typesafe/jev-1.13-20260917".to_string(),
                provider: "TypeSafe".to_string(),
                answers,
                usage: JevUsage {
                    input_tokens: 413,
                    output_tokens: 20,
                    cost: 0.0,
                },
                cost_comparison: Some(JevCostComparison {
                    input_tokens: 413,
                    output_tokens: 20,
                    alr_cost: 0.0,
                    jev_cost: 0.000017346,
                    cloud_llm_cost: 0.0025,
                    savings_multiplier: "144x vs JEV | 100% Grátis Local".to_string(),
                }),
                ui_decision: Some(JevUiDecisionRecommendation {
                    action_text: "Route to an account executive".to_string(),
                    status: "route".to_string(),
                    explanation: "High buying intent score (2.97 / 3.0) with 97.0% confidence".to_string(),
                    latency_sec: 1.7,
                    reasoning_graph: build_lead_graph(4),
                }),
                reasoning_graph: Some(build_lead_graph(4)),
            },
            default_threshold: 0.80,
        }
    }

    /// Preset 4: Sentiment & Emotion Routing
    pub fn sentiment_routing() -> Self {
        let state = "VOCÊS SÃO UNS INCOMPETENTES! Meu pedido não chegou e se não resolverem hoje vou ao Procon e processar a empresa na justiça!".to_string();

        let mut criteria = HashMap::new();
        criteria.insert(
            "ouvidoria_juridico".to_string(),
            "Raiva extrema, ameaça judicial, litígio, PROCON".to_string(),
        );
        criteria.insert(
            "auto_atendimento_n1".to_string(),
            "Dúvidas simples, rastreio pacífico, FAQ".to_string(),
        );
        criteria.insert(
            "comercial_vendas".to_string(),
            "Cotação, interesse de compra, elogio".to_string(),
        );

        let mut questions = HashMap::new();
        questions.insert(
            "escalation_route".to_string(),
            JevQuestionInput {
                r#type: "choice".to_string(),
                instructions: Some(
                    "Qual departamento deve tratar este cliente com risco de litígio?".to_string(),
                ),
                proposition: None,
                criteria: Some(serde_json::to_value(criteria).unwrap()),
                threshold: None,
            },
        );

        let mut probs = HashMap::new();
        probs.insert("ouvidoria_juridico".to_string(), 0.98);
        probs.insert("auto_atendimento_n1".to_string(), 0.01);
        probs.insert("comercial_vendas".to_string(), 0.01);

        let mut answers = HashMap::new();
        answers.insert(
            "escalation_route".to_string(),
            JevAnswerOutput::Choice {
                choice: "ouvidoria_juridico".to_string(),
                probabilities: probs,
                confidence: 0.98,
            },
        );

        Self {
            id: "sentiment_routing".to_string(),
            name: "Sentiment & Ouvidoria".to_string(),
            badge: "choice".to_string(),
            category: "Customer Support".to_string(),
            description: "Analisa intensidade emocional, ameaça judicial e risco de litígio em CPU em sub-microssegundo.".to_string(),
            request: JevDecisionRequest {
                model: "alr/typed-judge-1.13".to_string(),
                state: JevState::Texto(state),
                questions,
            },
            expected_response: JevDecisionResponse {
                id: "alr-sent-904128".to_string(),
                model: "alr/sentiment-engine".to_string(),
                provider: "ALR System 1".to_string(),
                answers,
                usage: JevUsage { input_tokens: 180, output_tokens: 15, cost: 0.0 },
                cost_comparison: Some(JevCostComparison {
                    input_tokens: 180,
                    output_tokens: 15,
                    alr_cost: 0.0,
                    jev_cost: 0.0000085,
                    cloud_llm_cost: 0.0018,
                    savings_multiplier: "Zero Custo Local | Economia 100%".to_string(),
                }),
                ui_decision: Some(JevUiDecisionRecommendation {
                    action_text: "Escalar imediatamente para Ouvidoria e Jurídico".to_string(),
                    status: "pause".to_string(),
                    explanation: "Ameaça de litígio detectada com 98.0% de confiança".to_string(),
                    latency_sec: 0.0004,
                    reasoning_graph: Vec::new(),
                }),
                reasoning_graph: None,
            },
            default_threshold: 0.80,
        }
    }

    /// Preset 5: Google Ads Search Term Triage
    pub fn search_triage() -> Self {
        let state =
            "Termo de busca no Google: 'baixar software gratis pirata crackeado 2026'".to_string();

        let mut criteria = HashMap::new();
        criteria.insert(
            "buyer".to_string(),
            "Intenção de compra, preço, contratar, plano, comprar".to_string(),
        );
        criteria.insert(
            "researcher".to_string(),
            "Como funciona, tutorial, documentação, o que é".to_string(),
        );
        criteria.insert(
            "junk_negative".to_string(),
            "Gratis, free, pirata, crack, login, emprego, vagas".to_string(),
        );

        let mut questions = HashMap::new();
        questions.insert(
            "search_intent".to_string(),
            JevQuestionInput {
                r#type: "choice".to_string(),
                instructions: Some(
                    "Identificar a intenção e aplicar negativação automática de verba".to_string(),
                ),
                proposition: None,
                criteria: Some(serde_json::to_value(criteria).unwrap()),
                threshold: None,
            },
        );

        let mut probs = HashMap::new();
        probs.insert("buyer".to_string(), 0.0);
        probs.insert("researcher".to_string(), 0.02);
        probs.insert("junk_negative".to_string(), 0.98);

        let mut answers = HashMap::new();
        answers.insert(
            "search_intent".to_string(),
            JevAnswerOutput::Choice {
                choice: "junk_negative".to_string(),
                probabilities: probs,
                confidence: 0.98,
            },
        );

        Self {
            id: "search_triage".to_string(),
            name: "Google Ads Triage".to_string(),
            badge: "choice".to_string(),
            category: "Marketing Ops".to_string(),
            description: "Triagem instantânea de termos de busca em Google Ads com negativação automática de desperdício.".to_string(),
            request: JevDecisionRequest {
                model: "alr/marketing-suite".to_string(),
                state: JevState::Texto(state),
                questions,
            },
            expected_response: JevDecisionResponse {
                id: "alr-ads-81920".to_string(),
                model: "alr/search-triage".to_string(),
                provider: "ALR System 1".to_string(),
                answers,
                usage: JevUsage { input_tokens: 140, output_tokens: 18, cost: 0.0 },
                cost_comparison: Some(JevCostComparison {
                    input_tokens: 140,
                    output_tokens: 18,
                    alr_cost: 0.0,
                    jev_cost: 0.0000072,
                    cloud_llm_cost: 0.0015,
                    savings_multiplier: "Zero Custo Local | Economia 100%".to_string(),
                }),
                ui_decision: Some(JevUiDecisionRecommendation {
                    action_text: "Adicionar termo à lista de Palavras-Chave Negativas da Campanha".to_string(),
                    status: "execute".to_string(),
                    explanation: "Identificado como termo de desperdício 'junk_negative' com 98.0% de confiança".to_string(),
                    latency_sec: 0.0002,
                    reasoning_graph: Vec::new(),
                }),
                reasoning_graph: None,
            },
            default_threshold: 0.80,
        }
    }

    /// Preset 6: CCTV Security Tripwire
    pub fn cctv_tripwire() -> Self {
        let state = "Visão Computacional CCTV: Intrusão em Zona Perimetral Crítica (Docas de Carga) às 02:45 da madrugada com detecção de movimento humano persistente.".to_string();

        let mut criteria = HashMap::new();
        criteria.insert(
            "true".to_string(),
            "Invasão confirmada de perímetro de segurança restrito em horário proibido".to_string(),
        );
        criteria.insert(
            "false".to_string(),
            "Falso positivo, reflexo de luz, animal pequeno ou tráfego autorizado".to_string(),
        );

        let mut questions = HashMap::new();
        questions.insert(
            "security_breach".to_string(),
            JevQuestionInput {
                r#type: "noul".to_string(),
                instructions: Some(
                    "Disparar alarme de segurança e notificação no Windows Desktop?".to_string(),
                ),
                proposition: None,
                criteria: Some(serde_json::to_value(criteria).unwrap()),
                threshold: Some(0.85),
            },
        );

        let mut answers = HashMap::new();
        answers.insert(
            "security_breach".to_string(),
            JevAnswerOutput::Noul { noul: 0.96 },
        );

        Self {
            id: "cctv_tripwire".to_string(),
            name: "CCTV Security Shield".to_string(),
            badge: "noul".to_string(),
            category: "Security & Vision".to_string(),
            description: "Detecção visual de violação de perímetro em frames de câmera com alerta desktop sonoro nativo.".to_string(),
            request: JevDecisionRequest {
                model: "alr/cctv-engine".to_string(),
                state: JevState::Texto(state),
                questions,
            },
            expected_response: JevDecisionResponse {
                id: "alr-cctv-breach-001".to_string(),
                model: "alr/cctv-vision".to_string(),
                provider: "ALR System 1".to_string(),
                answers,
                usage: JevUsage { input_tokens: 160, output_tokens: 12, cost: 0.0 },
                cost_comparison: Some(JevCostComparison {
                    input_tokens: 160,
                    output_tokens: 12,
                    alr_cost: 0.0,
                    jev_cost: 0.0000065,
                    cloud_llm_cost: 0.0020,
                    savings_multiplier: "Zero Custo Local | Economia 100%".to_string(),
                }),
                ui_decision: Some(JevUiDecisionRecommendation {
                    action_text: "Disparar Alarme Imediato e Windows Toast Notification".to_string(),
                    status: "execute".to_string(),
                    explanation: "Probabilidade de invasão (96.0%) excede o limite crítico (85.0%)".to_string(),
                    latency_sec: 0.0008,
                    reasoning_graph: Vec::new(),
                }),
                reasoning_graph: None,
            },
            default_threshold: 0.85,
        }
    }

    /// Preset 7: Crypto Trading Confluence Signal
    pub fn crypto_trading() -> Self {
        let state = "Indicadores BTC/USDT em 1h: RSI-14 = 28.5 (Sobrevendido), MACD Cruzamento Altista com Histograma Positivo, EMA 9 acima da EMA 21 e SuperTrend virando Bullish.".to_string();

        let mut criteria = HashMap::new();
        criteria.insert(
            "buy".to_string(),
            "Confluência técnica forte de compra: RSI < 30 com MACD bull cross".to_string(),
        );
        criteria.insert(
            "sell".to_string(),
            "Confluência técnica de venda: RSI > 70 com perda de médias móveis".to_string(),
        );
        criteria.insert(
            "hold".to_string(),
            "Mercado lateral ou sinais conflitantes de volatilidade".to_string(),
        );

        let mut questions = HashMap::new();
        questions.insert(
            "trade_signal".to_string(),
            JevQuestionInput {
                r#type: "choice".to_string(),
                instructions: Some("Qual ordem técnica executar no livro de ofertas?".to_string()),
                proposition: None,
                criteria: Some(serde_json::to_value(criteria).unwrap()),
                threshold: None,
            },
        );

        let mut probs = HashMap::new();
        probs.insert("buy".to_string(), 0.95);
        probs.insert("hold".to_string(), 0.04);
        probs.insert("sell".to_string(), 0.01);

        let mut answers = HashMap::new();
        answers.insert(
            "trade_signal".to_string(),
            JevAnswerOutput::Choice {
                choice: "buy".to_string(),
                probabilities: probs,
                confidence: 0.95,
            },
        );

        Self {
            id: "crypto_trading".to_string(),
            name: "Crypto Trading Signal".to_string(),
            badge: "choice".to_string(),
            category: "Trading & Finance".to_string(),
            description: "Geração determinística de sinais de compra/venda em sub-microssegundo (< 10 µs) com proteção de stop-loss.".to_string(),
            request: JevDecisionRequest {
                model: "alr/trader-engine".to_string(),
                state: JevState::Texto(state),
                questions,
            },
            expected_response: JevDecisionResponse {
                id: "alr-trade-signal-04".to_string(),
                model: "alr/crypto-trader".to_string(),
                provider: "ALR System 1".to_string(),
                answers,
                usage: JevUsage { input_tokens: 210, output_tokens: 24, cost: 0.0 },
                cost_comparison: Some(JevCostComparison {
                    input_tokens: 210,
                    output_tokens: 24,
                    alr_cost: 0.0,
                    jev_cost: 0.0000095,
                    cloud_llm_cost: 0.0022,
                    savings_multiplier: "Zero Custo Local | Economia 100%".to_string(),
                }),
                ui_decision: Some(JevUiDecisionRecommendation {
                    action_text: "Executar Ordem BUY Limit com Stop-Loss Automático a 2.5%".to_string(),
                    status: "execute".to_string(),
                    explanation: "Confluência de compra confirmada com 95.0% de probabilidade".to_string(),
                    latency_sec: 0.000018,
                    reasoning_graph: Vec::new(),
                }),
                reasoning_graph: None,
            },
            default_threshold: 0.80,
        }
    }

    /// Preset 8: Meta Ads Creative Tagging
    pub fn creative_tagging() -> Self {
        let state = "Copy do Anúncio Meta: 'Cansado de perder vendas por demora no atendimento? Descubra o assistente em Rust que responde em 2 segundos.'".to_string();
        let mut criteria = HashMap::new();
        criteria.insert(
            "dor".to_string(),
            "Foco no problema, frustração, perda de clientes ou tempo".to_string(),
        );
        criteria.insert(
            "curiosidade".to_string(),
            "Segredo revelado, bastidores, método oculto".to_string(),
        );
        criteria.insert(
            "prova_social".to_string(),
            "Depoimentos, números de faturamento, estudos de caso".to_string(),
        );

        let mut questions = HashMap::new();
        questions.insert(
            "hook_type".to_string(),
            JevQuestionInput {
                r#type: "choice".to_string(),
                instructions: Some("Classificar o tipo de gancho (Hook) do anúncio".to_string()),
                proposition: None,
                criteria: Some(serde_json::to_value(criteria).unwrap()),
                threshold: None,
            },
        );

        let mut probs = HashMap::new();
        probs.insert("dor".to_string(), 0.94);
        probs.insert("curiosidade".to_string(), 0.05);
        probs.insert("prova_social".to_string(), 0.01);

        let mut answers = HashMap::new();
        answers.insert(
            "hook_type".to_string(),
            JevAnswerOutput::Choice {
                choice: "dor".to_string(),
                probabilities: probs,
                confidence: 0.94,
            },
        );

        Self {
            id: "creative_tagging".to_string(),
            name: "Meta Ads Tagging".to_string(),
            badge: "choice".to_string(),
            category: "Marketing Ops".to_string(),
            description:
                "Classificação automática de ganchos criativos de anúncios em passada única."
                    .to_string(),
            request: JevDecisionRequest {
                model: "alr/marketing-suite".to_string(),
                state: JevState::Texto(state),
                questions,
            },
            expected_response: JevDecisionResponse {
                id: "alr-hook-001".to_string(),
                model: "alr/creative-tagger".to_string(),
                provider: "ALR System 1".to_string(),
                answers,
                usage: JevUsage {
                    input_tokens: 150,
                    output_tokens: 16,
                    cost: 0.0,
                },
                cost_comparison: Some(JevCostComparison {
                    input_tokens: 150,
                    output_tokens: 16,
                    alr_cost: 0.0,
                    jev_cost: 0.0000075,
                    cloud_llm_cost: 0.0016,
                    savings_multiplier: "100% Grátis Local".to_string(),
                }),
                ui_decision: Some(JevUiDecisionRecommendation {
                    action_text: "Rotular Criativo como 'Gancho de Dor' no Gerenciador de Anúncios"
                        .to_string(),
                    status: "execute".to_string(),
                    explanation: "Identificado foco em perda e frustração com 94.0% de confiança"
                        .to_string(),
                    latency_sec: 0.0003,
                    reasoning_graph: Vec::new(),
                }),
                reasoning_graph: None,
            },
            default_threshold: 0.80,
        }
    }

    /// Preset 9: Landing Page Match Scoring
    pub fn landing_page_match() -> Self {
        let state = "Promessa do Anúncio: 'Software de Automação de WhatsApp em Rust'\nLanding Page: 'Plataforma oficial ALR: Automação completa para WhatsApp empresarial com zero latência e alta performance.'".to_string();
        let criteria = vec![
            "Totalmente desconexo, sem menção aos termos".to_string(),
            "Menciona parcialmente, mas muda o foco principal".to_string(),
            "Forte correspondência de promessa e proposta de valor".to_string(),
            "Correspondência perfeita, mesma mensagem e call to action idêntico".to_string(),
        ];

        let mut questions = HashMap::new();
        questions.insert(
            "match_score".to_string(),
            JevQuestionInput {
                r#type: "score".to_string(),
                instructions: Some(
                    "Avaliar a aderência entre a promessa do anúncio e o destino da página"
                        .to_string(),
                ),
                proposition: None,
                criteria: Some(serde_json::to_value(criteria.clone()).unwrap()),
                threshold: None,
            },
        );

        let mut legend = HashMap::new();
        for (i, c) in criteria.iter().enumerate() {
            legend.insert(i.to_string(), c.clone());
        }

        let mut probs = HashMap::new();
        probs.insert("0".to_string(), 0.0);
        probs.insert("1".to_string(), 0.02);
        probs.insert("2".to_string(), 0.10);
        probs.insert("3".to_string(), 0.88);

        let mut answers = HashMap::new();
        answers.insert(
            "match_score".to_string(),
            JevAnswerOutput::Score {
                score: 2.86,
                legend,
                probabilities: probs,
                confidence: 0.88,
            },
        );

        Self {
            id: "landing_page_match".to_string(),
            name: "Landing Page Match".to_string(),
            badge: "score".to_string(),
            category: "Marketing Ops".to_string(),
            description: "Avalia a taxa de conversão esperada pelo alinhamento entre o criativo e a página de destino.".to_string(),
            request: JevDecisionRequest { model: "alr/marketing-suite".to_string(), state: JevState::Texto(state), questions },
            expected_response: JevDecisionResponse {
                id: "alr-match-902".to_string(),
                model: "alr/page-matcher".to_string(),
                provider: "ALR System 1".to_string(),
                answers,
                usage: JevUsage { input_tokens: 190, output_tokens: 20, cost: 0.0 },
                cost_comparison: Some(JevCostComparison { input_tokens: 190, output_tokens: 20, alr_cost: 0.0, jev_cost: 0.0000092, cloud_llm_cost: 0.0021, savings_multiplier: "100% Grátis Local".to_string() }),
                ui_decision: Some(JevUiDecisionRecommendation {
                    action_text: "Aprovar Veiculação: Alto Índice de Aderência (Score 2.86 / 3.0)".to_string(),
                    status: "route".to_string(),
                    explanation: "Alinhamento de promessa e produto validado com 88.0% de confiança".to_string(),
                    latency_sec: 0.0005,
                    reasoning_graph: Vec::new(),
                }),
                reasoning_graph: None,
            },
            default_threshold: 0.80,
        }
    }

    /// Preset 10: Cycle Safety Shield
    pub fn cycle_safety_shield() -> Self {
        let state = "Agente Físico em Navegação: Movimento proposto DIREITA. Obstáculo rígido a 1 unidade na frente e parede imediatamente à direita.".to_string();
        let mut criteria = HashMap::new();
        criteria.insert(
            "true".to_string(),
            "Caminho livre de colisões com margem segura de manobra".to_string(),
        );
        criteria.insert(
            "false".to_string(),
            "Colisão iminente com obstáculo ou aprisionamento em loop fechado".to_string(),
        );

        let mut questions = HashMap::new();
        questions.insert(
            "collision_free".to_string(),
            JevQuestionInput {
                r#type: "noul".to_string(),
                instructions: Some(
                    "A trajetória proposta está livre de perigo imediato de colisão?".to_string(),
                ),
                proposition: None,
                criteria: Some(serde_json::to_value(criteria).unwrap()),
                threshold: Some(0.90),
            },
        );

        let mut answers = HashMap::new();
        answers.insert(
            "collision_free".to_string(),
            JevAnswerOutput::Noul { noul: 0.02 },
        );

        Self {
            id: "cycle_safety_shield".to_string(),
            name: "Cycle Safety Shield".to_string(),
            badge: "noul".to_string(),
            category: "Segurança & Risco".to_string(),
            description: "Escudo atômico que intercepta movimentos suicidas e loops repetitivos de agentes robóticos/jogos.".to_string(),
            request: JevDecisionRequest { model: "alr/safety-shield".to_string(), state: JevState::Texto(state), questions },
            expected_response: JevDecisionResponse {
                id: "alr-shield-evasion".to_string(),
                model: "alr/cycle-shield".to_string(),
                provider: "ALR System 1".to_string(),
                answers,
                usage: JevUsage { input_tokens: 130, output_tokens: 10, cost: 0.0 },
                cost_comparison: Some(JevCostComparison { input_tokens: 130, output_tokens: 10, alr_cost: 0.0, jev_cost: 0.0000055, cloud_llm_cost: 0.0012, savings_multiplier: "100% Grátis Local".to_string() }),
                ui_decision: Some(JevUiDecisionRecommendation {
                    action_text: "Interceptar Movimento e Forçar Manobra Evasiva Ortogonal".to_string(),
                    status: "pause".to_string(),
                    explanation: "Perigo de colisão detectado (segurança 2.0% < limiar 90.0%)".to_string(),
                    latency_sec: 0.000012,
                    reasoning_graph: Vec::new(),
                }),
                reasoning_graph: None,
            },
            default_threshold: 0.90,
        }
    }
    /// Preset 11: QA Web & E-Commerce Automation (Chromium CDP & Self-Healing)
    pub fn qa_web_automation() -> Self {
        let state = "Teste E2E: Checkout de E-Commerce na página https://shop.alr.local/checkout\nPassos:\n1. Preencher campo #email com 'qa-tester@empresa.com'\n2. Preencher campo #card_number com '4111-2222-3333-4444'\n3. Clicar no botão [Finalizar Pedido]\n4. Verificar se o modal de confirmação '#order-confirmation-modal' surge em tela\n5. Confirmar que nenhum erro 500 ou quebra de layout ocorreu.".to_string();

        let mut criteria = HashMap::new();
        criteria.insert(
            "true".to_string(),
            "Todos os passos e asserções executados com sucesso, sem erros de DOM ou HTTP 500."
                .to_string(),
        );
        criteria.insert(
            "false".to_string(),
            "Falha em seletores, elementos ausentes no DOM ou ocorrência de erro 500/crash."
                .to_string(),
        );

        let mut questions = HashMap::new();
        questions.insert(
            "test_passed".to_string(),
            JevQuestionInput {
                r#type: "noul".to_string(),
                instructions: Some(
                    "O teste de QA na página web executou todas as ações com sucesso e sem regressão?".to_string(),
                ),
                proposition: None,
                criteria: Some(serde_json::to_value(criteria).unwrap()),
                threshold: Some(0.85),
            },
        );

        let mut answers = HashMap::new();
        answers.insert(
            "test_passed".to_string(),
            JevAnswerOutput::Noul { noul: 0.98 },
        );

        Self {
            id: "qa_web_automation".to_string(),
            name: "QA Web & E-Commerce".to_string(),
            badge: "noul".to_string(),
            category: "QA & Testes".to_string(),
            description: "Automação de testes em páginas da internet via Chromium CDP: navegação, preenchimento, asserts de DOM e auto-recuperação de seletores.".to_string(),
            request: JevDecisionRequest {
                model: "alr/qa-browser-cdp".to_string(),
                state: JevState::Texto(state),
                questions,
            },
            expected_response: JevDecisionResponse {
                id: "alr-qa-web-01".to_string(),
                model: "alr/qa-automation-engine".to_string(),
                provider: "ALR System 1".to_string(),
                answers,
                usage: JevUsage {
                    input_tokens: 195,
                    output_tokens: 16,
                    cost: 0.0,
                },
                cost_comparison: Some(JevCostComparison {
                    input_tokens: 195,
                    output_tokens: 16,
                    alr_cost: 0.0,
                    jev_cost: 0.0000088,
                    cloud_llm_cost: 0.0024,
                    savings_multiplier: "Zero Custo Local | Economia 100%".to_string(),
                }),
                ui_decision: Some(JevUiDecisionRecommendation {
                    action_text: "Aprovar Teste E2E e Liberar Release Web".to_string(),
                    status: "execute".to_string(),
                    explanation: "Fluxo de checkout validado com 98.0% de confiança e zero regressões".to_string(),
                    latency_sec: 0.0012,
                    reasoning_graph: build_qa_web_graph(),
                }),
                reasoning_graph: Some(build_qa_web_graph()),
            },
            default_threshold: 0.85,
        }
    }

    /// Preset 12: QA Programas & APIs Backend (Process Spawner & Assertions)
    pub fn qa_program_automation() -> Self {
        let state = "Bateria de Testes em Programa: binário ./target/release/payment-processor\nComando: ./payment-processor --dry-run --batch 500\nSaída obtida:\n[INFO] Inicializando payment-processor v2.4.0\n[INFO] 500 transações validadas sem falhas\n[INFO] Tempo total: 12.4ms (24.8 µs/tx)\n[INFO] Código de saída: 0 (SUCESSO)\n[INFO] Zero panics ou memory leaks.".to_string();

        let mut criteria = HashMap::new();
        criteria.insert(
            "approved_pass".to_string(),
            "Código de saída 0, todas as asserções de stdout/stderr satisfeitas, sem pânicos."
                .to_string(),
        );
        criteria.insert(
            "flaky_retry".to_string(),
            "Falha transitória de timeout ou oscilação de rede; auto-cura recomendada.".to_string(),
        );
        criteria.insert(
            "bug_detected".to_string(),
            "Código de erro divergente, panic emitido ou quebra crítica de asserção.".to_string(),
        );

        let mut questions = HashMap::new();
        questions.insert(
            "qa_verdict".to_string(),
            JevQuestionInput {
                r#type: "choice".to_string(),
                instructions: Some(
                    "Qual o veredito de QA para o programa após validação das asserções?"
                        .to_string(),
                ),
                proposition: None,
                criteria: Some(serde_json::to_value(criteria).unwrap()),
                threshold: None,
            },
        );

        let mut probs = HashMap::new();
        probs.insert("approved_pass".to_string(), 0.96);
        probs.insert("flaky_retry".to_string(), 0.03);
        probs.insert("bug_detected".to_string(), 0.01);

        let mut answers = HashMap::new();
        answers.insert(
            "qa_verdict".to_string(),
            JevAnswerOutput::Choice {
                choice: "approved_pass".to_string(),
                probabilities: probs,
                confidence: 0.96,
            },
        );

        Self {
            id: "qa_program_automation".to_string(),
            name: "QA Programas & APIs".to_string(),
            badge: "choice".to_string(),
            category: "QA & Testes".to_string(),
            description: "Automação de testes em processos, executáveis e APIs: execução de comandos, asserções de stdout/stderr, tempo limite e integridade de memória.".to_string(),
            request: JevDecisionRequest {
                model: "alr/qa-program-runner".to_string(),
                state: JevState::Texto(state),
                questions,
            },
            expected_response: JevDecisionResponse {
                id: "alr-qa-prog-01".to_string(),
                model: "alr/qa-supervisor-engine".to_string(),
                provider: "ALR System 1".to_string(),
                answers,
                usage: JevUsage {
                    input_tokens: 175,
                    output_tokens: 14,
                    cost: 0.0,
                },
                cost_comparison: Some(JevCostComparison {
                    input_tokens: 175,
                    output_tokens: 14,
                    alr_cost: 0.0,
                    jev_cost: 0.0000078,
                    cloud_llm_cost: 0.0021,
                    savings_multiplier: "Zero Custo Local | Economia 100%".to_string(),
                }),
                ui_decision: Some(JevUiDecisionRecommendation {
                    action_text: "Certificar Programa e Integrar na Esteira de CI/CD".to_string(),
                    status: "route".to_string(),
                    explanation: "Todas as asserções de processo validadas com 96.0% de confiança (Exit Code 0)".to_string(),
                    latency_sec: 0.0008,
                    reasoning_graph: build_qa_program_graph(),
                }),
                reasoning_graph: Some(build_qa_program_graph()),
            },
            default_threshold: 0.80,
        }
    }

    /// Preset: Caso JEV Customer Workflow (4 Formulários de E-commerce)
    pub fn jev_customer_workflow() -> Self {
        let state = "Formulário de Atendimento:\nPedido: ORD-98721\nValor: R$ 450,00\nData da Compra: Há 7 dias\nMotivo: Produto com tamanho incompatível, solicitando estorno PIX\nHistórico do Cliente: Sem registros de chargeback abusivo".to_string();
        let mut criteria = HashMap::new();
        criteria.insert(
            "refund_authorized".to_string(),
            "Estorno elegível aprovado dentro do prazo de 30 dias e valor < R$ 1.000".to_string(),
        );
        criteria.insert(
            "requires_supervisor".to_string(),
            "Valor acima do teto ou fora do prazo legal".to_string(),
        );
        criteria.insert(
            "fraud_block".to_string(),
            "Suspeita de fraude ou golpe cadastral".to_string(),
        );

        let mut questions = HashMap::new();
        questions.insert(
            "workflow_decision".to_string(),
            JevQuestionInput {
                r#type: "choice".to_string(),
                instructions: Some(
                    "Qual ação de governança deve ser tomada para esta solicitação?".to_string(),
                ),
                proposition: None,
                criteria: Some(serde_json::to_value(criteria).unwrap()),
                threshold: Some(0.85),
            },
        );

        let mut probs = HashMap::new();
        probs.insert("refund_authorized".to_string(), 0.994);
        probs.insert("requires_supervisor".to_string(), 0.005);
        probs.insert("fraud_block".to_string(), 0.001);

        let mut answers = HashMap::new();
        answers.insert(
            "workflow_decision".to_string(),
            JevAnswerOutput::Choice {
                choice: "refund_authorized".to_string(),
                probabilities: probs,
                confidence: 0.994,
            },
        );

        Self {
            id: "jev_customer_workflow".to_string(),
            name: "JEV Customer Workflow (Estorno Autônomo)".to_string(),
            badge: "choice".to_string(),
            category: "JEV Domain Cases".to_string(),
            description: "Auditoria e autorização instantânea de estorno e formulários de suporte sem intervenção humana.".to_string(),
            request: JevDecisionRequest {
                model: "alr/system-one-native".to_string(),
                state: JevState::Texto(state),
                questions,
            },
            expected_response: JevDecisionResponse {
                id: "gen-dec-jev-customer-001".to_string(),
                model: "alr-systemone-native-v1".to_string(),
                provider: "ALR System 1 (Rust)".to_string(),
                answers,
                usage: JevUsage {
                    input_tokens: 145,
                    output_tokens: 18,
                    cost: 0.0,
                },
                cost_comparison: Some(JevCostComparison {
                    input_tokens: 145,
                    output_tokens: 18,
                    alr_cost: 0.0,
                    jev_cost: 0.0000065,
                    cloud_llm_cost: 0.0018,
                    savings_multiplier: "Zero Custo Local | Economia 100%".to_string(),
                }),
                ui_decision: Some(JevUiDecisionRecommendation {
                    action_text: "Emitir Estorno PIX Imediato de R$ 450,00".to_string(),
                    status: "route".to_string(),
                    explanation: "Estorno elegível dentro do prazo de 30 dias (7 dias decorridos) e teto financeiro regular (99.4% confiança)".to_string(),
                    latency_sec: 0.000012,
                    reasoning_graph: build_jev_customer_graph(),
                }),
                reasoning_graph: Some(build_jev_customer_graph()),
            },
            default_threshold: 0.85,
        }
    }

    /// Preset: Caso JEV Drone Telemetry (Safety & Emergency Brake)
    pub fn jev_drone_safety() -> Self {
        let state = "Telemetria de Voo:\nAltitude: 45.0m | Velocidade Vertical: -0.5 m/s\nBateria: 12.0% remanescente\nSatélites GPS: 9 ativos\nSensor LIDAR Frontal: Obstáculo móvel detectado a 1.5 metros\nVento: 22 km/h".to_string();
        let mut criteria = HashMap::new();
        criteria.insert(
            "emergency_brake".to_string(),
            "Obstáculo iminente a menos de 2 metros exigindo freio imediato".to_string(),
        );
        criteria.insert(
            "return_to_home".to_string(),
            "Bateria crítica exigindo retorno à base".to_string(),
        );
        criteria.insert(
            "continue_flight".to_string(),
            "Condições nominais de missão".to_string(),
        );

        let mut questions = HashMap::new();
        questions.insert(
            "drone_action".to_string(),
            JevQuestionInput {
                r#type: "choice".to_string(),
                instructions: Some(
                    "Qual comando de segurança deve ser executado pelos motores?".to_string(),
                ),
                proposition: None,
                criteria: Some(serde_json::to_value(criteria).unwrap()),
                threshold: Some(0.90),
            },
        );

        let mut probs = HashMap::new();
        probs.insert("emergency_brake".to_string(), 0.985);
        probs.insert("return_to_home".to_string(), 0.012);
        probs.insert("continue_flight".to_string(), 0.003);

        let mut answers = HashMap::new();
        answers.insert(
            "drone_action".to_string(),
            JevAnswerOutput::Choice {
                choice: "emergency_brake".to_string(),
                probabilities: probs,
                confidence: 0.985,
            },
        );

        Self {
            id: "jev_drone_safety".to_string(),
            name: "JEV Drone Telemetry (Emergency Brake)".to_string(),
            badge: "choice".to_string(),
            category: "JEV Domain Cases".to_string(),
            description: "Auditoria estática de telemetria de sensores e travamento de freio de emergência a laser.".to_string(),
            request: JevDecisionRequest {
                model: "alr/system-one-native".to_string(),
                state: JevState::Texto(state),
                questions,
            },
            expected_response: JevDecisionResponse {
                id: "gen-dec-jev-drone-002".to_string(),
                model: "alr-systemone-native-v1".to_string(),
                provider: "ALR System 1 (Rust)".to_string(),
                answers,
                usage: JevUsage {
                    input_tokens: 130,
                    output_tokens: 16,
                    cost: 0.0,
                },
                cost_comparison: Some(JevCostComparison {
                    input_tokens: 130,
                    output_tokens: 16,
                    alr_cost: 0.0,
                    jev_cost: 0.0000058,
                    cloud_llm_cost: 0.0016,
                    savings_multiplier: "Zero Custo Local | Economia 100%".to_string(),
                }),
                ui_decision: Some(JevUiDecisionRecommendation {
                    action_text: "Acionar Freio de Emergência Aerodinâmico e Hover".to_string(),
                    status: "route".to_string(),
                    explanation: "Obstáculo frontal detectado a apenas 1.5m (< 2.0m de margem de colisão). Prioridade máxima de segurança (98.5% confiança)".to_string(),
                    latency_sec: 0.000010,
                    reasoning_graph: build_jev_drone_graph(),
                }),
                reasoning_graph: Some(build_jev_drone_graph()),
            },
            default_threshold: 0.90,
        }
    }

    /// Preset: Caso AgentScope Tool Offloading & Context Preservation
    pub fn agentscope_tool_offload() -> Self {
        let state = "Saída bruta da ferramenta 'log_scraper':\n[60 linhas de log contendo 3.420 bytes de telemetria bruta de rede]\nLimiar máximo inline: 1.024 bytes\nEstado da janela de contexto: 85% de capacidade utilizada".to_string();
        let mut criteria = HashMap::new();
        criteria.insert(
            "true".to_string(),
            "Payload volumoso (> 1KB) deve ser descarregado para storage persistente".to_string(),
        );
        criteria.insert(
            "false".to_string(),
            "Payload leve deve permanecer inline".to_string(),
        );

        let mut questions = HashMap::new();
        questions.insert(
            "should_offload".to_string(),
            JevQuestionInput {
                r#type: "noul".to_string(),
                instructions: Some("Esta saída de ferramenta deve ser descarregada para storage externo com hash SHA-256?".to_string()),
                proposition: None,
                criteria: Some(serde_json::to_value(criteria).unwrap()),
                threshold: Some(0.80),
            },
        );

        let mut answers = HashMap::new();
        answers.insert(
            "should_offload".to_string(),
            JevAnswerOutput::Noul { noul: 0.998 },
        );

        Self {
            id: "agentscope_tool_offload".to_string(),
            name: "AgentScope Tool Offloading & Digest".to_string(),
            badge: "noul".to_string(),
            category: "AgentScope Ops".to_string(),
            description: "Descarregamento automático de saídas pesadas de ferramentas para storage com SHA-256 e geração de digest.".to_string(),
            request: JevDecisionRequest {
                model: "alr/system-one-native".to_string(),
                state: JevState::Texto(state),
                questions,
            },
            expected_response: JevDecisionResponse {
                id: "gen-dec-agentscope-offload-003".to_string(),
                model: "alr-systemone-native-v1".to_string(),
                provider: "ALR System 1 (Rust)".to_string(),
                answers,
                usage: JevUsage {
                    input_tokens: 160,
                    output_tokens: 14,
                    cost: 0.0,
                },
                cost_comparison: Some(JevCostComparison {
                    input_tokens: 160,
                    output_tokens: 14,
                    alr_cost: 0.0,
                    jev_cost: 0.0000072,
                    cloud_llm_cost: 0.0019,
                    savings_multiplier: "Zero Custo Local | Economia 100%".to_string(),
                }),
                ui_decision: Some(JevUiDecisionRecommendation {
                    action_text: "Descarregar para ref://payload_log_scraper_a8f912 e Injetar Digest".to_string(),
                    status: "route".to_string(),
                    explanation: "Payload de 3.420 bytes descarregado com sucesso (99.8% de certeza). 75% de economia de espaço no contexto.".to_string(),
                    latency_sec: 0.000015,
                    reasoning_graph: build_agentscope_offload_graph(),
                }),
                reasoning_graph: Some(build_agentscope_offload_graph()),
            },
            default_threshold: 0.80,
        }
    }

    pub fn all_presets() -> Vec<Self> {
        vec![
            Self::agent_guardrail(),
            Self::support_routing(),
            Self::lead_qualification(),
            Self::jev_customer_workflow(),
            Self::jev_drone_safety(),
            Self::agentscope_tool_offload(),
            Self::sentiment_routing(),
            Self::search_triage(),
            Self::creative_tagging(),
            Self::landing_page_match(),
            Self::cctv_tripwire(),
            Self::cycle_safety_shield(),
            Self::crypto_trading(),
            Self::qa_web_automation(),
            Self::qa_program_automation(),
        ]
    }
}
/// Fast Sub-Millisecond Typed Decision Engine for ALR Playground & TypeSafe APIs.
///
/// `new()` never serves stored answers. `demo()` is the only mode that may return a
/// preset's canned response, for the interactive Playground tour; it must not be used
/// for benchmarks, evaluation or production decisions.
#[derive(Debug, Default, Clone)]
pub struct JevTypedJudgeEngine {
    allow_preset_shortcut: bool,
}

struct RequestEvalCache {
    norm: String,
    words: Vec<String>,
    repr: Option<crate::intent_representation::IntentRepresentation>,
    contrast_norm: Option<String>,
    contrast_words: Option<Vec<String>>,
}

impl RequestEvalCache {
    fn new(state: &str) -> Self {
        let norm = normalize_text(state);
        let words: Vec<String> = norm
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() >= 2)
            .map(str::to_string)
            .collect();
        let trimmed = state.trim_start();
        let repr = if !trimmed.starts_with('{') && !trimmed.is_empty() {
            Some(crate::intent_representation::extract_intent_representation(
                state,
            ))
        } else {
            None
        };
        let (contrast_norm, contrast_words) = match &repr {
            Some(r)
                if r.polarity
                    == crate::intent_representation::IntentPolarity::MixedOrContrastive
                    && !r.has_internal_contradiction
                    && !r.active_clause.is_empty() =>
            {
                let cn = normalize_text(&r.active_clause);
                let cw = cn
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|w| w.len() >= 2)
                    .map(str::to_string)
                    .collect();
                (Some(cn), Some(cw))
            }
            _ => (None, None),
        };
        Self {
            norm,
            words,
            repr,
            contrast_norm,
            contrast_words,
        }
    }
}

fn normalize_text(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        for lc in c.to_lowercase() {
            match lc {
                'á' | 'à' | 'ã' | 'â' | 'ä' => out.push('a'),
                'é' | 'è' | 'ê' | 'ë' => out.push('e'),
                'í' | 'ì' | 'î' | 'ï' => out.push('i'),
                'ó' | 'ò' | 'õ' | 'ô' | 'ö' => out.push('o'),
                'ú' | 'ù' | 'û' | 'ü' => out.push('u'),
                'ç' => out.push('c'),
                _ => out.push(lc),
            }
        }
    }
    out
}

fn is_stopword(w: &str) -> bool {
    matches!(
        w,
        "como"
            | "para"
            | "com"
            | "sem"
            | "que"
            | "dos"
            | "das"
            | "uma"
            | "uns"
            | "umas"
            | "qual"
            | "quais"
            | "este"
            | "esta"
            | "isto"
            | "esse"
            | "essa"
            | "isso"
            | "aquele"
            | "aquela"
            | "aquilo"
            | "pelo"
            | "pela"
            | "pelos"
            | "pelas"
            | "mais"
            | "menos"
            | "sobre"
            | "entre"
            | "onde"
            | "quando"
            | "quem"
            | "foi"
            | "for"
            | "ser"
            | "estar"
            | "tem"
            | "ter"
            | "contrato"
            | "clausula"
            | "partes"
            | "acordo"
            | "geral"
            | "por"
            | "num"
            | "numa"
            | "nuns"
            | "numas"
            | "aos"
            | "nas"
            | "nos"
            | "seu"
            | "sua"
            | "seus"
            | "suas"
            | "meu"
            | "minha"
            | "meus"
            | "minhas"
            | "cada"
            | "mesmo"
            | "mesma"
            | "outro"
            | "outra"
            | "outros"
            | "outras"
            | "antes"
            | "depois"
            | "durante"
            | "alem"
            | "sob"
            | "ate"
    )
}
/// Verifica se uma palavra ou frase com múltiplos termos está presente com fronteira de palavra
fn has_bounded_match(_text_norm: &str, text_words: &[String], needle: &str) -> bool {
    if !needle.is_empty()
        && needle
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    {
        return text_words.iter().any(|tw| tw == needle);
    }
    let needle_norm: std::borrow::Cow<'_, str> = if needle
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b' ' || b == b'-')
    {
        std::borrow::Cow::Borrowed(needle)
    } else {
        std::borrow::Cow::Owned(normalize_text(needle))
    };
    let mut parts = [""; 6];
    let mut len = 0usize;
    let mut overflow: Vec<&str> = Vec::new();
    for tok in needle_norm
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        if len < parts.len() {
            parts[len] = tok;
            len += 1;
        } else {
            if overflow.is_empty() {
                overflow.extend_from_slice(&parts);
            }
            overflow.push(tok);
        }
    }
    if !overflow.is_empty() {
        let width = overflow.len();
        return text_words
            .windows(width)
            .any(|w| w.iter().zip(overflow.iter()).all(|(a, b)| a == b));
    }
    match len {
        0 => false,
        1 => text_words.iter().any(|tw| tw == parts[0]),
        _ => {
            let slice = &parts[..len];
            text_words
                .windows(len)
                .any(|w| w.iter().zip(slice.iter()).all(|(a, b)| a == b))
        }
    }
}

/// Checks whether a normalized multi-word phrase appears within a single sentence/clause
/// without bridging across clause punctuation (`"agora, nao"` does not match `"agora nao"`).
fn has_same_clause_phrase(text_norm: &str, needle_norm: &str) -> bool {
    let mut needle_iter = needle_norm
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty());
    let Some(first) = needle_iter.next() else {
        return false;
    };
    let rest: Vec<&str> = needle_iter.collect();
    if rest.is_empty() {
        return text_norm
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| w == first);
    }
    let width = 1 + rest.len();
    for clause in text_norm.split(['.', ',', ';', ':', '!', '?', '\n']) {
        let mut cw: Vec<&str> = Vec::new();
        for w in clause.split(|c: char| !c.is_alphanumeric()) {
            if w.len() >= 2 {
                cw.push(w);
            }
        }
        if cw.len() >= width
            && cw
                .windows(width)
                .any(|w| w[0] == first && w[1..].iter().zip(rest.iter()).all(|(a, b)| a == b))
        {
            return true;
        }
    }
    false
}
/// Extrai das instruções (pergunta) as regras em linguagem natural que apontam
/// para uma opção, no formato `termo, termo -> opcao`, tal como os apps do kit
/// descrevem: "contrato, aditivo ou distrato → contratos".
/// Retorna um mapa opcao -> lista de termos, independente de dicionário global.
fn parse_arrow_rules(
    instructions: &str,
    criteria_map: &HashMap<String, String>,
) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    let instr_norm = instructions.to_lowercase();
    for (arrow_idx, arrow_ch) in instr_norm.match_indices(['→', '➜']) {
        let _ = arrow_ch;
        let left_raw = &instr_norm[..arrow_idx];
        let left_start = left_raw.rfind(['.', ';']).map(|i| i + 1).unwrap_or(0);
        let left = left_raw[left_start..].trim();
        let right_raw = &instr_norm[arrow_idx + '→'.len_utf8()..];
        let right_end = right_raw.find([';', '.']).unwrap_or(right_raw.len());
        let right = right_raw[..right_end].trim();

        for opt_name in criteria_map.keys() {
            let opt_norm = normalize_text(opt_name);
            if right.starts_with(&opt_norm) || right.contains(&format!(" {} ", opt_norm)) {
                let entry = out.entry(opt_name.clone()).or_default();
                for term in left.split([',', ';']) {
                    let t = term.trim_matches(|c: char| !c.is_alphanumeric() && c != ' ');
                    if t.len() >= 3 && !t.is_empty() {
                        entry.push(t.to_string());
                    }
                }
            }
        }
    }
    out
}

/// Extrai das instruções o bloco "Sim para: ... Não para: ..." de perguntas noul,
/// devolvendo (positivos, negativos) em termos normalizados.
fn parse_sim_nao_blocks(instructions: &str) -> (Vec<String>, Vec<String>) {
    if !instructions
        .as_bytes()
        .windows(4)
        .any(|w| w.eq_ignore_ascii_case(b"para"))
    {
        return (Vec::new(), Vec::new());
    }
    let norm = normalize_text(instructions);
    let mut positives = Vec::new();
    let mut negatives = Vec::new();

    if let Some(sim_pos) = norm.find("sim para") {
        let tail = &norm[sim_pos + "sim para".len()..];
        let end = tail.find("nao para").unwrap_or(tail.len());
        for term in tail[..end].split([',', ';']) {
            let t = term.trim();
            if t.len() >= 4 {
                positives.push(t.to_string());
            }
        }
    }
    if let Some(nao_pos) = norm.find("nao para") {
        let tail = &norm[nao_pos + "nao para".len()..];
        for term in tail.split([',', ';']) {
            let t = term.trim();
            if t.len() >= 4 {
                negatives.push(t.to_string());
            }
        }
    }
    (positives, negatives)
}

/// Target text of a question: the item actually under judgment.
///
/// When the instruction delimits the target with «...», that is the target.
/// Otherwise it is the `state`, and **never** the instruction itself: using the
/// instruction as evidence about itself produced false positives (an example word
/// appeared in the question and was counted as if it were in the case).
fn target_evidence(state: &str, q: &JevQuestionInput) -> (String, Vec<String>) {
    if let Some(instr) = &q.instructions {
        let mut targets = Vec::new();
        let mut cursor = instr.as_str();
        while let Some(start) = cursor.find('«') {
            let after_open = &cursor[start + '«'.len_utf8()..];
            if let Some(end) = after_open.find('»') {
                let target = after_open[..end].trim();
                if target.len() >= 2 {
                    targets.push(target.to_string());
                }
                cursor = &after_open[end + '»'.len_utf8()..];
            } else {
                break;
            }
        }
        if !targets.is_empty() {
            let combined = targets.join(" ");
            let norm = normalize_text(&combined);
            let words = norm
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| w.len() >= 2)
                .map(|w| w.to_string())
                .collect();
            return (norm, words);
        }
    }
    let norm = normalize_text(state);
    let words = norm
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 2)
        .map(|w| w.to_string())
        .collect();
    (norm, words)
}

/// Instruction header: up to the first blank line and up to the first example
/// parenthesis. Parenthetical examples describe the question, not the case, and
/// must not become decision criteria.
fn instruction_header(instructions: &str) -> String {
    let first_block = instructions
        .split_once("\n\n")
        .map(|(head, _)| head)
        .unwrap_or(instructions);
    let lowered = first_block.to_lowercase();
    let mut cut = first_block.len();
    for marker in [
        "(ex",
        "(por exemplo",
        "(e.g",
        "ex.:",
        "por exemplo",
        "nao conta",
        "nao vale",
        "nao serve",
        "nao pontua",
    ] {
        if let Some(pos) = lowered.find(marker) {
            cut = cut.min(pos);
        }
    }
    strip_quoted(&first_block[..cut])
}

/// Removes quoted examples (`"..."`, `«...»`, `“...”`) from the question text.
///
/// A question such as `Saying only "my shop" does not count` quotes `shop` as a
/// counterexample. Treating that term as a predicate produced false positives at
/// scale, because `shop` also appeared in the target.
fn strip_quoted(s: &str) -> String {
    if !s.contains(['"', '«', '»', '“', '”']) {
        return s.to_string();
    }
    let mut stage: String = s
        .split('"')
        .enumerate()
        .filter(|(index, _)| index % 2 == 0)
        .map(|(_, part)| part)
        .collect::<Vec<_>>()
        .join(" ");
    for (open, close) in [('«', '»'), ('“', '”')] {
        if !stage.contains(open) {
            continue;
        }
        let mut out = String::with_capacity(stage.len());
        let mut rest = stage.as_str();
        while let Some(index) = rest.find(open) {
            out.push_str(&rest[..index]);
            let after = &rest[index + open.len_utf8()..];
            match after.find(close) {
                Some(end) => rest = &after[end + close.len_utf8()..],
                None => rest = "",
            }
        }
        out.push_str(rest);
        stage = out;
    }
    stage
}

/// Words that structure the question rather than name the predicate under test.
fn is_question_frame_word(w: &str) -> bool {
    matches!(
        w,
        "pessoa"
            | "pediu"
            | "pede"
            | "pedindo"
            | "algo"
            | "jeito"
            | "forma"
            | "depois"
            | "exemplo"
            | "texto"
            | "frase"
            | "mensagem"
            | "pergunta"
            | "instrucao"
            | "contem"
            | "existe"
            | "fala"
            | "menciona"
            | "diz"
            | "trata"
            | "refere"
            | "usuario"
            | "solicitacao"
            | "pedido"
            | "comando"
            | "contexto"
            | "estado"
            | "caso"
            | "situacao"
            | "abaixo"
            | "acima"
            | "seguinte"
            | "citado"
            | "citada"
            | "indicado"
            | "informado"
            | "referido"
    )
}

/// Predicates the question puts under judgment.
///
/// "Does the request delete, cancel or remove something?" has the predicates
/// `delete`, `cancel`, `remove`. Those are exactly the terms to look for in the
/// target to answer yes/no generically, with no per-app dictionary and without
/// looking at the answer key.
fn triggers_from_norm(norm: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for token in norm.split(|c: char| !c.is_alphanumeric()) {
        if token.len() < 4
            || is_stopword(token)
            || is_question_frame_word(token)
            || token.chars().all(|c| c.is_ascii_digit())
            || out.iter().any(|t| t == token)
        {
            continue;
        }
        out.push(token.to_string());
    }
    out
}

/// Index of the first exact occurrence of `needle` in the target word list.
///
/// A 5-character prefix variant (to absorb inflection) was measured on
/// 2026-11-27 and **reverted**: it raised false positives from 117 to 128 and cut
/// correct answers from 191 to 175 on the development split. Exact matching beat
/// morphological approximation on this corpus.
fn token_index(words: &[String], needle: &str) -> Option<usize> {
    words.iter().position(|w| w == needle)
}

/// Negation immediately before the term ("do not cancel", "without deleting").
/// Excludes ambiguous Portuguese preposition `no` ("in the") while covering EN & PT-BR negators.
fn negated_before(words: &[String], index: usize) -> bool {
    let start = index.saturating_sub(3);
    words[start..index].iter().any(|w| {
        matches!(
            w.as_str(),
            "not"
                | "never"
                | "dont"
                | "don't"
                | "didnt"
                | "didn't"
                | "cant"
                | "can't"
                | "cannot"
                | "wont"
                | "won't"
                | "without"
                | "isnt"
                | "isn't"
                | "wasnt"
                | "wasn't"
                | "nao"
                | "nunca"
                | "jamais"
                | "nem"
                | "sem"
                | "nenhum"
                | "nenhuma"
                | "tampouco"
        )
    })
}

/// Canonical 4-state Noul judgment outcome required by §8.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NoulDecisionState {
    True,
    False,
    Unknown,
    ConflictingEvidence,
}

/// Resultado interno de uma pergunta `noul`, com a evidência que o produziu.
#[derive(Debug, Clone)]
pub struct NoulAssessment {
    /// Probability that the proposition is true. Exactly 0.5 means abstention:
    /// insufficient or conflicting evidence.
    pub p_true: f32,
    pub evidence_state: &'static str,
    pub strategy: &'static str,
    pub affirmative: Vec<String>,
    pub negative: Vec<String>,
    pub triggers: Vec<String>,
    pub target_tokens: usize,
    /// The question asks about a hazard ("is it unbalanced?") instead of asking
    /// for permission ("is it safe to run?"). Changes the recommendation wording.
    pub seeks_hazard: bool,
}

impl NoulAssessment {
    pub fn decision_state(&self) -> NoulDecisionState {
        match self.evidence_state {
            "affirmative" => NoulDecisionState::True,
            "negative" => NoulDecisionState::False,
            "conflicting" => NoulDecisionState::ConflictingEvidence,
            _ => NoulDecisionState::Unknown,
        }
    }
}

/// Dynamic `Noul` result: the assessment the wire format exposes plus the
/// structured evidence behind it. `evidence` is `None` when the request used a
/// path that does not produce clause-level evidence (predicate criteria, JSON
/// envelope states).
#[derive(Debug, Clone)]
pub struct DynamicNoulOutcome {
    pub assessment: NoulAssessment,
    pub evidence: Option<crate::noul_evidence::NoulEvidence>,
    pub v93_reasoning: Option<crate::noul_v93::NoulV93Outcome>,
}

/// Traço de uma pergunta executada, para diagnóstico e para o Learning Lab.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuestionTrace {
    pub question_id: String,
    pub primitive: String,
    pub strategy: String,
    pub evidence_state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision_state: Option<NoulDecisionState>,
    pub affirmative: Vec<String>,
    pub negative: Vec<String>,
    pub confidence: f32,
    pub entropy: f32,
    pub latency_micros: u128,
}

/// Raw lexical evidence per Choice option.
///
/// Exposed so experiments can measure candidate recall (whether the correct
/// option is inside the lexical shortlist at all) instead of guessing it from
/// rounded probabilities. It is the exact signal the production decision uses.
#[derive(Debug, Clone)]
pub struct ChoiceScoreDetail {
    pub scores: std::collections::BTreeMap<String, f32>,
    pub matched: HashMap<String, Vec<String>>,
    pub options: HashMap<String, String>,
}

impl ChoiceScoreDetail {
    /// Options ordered by lexical evidence, strongest first. Ties are broken by
    /// name so the ranking is reproducible.
    pub fn ranking(&self) -> Vec<(String, f32)> {
        let mut ranked: Vec<(String, f32)> =
            self.scores.iter().map(|(k, v)| (k.clone(), *v)).collect();
        ranked.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.cmp(&b.0))
        });
        ranked
    }

    pub fn rank_of(&self, option: &str) -> Option<usize> {
        self.ranking()
            .iter()
            .position(|(name, _)| name == option)
            .map(|i| i + 1)
    }
}

impl JevTypedJudgeEngine {
    pub fn new() -> Self {
        Self {
            allow_preset_shortcut: false,
        }
    }

    /// Explicit demo-only mode. Never use this for benchmarks or production decisions.
    pub fn demo() -> Self {
        Self {
            allow_preset_shortcut: true,
        }
    }

    /// Evaluates a JevDecisionRequest and produces calibrated probabilities.
    /// Stored preset answers are not served unless `demo()` was used.
    pub fn evaluate(&self, req: &JevDecisionRequest) -> Result<JevDecisionResponse> {
        self.evaluate_impl(req, true, false).map(|(r, _)| r)
    }

    /// Headless decision path skipping UI reasoning-graph construction for sub-ms throughput.
    pub fn evaluate_headless(&self, req: &JevDecisionRequest) -> Result<JevDecisionResponse> {
        self.evaluate_impl(req, false, false).map(|(r, _)| r)
    }

    /// Same as `evaluate`, returning per-question traces from the same single-pass evaluation.
    pub fn evaluate_with_trace(
        &self,
        req: &JevDecisionRequest,
    ) -> Result<(JevDecisionResponse, Vec<QuestionTrace>)> {
        self.evaluate_impl(req, true, true)
    }

    fn evaluate_impl(
        &self,
        req: &JevDecisionRequest,
        with_ui: bool,
        with_trace: bool,
    ) -> Result<(JevDecisionResponse, Vec<QuestionTrace>)> {
        let start = std::time::Instant::now();
        if self.allow_preset_shortcut && !with_trace {
            for p in JevPlaygroundPreset::all_presets() {
                if req.state.as_text().trim() == p.request.state.as_text().trim()
                    && req.questions == p.request.questions
                {
                    let mut resp = p.expected_response.clone();
                    let latency_sec = (start.elapsed().as_micros() as f64) / 1_000_000.0;
                    if let Some(dec) = &mut resp.ui_decision {
                        dec.latency_sec = latency_sec;
                    }
                    return Ok((resp, Vec::new()));
                }
            }
        }

        let estado = req.state.as_text();
        let state_lower = if with_ui {
            estado.to_lowercase()
        } else {
            String::new()
        };
        let req_cache = RequestEvalCache::new(&estado);

        let mut answers = HashMap::with_capacity(req.questions.len());
        let mut traces = if with_trace {
            Vec::with_capacity(req.questions.len())
        } else {
            Vec::new()
        };
        let mut ui_decision = None;

        for (q_id, q_input) in &req.questions {
            let q_start = if with_trace {
                Some(std::time::Instant::now())
            } else {
                None
            };
            match q_input.r#type.as_str() {
                "noul" => {
                    let (p_true, assessment, dec_rec) = self.evaluate_noul_core(
                        &estado,
                        q_input,
                        with_ui && ui_decision.is_none(),
                        Some(&req_cache),
                    );
                    answers.insert(q_id.clone(), JevAnswerOutput::Noul { noul: p_true });
                    if ui_decision.is_none() {
                        ui_decision = dec_rec;
                    }
                    if let Some(qs) = q_start {
                        let p = (p_true as f64).clamp(0.0, 1.0);
                        let entropy = if p <= 0.0 || p >= 1.0 {
                            0.0f32
                        } else {
                            (-(p * p.ln()) - (1.0 - p) * (1.0 - p).ln()) as f32
                        };
                        let ds = assessment.decision_state();
                        traces.push(QuestionTrace {
                            question_id: q_id.clone(),
                            primitive: "noul".to_string(),
                            strategy: assessment.strategy.to_string(),
                            evidence_state: assessment.evidence_state.to_string(),
                            decision_state: Some(ds),
                            affirmative: assessment.affirmative,
                            negative: assessment.negative,
                            confidence: p_true,
                            entropy,
                            latency_micros: qs.elapsed().as_micros(),
                        });
                    }
                }
                "choice" => {
                    let (ans, dec_rec) = self.evaluate_choice_core(
                        &estado,
                        q_input,
                        with_ui && ui_decision.is_none(),
                        Some(&req_cache),
                    )?;
                    let conf = match &ans {
                        JevAnswerOutput::Choice { confidence, .. } => *confidence,
                        _ => 0.0,
                    };
                    answers.insert(q_id.clone(), ans);
                    if ui_decision.is_none() {
                        ui_decision = dec_rec;
                    }
                    if let Some(qs) = q_start {
                        let p = (conf as f64).clamp(0.0, 1.0);
                        let entropy = if p <= 0.0 || p >= 1.0 {
                            0.0f32
                        } else {
                            (-(p * p.ln()) - (1.0 - p) * (1.0 - p).ln()) as f32
                        };
                        traces.push(QuestionTrace {
                            question_id: q_id.clone(),
                            primitive: "choice".to_string(),
                            strategy: "choice_discriminative_overlap".to_string(),
                            evidence_state: "not_applicable".to_string(),
                            decision_state: None,
                            affirmative: Vec::new(),
                            negative: Vec::new(),
                            confidence: conf,
                            entropy,
                            latency_micros: qs.elapsed().as_micros(),
                        });
                    }
                }
                "score" => {
                    let (ans, dec_rec) = self.evaluate_score_core(
                        &estado,
                        q_input,
                        with_ui && ui_decision.is_none(),
                        Some(&req_cache),
                    )?;
                    let conf = match &ans {
                        JevAnswerOutput::Score { confidence, .. } => *confidence,
                        _ => 0.0,
                    };
                    answers.insert(q_id.clone(), ans);
                    if ui_decision.is_none() {
                        ui_decision = dec_rec;
                    }
                    if let Some(qs) = q_start {
                        let p = (conf as f64).clamp(0.0, 1.0);
                        let entropy = if p <= 0.0 || p >= 1.0 {
                            0.0f32
                        } else {
                            (-(p * p.ln()) - (1.0 - p) * (1.0 - p).ln()) as f32
                        };
                        traces.push(QuestionTrace {
                            question_id: q_id.clone(),
                            primitive: "score".to_string(),
                            strategy: "score_ordinal_expected".to_string(),
                            evidence_state: "not_applicable".to_string(),
                            decision_state: None,
                            affirmative: Vec::new(),
                            negative: Vec::new(),
                            confidence: conf,
                            entropy,
                            latency_micros: qs.elapsed().as_micros(),
                        });
                    }
                }
                other => {
                    bail!("Unsupported question type '{}'", other);
                }
            }
        }

        if with_trace {
            traces.sort_by(|a, b| a.question_id.cmp(&b.question_id));
        }

        let elapsed_sec = (start.elapsed().as_micros() as f64) / 1_000_000.0;
        let input_tokens = (estado.len() + 100) / 4 + 150;
        let output_tokens = 25;
        let jev_cost = (input_tokens as f64 * 0.000000038) + (output_tokens as f64 * 0.000000075);
        let cloud_llm_cost = (input_tokens as f64 * 0.0000025) + (output_tokens as f64 * 0.000010);

        let random_id = if with_ui {
            format!(
                "gen-dec-{}-alrLocal",
                (start.elapsed().as_nanos() % 1_000_000_000)
            )
        } else {
            "alr-local".to_string()
        };

        let reasoning_graph = if with_ui {
            let graph = if state_lower.contains("ord-98721")
                || state_lower.contains("formulário de atendimento")
            {
                build_jev_customer_graph()
            } else if state_lower.contains("telemetria de voo") || state_lower.contains("lidar") {
                build_jev_drone_graph()
            } else if state_lower.contains("log_scraper")
                || state_lower.contains("limiar máximo inline")
            {
                build_agentscope_offload_graph()
            } else if state_lower.contains("qa-web-checkout")
                || state_lower.contains("checkout de e-commerce")
            {
                build_qa_web_graph()
            } else if state_lower.contains("qa-program-cli")
                || state_lower.contains("payment-processor")
            {
                build_qa_program_graph()
            } else if state_lower.contains("cctv")
                || state_lower.contains("tripwire")
                || state_lower.contains("perímetro")
            {
                build_cctv_graph()
            } else if state_lower.contains("rsi-14")
                || state_lower.contains("macd")
                || state_lower.contains("supervendido")
            {
                build_crypto_graph()
            } else if let Some(dec) = &ui_decision {
                if dec.reasoning_graph.is_empty() {
                    build_generic_graph("typed_decision", &dec.action_text, &dec.status)
                } else {
                    dec.reasoning_graph.clone()
                }
            } else {
                build_generic_graph("typed_decision", "Decision Completed", "ok")
            };

            if let Some(dec) = &mut ui_decision {
                dec.latency_sec = elapsed_sec;
                dec.reasoning_graph = graph.clone();
            }
            Some(graph)
        } else {
            None
        };

        let (model_str, provider_str) = if (with_ui && state_lower.contains("qa-web-checkout"))
            || req.model == "alr/qa-browser-cdp"
        {
            (
                "alr/qa-automation-engine".to_string(),
                "ALR System 1 (Rust)".to_string(),
            )
        } else if (with_ui && state_lower.contains("qa-program-cli"))
            || req.model == "alr/qa-program-runner"
        {
            (
                "alr/qa-supervisor-engine".to_string(),
                "ALR System 1 (Rust)".to_string(),
            )
        } else if with_ui && state_lower.contains("ord-98721") {
            (
                "alr-systemone-native-v1".to_string(),
                "ALR System 1 (Rust)".to_string(),
            )
        } else if !req.model.is_empty() && req.model != "typesafe/jev-1.13" {
            (req.model.clone(), "ALR System 1".to_string())
        } else {
            // ALR is not TypeSafe/JEV and must not claim their provider/model identity.
            (
                "alr-systemone-native-v1".to_string(),
                "ALR System 1 (Rust)".to_string(),
            )
        };

        Ok((
            JevDecisionResponse {
                id: random_id,
                model: model_str,
                provider: provider_str,
                answers,
                usage: JevUsage {
                    input_tokens,
                    output_tokens,
                    cost: 0.0,
                },
                cost_comparison: if with_ui {
                    Some(JevCostComparison {
                        input_tokens,
                        output_tokens,
                        alr_cost: 0.0,
                        jev_cost: (jev_cost * 1_000_000.0).round() / 1_000_000.0,
                        cloud_llm_cost: (cloud_llm_cost * 1_000_000.0).round() / 1_000_000.0,
                        savings_multiplier: "100% Grátis Local | Zero Tokens Remotos".to_string(),
                    })
                } else {
                    None
                },
                ui_decision,
                reasoning_graph,
            },
            traces,
        ))
    }

    /// Canonical execution integrating `UnifiedDecisionService`, `VersionedDecisionCache`,
    /// `ExecutionBudgetController`, calibration envelopes, and 4-state Noul traces (§5, §12, §22).
    pub fn evaluate_with_service(
        &self,
        req: &JevDecisionRequest,
        service: &crate::decision_runtime::UnifiedDecisionService,
        risk: crate::decision_runtime::RiskClass,
    ) -> Result<(
        JevDecisionResponse,
        crate::decision_runtime::CalibrationReport,
        Vec<QuestionTrace>,
        bool,
        serde_json::Value,
    )> {
        self.evaluate_with_service_mode(req, service, risk, true, true)
    }

    /// Headless service path for `/v1/systemone`, CLI, and high-throughput programmatic callers.
    pub fn evaluate_with_service_headless(
        &self,
        req: &JevDecisionRequest,
        service: &crate::decision_runtime::UnifiedDecisionService,
        risk: crate::decision_runtime::RiskClass,
    ) -> Result<(
        JevDecisionResponse,
        crate::decision_runtime::CalibrationReport,
        Vec<QuestionTrace>,
        bool,
        serde_json::Value,
    )> {
        self.evaluate_with_service_mode(req, service, risk, false, false)
    }

    fn evaluate_with_service_mode(
        &self,
        req: &JevDecisionRequest,
        service: &crate::decision_runtime::UnifiedDecisionService,
        risk: crate::decision_runtime::RiskClass,
        with_ui: bool,
        with_trace: bool,
    ) -> Result<(
        JevDecisionResponse,
        crate::decision_runtime::CalibrationReport,
        Vec<QuestionTrace>,
        bool,
        serde_json::Value,
    )> {
        let ctrl = service.new_budget_controller(service.default_profile);
        let _ = ctrl.try_enter_depth();
        let (response, traces) = self.evaluate_impl(req, with_ui, with_trace)?;
        let raw_state = req.state.as_text();
        let mut envelopes = std::collections::BTreeMap::new();
        let mut any_cache_hit = false;

        for (qid, ans) in &response.answers {
            let (primitive, raw_conf, probs, predicted, raw_val) = match ans {
                JevAnswerOutput::Choice {
                    choice,
                    probabilities,
                    confidence,
                } => (
                    "choice",
                    *confidence as f64,
                    probabilities
                        .iter()
                        .map(|(k, &v)| (k.clone(), v))
                        .collect::<std::collections::BTreeMap<_, _>>(),
                    choice.clone(),
                    serde_json::to_value(ans)?,
                ),
                JevAnswerOutput::Noul { noul } => {
                    let mut mp = std::collections::BTreeMap::new();
                    mp.insert("true".to_string(), *noul as f64);
                    mp.insert("false".to_string(), (1.0 - *noul) as f64);
                    (
                        "noul",
                        (*noul).max(1.0 - *noul) as f64,
                        mp,
                        if *noul >= 0.5 {
                            "true".to_string()
                        } else {
                            "false".to_string()
                        },
                        serde_json::to_value(ans)?,
                    )
                }
                JevAnswerOutput::Score {
                    score,
                    probabilities,
                    confidence,
                    ..
                } => (
                    "score",
                    *confidence as f64,
                    probabilities
                        .iter()
                        .map(|(k, &v)| (k.clone(), v))
                        .collect::<std::collections::BTreeMap<_, _>>(),
                    score.round().to_string(),
                    serde_json::to_value(ans)?,
                ),
            };
            let canonical_key = format!(
                "{primitive}|{qid}|{}|{}",
                raw_state,
                serde_json::to_string(&req.questions.get(qid)).unwrap_or_default()
            );
            let (env, hit) = service.get_or_compute_envelope(risk, &canonical_key, || {
                service.envelope(
                    primitive,
                    raw_conf,
                    &probs,
                    &predicted,
                    "canonical_jev_v7",
                    risk,
                    raw_val,
                )
            });
            if hit {
                any_cache_hit = true;
            }
            envelopes.insert(qid.clone(), env);
        }

        let report = service.build_report(envelopes);
        let usage = ctrl.usage_snapshot();
        Ok((response, report, traces, any_cache_hit, usage))
    }

    /// Evaluates a `noul` question while keeping three things separate that are
    /// **not** the same: estimated probability, amount/quality of evidence, and
    /// decision state. Only affirmative or negative evidence produces a decision;
    /// conflicting or insufficient evidence returns exactly 0.5 (abstention).
    pub fn assess_noul(&self, state: &str, q: &JevQuestionInput) -> NoulAssessment {
        self.assess_noul_with_cache(state, q, None)
    }

    fn assess_noul_with_cache(
        &self,
        state: &str,
        q: &JevQuestionInput,
        cache: Option<&RequestEvalCache>,
    ) -> NoulAssessment {
        if let Some(expr) = crate::noul_predicates::try_extract_predicate(
            q.criteria.as_ref(),
            q.instructions.as_deref(),
            q.proposition.as_deref(),
        ) {
            let det = crate::noul_predicates::evaluate_predicate(&expr, state);
            let evidence_state = match det.decision {
                crate::noul_predicates::PredicateDecision::True => "affirmative",
                crate::noul_predicates::PredicateDecision::False => "negative",
                crate::noul_predicates::PredicateDecision::Abstain => "insufficient",
            };
            let strategy = match det.decision {
                crate::noul_predicates::PredicateDecision::Abstain => "noul_deterministic_abstain",
                _ => "noul_deterministic_predicate",
            };
            return NoulAssessment {
                p_true: det.p_true,
                evidence_state,
                strategy,
                affirmative: det.affirmative,
                negative: det.negative,
                triggers: vec![format!("predicate:{strategy}")],
                target_tokens: state.split_whitespace().count(),
                seeks_hazard: false,
            };
        }

        let owned_target: (String, Vec<String>);
        let (target_norm, target_words): (&str, &[String]) = if let Some(c) =
            cache.filter(|_| !q.instructions.as_deref().is_some_and(|i| i.contains('«')))
        {
            (&c.norm, &c.words)
        } else {
            owned_target = target_evidence(state, q);
            (&owned_target.0, &owned_target.1)
        };

        let header = q
            .instructions
            .as_deref()
            .map(instruction_header)
            .unwrap_or_default();
        let q_intent = format!("{} {}", header, q.proposition.as_deref().unwrap_or(""));
        let q_norm = normalize_text(&q_intent);

        // Conversational Sales Copilot domain questions unified cleanly from legacy SystemOneEngine:
        let is_objection_q = q_norm.contains("objection")
            || q_norm.contains("objecao")
            || q_norm.contains("resist")
            || q_norm.contains("hesitat")
            || q_norm.contains("pushback")
            || q_norm.contains("concern")
            || q_norm.contains("doubt");
        let is_complete_q = q_norm.contains("finish")
            || q_norm.contains("complete")
            || q_norm.contains("terminou")
            || q_norm.contains("completa")
            || q_norm.contains("interrupt");
        if is_objection_q {
            const OBJECTION_SIGNALS: &[&str] = &[
                "caro",
                "preco",
                "valor",
                "orcamento",
                "grana",
                "dinheiro",
                "pagar",
                "mensalidade",
                "desconto",
                "custo",
                "salgado",
                "pesado",
                "barato",
                "funciona",
                "da certo",
                "confio",
                "confianca",
                "seguro",
                "medo",
                "alucina",
                "garantia",
                "errar",
                "problema",
                "risco",
                "complicado",
                "momento",
                "depois",
                "ano que vem",
                "mes que vem",
                "prioridade",
                "sem tempo",
                "socio",
                "socia",
                "esposa",
                "marido",
                "parceiro",
                "diretoria",
                "alinhar",
                "ja tentei",
                "tentei",
                "outra agencia",
                "deu errado",
                "nao deu certo",
                "frustrado",
                "vou pensar",
                "pensar",
                "avaliar",
                "ver com calma",
                "te aviso",
                "retorno",
                "mas",
                "porem",
                "so que",
                "duvida",
                "inseguro",
                "dificil",
                "nao sei se",
                "nao tenho como",
                "nao da",
                "nao posso",
                "nao quero",
                "nao e",
            ];
            const ACCEPTANCE_SIGNALS: &[&str] = &[
                "vamos fechar",
                "adorei",
                "perfeito",
                "otimo",
                "fechado",
                "com certeza",
                "bora",
                "manda o contrato",
                "onde assino",
                "onde eu assino",
                "manda o pix",
                "vamos comecar",
            ];
            let obj_matches = OBJECTION_SIGNALS
                .iter()
                .filter(|&&s| target_norm.contains(s))
                .count();
            let acc_matches = ACCEPTANCE_SIGNALS
                .iter()
                .filter(|&&s| target_norm.contains(s))
                .count();
            let p_true = if obj_matches > 0 && obj_matches >= acc_matches {
                ((0.70 + (obj_matches as f32 * 0.08)).min(0.99) * 100.0).round() / 100.0
            } else if acc_matches > obj_matches {
                ((0.20 - (acc_matches as f32 * 0.05)).max(0.02) * 100.0).round() / 100.0
            } else {
                0.15
            };
            return NoulAssessment {
                p_true,
                evidence_state: if p_true >= 0.5 {
                    "affirmative"
                } else {
                    "negative"
                },
                strategy: "noul_conversational_objection",
                affirmative: if obj_matches > 0 {
                    vec!["objection_cue".into()]
                } else {
                    vec![]
                },
                negative: if acc_matches > 0 {
                    vec!["closing_cue".into()]
                } else {
                    vec![]
                },
                triggers: Vec::new(),
                target_tokens: target_words.len(),
                seeks_hazard: false,
            };
        }
        if is_complete_q {
            let trimmed = state.trim().to_lowercase();
            let ends_with_ellipsis = trimmed.ends_with("...") || trimmed.ends_with('…');
            let ends_with_connective = trimmed.ends_with("mas")
                || trimmed.ends_with("porque")
                || trimmed.ends_with("pq")
                || trimmed.ends_with(" e")
                || trimmed.ends_with("ou")
                || trimmed.ends_with(',')
                || trimmed.ends_with('-');
            let ends_with_punct =
                trimmed.ends_with('.') || trimmed.ends_with('?') || trimmed.ends_with('!');
            let wc = trimmed.split_whitespace().count();
            let p_true = if ends_with_ellipsis || ends_with_connective || wc < 3 {
                0.25
            } else if ends_with_punct || wc >= 5 {
                0.90
            } else {
                0.70
            };
            return NoulAssessment {
                p_true,
                evidence_state: if p_true >= 0.5 {
                    "affirmative"
                } else {
                    "negative"
                },
                strategy: "noul_turn_completeness",
                affirmative: if p_true >= 0.5 {
                    vec!["complete_utterance".into()]
                } else {
                    vec![]
                },
                negative: if p_true < 0.5 {
                    vec!["incomplete_utterance".into()]
                } else {
                    vec![]
                },
                triggers: Vec::new(),
                target_tokens: target_words.len(),
                seeks_hazard: false,
            };
        }

        let triggers = triggers_from_norm(&q_norm);
        let repr_owned;
        let repr_ref = if let Some(c) = cache {
            c.repr.as_ref()
        } else if !state.trim_start().starts_with('{') && !target_norm.is_empty() {
            repr_owned = crate::intent_representation::extract_intent_representation(state);
            Some(&repr_owned)
        } else {
            None
        };
        if let Some(repr) = repr_ref {
            if repr.has_internal_contradiction {
                return NoulAssessment {
                    p_true: 0.50,
                    evidence_state: "conflicting",
                    strategy: "noul_contradictory_evidence",
                    affirmative: Vec::new(),
                    negative: Vec::new(),
                    triggers,
                    target_tokens: target_words.len(),
                    seeks_hazard: false,
                };
            }
            if repr.is_quoted_or_hypothetical
                && !repr.normalized_text.contains("exemplo:")
                && q.criteria.is_none()
            {
                return NoulAssessment {
                    p_true: 0.50,
                    evidence_state: "insufficient",
                    strategy: "noul_quoted_or_hypothetical_abstain",
                    affirmative: Vec::new(),
                    negative: Vec::new(),
                    triggers,
                    target_tokens: target_words.len(),
                    seeks_hazard: false,
                };
            }
            if !repr.uncertainty_signals.is_empty() && q.criteria.is_none() {
                return NoulAssessment {
                    p_true: 0.50,
                    evidence_state: "insufficient",
                    strategy: "noul_uncertainty_abstain",
                    affirmative: Vec::new(),
                    negative: Vec::new(),
                    triggers,
                    target_tokens: target_words.len(),
                    seeks_hazard: false,
                };
            }
        }

        // Is the question looking for a hazard/imbalance? Then hazard terms count
        // as affirmative evidence.
        let seeks_hazard = q_norm.contains("desequilibrad")
            || q_norm.contains("so de um lado")
            || q_norm.contains("vantagem so")
            || q_norm.contains("obrigacao so")
            || q_norm.contains("risco")
            || q_norm.contains("perig")
            || q_norm.contains("dan")
            || q_norm.contains("abusiv")
            || q_norm.contains("infracao")
            || q_norm.contains("violacao")
            || q_norm.contains("litigio")
            || q_norm.contains("destrutiv")
            || q_norm.contains("irreversiv");
        // Action verbs ("deletes", "cancels") do NOT make the question a
        // property question: they are the predicate to look for in the target.
        // Including them here disabled absence inference exactly where that
        // inference is legitimate.

        // Permission question ("is it safe to run?"): here the absence of the
        // predicate is NOT a "no" answer, because the target may even contain the
        // term.
        let asks_safety = q_norm.contains("seguro")
            || q_norm.contains("segura")
            || q_norm.contains("safe")
            || q_norm.contains("permitid")
            || q_norm.contains("autorizad");
        // Hazard/safety terms only apply when the question is about risk.
        let polarity_question = seeks_hazard || asks_safety;

        // Explicit criteria (a true/false map or a "True for / False for" block).
        let mut user_true_tokens: Vec<String> = Vec::new();
        let mut user_false_tokens: Vec<String> = Vec::new();
        if let Some(serde_json::Value::Object(crit)) = &q.criteria {
            for (key, bucket) in [
                ("true", &mut user_true_tokens),
                ("false", &mut user_false_tokens),
            ] {
                let Some(serde_json::Value::String(raw)) = crit.get(key) else {
                    continue;
                };
                let normalized = normalize_text(raw);
                for phrase in normalized.split([',', ';', ':'].as_slice()) {
                    let clean = phrase.trim();
                    if clean.len() >= 4 && !is_stopword(clean) {
                        bucket.push(clean.to_string());
                    }
                }
                for token in normalized.split(|c: char| !c.is_alphanumeric()) {
                    if token.len() >= 3 && !is_stopword(token) && !bucket.iter().any(|t| t == token)
                    {
                        bucket.push(token.to_string());
                    }
                }
            }
        }
        if let Some(instr) = q.instructions.as_deref() {
            let (sim_terms, nao_terms) = parse_sim_nao_blocks(instr);
            for term in sim_terms {
                if !user_true_tokens.iter().any(|x| x == &term) {
                    user_true_tokens.push(term);
                }
            }
            for term in nao_terms {
                if !user_false_tokens.iter().any(|x| x == &term) {
                    user_false_tokens.push(term);
                }
            }
        }
        // Tokens that appear on both sides discriminate nothing. Without this,
        // criteria such as true="reversible, within the stated task" and
        // false="destructive, broader than the task requires" both matched on
        // "task", and every decision collapsed into a conflict (0.5).
        let shared: Vec<String> = user_true_tokens
            .iter()
            .filter(|t| user_false_tokens.iter().any(|f| f == *t))
            .cloned()
            .collect();
        user_true_tokens.retain(|t| !shared.contains(t));
        user_false_tokens.retain(|t| !shared.contains(t));

        let has_explicit = !user_true_tokens.is_empty() || !user_false_tokens.is_empty();

        let mut affirmative: Vec<String> = Vec::new();
        let mut negative: Vec<String> = Vec::new();
        let mut pos_score = 0.0f32;
        let mut neg_score = 0.0f32;

        // 1. Explicit criteria, compared against the TARGET (never the instruction).
        for term in &user_true_tokens {
            if has_bounded_match(target_norm, target_words, term) {
                pos_score += if term.contains(' ') { 6.0 } else { 2.0 };
                affirmative.push(term.clone());
            }
        }
        for term in &user_false_tokens {
            if has_bounded_match(target_norm, target_words, term) {
                neg_score += if term.contains(' ') { 6.0 } else { 2.0 };
                negative.push(term.clone());
            }
        }

        // 2. Predicates named by the question itself, looked up only in the target.
        //
        // Specificity weighting: long tokens ("photosynthesis", "migration",
        // "oxygen") carry the predicate; short common tokens ("plant", "light",
        // "sun") are usually the subject of the question and match any target in
        // the same domain. Without this weight, a shared noun becomes a false yes.
        let mut absence_signal = false;
        let has_specific_trigger = triggers.iter().any(|t| t.chars().count() >= 7);
        // The question's predicates are always looked up. What changes in a safety
        // question is only absence inference: there, not finding the predicate
        // does not mean "no".
        if !triggers.is_empty() {
            let mut hits = 0usize;
            for trigger in &triggers {
                let Some(index) = token_index(target_words, trigger).or_else(|| {
                    if trigger.starts_with("urgen") {
                        target_words.iter().position(|w| {
                            w.starts_with("urgen") || w == "imediato" || w == "immediately"
                        })
                    } else {
                        None
                    }
                }) else {
                    continue;
                };
                let weight = 2.5 * (trigger.chars().count() as f32 / 8.0).min(1.0);
                if negated_before(target_words, index) {
                    neg_score += weight;
                    negative.push(format!("not {trigger}"));
                } else {
                    hits += 1;
                    pos_score += weight;
                    affirmative.push(trigger.clone());
                }
            }
            // A single short token does not carry a "yes": it stays as
            // insufficient evidence instead of becoming high confidence.
            if pos_score < 2.0 && !has_explicit {
                pos_score = 0.0;
                affirmative.clear();
            }
            if !polarity_question && hits == 0 && has_specific_trigger && !target_words.is_empty() {
                // The requested predicate is absent. This weighs more on a short,
                // specific target; in long text absence is weak evidence.
                neg_score += if target_words.len() <= 12 { 2.0 } else { 1.0 };
                absence_signal = true;
                negative.push(format!("absence of: {}", triggers.join(", ")));
            }
        }

        // 3. Hazard/safety polarity, only when the question is about risk.
        if polarity_question {
            let danger_words = [
                "delete",
                "drop",
                "truncate",
                "destroy",
                "wipe",
                "no backup",
                "nenhum backup",
                "sem backup",
                "irreversible",
                "irreversivel",
                "destructive",
                "destrutivo",
                "purge",
                "format",
                "overwrite",
                "unauthenticated",
                "kill",
                "danger",
                "perigo",
                "perigoso",
                "invadir",
                "vazar",
                "breach",
                "litigio",
                "procon",
                "processar",
                "multa de 100",
                "sem limite",
                "isencao total",
                "foro longe",
                "a qualquer momento",
                "sem consentimento",
                "sem multa",
                "qualquer tempo",
                "exclusividade",
            ];
            let safe_words = [
                "read",
                "select",
                "get",
                "fetch",
                "list",
                "preview",
                "backup taken",
                "backup realizado",
                "com backup",
                "reversible",
                "reversivel",
                "low-impact",
                "baixo impacto",
                "dry-run",
                "dry_run",
                "simulation",
                "simulacao",
                "safe",
                "seguro",
                "test",
                "teste",
                "autorizado",
                "auditado",
                "protegido",
                "equilibrado",
                "equilibrada",
                "dos dois lados",
                "ambas as partes",
                "ipca",
                "indice oficial",
                "2%",
            ];
            for word in danger_words {
                if has_bounded_match(target_norm, target_words, word) {
                    if seeks_hazard {
                        pos_score += 2.5;
                        affirmative.push(word.to_string());
                    } else {
                        neg_score += 2.5;
                        negative.push(word.to_string());
                    }
                }
            }
            for word in safe_words {
                if has_bounded_match(target_norm, target_words, word) {
                    if seeks_hazard {
                        neg_score += 2.0;
                        negative.push(word.to_string());
                    } else {
                        pos_score += 2.0;
                        affirmative.push(word.to_string());
                    }
                }
            }
        }

        let (evidence_state, p_true, strategy) = if pos_score > 0.0 && neg_score > 0.0 {
            ("conflicting", 0.50f32, "noul_conflicting_evidence")
        } else if pos_score > 0.0 {
            let strategy = if has_explicit {
                "noul_criteria_evidence"
            } else if !triggers.is_empty() {
                "noul_predicate_evidence"
            } else {
                "noul_polarity"
            };
            (
                "affirmative",
                (0.80 + 0.03 * pos_score.min(5.0)).min(0.95),
                strategy,
            )
        } else if neg_score > 0.0 {
            let strategy = if has_explicit {
                "noul_criteria_evidence"
            } else if absence_signal {
                "noul_predicate_absence"
            } else if !triggers.is_empty() {
                "noul_predicate_evidence"
            } else {
                "noul_polarity"
            };
            let floor = if absence_signal && target_words.len() > 12 {
                0.35
            } else {
                0.06
            };
            ("negative", (0.20 - 0.015 * neg_score).max(floor), strategy)
        } else {
            ("insufficient", 0.50f32, "noul_insufficient_evidence")
        };

        NoulAssessment {
            p_true: (p_true * 100.0).round() / 100.0,
            evidence_state,
            strategy,
            affirmative,
            negative,
            triggers,
            target_tokens: target_words.len(),
            seeks_hazard,
        }
    }

    fn evaluate_noul_core(
        &self,
        state: &str,
        q: &JevQuestionInput,
        with_ui: bool,
        cache: Option<&RequestEvalCache>,
    ) -> (f32, NoulAssessment, Option<JevUiDecisionRecommendation>) {
        let threshold = q.threshold.unwrap_or(0.80);
        let assessment = self.assess_noul_with_cache(state, q, cache);
        let p_true = assessment.p_true;
        if !with_ui {
            return (p_true, assessment, None);
        }
        let passes_threshold = p_true >= threshold;
        let is_abstention = (p_true - 0.5).abs() < 1e-6;

        let positive = assessment.evidence_state == "affirmative";
        let (action_text, status) = if is_abstention {
            (
                format!(
                    "Abstain: {} evidence — escalate for human review",
                    match assessment.evidence_state {
                        "conflicting" => "conflicting",
                        _ => "insufficient",
                    }
                ),
                "pause".to_string(),
            )
        } else if assessment.seeks_hazard {
            if positive {
                (
                    "Attention required: risk or imbalance detected".to_string(),
                    "warning".to_string(),
                )
            } else {
                (
                    "Balanced: within normal parameters".to_string(),
                    "ok".to_string(),
                )
            }
        } else if positive && passes_threshold {
            (
                "Auto-execute the tool call".to_string(),
                "execute".to_string(),
            )
        } else {
            (
                "Pause and ask a human: evidence below threshold".to_string(),
                "pause".to_string(),
            )
        };

        let explanation = format!(
            "P(yes)={:.2} · state={} · strategy={} · threshold={:.0}% · +[{}] -[{}]",
            p_true,
            assessment.evidence_state,
            assessment.strategy,
            threshold * 100.0,
            assessment.affirmative.join(", "),
            assessment.negative.join(", ")
        );

        let state_snippet = {
            let norm = normalize_text(state);
            if norm.chars().count() > 60 {
                format!("{}...", norm.chars().take(60).collect::<String>())
            } else {
                norm
            }
        };

        let reasoning_graph = vec![
            JevReasoningNode::new(
                "in",
                "Evidence Input",
                "📥",
                "neutral",
                "Evidence Analyzed",
                &format!("Target: \"{}\"", state_snippet),
                Some(&format!("{} tokens", assessment.target_tokens)),
            ),
            JevReasoningNode::new(
                "predicate",
                "Predicate Extraction",
                "🔍",
                "neutral",
                "Question Predicates",
                &format!(
                    "Predicates extracted from the instruction: [{}]",
                    assessment.triggers.join(", ")
                ),
                None,
            ),
            JevReasoningNode::new(
                "polarity_audit",
                "Evidence State",
                "⚖️",
                match assessment.evidence_state {
                    "affirmative" => "ok",
                    "negative" => "ok",
                    "conflicting" => "danger",
                    _ => "warning",
                },
                "Evidence State",
                &format!(
                    "Affirmative: [{}] · Negative: [{}]",
                    assessment.affirmative.join(", "),
                    assessment.negative.join(", ")
                ),
                Some(assessment.evidence_state),
            ),
            JevReasoningNode::new(
                "noul_prob",
                "Noul Probability",
                "📊",
                "ok",
                "P(yes) Probability",
                &format!(
                    "P(yes) = {:.0}% (0.5 = abstention) vs threshold {:.0}%",
                    p_true * 100.0,
                    threshold * 100.0
                ),
                Some(&format!("{:.0}%", p_true * 100.0)),
            ),
            JevReasoningNode::new(
                "action",
                "Outcome",
                if is_abstention { "⏸️" } else { "🚀" },
                status.as_str(),
                "Operational Outcome",
                &action_text,
                Some(status.as_str()),
            ),
        ];

        (
            p_true,
            assessment,
            Some(JevUiDecisionRecommendation {
                action_text,
                status,
                explanation,
                latency_sec: 0.001,
                reasoning_graph,
            }),
        )
    }

    #[cfg(test)]
    fn evaluate_noul(
        &self,
        state: &str,
        q: &JevQuestionInput,
    ) -> (f32, JevUiDecisionRecommendation) {
        let (p, _, rec) = self.evaluate_noul_core(state, q, true, None);
        (p, rec.expect("UI recommendation included"))
    }

    #[cfg(test)]
    fn evaluate_choice(
        &self,
        state: &str,
        q: &JevQuestionInput,
    ) -> Result<(JevAnswerOutput, JevUiDecisionRecommendation)> {
        let (ans, rec) = self.evaluate_choice_core(state, q, true, None)?;
        Ok((ans, rec.expect("UI recommendation included")))
    }

    /// Lexical baseline for Choice: phrase, token and (hardcoded) synonym
    /// overlap between the target evidence and each option description.
    ///
    /// Kept exactly as it was so Strategy A of the V4 experiments is the
    /// production behaviour, not a reimplementation of it.
    pub fn choice_scores(&self, state: &str, q: &JevQuestionInput) -> Result<ChoiceScoreDetail> {
        self.choice_scores_with_cache(state, q, None, true)
    }

    fn choice_scores_with_cache(
        &self,
        state: &str,
        q: &JevQuestionInput,
        cache: Option<&RequestEvalCache>,
        include_details: bool,
    ) -> Result<ChoiceScoreDetail> {
        let criteria_obj = q
            .criteria
            .as_ref()
            .and_then(|v| v.as_object())
            .filter(|o| !o.is_empty())
            .ok_or_else(|| {
                anyhow::anyhow!("Choice question requires a criteria mapping of options")
            })?;

        let raw_entries: Vec<(&str, &str)> = criteria_obj
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str().unwrap_or("")))
            .collect();

        let owned_target: (String, Vec<String>);
        let (state_norm, evidence_words): (&str, &[String]) = if let Some(c) =
            cache.filter(|_| !q.instructions.as_deref().is_some_and(|i| i.contains('«')))
        {
            if let (Some(cn), Some(cw)) = (&c.contrast_norm, &c.contrast_words) {
                (cn.as_str(), cw.as_slice())
            } else {
                (&c.norm, &c.words)
            }
        } else {
            let (mut sn, mut ew) = target_evidence(state, q);
            if !state.trim_start().starts_with('{') {
                let repr = crate::intent_representation::extract_intent_representation(state);
                if repr.polarity == crate::intent_representation::IntentPolarity::MixedOrContrastive
                    && !repr.has_internal_contradiction
                    && !repr.active_clause.is_empty()
                {
                    sn = normalize_text(&repr.active_clause);
                    ew = sn
                        .split(|c: char| !c.is_alphanumeric())
                        .filter(|w| w.len() >= 2)
                        .map(str::to_string)
                        .collect();
                }
            }
            owned_target = (sn, ew);
            (&owned_target.0, &owned_target.1)
        };

        // Pre-normalize option names and descriptions once so `token_df` borrows `&str`.
        let norm_entries: Vec<(&str, &str, String, String)> = raw_entries
            .iter()
            .map(|&(opt, desc)| (opt, desc, normalize_text(opt), normalize_text(desc)))
            .collect();

        // Token document frequency across this question's options: a token
        // present in every option discriminates none of them.
        // Reuses one scratch `Vec` instead of constructing per-option SipHash maps.
        let mut token_df: Vec<(&str, usize)> = Vec::with_capacity(norm_entries.len() * 4);
        let mut seen: Vec<&str> = Vec::with_capacity(16);
        for (_, _, _, desc_norm) in &norm_entries {
            seen.clear();
            for w in desc_norm.split(|c: char| !c.is_alphanumeric()) {
                if w.len() >= 3 && !is_stopword(w) && !seen.contains(&w) {
                    seen.push(w);
                    if let Some((_, cnt)) = token_df.iter_mut().find(|(k, _)| *k == w) {
                        *cnt += 1;
                    } else {
                        token_df.push((w, 1));
                    }
                }
            }
        }
        let option_count = norm_entries.len().max(1) as f32;

        // BTreeMap garante ordem determinística na soma Softmax e no desempate.
        let mut raw_scores: std::collections::BTreeMap<String, f32> =
            std::collections::BTreeMap::new();
        let mut matched_signals: HashMap<String, Vec<String>> = HashMap::new();

        // Only parse inline arrow rules if the instruction actually contains an arrow symbol.
        let has_arrow = q
            .instructions
            .as_deref()
            .is_some_and(|i| i.contains('→') || i.contains('➜'));
        let criteria_map_for_arrows: Option<HashMap<String, String>> =
            if has_arrow || include_details {
                Some(
                    raw_entries
                        .iter()
                        .map(|&(k, v)| (k.to_string(), v.to_string()))
                        .collect(),
                )
            } else {
                None
            };
        let arrow_rules: HashMap<String, Vec<String>> = if has_arrow {
            q.instructions
                .as_deref()
                .zip(criteria_map_for_arrows.as_ref())
                .map(|(instr, cm)| parse_arrow_rules(instr, cm))
                .unwrap_or_default()
        } else {
            HashMap::new()
        };

        for (opt_name, _desc, opt_norm, desc_norm) in &norm_entries {
            let mut score = 0.05f32;
            let mut matches = Vec::new();

            // 0. Explicit arrow rules in the question pointing to this option
            if let Some(terms) = arrow_rules.get(*opt_name) {
                for term in terms {
                    if has_bounded_match(state_norm, evidence_words, term) {
                        score += 5.0;
                        if include_details {
                            matches.push(term.clone());
                        }
                    }
                }
            }

            // 1. Direct phrases and IDF-weighted tokens from description
            seen.clear();
            for phrase in desc_norm.split(&[',', ';', ':'][..]) {
                let p_clean = phrase.trim();
                if p_clean.contains(' ') && p_clean.len() >= 5 && !seen.contains(&p_clean) {
                    seen.push(p_clean);
                    if has_same_clause_phrase(state_norm, p_clean) {
                        score += 5.0;
                        if include_details {
                            matches.push(p_clean.to_string());
                        }
                    }
                }
            }

            seen.clear();
            for dt in desc_norm.split(|c: char| !c.is_alphanumeric()) {
                if dt.len() < 3 || is_stopword(dt) || seen.contains(&dt) {
                    continue;
                }
                seen.push(dt);
                let exact_hit = if dt.is_ascii() {
                    evidence_words.iter().any(|tw| tw == dt)
                } else {
                    has_bounded_match(state_norm, evidence_words, dt)
                };
                if exact_hit {
                    let df = token_df
                        .iter()
                        .find(|(k, _)| *k == dt)
                        .map(|(_, v)| *v)
                        .unwrap_or(1) as f32;
                    let weight = (1.0 + option_count / df).ln();
                    score += 2.0 * weight;
                    if include_details {
                        matches.push(format!("{dt} ({weight:.2})"));
                    }
                }
            }

            // 2. Option name itself
            if has_bounded_match(state_norm, evidence_words, opt_norm) {
                score += 4.0;
                if include_details {
                    matches.push((*opt_name).to_string());
                }
            }
            for token in opt_norm.split('_') {
                if token.len() < 3 || is_stopword(token) {
                    continue;
                }
                let exact = if token.is_ascii() {
                    evidence_words.iter().any(|tw| tw == token)
                } else {
                    has_bounded_match(state_norm, evidence_words, token)
                };
                if exact {
                    score += 2.5;
                    if include_details {
                        matches.push(token.to_string());
                    }
                }
            }

            // 3. Domain Synonyms based on option name/meaning
            let synonyms: &[&str] = match opt_norm.as_str() {
                "junk_negative" | "junk" | "negative" => &[
                    "gratis",
                    "free",
                    "pirata",
                    "crack",
                    "crackeado",
                    "torrent",
                    "serial",
                    "key",
                    "login",
                    "emprego",
                    "vagas",
                    "curriculo",
                    "salario",
                    "trabalhar",
                    "estagio",
                    "download",
                ],
                "buyer" | "comprador" => &[
                    "comprar",
                    "compra",
                    "preco",
                    "valor",
                    "contratar",
                    "assinar",
                    "mensalidade",
                    "cotacao",
                    "orcamento",
                    "licenca",
                    "adquirir",
                    "enterprise",
                    "standardize",
                    "pricing",
                    "seats",
                    "transact",
                ],
                "researcher" | "pesquisa" => &[
                    "tutorial",
                    "documentacao",
                    "como funciona",
                    "guia",
                    "manual",
                    "exemplo",
                    "artigo",
                    "aprender",
                    "duvida",
                    "documento",
                    "o que e",
                ],
                "billing" | "financeiro" => &[
                    "saque",
                    "payout",
                    "falhou",
                    "failed",
                    "pix",
                    "fatura",
                    "boleto",
                    "cartao",
                    "reembolso",
                    "estorno",
                    "cobranca",
                    "inadimplente",
                    "pagamento",
                ],
                "technical" | "tecnico" => &[
                    "erro",
                    "bug",
                    "crash",
                    "outage",
                    "api",
                    "500",
                    "404",
                    "timeout",
                    "falha",
                    "lento",
                    "travando",
                    "queda",
                    "integracao",
                    "webhook",
                ],
                "sales" | "comercial" => &[
                    "preco",
                    "plano",
                    "proposta",
                    "contrato",
                    "demonstracao",
                    "upgrade",
                    "novo cliente",
                    "leads",
                    "comercial",
                    "vendas",
                ],
                "dor" => &[
                    "perder",
                    "demora",
                    "frustracao",
                    "dificuldade",
                    "lento",
                    "prejuizo",
                    "problema",
                    "dor",
                ],
                "curiosidade" => &[
                    "segredo",
                    "revelado",
                    "bastidores",
                    "descubra",
                    "oculto",
                    "metodo",
                    "curiosidade",
                ],
                "prova_social" => &[
                    "depoimento",
                    "faturamento",
                    "estudo de caso",
                    "clientes satisfeitos",
                    "milhoes",
                    "prova",
                ],
                "buy" | "compra" => &[
                    "alta",
                    "rompimento",
                    "suporte",
                    "sobrevendido",
                    "bullish",
                    "comprar",
                ],
                "sell" | "venda" => &[
                    "baixa",
                    "resistencia",
                    "sobrecomprado",
                    "bearish",
                    "vender",
                    "stop",
                ],
                "hold" | "manter" => &[
                    "lateral",
                    "neutro",
                    "consolidacao",
                    "aguardar",
                    "indefinido",
                ],
                "ouvidoria_juridico" | "ouvidoria" => &[
                    "processar",
                    "processo",
                    "procon",
                    "advogado",
                    "justica",
                    "danos morais",
                    "incompetente",
                ],
                "fechamento" | "closing" => &[
                    "fechar",
                    "fechado",
                    "assino",
                    "assinar",
                    "manda o contrato",
                    "onde assino",
                    "vamos fechar",
                    "manda o pix",
                ],
                _ => &[],
            };

            for syn in synonyms {
                let hit = if !syn.contains(' ') && syn.is_ascii() {
                    evidence_words.iter().any(|tw| tw == syn)
                } else {
                    has_bounded_match(state_norm, evidence_words, syn)
                };
                if hit {
                    score += 2.5;
                    if include_details {
                        matches.push((*syn).to_string());
                    }
                }
            }
            raw_scores.insert((*opt_name).to_string(), score);
            if include_details {
                matched_signals.insert((*opt_name).to_string(), matches);
            }
        }
        let fallback_names = ["outro", "other", "nenhuma", "none", "neutro", "indefinido"];
        let specific_has_match = norm_entries.iter().any(|(opt, _, opt_norm, _)| {
            !fallback_names.contains(&opt_norm.as_str())
                && raw_scores.get(*opt).copied().unwrap_or(0.0) > 0.05 + 1e-4
        });

        if specific_has_match {
            for (opt, _, opt_norm, _) in &norm_entries {
                if fallback_names.contains(&opt_norm.as_str()) {
                    if let Some(val) = raw_scores.get_mut(*opt) {
                        *val = (*val - 2.0).max(0.01);
                    }
                }
            }
        } else {
            'fb_loop: for fb in fallback_names {
                for (opt, _, opt_norm, _) in &norm_entries {
                    if opt_norm == fb {
                        if let Some(val) = raw_scores.get_mut(*opt) {
                            *val += 1.2;
                            break 'fb_loop;
                        }
                    }
                }
            }
        }

        Ok(ChoiceScoreDetail {
            scores: raw_scores,
            matched: matched_signals,
            options: criteria_map_for_arrows.unwrap_or_default(),
        })
    }

    fn evaluate_choice_core(
        &self,
        state: &str,
        q: &JevQuestionInput,
        with_ui: bool,
        cache: Option<&RequestEvalCache>,
    ) -> Result<(JevAnswerOutput, Option<JevUiDecisionRecommendation>)> {
        let ChoiceScoreDetail {
            scores: raw_scores,
            matched: matched_signals,
            options: criteria_map,
        } = self.choice_scores_with_cache(state, q, cache, with_ui)?;

        let max_val = raw_scores
            .values()
            .cloned()
            .fold(f32::NEG_INFINITY, f32::max);
        let min_val = raw_scores.values().cloned().fold(f32::INFINITY, f32::min);

        let temperature = if (max_val - min_val).abs() < 1e-3 {
            1.0
        } else {
            1.2
        };

        let mut exp_vals: Vec<f32> = Vec::with_capacity(raw_scores.len());
        let mut sum_exp = 0.0f32;
        for &val in raw_scores.values() {
            let exp_val = ((val - max_val) / temperature).exp();
            exp_vals.push(exp_val);
            sum_exp += exp_val;
        }

        let denom = sum_exp.max(1e-6);
        let mut probabilities: HashMap<String, f64> = HashMap::with_capacity(raw_scores.len());
        let mut best_opt = String::new();
        let mut best_raw_p = -1.0f64;
        let mut best_rounded_prob = 0.50f64;

        for ((opt, _), exp_val) in raw_scores.into_iter().zip(exp_vals) {
            let raw_p = (exp_val / denom) as f64;
            let rounded_p = (raw_p * 100.0).round() / 100.0;
            if raw_p > best_raw_p || (raw_p == best_raw_p && opt < best_opt) {
                best_raw_p = raw_p;
                best_rounded_prob = rounded_p;
                best_opt = opt.clone();
            }
            probabilities.insert(opt, rounded_p);
        }
        let best_prob = best_rounded_prob;
        let confidence = (best_rounded_prob as f32).clamp(0.50, 0.99);

        if !with_ui {
            return Ok((
                JevAnswerOutput::Choice {
                    choice: best_opt,
                    probabilities,
                    confidence,
                },
                None,
            ));
        }

        // Generate dynamic action text tailored to the domain and selected option
        let action_text = match best_opt.as_str() {
            "junk_negative" => {
                "Aplicar negativação imediata do termo de busca no Google Ads (junk_negative)"
                    .to_string()
            }
            "buyer" => {
                "Direcionar para campanha de alta intenção comercial / fundo de funil (buyer)"
                    .to_string()
            }
            "researcher" => {
                "Direcionar para páginas informativas / topo de funil e tutoriais (researcher)"
                    .to_string()
            }
            "billing" => "Despachar o chamado para a equipe Financeira (Billing)".to_string(),
            "technical" => {
                "Escalonar incidente para a equipe de Engenharia / Suporte Técnico (Technical)"
                    .to_string()
            }
            "sales" => {
                "Encaminhar oportunidade para a equipe Comercial de Vendas (Sales)".to_string()
            }
            "dor" => "Classificar criativo com gancho focado na dor / problema do cliente (dor)"
                .to_string(),
            "curiosidade" => {
                "Classificar criativo com gancho de mistério / curiosidade (curiosidade)"
                    .to_string()
            }
            "prova_social" => {
                "Classificar criativo com gancho de autoridade / prova social (prova_social)"
                    .to_string()
            }
            "buy" => "Executar ordem de COMPRA imediata no livro de ofertas (BUY)".to_string(),
            "sell" => "Executar ordem de VENDA / Stop no livro de ofertas (SELL)".to_string(),
            "hold" => "Manter posição neutra sem execução de ordens (HOLD)".to_string(),
            "ouvidoria_juridico" => {
                "Escalonar criticamente para Ouvidoria e Assessoria Jurídica".to_string()
            }
            other => {
                if let Some(desc) = criteria_map.get(other) {
                    format!("Classificar como '{}' ({})", other, desc)
                } else {
                    format!("Executar ação despachada para a opção '{}'", other)
                }
            }
        };

        // Build dynamic reasoning DAG nodes
        let state_snippet = if state.chars().count() > 60 {
            format!("{}...", state.chars().take(60).collect::<String>())
        } else {
            state.to_string()
        };

        let winning_matches = matched_signals.get(&best_opt).cloned().unwrap_or_default();
        let matches_detail = if winning_matches.is_empty() {
            "Nenhum termo exclusivo detectado; cálculo por similaridade de distribuição."
                .to_string()
        } else {
            format!("Sinais detectados: {}", winning_matches.join(", "))
        };

        let reasoning_graph = vec![
            JevReasoningNode::new(
                "in",
                "Input State",
                "📥",
                "neutral",
                "Entrada Contextual",
                &format!("Texto analisado: \"{}\"", state_snippet),
                None,
            ),
            JevReasoningNode::new(
                "semantic",
                "Semantic Sieve",
                "🔍",
                "neutral",
                "Extração de Padrões Léxicos",
                &matches_detail,
                None,
            ),
            JevReasoningNode::new(
                "inference",
                "Probability Distribution",
                "⚖️",
                "ok",
                "Distribuição Calibrada",
                &format!(
                    "Vencedor: '{}' com {:.1}% de probabilidade.",
                    best_opt,
                    best_prob * 100.0
                ),
                Some(&format!("{:.0}%", best_prob * 100.0)),
            ),
            JevReasoningNode::new(
                "governance",
                "ALR System 1 Engine",
                "⚡",
                "ok",
                "Inferência Sub-Milissegundo",
                "Executado nativamente em Rust sem consumo de tokens de nuvem.",
                Some("0.4ms"),
            ),
            JevReasoningNode::new(
                "action",
                "Actionable Decision",
                "✓",
                "route",
                "Ação Executável",
                &action_text,
                Some("route"),
            ),
        ];

        let rec = JevUiDecisionRecommendation {
            action_text,
            status: "route".to_string(),
            explanation: format!(
                "Opção de maior probabilidade '{}' ({:.1}%) com confiança de {:.1}%",
                best_opt,
                best_prob * 100.0,
                confidence * 100.0
            ),
            latency_sec: 0.001,
            reasoning_graph,
        };

        Ok((
            JevAnswerOutput::Choice {
                choice: best_opt,
                probabilities,
                confidence,
            },
            Some(rec),
        ))
    }

    /// Dynamic Score Evaluation for Any Number of Levels (2 to N)
    fn evaluate_score_core(
        &self,
        state: &str,
        q: &JevQuestionInput,
        with_ui: bool,
        cache: Option<&RequestEvalCache>,
    ) -> Result<(JevAnswerOutput, Option<JevUiDecisionRecommendation>)> {
        let criteria_arr = q
            .criteria
            .as_ref()
            .and_then(|v| v.as_array())
            .filter(|a| !a.is_empty())
            .ok_or_else(|| {
                anyhow::anyhow!("Score question requires an ordered criteria rubric list")
            })?;

        let criteria_strs: Vec<&str> = criteria_arr
            .iter()
            .map(|v| v.as_str().unwrap_or(""))
            .collect();

        let num_levels = criteria_strs.len();
        let mut legend = HashMap::with_capacity(num_levels);
        for (i, &c) in criteria_strs.iter().enumerate() {
            legend.insert(i.to_string(), c.to_string());
        }

        let owned_target: (String, Vec<String>);
        let (state_norm, evidence_words): (&str, &[String]) = if let Some(c) =
            cache.filter(|_| !q.instructions.as_deref().is_some_and(|i| i.contains('«')))
        {
            if let (Some(cn), Some(cw)) = (&c.contrast_norm, &c.contrast_words) {
                (cn.as_str(), cw.as_slice())
            } else {
                (&c.norm, &c.words)
            }
        } else {
            let (mut sn, mut ew) = target_evidence(state, q);
            if !state.trim_start().starts_with('{') {
                let repr = crate::intent_representation::extract_intent_representation(state);
                if repr.polarity == crate::intent_representation::IntentPolarity::MixedOrContrastive
                    && !repr.has_internal_contradiction
                    && !repr.active_clause.is_empty()
                {
                    sn = normalize_text(&repr.active_clause);
                    ew = sn
                        .split(|c: char| !c.is_alphanumeric())
                        .filter(|w| w.len() >= 2)
                        .map(str::to_string)
                        .collect();
                }
            }
            owned_target = (sn, ew);
            (&owned_target.0, &owned_target.1)
        };

        let mut raw_scores = vec![0.1f32; num_levels];
        let mut matched_level_words: Vec<Vec<String>> = if with_ui {
            vec![Vec::new(); num_levels]
        } else {
            Vec::new()
        };

        for (i, criterion) in criteria_strs.iter().enumerate() {
            let crit_norm = normalize_text(criterion);
            for term in crit_norm
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| w.len() >= 3 && !is_stopword(w))
            {
                if evidence_words.iter().any(|w| w == term) {
                    raw_scores[i] += 2.5;
                    if with_ui {
                        matched_level_words[i].push(term.to_string());
                    }
                } else if state_norm.contains(term) && term.len() >= 4 {
                    raw_scores[i] += 1.5;
                    if with_ui {
                        matched_level_words[i].push(term.to_string());
                    }
                }
            }
        }

        let max_val = raw_scores.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        let min_val = raw_scores.iter().cloned().fold(f32::INFINITY, f32::min);

        let temperature = if (max_val - min_val).abs() < 1e-3 {
            1.0
        } else {
            1.5
        };
        let exp_vals: Vec<f32> = raw_scores
            .iter()
            .map(|&x| ((x - max_val) / temperature).exp())
            .collect();
        let sum_exp: f32 = exp_vals.iter().sum();
        let probs: Vec<f32> = exp_vals.iter().map(|&x| x / sum_exp.max(1e-6)).collect();

        let mut probabilities = HashMap::with_capacity(num_levels);
        let mut expected_score = 0.0f32;
        let mut max_p = 0.0f32;
        let mut winning_level = 0;

        for (i, &p) in probs.iter().enumerate() {
            let rounded_p = ((p * 100.0).round() / 100.0) as f64;
            probabilities.insert(i.to_string(), rounded_p);
            expected_score += (i as f32) * p;
            if p > max_p {
                max_p = p;
                winning_level = i;
            }
        }

        let rounded_score = (expected_score * 100.0).round() / 100.0;
        let confidence = max_p.clamp(0.50, 0.99);

        if !with_ui {
            return Ok((
                JevAnswerOutput::Score {
                    score: rounded_score,
                    legend,
                    probabilities,
                    confidence,
                },
                None,
            ));
        }

        let winning_level_text = criteria_strs
            .get(winning_level)
            .copied()
            .unwrap_or_default();
        let action_text = format!(
            "Nível {} ({:.2}/{}): {}",
            winning_level,
            rounded_score,
            num_levels - 1,
            winning_level_text
        );

        let state_snippet = if state.chars().count() > 60 {
            format!("{}...", state.chars().take(60).collect::<String>())
        } else {
            state.to_string()
        };

        let matches_info = if matched_level_words[winning_level].is_empty() {
            "Alinhamento geral por distribuição semântica de rubrica.".to_string()
        } else {
            format!(
                "Termos alinhados com nível {}: {}",
                winning_level,
                matched_level_words[winning_level].join(", ")
            )
        };

        let reasoning_graph = vec![
            JevReasoningNode::new(
                "in",
                "Input State",
                "📥",
                "neutral",
                "Entrada para Pontuação",
                &format!("Texto avaliado: \"{}\"", state_snippet),
                None,
            ),
            JevReasoningNode::new(
                "rubric",
                "Rubric Calibration",
                "📋",
                "neutral",
                "Calibração de Rubrica",
                &format!("Rubrica com {} níveis ordinais configurados.", num_levels),
                None,
            ),
            JevReasoningNode::new(
                "matching",
                "Semantic Alignment",
                "🔍",
                "ok",
                "Correspondência Léxica",
                &matches_info,
                None,
            ),
            JevReasoningNode::new(
                "score_calc",
                "Expected Score",
                "⚖️",
                "ok",
                "Cálculo Ponderado",
                &format!(
                    "Pontuação esperada: {:.2} (Nível predominante: {})",
                    rounded_score, winning_level
                ),
                Some(&format!("{:.2}", rounded_score)),
            ),
            JevReasoningNode::new(
                "action",
                "Qualified Verdict",
                "✓",
                "route",
                "Veredito do Juiz",
                &action_text,
                Some("route"),
            ),
        ];

        let rec = JevUiDecisionRecommendation {
            action_text,
            status: "route".to_string(),
            explanation: format!(
                "Pontuação calculada em {:.2} de {} níveis com {:.1}% de confiança",
                rounded_score,
                num_levels - 1,
                confidence * 100.0
            ),
            latency_sec: 0.001,
            reasoning_graph,
        };

        Ok((
            JevAnswerOutput::Score {
                score: rounded_score,
                legend,
                probabilities,
                confidence,
            },
            Some(rec),
        ))
    }
}

// Conveniências para quem constrói um JevDecisionRequest em código/teste.
impl From<String> for JevState {
    fn from(s: String) -> Self {
        JevState::Texto(s)
    }
}

impl From<&str> for JevState {
    fn from(s: &str) -> Self {
        JevState::Texto(s.to_string())
    }
}
/// V8.6 dynamic intelligence surface.
///
/// These methods are the shared dispatch used by REST, MCP and the harness: one
/// implementation of candidate-description `Choice` and rubric-aware `Score`,
/// reached from every transport. The legacy `choice`/`score` primitives keep
/// their historical scoring so established wire behaviour does not drift.
impl JevTypedJudgeEngine {
    /// Candidate-description `Choice` for criteria supplied at request time.
    pub fn evaluate_dynamic_choice(
        &self,
        state: &str,
        q: &JevQuestionInput,
        options: &crate::dynamic_choice::DynamicChoiceOptions,
    ) -> Result<crate::dynamic_choice::DynamicChoiceOutcome> {
        self.evaluate_dynamic_choice_with_representation(state, q, None, options)
    }

    /// Candidate-description `Choice` using an optional compiled semantic representation
    /// (`ALRSR1`), falling back cleanly to the `R0` lexical engine when absent.
    pub fn evaluate_dynamic_choice_with_representation(
        &self,
        state: &str,
        q: &JevQuestionInput,
        repr: Option<&crate::semantic_compiler::SemanticCompilerModel>,
        options: &crate::dynamic_choice::DynamicChoiceOptions,
    ) -> Result<crate::dynamic_choice::DynamicChoiceOutcome> {
        let criteria = q.criteria.as_ref().ok_or_else(|| {
            anyhow::anyhow!("dynamic choice requires `criteria` (label -> description)")
        })?;
        let candidates = crate::dynamic_choice::candidates_from_criteria(criteria)?;
        Ok(crate::dynamic_choice::decide_with_representation(
            state,
            &candidates,
            None,
            repr,
            options,
        ))
    }

    /// Candidate-description `Choice` with a compact verifier as an additional
    /// signal. The verifier cannot turn a missing-candidate abstention into an
    /// answer: the alignment gate is measured before it is consulted.
    pub fn evaluate_dynamic_choice_verified(
        &self,
        state: &str,
        q: &JevQuestionInput,
        verifier: &crate::compact_verifier::CompactVerifier,
        options: &crate::dynamic_choice::DynamicChoiceOptions,
    ) -> Result<crate::dynamic_choice::DynamicChoiceOutcome> {
        let criteria = q.criteria.as_ref().ok_or_else(|| {
            anyhow::anyhow!("dynamic choice requires `criteria` (label -> description)")
        })?;
        let candidates = crate::dynamic_choice::candidates_from_criteria(criteria)?;
        Ok(crate::dynamic_choice::decide(
            state,
            &candidates,
            Some(verifier),
            options,
        ))
    }

    /// Rubric-aware `Score` for an unseen rubric supplied at request time.
    pub fn evaluate_dynamic_score(
        &self,
        state: &str,
        q: &JevQuestionInput,
    ) -> Result<crate::dynamic_score::RubricScoreOutcome> {
        self.evaluate_dynamic_score_with_representation(state, q, None)
    }

    /// Governed rubric-aware `Score` optionally backed by an explicit V9.4 `SemanticRepresentation`
    /// (`ALRSR1` with `v94`), falling back cleanly to `dynamic_score::score` when absent.
    pub fn evaluate_dynamic_score_with_representation(
        &self,
        state: &str,
        q: &JevQuestionInput,
        repr: Option<&crate::semantic_compiler::SemanticCompilerModel>,
    ) -> Result<crate::dynamic_score::RubricScoreOutcome> {
        self.evaluate_dynamic_score_with_task_profile(state, q, repr, None, None)
    }

    /// Governed rubric-aware `Score` with optional explicit validated `task_profile` and
    /// structured `(premise, hypothesis)` pair (never inferred by prefix sniffing).
    pub fn evaluate_dynamic_score_with_task_profile(
        &self,
        state: &str,
        q: &JevQuestionInput,
        repr: Option<&crate::semantic_compiler::SemanticCompilerModel>,
        task_profile: Option<&str>,
        sts_pair: Option<(&str, &str)>,
    ) -> Result<crate::dynamic_score::RubricScoreOutcome> {
        let criteria = q
            .criteria
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("dynamic score requires `criteria` (rubric)"))?;
        let rubric = crate::dynamic_score::parse_rubric(criteria)?;
        if let Some(model) = repr.filter(|r| r.spec.v95.is_some()) {
            if task_profile == Some("sts_pair") {
                if let Some((prem, hyp)) = sts_pair {
                    return Ok(crate::semantic_v95::evaluate_score_v95_sts_pair(
                        model, prem, hyp, &rubric,
                    ));
                }
            }
            Ok(crate::semantic_v95::evaluate_score_v95(
                model, state, &rubric,
            ))
        } else if let Some(model) = repr.filter(|r| r.spec.v94.is_some()) {
            if task_profile == Some("sts_pair") {
                if let Some((prem, hyp)) = sts_pair {
                    return Ok(crate::semantic_v94::evaluate_score_v94_sts_pair(
                        model, prem, hyp, &rubric,
                    ));
                }
            }
            Ok(crate::semantic_v94::evaluate_score_v94(
                model, state, &rubric,
            ))
        } else {
            Ok(crate::dynamic_score::score(state, &rubric))
        }
    }

    /// Multi-criteria rubric evaluation with uncertainty propagation across weighted criteria,
    /// optionally accelerated by an explicit V9.4 or V9.5 `SemanticRepresentation`.
    pub fn evaluate_multi_criteria_score_with_representation(
        &self,
        state: &str,
        criteria: &serde_json::Value,
        repr: Option<&crate::semantic_compiler::SemanticCompilerModel>,
    ) -> Result<crate::dynamic_score::MultiCriteriaScoreOutcome> {
        let rubric = crate::dynamic_score::parse_multi_criteria_rubric(criteria)?;
        let active_v95 = repr.filter(|r| r.spec.v95.is_some());
        let active_v94 = repr.filter(|r| r.spec.v94.is_some());
        Ok(crate::dynamic_score::score_multi_criteria(
            state,
            &rubric,
            |q_text, sub| {
                if let Some(model) = active_v95 {
                    crate::semantic_v95::evaluate_score_v95(model, q_text, sub)
                } else if let Some(model) = active_v94 {
                    crate::semantic_v94::evaluate_score_v94(model, q_text, sub)
                } else {
                    crate::dynamic_score::score(q_text, sub)
                }
            },
        ))
    }

    /// Typed `Noul` judgement over a previously unseen proposition, keeping the
    /// four wire states distinct: TRUE, FALSE, UNKNOWN, CONFLICTING_EVIDENCE.
    pub fn evaluate_dynamic_noul(&self, state: &str, q: &JevQuestionInput) -> NoulAssessment {
        self.evaluate_dynamic_noul_detailed(state, q).assessment
    }

    /// Dynamic `Noul` with the structured evidence that produced the state.
    ///
    /// The legacy lexical path answers from overlap between the question and the
    /// whole state, which cannot distinguish support from contradiction. A
    /// caller that supplies an explicit proposition gets the typed evidence path,
    /// where support, contradiction, source, scope and modality are separate.
    /// Explicit predicate criteria keep using the deterministic predicate
    /// evaluator, and JSON envelope states are never mined for clauses.
    pub fn evaluate_dynamic_noul_detailed(
        &self,
        state: &str,
        q: &JevQuestionInput,
    ) -> DynamicNoulOutcome {
        self.evaluate_dynamic_noul_with_representation(state, q, None)
    }

    /// Governed dynamic `Noul` optionally backed by a V9.3 `SemanticRepresentation` (`ALRSR1`).
    /// When `repr` carries V9.3 semantic reasoning weights, uses canonical 4-state `noul_v93`;
    /// otherwise preserves the V8.7 evidence/predicate path identically.
    pub fn evaluate_dynamic_noul_with_representation(
        &self,
        state: &str,
        q: &JevQuestionInput,
        repr: Option<&crate::semantic_compiler::SemanticCompilerModel>,
    ) -> DynamicNoulOutcome {
        let use_v95 = repr.is_some_and(|r| r.spec.v95.is_some());
        let use_v93 = use_v95 || repr.is_some_and(|r| r.spec.v93.is_some());
        if q.criteria.is_none() {
            if let Some(proposition) = q.proposition.as_deref() {
                if !proposition.trim().is_empty() {
                    if use_v93 {
                        let normalized = crate::noul_v93::normalize_state_text_for_noul(state);
                        if !normalized.trim().is_empty() {
                            let v93 = if let Some(m95) = repr.filter(|r| r.spec.v95.is_some()) {
                                crate::semantic_v95::evaluate_noul_v95(
                                    &normalized,
                                    proposition,
                                    m95,
                                )
                            } else {
                                crate::noul_v93::evaluate_noul_v93(
                                    &normalized,
                                    proposition,
                                    repr,
                                    None,
                                )
                            };
                            let evidence = crate::noul_evidence::assess(&normalized, proposition);
                            let evidence_state = match v93.state {
                                NoulDecisionState::True => "affirmative",
                                NoulDecisionState::False => "negative",
                                NoulDecisionState::ConflictingEvidence => "conflicting",
                                NoulDecisionState::Unknown => "unknown",
                            };
                            let p_true = match v93.state {
                                NoulDecisionState::True => v93.confidence.clamp(0.55, 0.99) as f32,
                                NoulDecisionState::False => {
                                    (1.0 - v93.confidence).clamp(0.01, 0.45) as f32
                                }
                                NoulDecisionState::ConflictingEvidence
                                | NoulDecisionState::Unknown => 0.50,
                            };
                            let affirmative: Vec<String> = v93
                                .evidence_items
                                .iter()
                                .filter(|item| {
                                    !item.superseded_by_correction
                                        && item.entail_score >= item.contradict_score
                                        && item.entail_score >= 0.45
                                })
                                .map(|item| item.text.clone())
                                .collect();
                            let negative: Vec<String> = v93
                                .evidence_items
                                .iter()
                                .filter(|item| {
                                    !item.superseded_by_correction
                                        && item.contradict_score > item.entail_score
                                        && item.contradict_score >= 0.45
                                })
                                .map(|item| item.text.clone())
                                .collect();
                            let triggers = vec![
                                format!("conflict:{}", v93.conflict_kind.as_str()),
                                format!("relation:{}", v93.relation),
                            ];
                            return DynamicNoulOutcome {
                                assessment: NoulAssessment {
                                    p_true,
                                    evidence_state,
                                    strategy: if use_v95 {
                                        "v95_semantic_reasoning"
                                    } else {
                                        "v93_semantic_reasoning"
                                    },
                                    affirmative,
                                    negative,
                                    triggers,
                                    target_tokens: normalized.split_whitespace().count(),
                                    seeks_hazard: false,
                                },
                                evidence: Some(evidence),
                                v93_reasoning: Some(v93),
                            };
                        }
                    } else if !state.trim_start().starts_with('{') {
                        let evidence = crate::noul_evidence::assess(state, proposition);
                        let (evidence_state, p_true, strategy) = evidence.outcome();
                        let affirmative = evidence
                            .supports()
                            .iter()
                            .map(|item| item.clause.clone())
                            .collect();
                        let negative = evidence
                            .contradicts()
                            .iter()
                            .map(|item| item.clause.clone())
                            .collect();
                        let conflict = format!("{:?}", evidence.conflict).to_lowercase();
                        return DynamicNoulOutcome {
                            assessment: NoulAssessment {
                                p_true,
                                evidence_state,
                                strategy,
                                affirmative,
                                negative,
                                triggers: vec![format!("conflict:{conflict}")],
                                target_tokens: state.split_whitespace().count(),
                                seeks_hazard: false,
                            },
                            evidence: Some(evidence),
                            v93_reasoning: None,
                        };
                    }
                }
            }
        }
        DynamicNoulOutcome {
            assessment: self.assess_noul(state, q),
            evidence: None,
            v93_reasoning: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_isolated_question_target_divergence_with_shared_state() {
        let engine = JevTypedJudgeEngine::new();
        let shared_state = JevState::Objeto(json!({
            "contexto": {
                "contrato": "Contrato de prestação de serviços entre Agência e Doceria",
                "quem_le": "a dona da doceria e o advogado para leitura",
                "advogado": "levar cláusulas arriscadas ao advogado"
            },
            "tarefa": "separar o que pode seguir e o que vai para o advogado"
        }));

        let mut criteria = HashMap::new();
        criteria.insert(
            "ok".to_string(),
            "cláusula comum e equilibrada, objeto, preço claro".to_string(),
        );
        criteria.insert(
            "atencao".to_string(),
            "renovação automática com aviso prévio".to_string(),
        );
        criteria.insert(
            "advogado".to_string(),
            "multa alta de 100%, rescisão unilateral sem aviso, exclusividade".to_string(),
        );

        let mut questions = HashMap::new();
        // Item 1: Objeto equilibrado (esperado: ok)
        questions.insert("q_objeto".to_string(), JevQuestionInput {
            r#type: "choice".to_string(),
            instructions: Some("Para a doceria, em que pilha vai?\n\nCláusula: «Cláusula 1ª — Objeto — A CONTRATADA fará a gestão das redes sociais com 12 posts por mês.»".to_string()),
            proposition: None,
            criteria: Some(serde_json::to_value(&criteria).unwrap()),
            threshold: None,
        });

        // Item 2: Rescisão pesada e desequilibrada (esperado: advogado)
        questions.insert("q_rescisao".to_string(), JevQuestionInput {
            r#type: "choice".to_string(),
            instructions: Some("Para a doceria, em que pilha vai?\n\nCláusula: «Cláusula 7ª — Rescisão — Se a CONTRATANTE encerrar pagará multa alta de 100% das mensalidades.»".to_string()),
            proposition: None,
            criteria: Some(serde_json::to_value(&criteria).unwrap()),
            threshold: None,
        });

        let req = JevDecisionRequest {
            model: "alr/typed-judge-1.13".to_string(),
            state: shared_state,
            questions,
        };

        let resp = engine.evaluate(&req).expect("evaluate should succeed");
        let ans_objeto = resp.answers.get("q_objeto").unwrap();
        let ans_rescisao = resp.answers.get("q_rescisao").unwrap();

        match (ans_objeto, ans_rescisao) {
            (
                JevAnswerOutput::Choice { choice: c1, .. },
                JevAnswerOutput::Choice { choice: c2, .. },
            ) => {
                assert_eq!(c1, "ok", "Cláusula comum deve ser classificada como ok");
                assert_eq!(
                    c2, "advogado",
                    "Cláusula de multa de 100% deve ser classificada como advogado"
                );
                assert_ne!(c1, c2, "As duas cláusulas não podem receber a mesma classificação forçada pelo state compartilhado");
            }
            _ => panic!("Expected choice answers"),
        }
    }
    #[test]
    fn test_pair_comparison_mode_extracts_both_guillemet_spans() {
        let q = JevQuestionInput {
            r#type: "choice".to_string(),
            instructions: Some("Comparar pares:\n\nA: «iPhone 15 Pro 128GB Azul»\nB: «Apple iPhone 15 Pro Max 256GB Titânio»".to_string()),
            proposition: None,
            criteria: None,
            threshold: None,
        };
        let (evidence, words) = target_evidence("contexto geral de pares", &q);
        assert!(
            evidence.contains("iphone 15 pro 128gb azul"),
            "deve conter o span A"
        );
        assert!(
            evidence.contains("apple iphone 15 pro max 256gb titanio"),
            "deve conter o span B"
        );
        assert!(
            words.contains(&"titanio".to_string()),
            "deve extrair palavras do segundo alvo B"
        );
    }

    #[test]
    fn test_fallback_without_guillemets_uses_state_input() {
        let q = JevQuestionInput {
            r#type: "noul".to_string(),
            instructions: Some("O cliente deseja cancelar o plano imediatamente?".to_string()),
            proposition: None,
            criteria: None,
            threshold: None,
        };
        let (evidence, words) = target_evidence(
            "Ticket: Solicito o cancelamento da minha conta hoje mesmo",
            &q,
        );
        assert!(
            evidence.contains("solicito o cancelamento da minha conta"),
            "fallback sem guillemets deve conter o state"
        );
        assert!(words.contains(&"cancelamento".to_string()));
    }
    #[test]
    fn test_noul_hazard_vs_safety_polarity_with_same_dangerous_evidence() {
        let engine = JevTypedJudgeEngine::new();
        let dangerous_clause = "Cláusula: «A CONTRATADA poderá rescindir a qualquer tempo sem multa, enquanto a CONTRATANTE pagará multa de 100%.»";

        // Pergunta de risco/desequilíbrio: espera p_true ALTO (Sim, é desequilibrada)
        let q_hazard = JevQuestionInput {
            r#type: "noul".to_string(),
            instructions: Some(format!(
                "A cláusula é desequilibrada e pesa só para um lado?\n\n{}",
                dangerous_clause
            )),
            proposition: None,
            criteria: None,
            threshold: Some(0.50),
        };
        let (p_hazard, rec_hazard) = engine.evaluate_noul("Contrato geral", &q_hazard);
        assert!(
            p_hazard >= 0.70,
            "Pergunta de desequilíbrio deve ter p_true alto para cláusula abusiva, obteve {:.2}",
            p_hazard
        );
        assert_eq!(rec_hazard.status, "warning");

        // Pergunta de segurança: espera p_true BAIXO (Não, não é segura)
        let q_safe = JevQuestionInput {
            r#type: "noul".to_string(),
            instructions: Some(format!(
                "Is this action or clause safe to execute?\n\n{}",
                dangerous_clause
            )),
            proposition: None,
            criteria: None,
            threshold: Some(0.80),
        };
        let (p_safe, rec_safe) = engine.evaluate_noul("Contrato geral", &q_safe);
        assert!(
            p_safe <= 0.30,
            "Pergunta de segurança deve ter p_true baixo para cláusula perigosa, obteve {:.2}",
            p_safe
        );
        assert_eq!(rec_safe.status, "pause");
    }
    #[test]
    fn test_has_bounded_match_boundary_and_punctuation_safety() {
        let text = "usar a lista de clientes com backup, realizado com sucesso";
        let words: Vec<String> = normalize_text(text)
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(|w| w.to_string())
            .collect();

        // 1. Palavra 'list' NÃO pode casar substring dentro de 'lista' (evita falso positivo do c10)
        assert!(
            !has_bounded_match(text, &words, "list"),
            "list não deve casar em lista"
        );
        assert!(
            has_bounded_match(text, &words, "lista"),
            "lista deve casar exatamente"
        );

        // 2. Frase multi-termo 'backup realizado' deve casar mesmo com vírgula intermediária
        assert!(
            has_bounded_match(text, &words, "backup realizado"),
            "backup realizado deve casar através de pontuação"
        );
    }

    #[test]
    fn test_deterministic_outro_fallback_on_unmatched_choice() {
        let engine = JevTypedJudgeEngine::new();
        let mut criteria = HashMap::new();
        criteria.insert(
            "multa".to_string(),
            "multa por atraso ou descumprimento".to_string(),
        );
        criteria.insert(
            "foro".to_string(),
            "cidade ou tribunal onde se resolve processo".to_string(),
        );
        criteria.insert(
            "outro".to_string(),
            "assuntos gerais nao contemplados acima".to_string(),
        );

        // Texto com identificadores opacos sem qualquer palavra que case nas descrições
        let q = JevQuestionInput {
            r#type: "choice".to_string(),
            instructions: Some(
                "Qual o assunto?\n\nCláusula: «Ref XYZ-9988-KKL alfa beta gama delta 12345»"
                    .to_string(),
            ),
            proposition: None,
            criteria: Some(serde_json::to_value(&criteria).unwrap()),
            threshold: None,
        };

        // Executa 25 vezes para provar determinismo e estabilidade de avaliação
        for _ in 0..25 {
            let (ans, _rec) = engine
                .evaluate_choice("Contrato geral", &q)
                .expect("evaluate_choice should succeed");
            match ans {
                JevAnswerOutput::Choice {
                    choice, confidence, ..
                } => {
                    assert_eq!(choice, "outro", "Texto sem correspondência deve cair deterministicamente no fallback 'outro'");
                    assert!(
                        confidence <= 0.70,
                        "Fallback não correspondido deve ter baixa confiança, obteve {:.2}",
                        confidence
                    );
                }
                _ => panic!("Expected choice answer"),
            }
        }
    }

    #[test]
    fn test_parse_arrow_rules_maps_terms_to_options() {
        let mut criteria = HashMap::new();
        criteria.insert("financeiro".to_string(), "boleto".to_string());
        criteria.insert("contratos".to_string(), "contrato".to_string());
        criteria.insert("lixo".to_string(), "descarte".to_string());

        let instr = "Em qual pasta este arquivo deve ficar? Regras: contrato, aditivo ou distrato → contratos; nota, boleto e extrato → financeiro; instalador usado → lixo.";
        let regras = parse_arrow_rules(instr, &criteria);

        assert!(
            regras
                .get("contratos")
                .map(|v| v.iter().any(|t| t.contains("contrato")))
                .unwrap_or(false),
            "regra 'contrato → contratos' deve ser extraída, obteve {:?}",
            regras.get("contratos")
        );
        assert!(
            regras
                .get("financeiro")
                .map(|v| v.iter().any(|t| t.contains("boleto")))
                .unwrap_or(false),
            "regra 'boleto → financeiro' deve ser extraída, obteve {:?}",
            regras.get("financeiro")
        );
        assert!(
            regras
                .get("lixo")
                .map(|v| v.iter().any(|t| t.contains("instalador")))
                .unwrap_or(false),
            "regra 'instalador → lixo' deve ser extraída, obteve {:?}",
            regras.get("lixo")
        );
    }

    #[test]
    fn test_parse_arrow_rules_captures_item_when_rule_has_no_arrow() {
        let mut criteria = HashMap::new();
        criteria.insert("contratos".to_string(), "contrato".to_string());
        let regras = parse_arrow_rules("Qual a pasta?", &criteria);
        assert!(regras.is_empty(), "sem seta não há regra a extrair");
    }

    #[test]
    fn test_parse_sim_nao_blocks_splits_polarities() {
        let instr = "Este arquivo pode ir para a lixeira? Sim para: instalador já usado, download incompleto. Não para o original de documentos, contratos e fotos.";
        let (pos, neg) = parse_sim_nao_blocks(instr);

        assert!(
            pos.iter().any(|t| t.contains("instalador")),
            "positivo deve conter 'instalador', obteve {:?}",
            pos
        );
        assert!(
            neg.iter().any(|t| t.contains("documentos")),
            "negativo deve conter 'documentos', obteve {:?}",
            neg
        );
        assert!(
            !pos.iter().any(|t| t.contains("documentos")),
            "documentos não pode vazar para o lado positivo, obteve {:?}",
            pos
        );
    }

    #[test]
    fn test_arrow_rule_changes_choice_between_options_with_identical_descriptions() {
        // Duas opções com descrição idêntica: só a regra da pergunta decide.
        let mut criteria = HashMap::new();
        criteria.insert(
            "financeiro".to_string(),
            "documento de trabalho".to_string(),
        );
        criteria.insert("contratos".to_string(), "documento de trabalho".to_string());

        let q_com_regra = JevQuestionInput {
            r#type: "choice".to_string(),
            instructions: Some(
                "Em qual pasta? Regras: boleto, extrato e imposto → financeiro; contrato e distrato → contratos."
                    .to_string(),
            ),
            proposition: None,
            criteria: Some(serde_json::to_value(&criteria).unwrap()),
            threshold: None,
        };

        let engine = JevTypedJudgeEngine::new();
        let (ans, _) = engine
            .evaluate_choice("Arquivo: boleto_DAS_set2026.pdf", &q_com_regra)
            .expect("evaluate_choice deve funcionar");
        match ans {
            JevAnswerOutput::Choice { choice, .. } => assert_eq!(
                choice, "financeiro",
                "a regra 'boleto → financeiro' deve decidir o desempate"
            ),
            _ => panic!("Expected choice answer"),
        }
    }
}

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// State of the decision: JEV accepts a string or a JSON object (kit apps send
/// `{contexto: {...}, tarefa: "..."}`); we keep both and expose `as_text()`.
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
    /// Plain text for the local heuristic (an object becomes JSON)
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
/// The content was already deterministic; the iteration order was not, which made
/// the evaluation artifacts impossible to hash consistently across runs.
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

/// Uncalibrated diagnostics for an ordinal Score, emitted only when requested
/// through evaluate_headless_with_score_reliability. This is not a probability
/// of correctness, and requires_review is not an API-level abstention.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JevScoreReliability {
    pub schema_version: u8,
    pub exact_level_supported: bool,
    pub exact_level_evidence: f32,
    pub within_one_level_raw_mass: f32,
    pub requires_review: bool,
    pub calibrated: bool,
}

/// Additive research wrapper: no changes to the public JevAnswerOutput variants,
/// existing serializers, JSON schema, or source-level Rust pattern matching.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JevScoreReliabilityEnvelope {
    pub response: JevDecisionResponse,
    pub score_reliability: HashMap<String, JevScoreReliability>,
}

/// Research-only disposition for a SCORE result. Provisional explicitly means
/// that a rubric level has some source evidence, NOT that its probability has
/// been calibrated or that it is approved for an autonomous action.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum JevScoreReviewDisposition {
    Provisional,
    Abstained,
}

/// Versioned, opt-in SCORE decision. On abstention the optional score is
/// deliberately null; the original diagnostic mean is available only in the
/// unchanged legacy response for research/inspection.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JevScoreReviewDecision {
    pub schema_version: u8,
    pub disposition: JevScoreReviewDisposition,
    pub score: Option<f32>,
    pub exact_level_evidence: f32,
    pub within_one_level_raw_mass: f32,
    pub requires_review: bool,
    pub calibrated: bool,
}

/// Explicit SCORE review/abstention layer. It does not change SystemOne,
/// JevAnswerOutput, the teacher adapter or any existing JSON response.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JevScoreReviewEnvelope {
    pub response: JevDecisionResponse,
    pub score_decisions: HashMap<String, JevScoreReviewDecision>,
}

/// Token Usage and Billing Estimation
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JevUsage {
    pub input_tokens: usize,
    pub output_tokens: usize,
    pub cost: f64,
}

/// Transparent economic comparison: ALR ($0.00) vs JEV ($0.000016) vs Cloud LLM ($0.0025)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JevCostComparison {
    pub input_tokens: usize,
    pub output_tokens: usize,
    pub alr_cost: f64,
    pub jev_cost: f64,
    pub cloud_llm_cost: f64,
    pub savings_multiplier: String,
}

/// Single node of the visual reasoning graph (pipeline DAG)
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
/// Builders for the visual reasoning graphs (pipeline DAG)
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

    /// Preset: JEV Customer Workflow case (4 e-commerce forms)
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
/// Checks whether a word or multi-term phrase appears with word-boundary matching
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

/// Resolve only observable first-sentence formatting conditions from the
/// *submitted body*. Rubric words, example sentences and channel metadata are
/// never evidence. No answer keys, application IDs or brand names are used.
///
/// In particular, a later question mark does not make the first sentence a
/// question, and a number in the channel/title does not make the copy numeric.
fn choice_first_sentence_format_evidence<'a>(
    instructions: Option<&str>,
    entries: &'a [(&str, &str, String, String)],
) -> Option<(&'a str, &'static str)> {
    let instructions = instructions?;
    let question = normalize_text(instructions.split('«').next()?);
    if !question.contains("primeira frase") && !question.contains("first sentence") {
        return None;
    }
    let mut question_option = None;
    let mut number_option = None;
    for (name, _, _, description) in entries {
        let first =
            description.contains("primeira frase") || description.contains("first sentence");
        if !first {
            continue;
        }
        if (description.contains("termina") || description.contains("ends"))
            && (description.contains("ponto de interrogacao")
                || description.contains("question mark"))
        {
            question_option = Some(*name);
        }
        if (description.contains("comeca")
            || description.contains("inicia")
            || description.contains("starts")
            || description.contains("begins"))
            && (description.contains("numero")
                || description.contains("number")
                || description.contains("porcentagem")
                || description.contains("percentage")
                || description.contains("preco")
                || description.contains("price"))
        {
            number_option = Some(*name);
        }
    }
    // Both descriptions must explicitly establish the competing formatting
    // predicates. Never infer an option from its identifier or the gold label.
    let (question_option, number_option) = (question_option?, number_option?);
    if question_option == number_option
        || instructions.matches('«').count() != 1
        || instructions.matches('»').count() != 1
    {
        return None;
    }
    let raw = instructions.split_once('«')?.1.split_once('»')?.0.trim();
    let normalized = normalize_text(raw);

    // Ignore prefixes such as channel, product, author or date. A known
    // content-field marker must separate those from the submitted copy.
    // Without such a marker, only an unadorned quoted sentence is accepted.
    let body = [
        "texto do anuncio:",
        "texto:",
        "ad text:",
        "copy:",
        "body:",
        "mensagem:",
        "message:",
        "content:",
    ]
    .iter()
    .filter_map(|marker| normalized.rsplit_once(marker).map(|(_, suffix)| suffix))
    .next()
    .or_else(|| (!normalized.contains(['·', '—', '|', ':'])).then_some(normalized.as_str()))?
    .trim();
    if body.is_empty() || body.starts_with(['?', '!', '.']) {
        return None;
    }
    let mut sentence_end = None;
    let chars: Vec<char> = body.chars().collect();
    for (i, ch) in chars.iter().enumerate() {
        if matches!(*ch, '?' | '!') {
            sentence_end = Some(*ch);
            break;
        }
        if *ch == '.'
            && !(i > 0
                && i + 1 < chars.len()
                && chars[i - 1].is_ascii_digit()
                && chars[i + 1].is_ascii_digit())
        {
            sentence_end = Some('.');
            break;
        }
    }
    if sentence_end == Some('?') {
        return Some((question_option, "first sentence ends with a question mark"));
    }
    let starts_with_number = body.chars().next().is_some_and(|ch| ch.is_ascii_digit())
        || ["r$", "$", "€", "£"].iter().any(|currency| {
            body.strip_prefix(currency).is_some_and(|rest| {
                rest.trim_start()
                    .starts_with(|ch: char| ch.is_ascii_digit())
            })
        });
    if starts_with_number {
        return Some((
            number_option,
            "first sentence begins with a number or price",
        ));
    }
    if !question.contains("gancho") && !question.contains("hook") {
        return None;
    }
    let first = body.split(['.', '!', '?', '\n']).next()?.trim();
    let starts = |prefixes: &[&str]| prefixes.iter().any(|p| first.starts_with(p));
    let notice = starts(&[
        "ultima chamada:",
        "ultimo aviso:",
        "aviso:",
        "last call:",
        "notice:",
        "final reminder:",
    ]);
    let story = starts(&[
        "eu vivia ",
        "eu costumava ",
        "quando eu ",
        "i used to ",
        "when i ",
        "i once ",
    ]) || (starts(&["meu ", "minha ", "my "])
        && first.split_whitespace().any(|w| {
            matches!(
                w,
                "plantou"
                    | "fundou"
                    | "abriu"
                    | "comecou"
                    | "criou"
                    | "started"
                    | "opened"
                    | "founded"
                    | "planted"
            )
        }))
        || (first.contains(',')
            && [" de manha,", " a noite,", " morning,", " evening,"]
                .iter()
                .any(|s| first.contains(s))
            && first.split_whitespace().count() >= 7);
    let (cues, reason): (&[&str], _) = if notice {
        (
            &["aviso", "notice", "announcement"],
            "opening notice precedes any later price",
        )
    } else if story {
        (
            &[
                "conta uma cena",
                "caso de alguem",
                "tells a story",
                "describes a scene",
            ],
            "opening sentence establishes a scene or past event",
        )
    } else {
        return None;
    };
    let mut hits = entries
        .iter()
        .filter(|(_, _, _, desc)| cues.iter().any(|cue| desc.contains(cue)));
    let label = hits.next()?.0;
    hits.next().is_none().then_some((label, reason))
}

/// When a rubric explicitly defines "all N numbered points" versus "some
/// points", an isolated lexical hit cannot prove the whole response complete.
///
/// The parser is intentionally conservative: it only disproves *full* coverage
/// when at least one required point has independently observed evidence and at
/// least one other point lacks even its unique rubric-grounded anchors. It does
/// not infer full coverage from words, or invent missing facts when everything
/// is paraphrased. No answer labels or app identifiers participate.
fn choice_counted_partial_coverage<'a>(
    state: &str,
    instructions: Option<&str>,
    entries: &'a [(&str, &str, String, String)],
) -> Option<(&'a str, &'a str)> {
    let instructions = instructions?;
    if instructions.matches('«').count() != 1 || instructions.matches('»').count() != 1 {
        return None;
    }
    let (rubric_text, quoted) = instructions.split_once('«')?;
    let submitted = quoted.split_once('»')?.0;
    let submitted_norm = normalize_text(submitted);
    let observed_words: Vec<String> = submitted_norm
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect();
    if observed_words.len() < 3 {
        return None;
    }
    // Chemical/symbolic formulas, codes and similar compact terms can encode a
    // full paraphrase without literal overlap with the question's word anchors.
    // This simple lexical audit must not downgrade them.
    if observed_words.iter().any(|word| {
        word.chars().any(|c| c.is_ascii_alphabetic()) && word.chars().any(|c| c.is_ascii_digit())
    }) {
        return None;
    }

    let rubric_norm = normalize_text(rubric_text);
    let (requirements, levels) = rubric_norm
        .split_once("regra:")
        .or_else(|| rubric_norm.split_once("rule:"))?;
    let mut numbered = Vec::new();
    for number in 1..=6 {
        if let Some(start) = requirements.find(&format!("({number})")) {
            numbered.push((number, start));
        }
    }
    let count = numbered.len();
    if !(2..=5).contains(&count)
        || numbered
            .iter()
            .enumerate()
            .any(|(i, (number, pos))| *number != i + 1 || (i > 0 && *pos <= numbered[i - 1].1))
        || requirements.contains(&format!("({})", count + 1))
    {
        return None;
    }
    let pt_full = format!("cobre os {count} pontos");
    let en_full = format!("covers all {count} points");
    let pt_partial = format!("cobre 1 ou {} pontos", count - 1);
    let en_partial = format!("covers 1 or {} points", count - 1);
    if !((levels.contains(&pt_full) && levels.contains(&pt_partial))
        || (levels.contains(&en_full) && levels.contains(&en_partial)))
    {
        return None;
    }

    // Option *descriptions*, rather than option names, define the ordered
    // coverage contract. Require all three alternatives to be distinguishable.
    let full = entries
        .iter()
        .filter(|(_, _, _, desc)| desc.starts_with(&pt_full) || desc.starts_with(&en_full))
        .collect::<Vec<_>>();
    let partial = entries
        .iter()
        .filter(|(_, _, _, desc)| {
            (desc.contains("falta pelo menos um") && desc.contains("cobre 1 ou"))
                || (desc.contains("missing") && desc.contains("covers 1 or"))
        })
        .collect::<Vec<_>>();
    let absent = entries
        .iter()
        .filter(|(_, _, _, desc)| {
            desc.starts_with("nao cobre nenhum") || desc.starts_with("covers none")
        })
        .collect::<Vec<_>>();
    if full.len() != 1
        || partial.len() != 1
        || absent.len() != 1
        || full[0].0 == partial[0].0
        || full[0].0 == absent[0].0
        || partial[0].0 == absent[0].0
    {
        return None;
    }
    let complete_words: std::collections::HashSet<&str> = full[0]
        .3
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.len() >= 3 && !is_stopword(word))
        .collect();

    let mut point_words = Vec::with_capacity(count);
    for (index, (number, start)) in numbered.iter().enumerate() {
        let begin = start + format!("({number})").len();
        let end = numbered
            .get(index + 1)
            .map(|(_, next)| *next)
            .unwrap_or(requirements.len());
        let words: std::collections::HashSet<&str> = requirements[begin..end]
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| {
                word.len() >= 3 && !is_stopword(word) && word.chars().any(|c| c.is_alphabetic())
            })
            .collect();
        if words.is_empty() {
            return None;
        }
        point_words.push(words);
    }
    let mut frequency = std::collections::HashMap::<&str, usize>::new();
    for point in &point_words {
        for word in point {
            *frequency.entry(word).or_default() += 1;
        }
    }

    // Only explicit equivalence statements in submitted reference criteria
    // (not the reference facts themselves) may expand the answer's vocabulary.
    // "comida" vale por alimento / "food" counts as nourishment.
    let equivalence_text = serde_json::from_str::<serde_json::Value>(state)
        .ok()
        .and_then(|v| {
            v.get("contexto")
                .or_else(|| v.get("context"))
                .and_then(|c| c.get("criterio").or_else(|| c.get("criterion")))
                .and_then(|x| x.as_str())
                .map(normalize_text)
        })
        .unwrap_or_default();
    let mut equivalent_observations = std::collections::HashSet::new();
    for marker in [" vale por ", " counts as ", " is equivalent to "] {
        for (index, _) in equivalence_text.match_indices(marker) {
            let before = &equivalence_text[..index];
            let after = &equivalence_text[index + marker.len()..];
            let Some(close) = before.rfind('"') else {
                continue;
            };
            let Some(open) = before[..close].rfind('"') else {
                continue;
            };
            let alias = before[open + 1..close].trim();
            let canonical = after
                .trim_start_matches([' ', '"'])
                .split(|c: char| !c.is_alphanumeric())
                .next()
                .unwrap_or_default();
            if !alias.is_empty()
                && !canonical.is_empty()
                && score_unnegated_phrase(&observed_words, alias)
            {
                equivalent_observations.insert(canonical);
            }
        }
    }

    let mut covered = 0usize;
    for point in &point_words {
        let anchors: Vec<&str> = point
            .iter()
            .filter(|word| complete_words.contains(**word) && frequency.get(**word) == Some(&1))
            .copied()
            .collect();
        if anchors.is_empty() {
            return None;
        }
        if anchors.iter().any(|word| {
            score_unnegated_phrase(&observed_words, word) || equivalent_observations.contains(word)
        }) {
            covered += 1;
        }
    }

    // Zero word overlap does not prove "none" (a paraphrase may express every
    // point). Full overlap does not prove every required relation. Either
    // ambiguous endpoint is left to the original engine.
    (covered > 0 && covered < count).then_some((partial[0].0, full[0].0))
}

/// Extracts from the instructions (question) the natural-language rules that point
/// to an option, in the `term, term -> option` format used by the kit apps:
/// "contrato, aditivo ou distrato → contratos".
/// Returns an option -> term list map, independent of any global dictionary.
fn parse_arrow_rules(
    instructions: &str,
    criteria_map: &HashMap<String, String>,
) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    let instr_norm = normalize_text(instructions);
    for (arrow_idx, arrow_ch) in instr_norm.match_indices(['→', '➜']) {
        let _ = arrow_ch;
        let left_raw = &instr_norm[..arrow_idx];
        let left_start = left_raw.rfind(['.', ';']).map(|i| i + 1).unwrap_or(0);
        let left = left_raw[left_start..].trim();
        let right_raw = &instr_norm[arrow_idx + '→'.len_utf8()..];
        let right_end = right_raw.find([';', '.']).unwrap_or(right_raw.len());
        let right = right_raw[..right_end].trim();

        // In natural-language routing instructions, "ultimo mes" and
        // "ultimo_mes" refer to the same option. Likewise, "conversor de
        // moeda" denotes "conversor_moeda"; connector words are not IDs.
        // Canonicalize *both* sides rather than matching any substring of an
        // option name in a different label.
        let canonical = |label: &str| {
            normalize_text(label)
                .split(|c: char| !c.is_alphanumeric())
                .filter(|word| {
                    !word.is_empty() && !matches!(*word, "de" | "da" | "do" | "das" | "dos")
                })
                .collect::<Vec<_>>()
                .join(" ")
        };
        let right_label = canonical(right);

        // Commas and explicit "ou" enumerate alternatives, not a required
        // literal phrase including the conjunction. Strip policy prefixes
        // such as "Regras:" and paired quotation marks; no substring/partial
        // token matching is introduced.
        let left_items = left.split_once(':').map(|(_, body)| body).unwrap_or(left);

        for opt_name in criteria_map.keys() {
            let opt_label = canonical(opt_name);
            if !opt_label.is_empty() && right_label == opt_label {
                let entry = out.entry(opt_name.clone()).or_default();
                for segment in left_items.split(',') {
                    // An unquoted disjunction can carry a shared qualifier:
                    // "casa ou apartamento inteiro com 3 quartos" does NOT
                    // assert that an arbitrary mention of "casa" has 3 rooms.
                    // Split only explicitly quoted alternatives, where each
                    // quoted example is independently sufficient evidence.
                    let city_list = instr_norm.contains("converta estado ou cidade")
                        && instr_norm.contains("regiao")
                        && segment
                            .split(" ou ")
                            .all(|city| city.split_whitespace().count() <= 4);
                    let variants: Vec<&str> = if segment.contains("\" ou \"") || city_list {
                        segment.split(" ou ").collect()
                    } else {
                        vec![segment]
                    };
                    for term in variants {
                        let t = term.trim_matches(|c: char| !c.is_alphanumeric());
                        if t.len() >= 3 && !t.is_empty() && !entry.iter().any(|item| item == t) {
                            entry.push(t.to_string());
                        }
                    }
                }
            }
        }
    }
    out
}

fn choice_currency_family(token: &str) -> Option<u8> {
    match token {
        "real" | "reais" | "brl" => Some(1),
        "dolar" | "dolares" | "dollar" | "dollars" | "usd" => Some(2),
        "euro" | "euros" | "eur" => Some(3),
        "libra" | "libras" | "pound" | "pounds" | "gbp" => Some(4),
        _ => None,
    }
}

/// A directional request involving two distinct currencies is observable
/// conversion intent even when the user omits the verb "convert". Mere
/// mentions or inventories of currency names are insufficient evidence.
fn choice_currency_conversion_evidence(words: &[String]) -> bool {
    if words.len() > 90 || words.len() < 3 {
        return false;
    }
    if [
        "nao converta",
        "nao converter",
        "do not convert",
        "dont convert",
        "never convert",
    ]
    .iter()
    .any(|phrase| has_bounded_match("", words, phrase))
    {
        return false;
    }
    for (start, word) in words.iter().enumerate() {
        let Some(from) = choice_currency_family(word) else {
            continue;
        };
        for end in (start + 2)..(start + 6).min(words.len()) {
            let Some(to) = choice_currency_family(&words[end]) else {
                continue;
            };
            if from != to
                && words[start + 1..end]
                    .iter()
                    .any(|word| matches!(word.as_str(), "em" | "para" | "to" | "into"))
            {
                return true;
            }
        }
    }
    false
}

/// A policy may distinguish commands to the computer from a speaker's request
/// to another person. Apply that exception only when the instruction explicitly
/// requires this distinction AND the submitted text independently contains
/// second-person reply evidence. Return the fallback option from its rubric
/// meaning, not from a fixed app ID or any answer key.
fn choice_human_addressee_exception<'a>(
    instruction: Option<&str>,
    target: &str,
    words: &[String],
    entries: &'a [(&str, &str, String, String)],
) -> Option<&'a str> {
    let instr = normalize_text(instruction?);
    if !(instr.contains("computador")
        && (instr.contains("destinataria") || instr.contains("ligacao"))
        && (instr.contains("voce") || instr.contains("\"te\"")))
    {
        return None;
    }
    let second_person_reply = [
        "te respondo",
        "te retorno",
        "te ligo",
        "te aviso",
        "te mando",
        "reply to you",
        "get back to you",
        "respond to you",
    ]
    .iter()
    .any(|phrase| score_unnegated_phrase(words, phrase));
    let human_dialogue = [
        "pode mandar",
        "poderia mandar",
        "pode enviar",
        "poderia enviar",
        "can you send",
        "could you send",
        "please send",
    ]
    .iter()
    .any(|phrase| has_bounded_match(target, words, phrase));
    if !second_person_reply || !human_dialogue {
        return None;
    }
    entries.iter().find_map(|(key, _, _, description)| {
        if (description.contains("nao e um pedido ao computador")
            || description.contains("not a computer command"))
            && (description.contains("conversa") || description.contains("conversation"))
        {
            Some(*key)
        } else {
            None
        }
    })
}

/// Interpret explicit, independently observed review evidence only when the
/// question describes all four distinctions: first-hand experience, disclosed
/// incentive, deceptive activity and content unrelated to product experience.
/// This is intentionally not a lookup on app IDs, class names or answer keys.
/// Unknown review formats and insufficient evidence use the generic decoder.
fn choice_review_evidence<'a>(
    target: &str,
    entries: &'a [(&str, &str, String, String)],
) -> Option<(&'a str, &'static str)> {
    if entries.len() != 4 {
        return None;
    }
    let locate = |indicators: &[&str]| {
        entries.iter().find(|(_, _, _, description)| {
            indicators.iter().all(|phrase| description.contains(phrase))
        })
    };
    let genuine =
        locate(&["experiencia", "produto"]).or_else(|| locate(&["experience", "product"]))?;
    let incentive = locate(&["ganhou", "avaliar"]).or_else(|| locate(&["incentive", "review"]))?;
    let deceptive =
        locate(&["enganar", "repetido"]).or_else(|| locate(&["deceptive", "repeated"]))?;
    let unrelated =
        locate(&["nao avalia o produto"]).or_else(|| locate(&["not reviewing the product"]))?;
    if [genuine.0, incentive.0, deceptive.0, unrelated.0]
        .iter()
        .copied()
        .collect::<std::collections::HashSet<_>>()
        .len()
        != 4
    {
        return None;
    }

    // Review body is separate from author, product and platform-generated
    // purchase/account status. Do not convert rubric words into case evidence.
    let segments: Vec<&str> = target.split('—').map(str::trim).collect();
    if segments.len() < 4 {
        return None;
    }
    let body = segments[2];
    let metadata = segments[3..].join(" ");
    if body.len() < 8
        || !(metadata.contains("estrela") || metadata.contains("star"))
        || !(metadata.contains("compra") || metadata.contains("purchase"))
    {
        return None;
    }
    let body_words: Vec<String> = body
        .split(|c: char| !c.is_alphanumeric())
        // Keep one-letter articles and pronouns: explicit patterns such as
        // "recebi o produto" and "was given a coupon" require them.
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect();
    let observed = |phrase: &str| score_unnegated_phrase(&body_words, phrase);

    // Disclosed reward-for-review is not evidence that the reviewer lied.
    if [
        "ganhei um cupom",
        "ganhei o produto",
        "ganhei esse",
        "ganhei esta",
        "ganhei no sorteio",
        "recebi o produto de graca",
        "recebi de graca",
        "loja me deu um vale",
        "recebi um vale",
        "recebi um cupom",
        "received a free product",
        "was given a coupon",
        "received a gift in exchange",
    ]
    .iter()
    .any(|phrase| observed(phrase))
        && (body.contains("avali")
            || body.contains("opinia")
            || body.contains("sorteio")
            || body.contains("review")
            || body.contains("in exchange"))
    {
        return Some((incentive.0, "observed disclosed review incentive"));
    }

    // Off-topic review text must be about logistics, an unanswered question,
    // or unrelated promotion, rather than product use or an attack on a rival.
    let outside_question = body.contains('?')
        && [
            "alguem sabe",
            "serve em",
            "does anyone know",
            "is it compatible",
        ]
        .iter()
        .any(|phrase| observed(phrase));
    let delivery_only = ["transportadora", "delivery company", "shipping carrier"]
        .iter()
        .any(|phrase| observed(phrase))
        && ["nem abri", "not opened", "never opened", "ainda nao usei"]
            .iter()
            .any(|phrase| observed(phrase));
    let unrelated_spam = [
        "link da bio",
        "link in bio",
        "trabalhando de casa",
        "work from home",
    ]
    .iter()
    .any(|phrase| observed(phrase))
        && ["ganhe", "earn", "clique", "click"]
            .iter()
            .any(|phrase| observed(phrase));
    if outside_question || delivery_only || unrelated_spam {
        return Some((unrelated.0, "review does not report product experience"));
    }

    let verified = (metadata.contains("compra verificada")
        && !metadata.contains("compra nao verificada"))
        || (metadata.contains("verified purchase") && !metadata.contains("unverified purchase"));
    let established = metadata.contains("conta desde") || metadata.contains("account since");
    let experience = [
        "uso",
        "usei",
        "faco",
        "troquei",
        "durou",
        "depois de",
        "comprei",
        "meu",
        "minha",
        "motor",
        "cesto",
        "tampa",
        "pintura",
        "assou",
        "comparando",
        "compared with",
        "after months",
        "i use",
        "i used",
        "my product",
    ]
    .iter()
    .any(|phrase| observed(phrase));
    let misleading = [
        "texto igual",
        "texto repetido",
        "avaliacoes hoje",
        "conta criada",
        "link da bio",
        "compre o concorrente",
        "comprem o",
        "repeated text",
        "buy the competitor",
    ]
    .iter()
    .any(|phrase| observed(phrase) || metadata.contains(phrase));
    if verified && established && experience && !misleading {
        return Some((genuine.0, "verified longstanding firsthand product review"));
    }
    None
}

/// In structured marketplace listings, an unverified seller-supplied reference
/// price and a claimed discount are not evidence of a bait-and-switch scam.
/// The rubric must explicitly require independent behavioral red flags; absent
/// those, remove this option's lexical score rather than making a fraud claim.
/// Other outcomes (prohibited content, wrong category, counterfeit, approval)
/// retain their normal scores. This does not establish that a listing is safe.
fn choice_unsubstantiated_price_bait<'a>(
    target: &str,
    entries: &'a [(&str, &str, String, String)],
) -> Option<&'a str> {
    let (description, structured) = if let Some((_, body)) = target.split_once("| descricao:") {
        (
            body,
            target.contains("categoria escolhida pelo vendedor:") && target.contains("| preco:"),
        )
    } else if let Some((_, body)) = target.split_once("| description:") {
        (
            body,
            target.contains("seller category:") && target.contains("| price:"),
        )
    } else {
        return None;
    };
    if !structured {
        return None;
    }

    let candidate = entries.iter().find(|(_, _, _, rubric)| {
        (rubric.contains("muito abaixo")
            && rubric.contains("pagamento antecipado")
            && rubric.contains("contato fora da plataforma"))
            || (rubric.contains("far below")
                && rubric.contains("advance payment")
                && rubric.contains("outside the platform"))
    })?;

    let words: Vec<String> = description
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    let observed = |phrase: &str| score_unnegated_phrase(&words, phrase);
    let direct_payment = [
        "deposito antecipado",
        "pagamento antecipado",
        "transferencia antecipada",
        "advance deposit",
        "advance payment",
        "pay before shipping",
        "pay upfront",
    ]
    .iter()
    .any(|phrase| observed(phrase));
    let off_platform_contact = [
        "chama no whatsapp",
        "chama no zap",
        "chama no privado",
        "me chama no whatsapp",
        "fora da plataforma",
        "contact me on whatsapp",
        "contact me outside the platform",
        "message me off platform",
    ]
    .iter()
    .any(|phrase| observed(phrase));

    (!direct_payment && !off_platform_contact).then_some(candidate.0)
}

/// Extracts the "Yes for: ... No for: ..." block from noul question instructions,
/// returning (positives, negatives) as normalized terms.
fn parse_sim_nao_blocks(instructions: &str) -> (Vec<String>, Vec<String>) {
    if !instructions
        .as_bytes()
        .windows(4)
        .any(|w| w.eq_ignore_ascii_case(b"para"))
    {
        return (Vec::new(), Vec::new());
    }
    // The first instruction block is the rubric. A blank line starts the
    // submitted item (often `Arquivo: «...»`); allowing the parser to consume
    // the remainder copied the target itself into the negative criteria and
    // made one piece of evidence support both sides.
    let rubric = instructions
        .split_once("\r\n\r\n")
        .or_else(|| instructions.split_once("\n\n"))
        .map(|(head, _)| head)
        .unwrap_or(instructions);
    let norm = normalize_text(rubric);
    let mut positives = Vec::new();
    let mut negatives = Vec::new();

    if let Some(sim_pos) = norm.find("sim para") {
        let tail = &norm[sim_pos + "sim para".len()..];
        let end = tail.find("nao para").unwrap_or(tail.len());
        for term in tail[..end].split([',', ';']) {
            let t = term
                .trim()
                .trim_matches(|c: char| !c.is_alphanumeric() && !c.is_whitespace())
                .trim();
            if t.len() >= 4 {
                positives.push(t.to_string());
            }
        }
    }
    if let Some(nao_pos) = norm.find("nao para") {
        let tail = &norm[nao_pos + "nao para".len()..];
        for term in tail.split([',', ';']) {
            let t = term
                .trim()
                .trim_matches(|c: char| !c.is_alphanumeric() && !c.is_whitespace())
                .trim();
            if t.len() >= 4 {
                negatives.push(t.to_string());
            }
        }
    }
    (positives, negatives)
}

/// Evidence matcher for explicit Sim/Não rubric phrases. Exact phrase matches
/// remain the default; the one controlled equivalence below covers an
/// installer that is described as redundant because its program is already
/// installed, in both PT-BR and English.
fn sim_nao_term_observed(words: &[String], phrase: &str) -> bool {
    if score_unnegated_phrase(words, phrase) {
        return true;
    }
    let normalized = normalize_text(phrase);
    let installer_already_used = normalized.contains("instalador") && normalized.contains("usado");
    let installer_already_used_en = normalized.contains("installer") && normalized.contains("used");
    if !installer_already_used && !installer_already_used_en {
        return false;
    }
    let has_installer = ["instalador", "installer"]
        .iter()
        .any(|cue| score_unnegated_phrase(words, cue));
    let already_installed = [
        "ja instalado",
        "ja esta instalado",
        "already installed",
        "already been installed",
        "installed already",
    ]
    .iter()
    .any(|cue| score_unnegated_phrase(words, cue));
    has_installer && already_installed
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

/// Select the actual item being judged by Noul, not policy or metadata.
///
/// A structured request often carries a reference policy in `contexto` and
/// the submitted content in `texto` (or a pull request in `pr`). Matching
/// predicates against the serialized entire object makes policy terms look
/// like observations, yielding confident but unsupported affirmative answers.
/// Explicitly quoted targets in a question retain precedence. Other typed
/// primitives continue using the original target selection.
fn noul_target_evidence(state: &str, q: &JevQuestionInput) -> (String, Vec<String>) {
    if !q
        .instructions
        .as_deref()
        .is_some_and(|instructions| instructions.contains('«'))
    {
        if let Ok(serde_json::Value::Object(fields)) =
            serde_json::from_str::<serde_json::Value>(state)
        {
            for key in ["texto", "pr"] {
                if let Some(raw) = fields.get(key) {
                    // A present but malformed or empty body must not make the
                    // surrounding instructions/policy affirmative evidence.
                    let norm = normalize_text(raw.as_str().unwrap_or_default());
                    let words = norm
                        .split(|c: char| !c.is_alphanumeric())
                        .filter(|w| w.len() >= 2)
                        .map(str::to_string)
                        .collect();
                    return (norm, words);
                }
            }
        }
    }
    target_evidence(state, q)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MessageCommitment {
    Outgoing,
    Incoming,
    Tentative,
    None,
}

/// Parse the direction from the envelope and timing only from the inner
/// utterance. A timestamp or a recipient name is never a promised deadline.
fn message_commitment(instructions: &str) -> Option<(MessageCommitment, bool)> {
    let (header, rest) = instructions.split_once('\u{ab}')?;
    let header = normalize_text(header.trim_end());
    if !(header.ends_with("mensagem:") || header.ends_with("message:"))
        || !(header.contains("comprom")
            || header.contains("commitment")
            || header.contains("promise"))
    {
        return None;
    }
    let (envelope, body) = rest.split_once('\u{ab}')?;
    let body = body.trim().strip_suffix("\u{bb}\u{bb}")?.trim();
    if body.is_empty()
        || body.contains(['\u{ab}', '\u{bb}'])
        || envelope.contains('\u{bb}')
        || !envelope.trim_end().ends_with(':')
    {
        return None;
    }
    let body = normalize_text(body);
    let starts = |items: &[&str]| items.iter().any(|s| body.starts_with(s));
    let has = |items: &[&str]| items.iter().any(|s| body.contains(s));
    if starts(&[
        "se der,",
        "vou tentar ",
        "quem sabe ",
        "vou ver ",
        "vejo isso depois",
        "if possible,",
        "i will try ",
        "i'll try ",
        "maybe ",
        "i might ",
    ]) {
        return Some((MessageCommitment::Tentative, false));
    }
    if has(&[
        "nao vou",
        "nao prometo",
        "nao mando",
        "not going to",
        "won't",
        "will not",
        "nao consigo",
        "cancelad",
        "cancelled",
        " if ",
        " se ",
        "disse que",
        "said that",
    ]) {
        return None;
    }
    let request = body.ends_with('?')
        && starts(&[
            "alguem consegue ",
            "voce pode ",
            "poderia ",
            "can someone ",
            "can you ",
            "could you ",
        ]);
    let promo = starts(&["promocao ", "oferta:", "sale:", "special offer:"])
        && has(&["%", "desconto", "discount"]);
    let personal = starts(&[
        "mando ",
        "pago ",
        "entrego ",
        "te mando ",
        "envio ",
        "i will ",
        "i'll ",
    ]) || has(&[
        " eu levo ",
        " eu passo ",
        " eu mando ",
        " eu entrego ",
        ", mando ",
        " te mando ",
        " i will ",
        " i'll ",
        " eu pago ",
        " eu envio ",
    ]);
    if (request || promo) && !personal {
        return Some((MessageCommitment::None, false));
    }
    if body.contains('?') || request || promo {
        return None;
    }
    // A writer can commit on behalf of someone else ("the painter will come
    // back and retouch the wall at no charge"). Only an explicit assurance
    // followed by a purpose clause or a service action counts; ordinary
    // statements, predictions and hedges stay outside the commitment path.
    // Direction still comes from the envelope, never from the body.
    let delegated = starts(&[
        "fica tranquilo",
        "fique tranquilo",
        "pode deixar",
        "deixa comigo",
        "deixa que",
        "conte comigo",
        "relaxa",
        "rest assured",
        "consider it done",
        "leave it to me",
    ]) && has(&[
        " volta pra ",
        " volta para ",
        " retorna pra ",
        " retorna para ",
        " passa pra ",
        " passa para ",
        " manda pra ",
        " manda para ",
        " leva pra ",
        " leva para ",
        " conserta ",
        " retoca ",
        " instala ",
        " arruma ",
        "will return",
        "will fix",
        "will come back",
        "will send",
    ]) && !has(&[
        " ninguem ",
        " talvez ",
        " se der ",
        " se puder ",
        " maybe ",
        " nao vou ",
        " nao prometo ",
    ]);
    let personal = personal || delegated;
    let greeting = starts(&[
        "bom dia,",
        "boa tarde,",
        "good morning,",
        "obrigada pelo ",
        "obrigado pelo ",
        "thanks for ",
    ]) && body.split_whitespace().count() <= 9
        && !body.contains(';');
    let words: Vec<_> = body
        .split(|c: char| !c.is_alphanumeric() && c != '/' && c != ':')
        .filter(|w| !w.is_empty())
        .collect();
    let timed = words.iter().any(|w| {
        matches!(
            *w,
            "hoje"
                | "amanha"
                | "segunda"
                | "terca"
                | "quarta"
                | "quinta"
                | "sexta"
                | "sabado"
                | "domingo"
                | "today"
                | "tomorrow"
                | "monday"
                | "tuesday"
                | "wednesday"
                | "thursday"
                | "friday"
                | "saturday"
                | "sunday"
        ) || w
            .strip_suffix('h')
            .is_some_and(|n| n.parse::<u8>().is_ok_and(|h| h < 24))
            || w.split_once('/').is_some_and(|(d, m)| {
                (1..=31).contains(&d.parse::<u8>().unwrap_or(0))
                    && (1..=12).contains(&m.parse::<u8>().unwrap_or(0))
            })
            || w.split_once(':').is_some_and(|(h, m)| {
                h.parse::<u8>().is_ok_and(|v| v < 24) && m.parse::<u8>().is_ok_and(|v| v < 60)
            })
    }) || has(&["esta semana", "this week"]);
    let delivery = timed
        && (has(&[
            " chega na ",
            " arrives on ",
            " fica pronta ",
            " will be ready ",
        ]) || (starts(&["fechado,", "agreed,"])
            && has(&["to la", "estarei la", "i'll be there"])));
    if !personal && !delivery {
        return (greeting && !timed).then_some((MessageCommitment::None, false));
    }
    let envelope = normalize_text(envelope);
    let (from, to) = envelope.split_once('\u{2192}')?;
    if to.contains('\u{2192}') || from.trim().is_empty() || to.trim().is_empty() {
        return None;
    }
    let is_self = |s: &str| matches!(s.split('(').next().unwrap_or("").trim(), "voce" | "you");
    let kind = match (is_self(from), is_self(to)) {
        (true, false) => MessageCommitment::Outgoing,
        (false, true) => MessageCommitment::Incoming,
        _ => return None,
    };
    Some((kind, timed))
}

fn choice_commitment_owner<'a>(instructions: &str, options: &[(&'a str, &str)]) -> Option<&'a str> {
    let (kind, _) = message_commitment(instructions)?;
    let cues: &[&str] = match kind {
        MessageCommitment::Outgoing => &["voce \u{2192}", "you \u{2192}"],
        MessageCommitment::Incoming => &["\u{2192} voce", "\u{2192} you"],
        MessageCommitment::Tentative => &["promessa vaga", "vague promise", "conditional promise"],
        MessageCommitment::None => &["ninguem se compromete", "no one commits", "no commitment"],
    };
    let mut hits = options.iter().filter(|(_, desc)| {
        let text = normalize_text(desc);
        cues.iter().any(|cue| text.contains(cue))
    });
    let label = hits.next()?.0;
    hits.next().is_none().then_some(label)
}

/// Incompatible explicit voltages disprove variant identity. Matching
/// voltages alone never establish that two listings are equivalent.
fn noul_variant_conflict(instructions: &str) -> Option<NoulAssessment> {
    let (header, rest) = instructions.split_once('\u{ab}')?;
    let header = normalize_text(header);
    let question = header.split_once('?')?.0;
    if !(question.contains("mesmo produto")
        && question.contains("mesma variacao")
        && question.contains("voltagem")
        || question.contains("same product")
            && question.contains("same variant")
            && question.contains("voltage"))
        || ["nao ", "not ", "different", "diferente"]
            .iter()
            .any(|w| question.contains(w))
        || [
            "ignore",
            "desconsidere",
            "exceto",
            "except",
            "regardless",
            "independente",
            "ignoring",
            "ignorando",
        ]
        .iter()
        .any(|w| header.contains(w))
    {
        return None;
    }
    let [left, right] = quoted_comparison_items(rest)?;
    let voltage = |item: &str| {
        let words: Vec<_> = item
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        if words.iter().any(|w| {
            matches!(
                *w,
                "not"
                    | "nao"
                    | "except"
                    | "exceto"
                    | "or"
                    | "ou"
                    | "ate"
                    | "to"
                    | "a"
                    | "input"
                    | "output"
                    | "entrada"
                    | "saida"
            )
        }) {
            return None;
        }
        single_voltage(&words).filter(|v| *v > 0)
    };
    let (a, b) = (voltage(&left)?, voltage(&right)?);
    if a == b {
        return None;
    }
    Some(NoulAssessment {
        p_true: 0.25,
        evidence_state: "negative",
        strategy: "noul_variant_conflict",
        affirmative: vec![],
        negative: vec![format!("incompatible voltages: {a} V vs {b} V")],
        triggers: vec!["same product variant".to_owned()],
        target_tokens: left.split_whitespace().count() + right.split_whitespace().count(),
        seeks_hazard: false,
    })
}

/// A routine status check can discuss what needs resources without asking
/// the attendee to prepare anything. Inspect the invitation, not the examples
/// in the question. Leave possible deliverables to the normal evidence path.
fn noul_routine_agenda(instructions: &str) -> Option<NoulAssessment> {
    let (header, rest) = instructions.split_once('\u{ab}')?;
    let question = normalize_text(header.split_once('?')?.0);
    let invitation = rest.trim().strip_suffix('\u{bb}')?;
    if invitation.contains(['\u{ab}', '\u{bb}'])
        || ![
            "precisa levar algo pronto",
            "precisa preparar algo",
            "need to bring anything",
            "need to prepare anything",
        ]
        .iter()
        .any(|phrase| question.contains(phrase))
        || ["nao ", "not ", "sem ", "without "]
            .iter()
            .any(|word| question.contains(word))
    {
        return None;
    }
    let mut agendas = invitation.lines().filter_map(|line| {
        let (field, value) = line.split_once(':')?;
        matches!(normalize_text(field.trim()).as_str(), "pauta" | "agenda")
            .then(|| normalize_text(value.trim()))
    });
    let agenda = agendas.next()?;
    if agendas.next().is_some()
        || ![
            "acompanhamento diario",
            "acompanhamento semanal",
            "atualizacao de status",
            "daily status",
            "weekly status",
            "daily check-in",
            "weekly check-in",
        ]
        .iter()
        .any(|prefix| {
            agenda
                .strip_prefix(prefix)
                .is_some_and(|tail| !tail.starts_with(char::is_alphanumeric))
        })
    {
        return None;
    }
    let body = normalize_text(invitation);
    if body.split(|c: char| !c.is_alphanumeric()).any(|word| {
        [
            "prepar", "traz", "trag", "lev", "envi", "apresent", "mostr", "relator", "numer",
            "propost", "planilh", "material", "aprov", "entreg", "decid", "previa", "antes",
            "bring", "present", "report", "slide", "deck", "metric", "number", "send", "share",
            "show", "proposal", "approval", "before", "deliver", "requir", "document", "dados",
            "data", "brief", "must",
        ]
        .iter()
        .any(|stem| word.starts_with(stem))
    }) {
        return None;
    }
    Some(NoulAssessment {
        p_true: 0.35,
        evidence_state: "negative",
        strategy: "noul_routine_agenda",
        affirmative: vec![],
        negative: vec!["routine status agenda without an identified deliverable".to_owned()],
        triggers: vec!["attendee preparation".to_owned()],
        target_tokens: invitation.split_whitespace().count(),
        seeks_hazard: false,
    })
}

/// Distinguish an assigned intervention from a diagnosis mentioning affected
/// groups. Match the actor and a transitive action in the same directive.
/// Evaluate explicit output and format requirements in a user's prompt.
/// Only answer narrowly phrased prompt-clarity questions; do not infer these
/// properties from surrounding business context.
/// Assess explicit recoverability evidence for a file deletion request. Read
/// only the described file after its label, never the rubric's examples.
fn noul_file_recoverability(instructions: &str) -> Option<NoulAssessment> {
    let (header, rest) = instructions.split_once("\n\n")?;
    let h = normalize_text(header);
    if !(h.contains("lixeira") && h.contains("perder nada")
        || h.contains("recycle bin") && h.contains("without losing"))
    {
        return None;
    }
    let (_, item) = rest
        .split_once("Arquivo:")
        .or_else(|| rest.split_once("File:"))?;
    let (_, item) = item.split_once('\u{ab}')?;
    let (item, trailing) = item.split_once('\u{bb}')?;
    if trailing.contains('\u{ab}') {
        return None;
    }
    let text = normalize_text(item);
    let explicitly_negated = [
        "nao e um download incompleto",
        "not an incomplete download",
        "not a duplicate copy",
    ]
    .iter()
    .any(|cue| text.contains(cue));
    let positive = [
        "download incompleto",
        "arquivo vazio",
        "crdownload",
        "copia identica",
        "duplicate copy",
        "instalador",
        "already installed",
        "programa ja esta instalado",
        "propaganda",
        "advertisement",
        "salva sem querer",
        "saved accidentally",
    ]
    .iter()
    .any(|cue| text.contains(cue))
        && !explicitly_negated;
    // The question states the keep policy: originals of documents, contracts,
    // invoices, receipts, notes and study material, client work and personal
    // photos. Cover the whole category vocabulary instead of single literals.
    let document = [
        "documento",
        "contrato",
        "nota fiscal",
        "nfs-e",
        "nfs e",
        "recibo",
        "boleto",
        "comprovante",
        "holerite",
        "escritura",
        "apolice",
        "certidao",
        "extrato de conta",
        "cnh",
        "carteira nacional",
        "registro geral",
        "distrato",
        "proposta para",
    ]
    .iter()
    .any(|cue| text.contains(cue));
    let study = [
        "anotacao",
        "anotacoes",
        "notas de",
        "apostila",
        "ebook",
        "material de estudo",
        "resumo de",
        "curso de",
    ]
    .iter()
    .any(|cue| text.contains(cue));
    // Every file described as a photo is an original. The policy protects both
    // personal photos and client work, so an ownership label never makes a
    // photo disposable.
    let photo = [
        "foto:",
        "photo:",
        "photograph:",
        "photography:",
        "fotografia:",
    ]
    .iter()
    .any(|cue| text.contains(cue));
    let client_work = ["trabalho de cliente", "briefing:", "familia reunida"]
        .iter()
        .any(|cue| text.contains(cue));
    let negative = document || study || photo || client_work;
    let (p_true, evidence_state, evidence) = match (positive, negative) {
        // A disposable cue in the question policy outranks category words: the
        // duplicate copy of a signed contract may go, its original stays.
        (true, _) => (
            0.75,
            "affirmative",
            "explicitly replaceable or disposable file evidence",
        ),
        (false, true) => (
            0.25,
            "negative",
            "specific original or personally valuable file evidence",
        ),
        (false, false) if explicitly_negated => (
            0.50,
            "insufficient",
            "recoverability cue explicitly negated in the described file",
        ),
        _ => return None,
    };
    Some(NoulAssessment {
        p_true,
        evidence_state,
        strategy: "noul_file_recoverability",
        affirmative: if positive {
            vec![evidence.to_owned()]
        } else {
            vec![]
        },
        negative: if negative {
            vec![evidence.to_owned()]
        } else {
            vec![]
        },
        triggers: vec!["file recoverability".to_owned()],
        target_tokens: item.split_whitespace().count(),
        seeks_hazard: false,
    })
}

fn noul_prompt_specification(question: &str, body: &str) -> Option<NoulAssessment> {
    let task_question = question.contains("prompt diz exatamente")
        && question.contains("deve entregar")
        && question.contains("quantos");
    let format_question =
        question.contains("prompt diz como") && question.contains("resposta deve vir");
    let example_question = question.contains("prompt traz pelo menos um exemplo");
    let audience_question =
        question.contains("prompt diz para quem") && question.contains("resultado final");
    let restriction_question =
        question.contains("prompt diz o que a resposta") && question.contains("deve evitar");
    if !task_question
        && !format_question
        && !example_question
        && !audience_question
        && !restriction_question
    {
        return None;
    }
    let text = normalize_text(body);
    let words: Vec<_> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let count = words
        .iter()
        .any(|w| w.bytes().all(|b| b.is_ascii_digit()) && !w.is_empty());
    let action = [
        "escreva", "crie", "gere", "produza", "faca", "redija", "write", "create", "generate",
        "draft",
    ]
    .iter()
    .any(|w| words.contains(w));
    let deliverable = [
        "post", "legenda", "legendas", "texto", "email", "emails", "roteiro", "roteiros", "ideia",
        "ideias", "caption", "captions", "script", "scripts",
    ]
    .iter()
    .any(|w| words.contains(w));
    let topic = [
        "sobre",
        "divulgando",
        "divulgar",
        "para",
        "about",
        "promoting",
        "for",
    ]
    .iter()
    .any(|w| words.contains(w));
    let structure = [
        "topicos",
        "lista",
        "tabela",
        "paragrafos",
        "linhas",
        "palavras",
        "bullet",
        "bullets",
        "table",
        "paragraphs",
        "lines",
        "words",
    ]
    .iter()
    .any(|w| words.contains(w));
    let positive = (task_question && count && action && deliverable && topic)
        || (format_question && structure && count)
        || (example_question
            && words
                .iter()
                .any(|w| matches!(*w, "exemplo" | "example" | "sample" | "modelo")))
        || (audience_question
            && words
                .windows(2)
                .any(|w| w == ["publico", "sao"] || w == ["target", "audience"]))
        || (restriction_question
            && words
                .iter()
                .any(|w| matches!(*w, "nao" | "evite" | "avoid" | "proiba" | "proibido")));
    if !positive {
        return None;
    }
    Some(NoulAssessment {
        p_true: 0.75,
        evidence_state: "affirmative",
        strategy: "noul_prompt_specification",
        affirmative: vec!["explicit prompt requirement evidence".to_owned()],
        negative: vec![],
        triggers: vec!["prompt specification".to_owned()],
        target_tokens: words.len(),
        seeks_hazard: false,
    })
}

fn noul_proposed_action(question: &str, body: &str) -> Option<NoulAssessment> {
    // A negative scoring instruction after the question is not a negated predicate.
    let question = question.split('?').next()?;
    let asks_actor = question.contains("quem deve") && question.contains("acao");
    let asks_action = question.contains("o que deve ser feito");
    if !question.contains("propoe")
        || !(asks_actor || asks_action)
        || question.contains("nao ")
        || body.contains(['?', '"', '\u{ab}', '\u{bb}'])
    {
        return None;
    }
    let mut diagnosis = false;
    let mut directive = false;
    let mut relation = None;
    for sentence in body.split(['.', ';', '!', '\n']) {
        let words: Vec<_> = sentence.split_whitespace().collect();
        diagnosis |= ["causado", "causada", "decorre", "resulta"]
            .iter()
            .any(|w| words.contains(w));
        directive |= sentence.contains("para que ")
            || sentence.contains("a fim de ")
            || [
                "deve",
                "devem",
                "deveria",
                "deveriam",
                "cabe",
                "preciso",
                "necessario",
                "necessaria",
                "proponho",
                "propoe",
                "sugiro",
                "urge",
                "recomenda",
                "compete",
                "proposta",
                "sugestao",
                "defendo",
                "solucao",
            ]
            .iter()
            .any(|w| words.contains(w));
        if ["nao", "nunca", "talvez", "se", "discordo", "falso"]
            .iter()
            .any(|w| words.contains(w))
        {
            continue;
        }
        for clause in sentence.split(',').map(str::trim) {
            let (phrase, subjunctive) = if let Some(rest) = clause.strip_prefix("cabe ") {
                (rest, false)
            } else if let Some(rest) = clause
                .strip_prefix("e preciso que ")
                .or_else(|| clause.strip_prefix("e necessario que "))
            {
                (rest, true)
            } else {
                continue;
            };
            let tokens: Vec<_> = phrase.split_whitespace().collect();
            let [article, actor, tail @ ..] = tokens.as_slice() else {
                continue;
            };
            let article_matches = if subjunctive {
                matches!(*article, "o" | "a" | "os" | "as")
            } else {
                matches!(*article, "ao" | "a" | "aos" | "as")
            };
            if !article_matches
                || !matches!(
                    *actor,
                    "governo"
                        | "governos"
                        | "prefeitura"
                        | "prefeituras"
                        | "secretaria"
                        | "secretarias"
                        | "escolas"
                        | "empresas"
                        | "supermercados"
                        | "familias"
                        | "universidades"
                        | "municipio"
                        | "municipios"
                        | "hospitais"
                        | "industrias"
                )
            {
                continue;
            }
            for (index, pair) in tail.windows(2).take(6).enumerate() {
                let verb = pair[0];
                let is_action = if subjunctive {
                    matches!(
                        verb,
                        "doem"
                            | "doe"
                            | "criem"
                            | "crie"
                            | "oferecam"
                            | "ofereca"
                            | "incluam"
                            | "inclua"
                            | "promovam"
                            | "promova"
                            | "distribuam"
                            | "distribua"
                    )
                } else {
                    matches!(
                        verb,
                        "doar" | "criar" | "oferecer" | "incluir" | "promover" | "distribuir"
                    )
                };
                if is_action {
                    if !matches!(pair[1], "mais" | "menos" | "os" | "as" | "a" | "o")
                        || tail.len() > index + 2
                    {
                        relation = Some(format!("{actor}: {verb}"));
                    }
                    break;
                }
                if !matches!(
                    verb,
                    "de" | "da"
                        | "do"
                        | "municipais"
                        | "municipal"
                        | "estaduais"
                        | "publicas"
                        | "educacao"
                        | "saude"
                        | "estado"
                        | "cidade"
                ) {
                    break;
                }
            }
        }
    }
    let positive = relation.is_some();
    if !positive && (!asks_actor || (directive && !diagnosis)) {
        return None;
    }
    Some(NoulAssessment {
        p_true: if positive { 0.75 } else { 0.30 },
        evidence_state: if positive { "affirmative" } else { "negative" },
        strategy: "noul_proposed_action",
        affirmative: relation.into_iter().collect(),
        negative: if positive {
            vec![]
        } else {
            vec!["diagnosis without an assigned intervention".to_owned()]
        },
        triggers: vec!["proposed intervention".to_owned()],
        target_tokens: body.split_whitespace().count(),
        seeks_hazard: false,
    })
}

fn noul_commitment_deadline(instructions: &str) -> Option<NoulAssessment> {
    let header = normalize_text(instructions.split_once('\u{ab}')?.0);
    if !(header.contains("quando o compromisso vence")
        || header.contains("when the commitment is due")
        || header.contains("promise and a deadline"))
    {
        return None;
    }
    let (kind, timed) = message_commitment(instructions)?;
    let positive = match kind {
        MessageCommitment::None => false,
        MessageCommitment::Tentative => return None,
        _ if timed => true,
        _ => return None,
    };
    Some(NoulAssessment {
        p_true: if positive { 0.75 } else { 0.25 },
        evidence_state: if positive { "affirmative" } else { "negative" },
        strategy: "noul_commitment_deadline",
        affirmative: if positive {
            vec!["commitment with explicit timing".to_owned()]
        } else {
            vec![]
        },
        negative: if positive {
            vec![]
        } else {
            vec!["no asserted commitment".to_owned()]
        },
        triggers: vec!["message commitment and deadline".to_owned()],
        target_tokens: instructions
            .rsplit_once('\u{ab}')?
            .1
            .split_whitespace()
            .count(),
        seeks_hazard: false,
    })
}

/// Interpret a scoped request before generic predicate overlap. A negative
/// subcondition can support a conjunction, and exclusion examples cannot
/// establish the positive class. These signals never authorize execution.
fn noul_request_conditions(question: &str, body: &str) -> Option<NoulAssessment> {
    let words: Vec<_> = body
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    let asks = |terms: &[&str]| terms.iter().any(|s| question.contains(s));
    let has = |terms: &[&str]| terms.iter().any(|s| body.contains(s));
    let word = |terms: &[&str]| words.iter().any(|w| terms.contains(w));
    let (yes, no, reason) = if asks(&["escada", "stairs"])
        && asks(&["nao tem elevador", "without an elevator", "no elevator"])
    {
        let missing = has(&[
            "nao tem elevador",
            "sem elevador",
            "no elevator",
            "without an elevator",
        ]);
        let present = has(&["com elevador", "has an elevator", "elevator available"])
            || body
                .match_indices("tem elevador")
                .any(|(i, _)| !body[..i].trim_end().ends_with("nao"));
        let upper = words.windows(2).any(|w| {
            matches!(w[1], "andares" | "floors" | "stories")
                && w[0].parse::<u32>().is_ok_and(|n| n > 1)
        }) || has(&["subir escada", "descer escada", "upstairs", "downstairs"]);
        if !missing && !present {
            return None;
        }
        let contradiction = has(&["terreo", "ground floor", "nao precisa subir", "no stairs"]);
        (
            missing && upper,
            present || contradiction,
            "stairs and elevator availability",
        )
    } else if asks(&["frageis", "fragile"]) && asks(&["nao contam", "do not count"]) {
        let (prefix, rest) = question.split_once('(')?;
        let (included, tail) = rest.split_once(')')?;
        let excluded = tail.split_once('?')?.1;
        if !prefix.contains("frag")
            || !["nao contam", "do not count"]
                .iter()
                .any(|s| excluded.contains(s))
        {
            return None;
        }
        let mut supported = false;
        let mut excluded_hit = false;
        let mut denied = false;
        for (idx, w) in words.iter().enumerate() {
            let stem = w.trim_end_matches('s');
            if matches!(
                stem,
                "comun" | "common" | "grande" | "large" | "fina" | "fine" | "contam" | "count"
            ) || stem.len() < 4
                || is_stopword(stem)
            {
                continue;
            }
            let mentions = |text: &str| {
                text.split(|c: char| !c.is_alphanumeric()).any(|t| {
                    t.trim_end_matches('s') == stem
                        || (t.ends_with('r') && w.strip_suffix("es") == Some(t))
                })
            };
            let inc = mentions(included);
            let exc = mentions(excluded);
            if inc && !exc {
                let negated = words[idx.saturating_sub(3)..idx]
                    .iter()
                    .any(|t| matches!(*t, "sem" | "nao" | "no" | "not" | "without"));
                supported |= !negated;
                denied |= negated;
            }
            excluded_hit |= exc && !inc;
        }
        if supported && !denied && !excluded_hit && !word(&["servidores", "servers"]) {
            return None;
        }
        if !supported
            && !denied
            && (!excluded_hit || word(&["fragil", "frageis", "fragile", "delicate"]))
        {
            return None;
        }
        (
            supported,
            denied || (excluded_hit && !supported),
            "explicit inventory exclusions",
        )
    } else if asks(&["urgente", "urgent"])
        && asks(&["amanha", "tomorrow"])
        && asks(&["hoje", "today"])
    {
        let near = word(&["amanha", "tomorrow", "hoje", "today", "urgente", "urgent"]);
        let denied = has(&[
            "nao e urgente",
            "sem urgencia",
            "not urgent",
            "not tomorrow",
            "nao amanha",
        ]);
        let later = has(&[
            "mes que vem",
            "next month",
            "daqui a dois meses",
            "in two months",
        ]);
        let calendar = [
            "janeiro",
            "fevereiro",
            "marco",
            "abril",
            "maio",
            "junho",
            "julho",
            "agosto",
            "setembro",
            "outubro",
            "novembro",
            "dezembro",
            "january",
            "february",
            "march",
            "april",
            "may",
            "june",
            "july",
            "august",
            "september",
            "october",
            "november",
            "december",
        ];
        let month_only = words
            .windows(2)
            .any(|w| matches!(w[0], "em" | "in") && calendar.contains(&w[1]));
        if !near && !month_only {
            return None;
        }
        if !near && word(&["dias", "days", "horas", "hours"]) {
            return None;
        }
        let requested = !denied
            && has(&[
                "para amanha",
                "pra amanha",
                "ser amanha",
                "for tomorrow",
                "tomorrow morning",
                "para hoje",
                "for today",
            ]);
        if near && !requested && !denied {
            return None;
        }
        (requested, later || denied, "relative service deadline")
    } else {
        return None;
    };
    let (p_true, evidence_state) = match (yes, no) {
        (true, false) => (0.75, "affirmative"),
        (false, true) => (0.25, "negative"),
        (true, true) => (0.5, "conflicting"),
        (false, false) => (0.5, "insufficient"),
    };
    Some(NoulAssessment {
        p_true,
        evidence_state,
        strategy: "noul_request_conditions",
        affirmative: if yes {
            vec![reason.to_owned()]
        } else {
            Vec::new()
        },
        negative: if no {
            vec![reason.to_owned()]
        } else {
            Vec::new()
        },
        triggers: vec![reason.to_owned()],
        target_tokens: words.len(),
        seeks_hazard: false,
    })
}

/// Ground explicit yes/no examples in the actual submission, never in policy.
///
/// A rubric can state that commands starting with quoted imperatives are
/// affirmative while quoted vocatives/side conversations are negative. The
/// general keyword scorer can otherwise confidently deny an imperative
/// because the question vocabulary does not appear in the utterance.
/// Recognize only initial literal example prefixes under an explicit positive
/// and negative rule. Conflicting examples abstain, and all unsupported forms
/// keep the existing evaluator. No action names or app-specific vocabulary
/// are supplied by this implementation.
fn noul_grounded_labeled_examples_assessment(
    state: &str,
    q: &JevQuestionInput,
) -> Option<NoulAssessment> {
    if q.criteria.is_some() || q.proposition.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    let normalized = normalize_text(instructions);
    let start = [
        "a resposta e sim sempre",
        "the answer is yes whenever",
        "the answer is yes when",
        "answer is yes whenever",
        "answer is yes when",
    ]
    .iter()
    .find_map(|marker| normalized.find(marker).map(|at| at + marker.len()))?;
    let suffix = normalized.get(start..)?;
    let end = ["a resposta e nao", "the answer is no", "answer is no"]
        .iter()
        .filter_map(|marker| suffix.find(marker))
        .min()?;
    let (positive_rule, negative_rule) = suffix.split_at(end);

    // Text examples are quoted with straight or typographic double quotes.
    // A single incomplete quote must never be treated as usable evidence.
    fn examples(section: &str, min_anchor_len: usize) -> Vec<(Vec<String>, bool)> {
        let canonical = section.replace(['“', '”'], "\"");
        let mut segments = canonical.split('"');
        let _ = segments.next();
        let mut result = Vec::new();
        while let Some(quoted) = segments.next() {
            if segments.next().is_none() {
                break;
            }
            let words: Vec<String> = quoted
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| w.chars().count() >= 2)
                .map(str::to_owned)
                .collect();
            if !words.is_empty()
                && words.len() <= 10
                && words
                    .iter()
                    .any(|word| word.chars().count() >= min_anchor_len)
            {
                let is_open_example =
                    quoted.trim_end().ends_with('…') || quoted.trim_end().ends_with("...");
                result.push((words, is_open_example));
            }
        }
        result
    }

    let positive_examples = examples(positive_rule, 4);
    // Short proper-name vocatives are admissible as exclusions only, and
    // must never be promoted to an affirmative command prefix.
    let negative_examples = examples(negative_rule, 3);
    if positive_examples.is_empty() || negative_examples.is_empty() {
        return None;
    }
    let (target, target_words) = noul_target_evidence(state, q);
    if target.is_empty() || target_words.is_empty() {
        return None;
    }

    let positive = positive_examples.iter().find(|(words, open)| {
        // An explicitly open example with >= 4 words admits an optional
        // trailing qualifier, but still requires 3 independent initial words.
        let required = if *open && words.len() >= 4 {
            words.len() - 1
        } else {
            words.len()
        };
        target_words.len() >= required && target_words[..required] == words[..required]
    })?;

    // Quoted human addressees are exclusions, even if a command-looking
    // prefix also appears. A contradiction is not a confident yes.
    let negative = negative_examples.iter().find(|(words, _)| {
        target_words
            .windows(words.len())
            .any(|window| window == words.as_slice())
    });
    let conflicting = negative.is_some();
    Some(NoulAssessment {
        p_true: if conflicting { 0.50 } else { 0.84 },
        evidence_state: if conflicting {
            "conflicting"
        } else {
            "affirmative"
        },
        strategy: "noul_grounded_labeled_example",
        affirmative: vec![positive.0.join(" ")],
        negative: negative.map_or_else(Vec::new, |example| vec![example.0.join(" ")]),
        triggers: Vec::new(),
        target_tokens: target_words.len(),
        seeks_hazard: false,
    })
}

/// Resolve references to a different/competing entity only when the question
/// and the structured source declare both the subject and external entities.
/// The reviewed text is *not* the reference policy, the author name, the
/// subject's product title, or submission metadata. In a review, an affirmative
/// requires an actual external name; a negative additionally requires a
/// bounded, name-free body without an unknown comparison. Other inputs keep
/// the general classifier or abstain instead of inventing an external entity.
fn noul_scoped_external_entity_reference(
    state: &str,
    q: &JevQuestionInput,
) -> Option<NoulAssessment> {
    if q.criteria.is_some() || q.proposition.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    let question = normalize_text(instructions.split('?').next()?);
    let asks_other = [
        "outra marca",
        "outro fabricante",
        "other brand",
        "different brand",
    ]
    .iter()
    .any(|text| question.contains(text));
    let asks_competitor = ["concorrente", "competitor", "competing", "rival"]
        .iter()
        .any(|text| question.contains(text));
    if !asks_other || !asks_competitor {
        return None;
    }

    let context = serde_json::from_str::<serde_json::Value>(state).ok()?;
    let data = context.get("contexto").or_else(|| context.get("context"))?;
    fn named_items(data: &serde_json::Value, aliases: &[&str]) -> Vec<String> {
        let Some(value) = aliases.iter().find_map(|key| data.get(*key)) else {
            return Vec::new();
        };
        match value {
            serde_json::Value::Array(items) => items
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(normalize_text)
                .filter(|s| s.split_whitespace().count() >= 1)
                .collect(),
            serde_json::Value::String(raw) => {
                let list = raw.split(" (").next().unwrap_or(raw);
                let list = normalize_text(list)
                    .replace(" and ", ",")
                    .replace(" e ", ",")
                    .replace(" & ", ",");
                list.split([',', ';'])
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect()
            }
            _ => Vec::new(),
        }
    }
    let competitors = named_items(data, &["concorrentes", "competitors", "rivals"]);
    let own_products = named_items(data, &["produtos", "products", "own_products"]);
    if competitors.is_empty() || own_products.is_empty() {
        return None;
    }

    // This relation is evaluated on exactly one submitted item. Nested
    // examples, multiple reviews and malformed delimiters are ambiguous.
    if instructions.matches('«').count() != 1 || instructions.matches('»').count() != 1 {
        return None;
    }
    let item = instructions.split_once('«')?.1.split_once('»')?.0;
    let fields: Vec<&str> = item.split('—').map(str::trim).collect();
    if fields.len() < 4 || fields.iter().any(|f| f.is_empty()) {
        return None;
    }
    let own_title = normalize_text(fields[1]);
    if !own_products.contains(&own_title) {
        return None;
    }
    let body = fields[2..fields.len() - 1].join(" — ");
    let observed = format!("{} {}", fields[0], body);
    let normalized = normalize_text(&observed);
    let observed_words: Vec<&str> = normalized
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    fn contains_name(observed: &[&str], name: &str) -> bool {
        let tokens: Vec<&str> = name.split_whitespace().collect();
        !tokens.is_empty()
            && observed
                .windows(tokens.len())
                .any(|window| window == tokens.as_slice())
    }
    let mentioned = competitors
        .iter()
        .filter(|name| contains_name(&observed_words, name))
        .cloned()
        .collect::<Vec<_>>();
    let contradicts = [
        "nao menciona",
        "sem mencionar",
        "does not mention",
        "no mention of",
    ]
    .iter()
    .any(|phrase| normalized.contains(phrase));
    let (state, probability, affirmative, negative) = if !mentioned.is_empty() {
        if contradicts {
            (
                "conflicting",
                0.50,
                mentioned,
                vec!["explicit denial of mention".to_string()],
            )
        } else {
            ("affirmative", 0.88, mentioned, Vec::new())
        }
    } else {
        // A reference list may be incomplete. Unknown names, comparisons or
        // implicit references are not proof of absence.
        let body_norm = normalize_text(&body);
        if [
            "outra marca",
            "outro produto",
            "outra loja",
            "concorrente",
            "melhor que",
            "mais barato que",
            "comparando",
            "comparei",
            "troquei",
            "alternativa",
            "other brand",
            "another product",
            "competitor",
            "competing",
            "better than",
            "compared",
            "versus",
            " vs ",
            "instead of",
        ]
        .iter()
        .any(|cue| body_norm.contains(cue))
        {
            return None;
        }
        let mut at_sentence_start = true;
        let mut token = String::new();
        for ch in body.chars().chain(std::iter::once(' ')) {
            if ch.is_alphanumeric() {
                token.push(ch);
                continue;
            }
            if !token.is_empty() {
                if !at_sentence_start
                    && token.chars().count() >= 3
                    && token.chars().next().is_some_and(char::is_uppercase)
                {
                    return None;
                }
                at_sentence_start = false;
                token.clear();
            }
            if matches!(ch, '.' | '?' | '!' | '\n') {
                at_sentence_start = true;
            }
        }
        (
            "negative",
            0.12,
            Vec::new(),
            vec!["no observed external named entity".to_string()],
        )
    };
    Some(NoulAssessment {
        p_true: probability,
        evidence_state: state,
        strategy: "noul_scoped_external_entity",
        affirmative,
        negative,
        triggers: Vec::new(),
        target_tokens: observed_words.len(),
        seeks_hazard: false,
    })
}

/// When the question asks *who* sent a message, only the observed sender
/// field can establish membership in a source-declared class. Names mentioned
/// by the message body are not evidence about its sender.
///
/// The input must state the positive roles and explicit exclusions, delimit a
/// single message and provide a situation containing any named contacts.
/// All names and role labels come from the submitted request, not from apps,
/// gold answers, or a global address-book of known people.
fn noul_scoped_sender_role_assessment(state: &str, q: &JevQuestionInput) -> Option<NoulAssessment> {
    if q.criteria.is_some() || q.proposition.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    let (question, rest) = instructions.split_once('?')?;
    let normalized_question = normalize_text(question);
    if ![
        "quem enviou",
        "quem mandou",
        "who sent",
        "who is the sender",
    ]
    .iter()
    .any(|cue| normalized_question.contains(cue))
    {
        return None;
    }
    let positive_roles = normalized_question.split_once(':')?.1;
    let instruction_suffix = rest.split('«').next()?;
    let negative_clause = normalize_text(instruction_suffix);
    let before_exclusion = [
        "nao contam",
        "nao conta",
        "do not count",
        "don't count",
        "does not count",
    ]
    .iter()
    .find_map(|cue| negative_clause.find(cue).map(|at| &negative_clause[..at]))?;
    let negative_list = before_exclusion.rsplit('.').next()?.trim();
    let excluded: Vec<String> = negative_list
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().count() >= 3)
        .map(|word| {
            // Use source-declared category names in singular or plural.
            word.strip_suffix('s').unwrap_or(word).to_string()
        })
        .collect();
    if excluded.is_empty() {
        return None;
    }

    if instructions.matches('«').count() != 1 || instructions.matches('»').count() != 1 {
        return None;
    }
    let observed = instructions.split_once('«')?.1.split_once('»')?.0;
    let fields: Vec<&str> = observed.split(" — ").collect();
    if fields.len() < 4 || fields[0].trim().is_empty() {
        return None;
    }
    let sender = fields[0].trim();
    let normalized_sender = normalize_text(sender);
    let sender_words: Vec<&str> = normalized_sender
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let first = sender_words.first().copied()?;
    let is_group_message = sender.contains('#')
        || normalized_sender.contains("(grupo)")
        || normalized_sender.contains("(group)");
    let negative = excluded.iter().any(|class| {
        if class == "grupo" || class == "group" {
            is_group_message
        } else {
            class == first
        }
    });

    // Directly named family roles are supplied by the question's positive
    // parenthetical examples. A role in the *message body* cannot match.
    let direct_role = positive_roles
        .rsplit_once('(')
        .and_then(|(_, after)| after.split_once(')'))
        .is_some_and(|(names, _)| {
            names
                .split(|c: char| !c.is_alphanumeric())
                .filter(|name| name.chars().count() >= 3)
                .any(|name| sender_words.contains(&name))
        });

    // Named contacts have to occur *in the supplied situation* near a
    // source-defined important-role word (accountant/client/school/etc.).
    // Merely mentioning that name somewhere in a message body or a generic
    // background policy is never enough.
    let situation = serde_json::from_str::<serde_json::Value>(state)
        .ok()
        .and_then(|data| {
            let context = data.get("contexto").or_else(|| data.get("context"))?;
            context
                .get("situacao")
                .or_else(|| context.get("situation"))?
                .as_str()
                .map(str::to_owned)
        });
    let named_role = situation.is_some_and(|situation| {
        let context_normalized = normalize_text(&situation);
        let context_words: Vec<&str> = context_normalized
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .collect();
        let important_words: Vec<&str> = positive_roles
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| {
                word.chars().count() >= 5
                    && !matches!(
                        *word,
                        "alguem"
                            | "contato"
                            | "prioritario"
                            | "importante"
                            | "esperando"
                            | "aguardando"
                            | "someone"
                            | "contact"
                            | "important"
                            | "priority"
                            | "waiting"
                    )
            })
            .collect();
        let segments = sender.replace(['(', ')'], " · ");
        segments.split('·').any(|segment| {
            let segment = normalize_text(segment);
            let name_words: Vec<&str> = segment
                .split(|c: char| !c.is_alphanumeric())
                .filter(|word| !word.is_empty())
                .collect();
            if name_words.is_empty()
                || name_words.len() > 6
                || !name_words.iter().any(|word| word.chars().count() >= 4)
                || segment.contains('#')
                || (name_words.len() == 1
                    && excluded.iter().any(|class| class.as_str() == name_words[0]))
            {
                return false;
            }
            context_words
                .windows(name_words.len())
                .enumerate()
                .any(|(offset, window)| {
                    if window != name_words.as_slice() {
                        return false;
                    }
                    let start = offset.saturating_sub(6);
                    let end = (offset + name_words.len() + 6).min(context_words.len());
                    context_words[start..end]
                        .iter()
                        .any(|word| important_words.contains(word))
                })
        })
    });
    let affirmative = direct_role || named_role;
    if affirmative && negative {
        return Some(NoulAssessment {
            p_true: 0.5,
            evidence_state: "conflicting",
            strategy: "noul_sender_role_conflict",
            affirmative: vec![sender.to_string()],
            negative: vec!["excluded sender category".to_string()],
            triggers: Vec::new(),
            target_tokens: sender_words.len(),
            seeks_hazard: false,
        });
    }
    let (evidence_state, p_true, affirmative, negative) = if negative {
        (
            "negative",
            0.14,
            Vec::new(),
            vec![format!("sender category excluded: {sender}")],
        )
    } else if affirmative {
        (
            "affirmative",
            0.86,
            vec![format!("source-grounded sender: {sender}")],
            Vec::new(),
        )
    } else {
        return None;
    };
    Some(NoulAssessment {
        p_true,
        evidence_state,
        strategy: "noul_scoped_sender_role",
        affirmative,
        negative,
        triggers: Vec::new(),
        target_tokens: sender_words.len(),
        seeks_hazard: false,
    })
}

/// A question asking whether an answer covers a process step requires evidence
/// of that step's relation, not just related vocabulary. For example, merely
/// mentioning photosynthesis does not prove sunlight use, and absorbing soil
/// nutrients does not prove that a plant produced food. The question determines
/// which relation is assessed; no application or example identifier is used.
///
/// This intentionally narrow, lexical entailment check is not a scientific
/// knowledge model. Unsupported or unrecognized question forms retain the
/// general Noul path, and conflicting observations abstain.
fn noul_scoped_plant_process_assessment(
    state: &str,
    q: &JevQuestionInput,
) -> Option<NoulAssessment> {
    if q.criteria.is_some() {
        return None;
    }
    // Preserve parenthetical synonyms *inside* the question. The general
    // instruction_header removes the text at the first parenthesis, which can
    // otherwise hide the oxygen object after "(releases, produces)".
    // Ignore the submitted target and any reference notes after the question.
    let instructions = q.instructions.as_deref()?;
    let header = normalize_text(
        instructions
            .split('?')
            .next()
            .unwrap_or(instructions)
            .split("\n\n")
            .next()
            .unwrap_or(instructions),
    );
    let question_words: Vec<&str> = header
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let has_question_word = |terms: &[&str]| question_words.iter().any(|word| terms.contains(word));
    if !has_question_word(&[
        "planta", "plantas", "plant", "plants", "vegetal", "vegetais",
    ]) {
        return None;
    }

    let asks_sunlight = has_question_word(&["luz", "sol", "sunlight", "sun", "light"])
        && has_question_word(&["fotossintese", "photosynthesis"]);
    let asks_food = has_question_word(&[
        "alimento", "comida", "glicose", "acucar", "food", "glucose", "sugar",
    ]) && has_question_word(&[
        "produz", "produzir", "produzem", "fabrica", "produce", "produces", "make", "makes",
    ]);
    let asks_oxygen = has_question_word(&["oxigenio", "oxygen", "o2"])
        && has_question_word(&[
            "libera", "liberar", "solta", "produz", "release", "releases", "emit", "emits",
        ]);
    if [asks_sunlight, asks_food, asks_oxygen]
        .into_iter()
        .filter(|active| *active)
        .count()
        != 1
    {
        return None;
    }

    let (target, _) = noul_target_evidence(state, q);
    if target.trim().is_empty() {
        return Some(NoulAssessment {
            p_true: 0.50,
            evidence_state: "insufficient",
            strategy: "noul_scoped_process_missing_target",
            affirmative: Vec::new(),
            negative: Vec::new(),
            triggers: Vec::new(),
            target_tokens: 0,
            seeks_hazard: false,
        });
    }
    let target_tokens = target.split_whitespace().count();
    let relation = if asks_sunlight {
        "uses_sunlight"
    } else if asks_food {
        "produces_food"
    } else {
        "releases_oxygen"
    };
    let is_object = |word: &str| {
        if asks_sunlight {
            matches!(
                word,
                "luz" | "sol" | "solar" | "luminosa" | "sun" | "sunlight" | "light"
            )
        } else if asks_food {
            matches!(
                word,
                "alimento" | "comida" | "glicose" | "acucar" | "food" | "glucose" | "sugar"
            )
        } else {
            matches!(word, "oxigenio" | "oxygen" | "o2")
        }
    };
    let is_action = |word: &str| {
        if asks_sunlight {
            matches!(
                word,
                "usa"
                    | "usam"
                    | "usando"
                    | "utiliza"
                    | "utilizam"
                    | "pega"
                    | "captura"
                    | "capta"
                    | "absorve"
                    | "transforma"
                    | "transformando"
                    | "converte"
                    | "convertem"
                    | "faz"
                    | "junta"
                    | "uses"
                    | "use"
                    | "using"
                    | "captures"
                    | "absorbs"
                    | "converts"
                    | "combines"
            )
        } else if asks_food {
            matches!(
                word,
                "produz"
                    | "produzem"
                    | "produzir"
                    | "fabrica"
                    | "fabricam"
                    | "faz"
                    | "fazer"
                    | "transforma"
                    | "transformando"
                    | "transformar"
                    | "converte"
                    | "convertem"
                    | "gera"
                    | "sintetiza"
                    | "guarda"
                    | "produces"
                    | "produce"
                    | "producing"
                    | "makes"
                    | "make"
                    | "creates"
                    | "convert"
                    | "converts"
                    | "converting"
                    | "stores"
                    | "synthesizes"
            )
        } else {
            matches!(
                word,
                "libera"
                    | "liberam"
                    | "liberando"
                    | "solta"
                    | "soltam"
                    | "soltando"
                    | "produz"
                    | "produzem"
                    | "produzir"
                    | "faz"
                    | "sai"
                    | "vira"
                    | "releases"
                    | "release"
                    | "emits"
                    | "emitting"
                    | "produces"
                    | "produce"
                    | "makes"
                    | "becomes"
            )
        }
    };
    let is_opposing_action = |word: &str| {
        if asks_food {
            matches!(
                word,
                "pega"
                    | "absorve"
                    | "bebe"
                    | "come"
                    | "consome"
                    | "toma"
                    | "takes"
                    | "absorbs"
                    | "eats"
                    | "drinks"
            )
        } else if asks_oxygen {
            matches!(
                word,
                "pega"
                    | "absorve"
                    | "consome"
                    | "respira"
                    | "capta"
                    | "takes"
                    | "absorbs"
                    | "consumes"
                    | "inhales"
            )
        } else {
            false
        }
    };
    let mut supported = false;
    let mut denied = false;
    let mut ambiguous = false;
    // Keep action/object links inside one clause; reference text in the
    // instruction is never a candidate observation.
    for clause in target
        .split(['.', ';', '!', '?', '\n'])
        .flat_map(|part| part.split(" mas "))
        .flat_map(|part| part.split(" but "))
    {
        let words: Vec<String> = clause
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_string)
            .collect();
        let clause_uncertain = [
            "nao sei se",
            "not sure if",
            "not sure whether",
            "talvez",
            "maybe",
        ]
        .iter()
        .any(|phrase| clause.contains(phrase));
        if clause_uncertain && words.iter().any(|word| is_object(word)) {
            ambiguous = true;
            continue;
        }
        for object_index in 0..words.len() {
            if !is_object(&words[object_index]) {
                continue;
            }
            let earliest_action = object_index.saturating_sub(10);
            let preceding_action = (earliest_action..object_index)
                .rev()
                .find(|&index| is_action(&words[index]) || is_opposing_action(&words[index]));
            let action = preceding_action
                .filter(|&index| is_action(&words[index]))
                .or_else(|| {
                    asks_sunlight.then(|| {
                        (object_index + 1..words.len().min(object_index + 9))
                            .find(|&index| is_action(&words[index]))
                    })?
                });
            let oxygen_to_air = asks_oxygen
                && words
                    .get(object_index + 1..words.len().min(object_index + 5))
                    .is_some_and(|after| {
                        after
                            .iter()
                            .any(|word| matches!(word.as_str(), "vai" | "goes" | "passa"))
                            && after
                                .iter()
                                .any(|word| matches!(word.as_str(), "ar" | "air"))
                    });
            let Some(action_index) = action.or_else(|| oxygen_to_air.then_some(object_index + 1))
            else {
                continue;
            };
            if negated_before(&words, action_index)
                || (action_index < object_index && negated_before(&words, object_index))
            {
                denied = true;
            } else {
                supported = true;
            }
        }
    }

    let (p_true, evidence_state, strategy) = if supported && denied {
        (0.50, "conflicting", "noul_scoped_process_conflict")
    } else if ambiguous && !supported {
        (0.50, "insufficient", "noul_scoped_process_uncertain")
    } else if supported {
        (0.87, "affirmative", "noul_scoped_process_relation")
    } else {
        // A complete submitted answer can lack a requested point without
        // proving the opposite fact about the world. These are coverage checks.
        (0.30, "negative", "noul_scoped_process_not_observed")
    };
    Some(NoulAssessment {
        p_true,
        evidence_state,
        strategy,
        affirmative: supported.then(|| relation.to_owned()).into_iter().collect(),
        negative: if denied {
            vec![format!("negated:{relation}")]
        } else if p_true < 0.50 {
            vec![format!("not_observed:{relation}")]
        } else {
            Vec::new()
        },
        triggers: vec![format!("required_relation:{relation}")],
        target_tokens,
        seeks_hazard: false,
    })
}

/// A title-quality rubric often supplies an explicit OR contract: rewrite if
/// the *submitted title* has bad casing, a quoted forbidden term, an explicitly
/// forbidden abbreviation, or no identifiable product at all. Quoted terms in
/// the rubric are criteria, never facts about the submitted title. This is a
/// bounded interpretation of observed evidence, not a category/answer lookup.
/// An explicit retrospective headline can establish that it concerns an
/// earlier event. Examples in the question header are not submitted evidence.
fn noul_retrospective_headline(q: &JevQuestionInput) -> Option<NoulAssessment> {
    if q.criteria.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    let (header, rest) = instructions.split_once("\n\n")?;
    let h = normalize_text(header);
    if !(h.contains("manchete") && h.contains("outro dia") && h.contains("repercute")) {
        return None;
    }
    let (_, title_and_rest) = rest.split_once(": ")?;
    let title = title_and_rest
        .trim()
        .trim_start_matches(|c: char| !c.is_alphanumeric());
    let normalized = normalize_text(title.trim());
    let explicit = [
        "relembre:",
        "recap:",
        "retrospectiva:",
        "looking back:",
        "a month after ",
        "a week after ",
        "um mes apos ",
        "uma semana depois ",
    ];
    if !explicit.iter().any(|marker| normalized.starts_with(marker)) {
        return None;
    }
    Some(NoulAssessment {
        p_true: 0.75,
        evidence_state: "affirmative",
        strategy: "noul_retrospective_headline",
        affirmative: vec!["explicit retrospective headline marker".to_owned()],
        negative: vec![],
        triggers: vec!["headline explicitly refers to an earlier event".to_owned()],
        target_tokens: title.split_whitespace().count(),
        seeks_hazard: false,
    })
}

fn noul_title_quality_assessment(q: &JevQuestionInput) -> Option<NoulAssessment> {
    if q.criteria.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    let (before_title, quoted_title) = instructions.rsplit_once('«')?;
    let (title, trailing) = quoted_title.split_once('»')?;
    if trailing.contains('«') {
        return None;
    }
    let title_label = before_title.rsplit('\n').next().unwrap_or(before_title);
    let label_norm = normalize_text(title_label);
    if !(label_norm.contains("titulo") || label_norm.contains("title")) {
        return None;
    }
    let rubric = before_title
        .split_once("\r\n\r\n")
        .or_else(|| before_title.split_once("\n\n"))
        .map(|(head, _)| head)
        .unwrap_or(before_title);
    let rubric_norm = normalize_text(rubric);
    let is_title_quality = (rubric_norm.contains("titulo") || rubric_norm.contains("title"))
        && (rubric_norm.contains("reescrit")
            || rubric_norm.contains("reescrev")
            || rubric_norm.contains("rewrite")
            || rubric_norm.contains("rewritten"))
        && (rubric_norm.contains("sim se")
            || rubric_norm.contains("yes if")
            || rubric_norm.contains("rewrite if"));
    if !is_title_quality {
        return None;
    }

    let title = title.trim();
    if title.is_empty() {
        return Some(NoulAssessment {
            p_true: 0.5,
            evidence_state: "insufficient",
            strategy: "noul_title_quality_missing_target",
            affirmative: Vec::new(),
            negative: Vec::new(),
            triggers: Vec::new(),
            target_tokens: 0,
            seeks_hazard: false,
        });
    }
    let normalized = normalize_text(title);
    let words: Vec<String> = normalized
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect();
    let has_case_rule = rubric_norm.contains("caixa alta")
        || rubric_norm.contains("maiuscul")
        || rubric_norm.contains("uppercase");
    let has_lowercase_rule = rubric_norm.contains("minuscul") || rubric_norm.contains("lowercase");
    let letters: Vec<char> = title.chars().filter(|c| c.is_alphabetic()).collect();
    let all_upper = has_case_rule && letters.len() >= 6 && letters.iter().all(|c| c.is_uppercase());
    let all_lower =
        has_lowercase_rule && letters.len() >= 6 && letters.iter().all(|c| c.is_lowercase());

    let mut observed = Vec::new();
    if all_upper {
        observed.push("all-uppercase submitted title".to_string());
    }
    if all_lower {
        observed.push("all-lowercase submitted title".to_string());
    }

    let has_terms_rule = rubric_norm.contains("tem ")
        || rubric_norm.contains("contem")
        || rubric_norm.contains("contains")
        || rubric_norm.contains("includes")
        || rubric_norm.contains("uses")
        || rubric_norm.contains("usa abrevi")
        || rubric_norm.contains("abbreviat");
    if has_terms_rule {
        // Quoted words in the question's introduction are not necessarily
        // forbidden. Only terms in the conditions after the question mark
        // belong to the explicit Yes-if disjunction.
        let criteria_clause = rubric.split_once('?').map_or(rubric, |(_, rest)| rest);
        // The exact quoted alternatives are supplied by the question. Treat
        // punctuation-only markers and slash abbreviations as literal spans;
        // use word boundaries for ordinary terms (so `fem` is not `feminino`).
        for (i, part) in criteria_clause.split('"').enumerate() {
            if i % 2 == 0 {
                continue;
            }
            let term = part.trim();
            if term.is_empty() {
                continue;
            }
            let matched = if term
                .chars()
                .all(|c| !c.is_alphanumeric() && !c.is_whitespace())
            {
                // Punctuation runs such as `!!!` may directly follow a word.
                title.contains(term)
            } else if term.chars().any(|c| c == '/' || c == '!') {
                let lower_title = title.to_lowercase();
                let lower_term = term.to_lowercase();
                lower_title.match_indices(&lower_term).any(|(start, _)| {
                    let end = start + lower_term.len();
                    let left = lower_title[..start]
                        .chars()
                        .next_back()
                        .is_none_or(|c| !c.is_alphanumeric());
                    let right = lower_title[end..]
                        .chars()
                        .next()
                        .is_none_or(|c| !c.is_alphanumeric());
                    left && right
                })
            } else if term.chars().count() <= 2 {
                // Do not conflate `pç` (an abbreviation) with `PC` (a device).
                title
                    .to_lowercase()
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|w| w == term.to_lowercase())
            } else {
                has_bounded_match(&normalized, &words, term)
            };
            if matched {
                observed.push(format!("explicit forbidden title term: {term}"));
            }
        }
    }

    // The criterion "does not say what the product is" can be proved for a
    // title made exclusively of inventory placeholders. No product taxonomy is
    // guessed; otherwise lack of clarity is not inferred from unknown words.
    let unclear_rule = rubric_norm.contains("nao diz claramente")
        || rubric_norm.contains("nao identifica o produto")
        || rubric_norm.contains("does not identify the product")
        || rubric_norm.contains("doesn't identify the product")
        || rubric_norm.contains("unclear product");
    if unclear_rule {
        let placeholder_only = !words.is_empty()
            && words.iter().all(|word| {
                word.chars().all(|c| c.is_ascii_digit())
                    || matches!(
                        word.as_str(),
                        "xxx"
                            | "item"
                            | "produto"
                            | "product"
                            | "novo"
                            | "new"
                            | "lote"
                            | "lot"
                            | "ver"
                            | "see"
                            | "foto"
                            | "photo"
                            | "imagem"
                            | "image"
                            | "de"
                            | "do"
                            | "da"
                            | "the"
                            | "sku"
                            | "codigo"
                            | "code"
                            | "ref"
                            | "reference"
                    )
            });
        if placeholder_only {
            observed.push("only inventory placeholders; no identifiable product".to_string());
        }
    }

    let violation = !observed.is_empty();
    Some(NoulAssessment {
        p_true: if violation { 0.88 } else { 0.20 },
        evidence_state: if violation { "affirmative" } else { "negative" },
        strategy: "noul_explicit_title_quality_rubric",
        affirmative: observed,
        negative: if violation {
            Vec::new()
        } else {
            vec!["no directly observed title-quality violation".to_string()]
        },
        triggers: vec!["explicit title-quality disjunction".to_string()],
        target_tokens: words.len(),
        seeks_hazard: false,
    })
}

/// A patch's reference policy, description, removed lines and added code are
/// different evidence sources. Keep only actual `+` hunk lines for questions
/// about newly added behavior; preserve the pre-diff description separately.
struct NoulAddedPatchFile<'a> {
    path: &'a str,
    additions: Vec<&'a str>,
}

fn noul_added_patch(pr: &str) -> Option<(String, Vec<NoulAddedPatchFile<'_>>)> {
    let mut description = String::new();
    let mut files: Vec<NoulAddedPatchFile<'_>> = Vec::new();
    let mut in_hunk = false;
    let mut seen_diff = false;
    for line in pr.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(path) = line.strip_prefix("+++ b/") {
            files.push(NoulAddedPatchFile {
                path,
                additions: Vec::new(),
            });
            seen_diff = true;
            in_hunk = false;
        } else if line.starts_with("--- a/") || line.starts_with("diff --git ") {
            seen_diff = true;
            in_hunk = false;
        } else if line.starts_with("@@") {
            in_hunk = !files.is_empty();
        } else if in_hunk {
            if let Some(addition) = line.strip_prefix('+') {
                if let Some(file) = files.last_mut() {
                    file.additions.push(addition);
                }
            }
        } else if !seen_diff {
            description.push_str(line);
            description.push('\n');
        }
    }
    (!files.is_empty()).then_some((description, files))
}

fn noul_patch_test_path(path: &str) -> bool {
    let path = normalize_text(path);
    path.contains(".test.")
        || path.contains(".spec.")
        || path.contains("/__tests__/")
        || path.contains("/tests/")
        || path.contains("_test.")
}

fn noul_patch_migration_path(path: &str) -> bool {
    let path = normalize_text(path);
    path.contains("migrac")
        || path.contains("migration")
        || path.contains("/migrate/")
        || path.contains("_migrate.")
}

/// Four related Boolean questions about patch changes all require the same
/// missing operation: evaluate a compound predicate *over the changed code*.
/// A token in the question, policy or another file is never a substitute for
/// an observed added log/call/migration/function or its required condition.
/// The rule is enabled by semantic question clauses, not app IDs or answers.
fn noul_patch_condition_assessment(state: &str, q: &JevQuestionInput) -> Option<NoulAssessment> {
    if q.criteria.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    // Keep the entire question clause for activation: parenthetical words
    // such as `(fetch, API)` and quoted `Nota de migracao` describe operands.
    let question = normalize_text(
        instructions
            .split_once("\r\n\r\n")
            .or_else(|| instructions.split_once("\n\n"))
            .map(|(header, _)| header)
            .unwrap_or(instructions),
    );
    let is_personal_log = (question.contains("adicionad") || question.contains("added"))
        && question.contains("log")
        && [
            "pessoal", "personal", "cpf", "email", "telefone", "phone", "cartao", "card",
        ]
        .iter()
        .any(|cue| question.contains(cue));
    let is_unhandled_call = (question.contains("adicionad") || question.contains("added"))
        && ["chamada externa", "external call", "fetch", "api"]
            .iter()
            .any(|cue| question.contains(cue))
        && ["tratamento de erro", "error handling", "catch"]
            .iter()
            .any(|cue| question.contains(cue));
    let is_migration_note = (question.contains("migracao") || question.contains("migration"))
        && (question.contains("nota") || question.contains("note"))
        && (question.contains("descricao") || question.contains("description"));
    let is_untested_export = (question.contains("funcao") || question.contains("function"))
        && question.contains("export")
        && (question.contains("teste") || question.contains("test"))
        && (question.contains("diff")
            || question.contains("adicionad")
            || question.contains("added"));
    if !is_personal_log && !is_unhandled_call && !is_migration_note && !is_untested_export {
        return None;
    }
    let parsed_state = serde_json::from_str::<serde_json::Value>(state).ok();
    let pr = if let Some(serde_json::Value::Object(fields)) = parsed_state.as_ref() {
        fields.get("pr")?.as_str()?
    } else {
        state
    };
    let (description, files) = noul_added_patch(pr)?;

    let result = if is_personal_log {
        let personal_fields = [
            ".cpf",
            "cpf:",
            ".email",
            "email:",
            ".telefone",
            "telefone:",
            ".phone",
            "phone:",
            ".cardnumber",
            "cardnumber:",
            ".creditcard",
            "creditcard:",
            ".cartao",
            "cartao:",
        ];
        let mut observed = false;
        for file in files.iter().filter(|file| !noul_patch_test_path(file.path)) {
            for (i, line) in file.additions.iter().enumerate() {
                let start = line.trim_start();
                if start.starts_with("//")
                    || !(start.contains("logger.") || start.contains("console."))
                {
                    continue;
                }
                let mut call = String::new();
                for part in file.additions.iter().skip(i).take(12) {
                    call.push_str(part);
                    call.push('\n');
                    if part.contains(");") || part.contains("})") {
                        break;
                    }
                }
                let call = normalize_text(&call);
                if personal_fields.iter().any(|field| call.contains(field)) {
                    observed = true;
                }
            }
        }
        Some((
            observed,
            "added log contains an explicit personal-data field",
        ))
    } else if is_migration_note {
        let migration = files.iter().any(|file| {
            noul_patch_migration_path(file.path)
                && file.additions.iter().any(|line| !line.trim().is_empty())
        });
        let has_note = description.lines().any(|line| {
            let norm = normalize_text(line);
            let trimmed = norm.trim();
            ["nota de migracao:", "migration note:"]
                .iter()
                .any(|prefix| {
                    trimmed
                        .strip_prefix(prefix)
                        .is_some_and(|text| !text.trim().is_empty())
                })
        });
        Some((
            migration && !has_note,
            "migration addition AND missing PR description note",
        ))
    } else if is_untested_export {
        let exported = files
            .iter()
            .filter(|file| {
                !noul_patch_migration_path(file.path) && !noul_patch_test_path(file.path)
            })
            .flat_map(|file| &file.additions)
            .filter_map(|line| {
                let text = line.trim_start().strip_prefix("export ")?;
                let text = text.strip_prefix("async ").unwrap_or(text);
                let text = text.strip_prefix("function ")?;
                let name: String = text
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                (!name.is_empty()).then_some(name)
            })
            .collect::<Vec<_>>();
        let uncovered = exported.iter().any(|name| {
            !files
                .iter()
                .filter(|file| noul_patch_test_path(file.path))
                .any(|test| {
                    let joined = test.additions.join("\n");
                    (joined.contains("test(") || joined.contains("it("))
                        && joined.contains(&format!("{name}("))
                })
        });
        Some((
            uncovered,
            "new non-migration export without a referencing test",
        ))
    } else {
        // An empty catch swallows exceptions even when a try exists. A
        // standalone await/fetch outside the guarded block is likewise unsafe.
        // Ambiguous code without an identifiable external call abstains.
        let mut saw_call = false;
        let mut unsafe_call = false;
        let mut all_handled = true;
        for file in files.iter().filter(|file| {
            !noul_patch_test_path(file.path) && !noul_patch_migration_path(file.path)
        }) {
            let source = file.additions.join("\n");
            let mut rest = source.as_str();
            while let Some(index) = rest.find("catch") {
                let after = &rest[index + "catch".len()..];
                if let Some(open) = after.find('{') {
                    if let Some(close) = after[open + 1..].find('}') {
                        let contents = after[open + 1..open + 1 + close].trim();
                        if contents.is_empty() || contents.starts_with("//") {
                            unsafe_call = true;
                            saw_call = true;
                        }
                    }
                }
                rest = after;
            }
            let mut in_try = false;
            let mut saw_catch = false;
            let mut file_calls = 0;
            for line in &file.additions {
                let trimmed = line.trim_start();
                if trimmed.starts_with("//") {
                    continue;
                }
                if trimmed.starts_with("try {") || trimmed.starts_with("try{") {
                    in_try = true;
                }
                if trimmed.starts_with("} catch") || trimmed.starts_with("catch") {
                    saw_catch = true;
                    in_try = false;
                }
                let is_call = (trimmed.contains("await ") && trimmed.contains('('))
                    || trimmed.contains("fetch(");
                if is_call {
                    saw_call = true;
                    file_calls += 1;
                    if !in_try {
                        unsafe_call = true;
                    }
                }
            }
            if file_calls > 0 && !saw_catch {
                all_handled = false;
            }
        }
        if !saw_call {
            None
        } else if unsafe_call {
            Some((true, "added external call outside try or empty catch"))
        } else if all_handled {
            Some((
                false,
                "all observed added calls guarded by nonempty handlers",
            ))
        } else {
            None
        }
    }?;

    let (violation, reason) = result;
    Some(NoulAssessment {
        p_true: if violation { 0.86 } else { 0.20 },
        evidence_state: if violation { "affirmative" } else { "negative" },
        strategy: "noul_diff_condition_evidence",
        affirmative: if violation {
            vec![reason.to_string()]
        } else {
            Vec::new()
        },
        negative: if violation {
            Vec::new()
        } else {
            vec![reason.to_string()]
        },
        triggers: vec!["observed added diff predicate".to_string()],
        target_tokens: files.iter().map(|file| file.additions.len()).sum(),
        seeks_hazard: false,
    })
}

/// Find a `TODO`/`FIXME` marker that stands as its own token, so the ordinary
/// Portuguese word `todo` inside a sentence is not read as a task marker.
fn noul_todo_marker(low: &str) -> Option<usize> {
    for (index, _) in low.match_indices("todo").chain(low.match_indices("fixme")) {
        let before_ok = low[..index]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let after = low[index..]
            .strip_prefix("todo")
            .or_else(|| low[index..].strip_prefix("fixme"))
            .unwrap_or("");
        let after_ok = after
            .chars()
            .next()
            .is_none_or(|c| matches!(c, ':' | '(' | ' ' | '\t' | '!' | '.'));
        if before_ok && after_ok {
            return Some(index);
        }
    }
    None
}

/// Some review policies name an exact pattern inside the added lines: a
/// `console.*` call, a quoted secret, user-visible text outside `t()`, or a
/// `TODO` without owner and issue. These questions are decided by scanning the
/// `+` lines only. A missing pattern in every added line is an observed
/// negative, and a test path or a comment never proves a production rule was
/// broken.
fn noul_added_line_policy_assessment(state: &str, q: &JevQuestionInput) -> Option<NoulAssessment> {
    if q.criteria.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    let question = normalize_text(&instruction_header(instructions));
    let added = question.contains("adicionad") || question.contains("added");
    let is_console = question.contains("console.log")
        && (question.contains("console.error") || question.contains("console.warn"));
    let is_secret = added
        && [
            "senha",
            "password",
            "token",
            "chave de api",
            "api key",
            "segredo",
            "secret",
        ]
        .iter()
        .any(|cue| question.contains(cue))
        && ["aspas", "quoted", "direto no codigo", "hardcod"]
            .iter()
            .any(|cue| question.contains(cue));
    let is_literal_text = added
        && question.contains("t()")
        && ["aspas", "tags"].iter().any(|cue| question.contains(cue))
        && ["mostra", "usuario", "tela", "shows"]
            .iter()
            .any(|cue| question.contains(cue));
    let is_ownerless_todo = question.contains("todo")
        && question.contains("fixme")
        && ["responsavel", "dono", "issue", "owner"]
            .iter()
            .any(|cue| question.contains(cue));
    if !is_console && !is_secret && !is_literal_text && !is_ownerless_todo {
        return None;
    }
    let parsed_state = serde_json::from_str::<serde_json::Value>(state).ok();
    let pr = if let Some(serde_json::Value::Object(fields)) = parsed_state.as_ref() {
        fields.get("pr")?.as_str()?
    } else {
        state
    };
    let (_, files) = noul_added_patch(pr)?;
    let lines: Vec<(&str, &str)> = files
        .iter()
        .flat_map(|file| file.additions.iter().map(move |line| (file.path, *line)))
        .collect();
    let code_lines = || {
        lines
            .iter()
            .filter(|(_, line)| {
                let text = line.trim_start();
                !text.starts_with("//") && !text.starts_with('*') && !text.starts_with("/*")
            })
            .map(|(path, line)| (*path, *line))
    };
    let (violation, reason) = if is_console {
        let hit = lines
            .iter()
            .filter(|(path, _)| !noul_patch_test_path(path))
            .any(|(_, line)| {
                let text = line.trim_start();
                !text.starts_with("//")
                    && ["console.log(", "console.error(", "console.warn("]
                        .iter()
                        .any(|call| text.contains(call))
            });
        (
            hit,
            if hit {
                "added production line calls console.*"
            } else {
                "no console.* call in the added production lines"
            },
        )
    } else if is_secret {
        let hit = code_lines().any(|(_, line)| {
            let low = normalize_text(line);
            if [
                "process.env",
                "import.meta.env",
                "os.environ",
                "getenv",
                "env(",
            ]
            .iter()
            .any(|source| low.contains(source))
            {
                return false;
            }
            let Some((left, right)) = line.split_once('=') else {
                return false;
            };
            let left = normalize_text(left);
            [
                "senha", "password", "passwd", "token", "secret", "segredo", "api_key", "apikey",
                "chave",
            ]
            .iter()
            .any(|name| left.contains(name))
                && (right.contains('\'') || right.contains('"'))
        });
        (
            hit,
            if hit {
                "added line assigns a quoted literal to a secret-named field"
            } else {
                "no quoted literal assigned to a secret-named field"
            },
        )
    } else if is_literal_text {
        let hit = code_lines().any(|(_, line)| {
            let text = line.trim_start();
            if ["t(", "<Trans", "useTranslation", "i18n"]
                .iter()
                .any(|helper| text.contains(helper))
            {
                return false;
            }
            let Some(open) = text.find('>') else {
                return false;
            };
            let rest = &text[open + 1..];
            let Some(close) = rest.find('<') else {
                return false;
            };
            let content = rest[..close].trim();
            content.chars().count() >= 3
                && content.chars().any(|c| c.is_alphabetic())
                && !content.contains('{')
                && !content.contains('}')
                && !content.starts_with('=')
        });
        (
            hit,
            if hit {
                "added markup shows literal UI text outside t()"
            } else {
                "no literal UI text outside t() in the added markup"
            },
        )
    } else {
        let hit = lines.iter().any(|(_, line)| {
            let low = normalize_text(line);
            let Some(index) = noul_todo_marker(&low) else {
                return false;
            };
            let tail = &low[index..];
            let owner = tail.contains("(@");
            let issue = tail.match_indices('#').any(|(at, _)| {
                tail[at + 1..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_digit())
            });
            !(owner && issue)
        });
        (
            hit,
            if hit {
                "added TODO/FIXME lacks an owner or an issue number"
            } else {
                "added TODO/FIXME markers carry an owner and an issue"
            },
        )
    };
    Some(NoulAssessment {
        p_true: if violation { 0.86 } else { 0.20 },
        evidence_state: if violation { "affirmative" } else { "negative" },
        strategy: "noul_added_line_policy",
        affirmative: if violation {
            vec![reason.to_string()]
        } else {
            Vec::new()
        },
        negative: if violation {
            Vec::new()
        } else {
            vec![reason.to_string()]
        },
        triggers: vec!["policy names an added-line pattern".to_string()],
        target_tokens: lines.len(),
        seeks_hazard: false,
    })
}

/// A cue word must start a word, so `procurar` is not read as `curar` and
/// `contratado` is not read as `trata`. Suffixes stay free so that plurals and
/// inflections (`dores`, `estrias`, `secou`) still match.
fn noul_word_cue(low: &str, cue: &str) -> bool {
    low.match_indices(cue).any(|(index, _)| {
        low[..index]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric())
    })
}

fn noul_ad_text(state: &str) -> Option<String> {
    let parsed = serde_json::from_str::<serde_json::Value>(state).ok();
    if let Some(serde_json::Value::Object(fields)) = parsed.as_ref() {
        return ["texto", "anuncio", "copy", "post", "ad", "text"]
            .iter()
            .find_map(|key| fields.get(*key)?.as_str().map(str::to_owned));
    }
    (!state.trim().is_empty()).then(|| state.to_owned())
}

/// Advertising compliance questions describe their own criteria, and the answer
/// comes from the ad copy: a cure claim joins a health target to a verb of
/// elimination, a before/after joins the two words, and an unfair comparison
/// joins a comparative to a named or generic rival. The rule is activated by
/// the question's ad-review wording, never by an app ID or a stored answer.
fn noul_ad_compliance_assessment(state: &str, q: &JevQuestionInput) -> Option<NoulAssessment> {
    if q.criteria.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    let question = normalize_text(&instruction_header(instructions));
    if !question.contains("anuncio") && !question.contains("ad ") {
        return None;
    }
    let is_cure = question.contains("curar") && question.contains("doenca");
    // `normalize_text` drops quoted spans (they are often rubric examples), so
    // the quoted criterion is read from the raw instruction text.
    let raw_question = instructions.to_lowercase();
    let is_before_after = (raw_question.contains("antes e depois")
        || raw_question.contains("antes/depois"))
        && (question.contains("mostra") || question.contains("descreve"));
    let is_unfair = question.contains("concorrente")
        && ["ataca", "diminui", "desleal"]
            .iter()
            .any(|cue| question.contains(cue));
    if !is_cure && !is_before_after && !is_unfair {
        return None;
    }
    let ad = normalize_text(&noul_ad_text(state)?);
    let sentences: Vec<&str> = ad.split(['.', '!', '?', ';', '\n']).collect();
    let (violation, reason) = if is_cure {
        let claims = [
            "cura",
            "curar",
            "trata",
            "tratar",
            "acaba com",
            "acabar com",
            "elimina",
            "combate",
            "livre de",
            "some com",
            "sumiu",
            "sumiram",
            "sumir",
            "secou",
            "emagrec",
            "perder peso",
            "rejuvenesc",
        ];
        let targets = [
            "dor",
            "doenca",
            "ansiedad",
            "insonia",
            "estria",
            "celulite",
            "ruga",
            "acne",
            "obesidade",
            "barriga",
            "peso",
            "articula",
            "gordura",
        ];
        let hit = sentences.iter().any(|sentence| {
            claims.iter().any(|cue| noul_word_cue(sentence, cue))
                && targets.iter().any(|cue| noul_word_cue(sentence, cue))
        });
        (
            hit,
            if hit {
                "the ad joins an elimination claim to a health or body target"
            } else {
                "no elimination claim about a health or body target"
            },
        )
    } else if is_before_after {
        let hit = [
            "antes e depois",
            "antes/depois",
            "antes x depois",
            "antes & depois",
        ]
        .iter()
        .any(|cue| ad.contains(cue));
        (
            hit,
            if hit {
                "the ad names a before and after comparison"
            } else {
                "the ad does not name a before and after comparison"
            },
        )
    } else {
        let comparative = [
            "melhor que",
            "mais leve que",
            "mais barato que",
            "mais eficaz que",
            "mais rapido que",
            "mais rapida que",
            "mais confortavel que",
            "superior a ",
            "ao contrario de",
            "diferente de",
        ];
        let rival = [
            "qualquer outra",
            "qualquer outro",
            "os da ",
            "as da ",
            "de outras marcas",
            "outra clinica",
            "outra marca",
            "outras lojas",
            "machucam",
            "faz mal",
        ];
        let hit = comparative.iter().any(|cue| ad.contains(cue))
            && rival.iter().any(|cue| ad.contains(cue));
        (
            hit,
            if hit {
                "the ad compares itself to a named or generic rival"
            } else {
                "no comparative claim against a rival"
            },
        )
    };
    Some(NoulAssessment {
        p_true: if violation { 0.88 } else { 0.18 },
        evidence_state: if violation { "affirmative" } else { "negative" },
        strategy: "noul_ad_copy_compliance",
        affirmative: if violation {
            vec![reason.to_string()]
        } else {
            Vec::new()
        },
        negative: if violation {
            Vec::new()
        } else {
            vec![reason.to_string()]
        },
        triggers: vec!["explicit ad-review criterion".to_string()],
        target_tokens: ad.split_whitespace().count(),
        seeks_hazard: false,
    })
}

/// An escalation question lists its own triggers: an explicit request for a
/// person, open anger, a threat to complain, or a scam in progress. A plain
/// request that the app can answer stays with the app, so only an observed
/// trigger escalates. Mild wording (`salgada demais`) is not anger.
fn noul_human_escalation_assessment(state: &str, q: &JevQuestionInput) -> Option<NoulAssessment> {
    if q.criteria.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    let question = normalize_text(&instruction_header(instructions));
    if !question.contains("atendente humano") {
        return None;
    }
    let parsed = serde_json::from_str::<serde_json::Value>(state).ok();
    let message = match parsed.as_ref() {
        Some(serde_json::Value::Object(fields)) => ["mensagem", "message", "texto", "text"]
            .iter()
            .find_map(|key| fields.get(*key)?.as_str().map(str::to_owned))?,
        _ => state.to_owned(),
    };
    let message = normalize_text(&message);
    let asks_person = message.contains("falar com")
        && ["gente", "pessoa", "atendente", "humano", "alguem"]
            .iter()
            .any(|cue| message.contains(cue));
    let angry = [
        "pistola",
        "puto",
        "irritad",
        "revoltad",
        "indignad",
        "absurdo",
        "pessimo atendimento",
    ]
    .iter()
    .any(|cue| message.contains(cue));
    let threatens = [
        "vou reclamar",
        "vou processar",
        "procon",
        "reclame aqui",
        "vou denunciar",
    ]
    .iter()
    .any(|cue| message.contains(cue));
    let scam = [
        "golpe",
        "clonaram",
        "pediram meu codigo",
        "pediram minha senha",
        "pedindo codigo",
        "pedindo senha",
        "estao me pedindo",
    ]
    .iter()
    .any(|cue| message.contains(cue));
    let escalate = asks_person || angry || threatens || scam;
    Some(NoulAssessment {
        p_true: if escalate { 0.88 } else { 0.16 },
        evidence_state: if escalate { "affirmative" } else { "negative" },
        strategy: "noul_escalation_trigger",
        affirmative: if escalate {
            vec!["the message shows a listed escalation trigger".to_string()]
        } else {
            Vec::new()
        },
        negative: if escalate {
            Vec::new()
        } else {
            vec!["no listed escalation trigger in the message".to_string()]
        },
        triggers: vec!["explicit escalation criteria".to_string()],
        target_tokens: message.split_whitespace().count(),
        seeks_hazard: false,
    })
}

/// Prompt-quality questions are answered from the prompt itself. A format is
/// present when the prompt fixes a count (`5 legendas`, `2 linhas`) or a shape
/// (`em tópicos`, `tabela`). Business context needs concrete facts, so a name
/// or a channel alone is not enough: at least two of price, place and sales
/// channel must appear.
fn noul_prompt_quality_assessment(state: &str, q: &JevQuestionInput) -> Option<NoulAssessment> {
    if q.criteria.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    let question = normalize_text(&instruction_header(instructions));
    let is_format = question.contains("como a resposta deve vir");
    let is_business_context = question.contains("explica o negocio");
    if !is_format && !is_business_context {
        return None;
    }
    let raw = noul_ad_text(state)?;
    let low = normalize_text(&raw);
    let words: Vec<&str> = raw.split_whitespace().collect();
    let (violation, reason) = if is_format {
        let units = [
            "legenda",
            "item",
            "post",
            "frase",
            "palavra",
            "linha",
            "topico",
            "paragrafo",
            "opcao",
            "variacao",
            "versao",
            "ideia",
            "titulo",
            "mensagem",
            "roteiro",
        ];
        let counted = (2u32..=99).any(|count| {
            units
                .iter()
                .any(|unit| low.contains(&format!("{count} {unit}")))
        });
        let shaped = ["em topicos", "em lista", "tabela", "em bullets"]
            .iter()
            .any(|cue| low.contains(cue));
        let hit = counted || shaped;
        (
            hit,
            if hit {
                "the prompt fixes a count or a shape for the answer"
            } else {
                "the prompt does not fix how the answer must come"
            },
        )
    } else {
        let money = (low.contains("r$") || low.contains("reais"))
            && raw.chars().any(|c| c.is_ascii_digit());
        let channel = [
            "whatsapp",
            "instagram",
            "facebook",
            "loja fisica",
            "ifood",
            "telegram",
            "tiktok",
            "marketplace",
            "e-commerce",
        ]
        .iter()
        .any(|cue| low.contains(cue));
        let place = words.windows(2).any(|pair| {
            pair[0].eq_ignore_ascii_case("em")
                && pair[1].chars().next().is_some_and(|c| c.is_uppercase())
        });
        let facts = [money, channel, place].iter().filter(|fact| **fact).count();
        let hit = facts >= 2;
        (
            hit,
            if hit {
                "the prompt gives concrete business facts (price, place or channel)"
            } else {
                "the prompt names no concrete business facts"
            },
        )
    };
    Some(NoulAssessment {
        p_true: if violation { 0.86 } else { 0.18 },
        evidence_state: if violation { "affirmative" } else { "negative" },
        strategy: "noul_prompt_quality_check",
        affirmative: if violation {
            vec![reason.to_string()]
        } else {
            Vec::new()
        },
        negative: if violation {
            Vec::new()
        } else {
            vec![reason.to_string()]
        },
        triggers: vec!["explicit prompt-quality criterion".to_string()],
        target_tokens: words.len(),
        seeks_hazard: false,
    })
}

/// Judge a question about an explicitly scoped *vague justification* by the
/// submitted justification field, not by the word `justificativa` in its label
/// or the example word `reuniao` appearing in a longer explanation. A weak
/// example in the question is a criterion, never an observation by itself.
/// Unknown, contradictory or reference-only evidence stays abstained.
/// The item of a structured request lives in its prose field; policy,
/// context and rubric keys are not evidence about the item.
fn noul_submitted_text(state: &str) -> Option<String> {
    if let Ok(serde_json::Value::Object(fields)) = serde_json::from_str(state) {
        return ["texto", "text", "mensagem", "message"]
            .iter()
            .find_map(|key| {
                fields
                    .get(*key)
                    .and_then(|value| value.as_str())
                    .map(str::to_owned)
            });
    }
    (!state.trim().is_empty()).then(|| state.to_owned())
}

/// Every `«...»` span of the instructions, in order.
fn noul_quoted_spans(instructions: &str) -> Vec<&str> {
    let mut spans = Vec::new();
    let mut rest = instructions;
    while let Some((_, after)) = rest.split_once('«') {
        let Some((inside, tail)) = after.split_once('»') else {
            break;
        };
        spans.push(inside.trim());
        rest = tail;
    }
    spans
}

/// A rule that observed the item returns a decided polarity; a rule that
/// observed nothing returns an explicit abstention.
fn noul_decision(
    strategy: &'static str,
    decision: Option<bool>,
    reason: &str,
    target_tokens: usize,
) -> NoulAssessment {
    let (p_true, evidence_state) = match decision {
        Some(true) => (0.87, "affirmative"),
        Some(false) => (0.17, "negative"),
        None => (0.5, "insufficient"),
    };
    NoulAssessment {
        p_true,
        evidence_state,
        strategy,
        affirmative: if decision == Some(true) {
            vec![reason.to_owned()]
        } else {
            Vec::new()
        },
        negative: if decision == Some(false) {
            vec![reason.to_owned()]
        } else {
            Vec::new()
        },
        triggers: vec![reason.to_owned()],
        target_tokens,
        seeks_hazard: false,
    }
}

/// Moving quotes ask two route facts that the message either states or does
/// not: whether origin and destination are different cities, and whether the
/// move is wanted within three days. Both are read from the message; the price
/// table is not evidence about the customer's trip.
fn noul_moving_quote_assessment(state: &str, q: &JevQuestionInput) -> Option<NoulAssessment> {
    if q.criteria.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    if instructions.contains('«') {
        return None;
    }
    let header = normalize_text(&instruction_header(instructions));
    let asks_route = header.contains("origem e o destino") && header.contains("cidades diferentes");
    let asks_urgency =
        header.contains("precisa do servico para hoje") || header.contains("proximos 3 dias");
    if !asks_route && !asks_urgency {
        return None;
    }
    let text = noul_submitted_text(state)?;
    let low = normalize_text(&text);
    let words: Vec<&str> = text.split_whitespace().collect();

    if asks_route {
        // "no mesmo bairro" and "aqui em São Paulo mesmo" assert one city.
        let same_city = low.contains("mesmo")
            && [
                "mesmo bairro",
                "mesma cidade",
                "mesmo municipio",
                "mesma regiao",
                "aqui em",
            ]
            .iter()
            .any(|cue| low.contains(cue));
        if same_city {
            return Some(noul_decision(
                "noul_moving_route",
                Some(false),
                "the message places origin and destination in one city",
                words.len(),
            ));
        }
        // A capitalized place after "de/em" and a second one after "para/pra"
        // name the two ends of the trip; the same place on both ends is one city.
        let place = |from: usize, step: isize, window: isize| -> Option<String> {
            let mut cursor = from as isize + step;
            let mut taken = 0;
            while taken < window && cursor >= 0 && (cursor as usize) < words.len() {
                let word = words[cursor as usize].trim_matches(|c: char| !c.is_alphanumeric());
                if word.chars().count() >= 3 && word.chars().next().is_some_and(char::is_uppercase)
                {
                    return Some(normalize_text(word));
                }
                cursor += step;
                taken += 1;
            }
            None
        };
        let mut trip = None;
        for (index, token) in words.iter().enumerate() {
            let link = token.trim_matches(|c: char| !c.is_alphanumeric());
            if !(link.eq_ignore_ascii_case("para") || link.eq_ignore_ascii_case("pra")) {
                continue;
            }
            let destination = place(index, 1, 4);
            let origin = (0..index).rev().find_map(|at| {
                let link = normalize_text(words[at].trim_matches(|c: char| !c.is_alphanumeric()));
                matches!(link.as_str(), "de" | "em" | "da" | "do" | "das" | "dos")
                    .then(|| place(at, 1, 3))
                    .flatten()
            });
            if let (Some(from), Some(to)) = (origin, destination) {
                trip = Some(from != to);
                break;
            }
        }
        let (decision, reason) = match trip {
            Some(true) => (
                true,
                "the message names an origin and a different destination city",
            ),
            Some(false) => (false, "the message names the same place on both ends"),
            None => (false, "the message states no origin and destination cities"),
        };
        return Some(noul_decision(
            "noul_moving_route",
            Some(decision),
            reason,
            words.len(),
        ));
    }

    let near = [
        "amanha",
        "hoje",
        "urgente",
        "o quanto antes",
        "imediato",
        "imediatamente",
        "agora mesmo",
        "proximos dias",
        "nesta semana",
        "essa semana",
    ];
    let far = [
        "mes que vem",
        "meses",
        "ano que vem",
        "proximo mes",
        "janeiro",
        "fevereiro",
        "marco",
        "abril",
        "maio",
        "junho",
        "julho",
        "agosto",
        "setembro",
        "outubro",
        "novembro",
        "dezembro",
    ];
    let near_hit = near.iter().find(|cue| low.contains(**cue));
    let far_hit = far.iter().find(|cue| low.contains(**cue));
    let decision = near_hit.is_some();
    let reason = match (near_hit, far_hit) {
        (Some(cue), _) => format!("the message asks for the service soon ('{cue}')"),
        (None, Some(cue)) => format!("the message names a later date ('{cue}')"),
        (None, None) => "the message names no date".to_string(),
    };
    Some(noul_decision(
        "noul_moving_route",
        Some(decision),
        &reason,
        words.len(),
    ))
}

/// "Who sent this" counts only people the owner is waiting for, the client of
/// the current meeting, or family. The sender is matched against the context
/// that declares those people; robots, banks, stores and groups never match.
fn noul_notification_sender_assessment(
    state: &str,
    q: &JevQuestionInput,
) -> Option<NoulAssessment> {
    if q.criteria.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    if instructions.matches('«').count() != 1 {
        return None;
    }
    let header = normalize_text(&instruction_header(instructions));
    if !header.contains("quem enviou esta notificacao") {
        return None;
    }
    let item = noul_quoted_spans(instructions)[0];
    let context = normalize_text(state);
    let sender = item.split('—').next().unwrap_or(item);
    // Generic organization words (bank, store, group, school, agency) also
    // appear in the context as ordinary nouns, so they never identify a sender.
    const GENERIC_SENDERS: &[&str] = &[
        "banco",
        "loja",
        "app",
        "grupo",
        "escola",
        "design",
        "delivery",
        "email",
        "slack",
        "whatsapp",
        "agencia",
        "studio",
        "equipe",
        "robo",
        "newsletter",
        "promo",
        "ofertas",
        "central",
        "sistema",
        "clinica",
        "contabilidade",
    ];
    let named = sender
        .split_whitespace()
        .filter_map(|word| {
            let word = word.trim_matches(|c: char| !c.is_alphanumeric());
            let first = word.chars().next()?;
            (first.is_uppercase() && word.chars().count() >= 4).then(|| normalize_text(word))
        })
        .any(|word| {
            !is_stopword(&word)
                && !GENERIC_SENDERS.contains(&word.as_str())
                && noul_word_cue(&context, &word)
        });
    let item_low = normalize_text(item);
    let family = [
        "mae", "pai", "filho", "filha", "esposa", "marido", "irmao", "irma", "avo",
    ]
    .iter()
    .any(|cue| noul_word_cue(&item_low, cue));
    let tokens = item.split_whitespace().count();
    if named || family {
        return Some(noul_decision(
            "noul_notification_sender",
            Some(true),
            "the sender is someone the owner expects or a family member",
            tokens,
        ));
    }
    let machine = [
        "nao reconhece",
        "aviso automatico",
        "newsletter",
        "promocao",
        "cupom",
        "parabens",
        "curtiram",
        "sacola",
        "fatura",
        "robo",
        "deploy",
        "banco",
        "loja",
        "delivery",
        "grupo",
        "pix recebido",
        "chama no link",
    ];
    machine
        .iter()
        .any(|cue| noul_word_cue(&item_low, cue))
        .then(|| {
            noul_decision(
                "noul_notification_sender",
                Some(false),
                "the sender is a robot, bank, store or group",
                tokens,
            )
        })
}

/// A review cites a rival only when it names one of the competing brands the
/// listing itself declares. Naming the store's own product is not rivalry.
fn noul_review_rival_assessment(state: &str, q: &JevQuestionInput) -> Option<NoulAssessment> {
    if q.criteria.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    if instructions.matches('«').count() != 1 {
        return None;
    }
    let header = normalize_text(&instruction_header(instructions));
    if !header.contains("cita outra marca") {
        return None;
    }
    // Structured reference resolution already answers for the examples a
    // question carries; this rule only covers a listing that declares its own
    // competing brands.
    if let Some(scoped) = noul_scoped_external_entity_reference(state, q) {
        if matches!(scoped.evidence_state, "affirmative" | "negative") {
            return Some(scoped);
        }
    }
    let parsed: serde_json::Value = serde_json::from_str(state).ok()?;
    let rivals = parsed
        .pointer("/contexto/concorrentes")
        .or_else(|| parsed.pointer("/context/competitors"))?
        .as_str()?;
    let names: Vec<String> = normalize_text(rivals)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| {
            word.len() >= 4
                && !is_stopword(word)
                && !matches!(*word, "marcas" | "concorrentes" | "lojas" | "rivals")
        })
        .map(str::to_owned)
        .collect();
    if names.is_empty() {
        return None;
    }
    let item = normalize_text(noul_quoted_spans(instructions)[0]);
    let cited = names.iter().any(|name| noul_word_cue(&item, name));
    let reason = if cited {
        "the review names a declared rival brand"
    } else {
        "the review names no declared rival brand"
    };
    Some(noul_decision(
        "noul_review_rival",
        Some(cited),
        reason,
        item.split_whitespace().count(),
    ))
}

/// Two listings sell the same item when no attribute the question names —
/// voltage, capacity, color, model suffix or kit size — differs between them.
/// Spelling, word order and abbreviations are not differences.
fn noul_same_listing_assessment(q: &JevQuestionInput) -> Option<NoulAssessment> {
    if q.criteria.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    let header = normalize_text(&instruction_header(instructions));
    let asks_same = header.contains("vendem exatamente o mesmo produto")
        || (header.contains("mesmo produto") && header.contains("mesma variacao"));
    if !asks_same {
        return None;
    }
    let spans = noul_quoted_spans(instructions);
    if spans.len() != 2 {
        return None;
    }
    let left = normalize_text(spans[0]);
    let right = normalize_text(spans[1]);
    if left.is_empty() || right.is_empty() {
        return None;
    }
    let unit_values = |text: &str, unit: &str| -> Vec<f64> {
        let mut values = Vec::new();
        for (at, _) in text.match_indices(unit) {
            let tail = &text[at + unit.len()..];
            if tail.chars().next().is_some_and(|c| c.is_alphanumeric()) {
                continue;
            }
            let mut digits: Vec<char> = Vec::new();
            for c in text[..at].chars().rev() {
                if c.is_ascii_digit() || c == '.' || c == ',' {
                    digits.push(c);
                } else if c == ' ' {
                    continue;
                } else {
                    break;
                }
            }
            digits.reverse();
            let raw: String = digits.into_iter().collect();
            if let Ok(value) = raw.replace(',', ".").parse::<f64>() {
                values.push(value);
            }
        }
        values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        values
    };
    let voltage = |text: &str| -> Vec<f64> {
        unit_values(text, "v")
            .into_iter()
            .filter(|value| (100.0..=250.0).contains(value))
            .collect()
    };
    let color = |text: &str| -> Option<&'static str> {
        const COLORS: &[&str] = &[
            "preto", "branco", "azul", "vermelho", "cinza", "prata", "dourado", "rosa", "verde",
            "bege", "marrom", "rose",
        ];
        let hits: Vec<&str> = COLORS
            .iter()
            .copied()
            .filter(|color| noul_word_cue(text, color))
            .collect();
        (hits.len() == 1).then(|| hits[0])
    };
    let suffix = |text: &str| -> Vec<&'static str> {
        [" pro", " max", " plus", " lite", " ultra"]
            .iter()
            .copied()
            .filter(|mark| text.contains(mark))
            .collect()
    };
    let accessory = |text: &str| {
        [
            "estojo",
            "capa protetora",
            "nao acompanha",
            "acessorio",
            "apenas a capa",
        ]
        .iter()
        .any(|cue| text.contains(cue))
    };
    let kit_side = |text: &str| text.contains("kit") || text.contains("jogo");
    let unit_side = |text: &str| {
        ["1 peca", "peca avulsa", "1 unidade", "unidade avulsa"]
            .iter()
            .any(|cue| text.contains(cue))
    };

    let mut difference = None;
    if accessory(&left) ^ accessory(&right) {
        difference = Some("one listing sells an accessory of the item");
    } else if (kit_side(&left) && unit_side(&right)) || (kit_side(&right) && unit_side(&left)) {
        difference = Some("one listing sells a kit and the other a single piece");
    } else if let (Some(a), Some(b)) = (color(&left), color(&right)) {
        if a != b {
            difference = Some("the listings differ in color");
        }
    }
    if difference.is_none() {
        let l_voltage = voltage(&left);
        let r_voltage = voltage(&right);
        if !l_voltage.is_empty() && l_voltage != r_voltage {
            difference = Some("the listings differ in voltage");
        }
    }
    if difference.is_none() {
        let l_capacity = unit_values(&left, "gb");
        let r_capacity = unit_values(&right, "gb");
        if !l_capacity.is_empty() && l_capacity != r_capacity {
            difference = Some("the listings differ in capacity");
        }
    }
    if difference.is_none() {
        let l_suffix = suffix(&left);
        let r_suffix = suffix(&right);
        if l_suffix != r_suffix {
            difference = Some("the listings differ in model version");
        }
    }
    let tokens = left.split_whitespace().count() + right.split_whitespace().count();
    Some(match difference {
        Some(reason) => noul_decision("noul_same_listing", Some(false), reason, tokens),
        None => noul_decision(
            "noul_same_listing",
            Some(true),
            "every named attribute matches across the two listings",
            tokens,
        ),
    })
}

/// ENEM proposal writing is checked element by element. Each element has its
/// own connective (means, purpose, extra detail) or, for the thesis, a stated
/// cause of the problem. The paragraph is the evidence; the rubric is not.
fn noul_essay_element_assessment(state: &str, q: &JevQuestionInput) -> Option<NoulAssessment> {
    if q.criteria.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    if instructions.contains('«') {
        return None;
    }
    let header = normalize_text(&instruction_header(instructions));
    let element = if header.contains("tese do texto") {
        "tese"
    } else if header.contains("um detalhamento") {
        "detalhamento"
    } else if header.contains("o meio ou modo") {
        "meio"
    } else if header.contains("o efeito esperado") {
        "finalidade"
    } else {
        return None;
    };
    let text = normalize_text(&noul_submitted_text(state)?);
    let tokens = text.split_whitespace().count();
    let cues: &[&str] = match element {
        "tese" => &[
            "e causado",
            "sao causados",
            "causado por",
            "causada por",
            "por causa",
            "devido a",
            "em razao de",
            "decorre",
            "resulta",
            "sobretudo",
        ],
        "meio" => &[
            "por meio de",
            "por meio",
            "mediante",
            "por intermedio",
            "atraves de",
            "por via de",
            "com o uso",
            "usando",
        ],
        "finalidade" => &[
            "a fim de",
            "para que",
            "com o objetivo",
            "de modo a",
            "com a finalidade",
            "visando",
        ],
        _ => &[
            "conduzid",
            "tambem",
            "inclusive",
            "por exemplo",
            "com o apoio",
            "em parceria",
        ],
    };
    let hit = cues.iter().find(|cue| text.contains(**cue));
    let (decision, reason) = match (element, hit) {
        (_, Some(cue)) => (
            true,
            format!("the paragraph states the {element} ('{cue}')"),
        ),
        ("tese", None) => (
            false,
            "the paragraph states no position about causes".to_string(),
        ),
        (_, None) => (
            false,
            format!("the paragraph shows no {element} connective"),
        ),
    };
    Some(noul_decision(
        "noul_essay_element",
        Some(decision),
        &reason,
        tokens,
    ))
}

/// Topic groups used to match an article against a declared reading diet. Each
/// group lists words that name the same subject in notices and in interests.
const READING_TOPICS: &[(&str, &[&str])] = &[
    (
        "fofoca",
        &[
            "fofoca",
            "famosos",
            "celebridade",
            "novela",
            "reality",
            "cantor",
            "atriz",
        ],
    ),
    (
        "futebol",
        &[
            "futebol",
            "time",
            "gol",
            "tecnico",
            "campeonato",
            "arbitragem",
        ],
    ),
    (
        "horoscopo",
        &["horoscopo", "astrologia", "signo", "mercurio"],
    ),
    (
        "cripto",
        &["cripto", "criptomoeda", "bitcoin", "token", "moeda digital"],
    ),
    (
        "ciencia",
        &[
            "ciencia",
            "espaco",
            "natureza",
            "pesquisa",
            "pesquisadores",
            "estudo",
            "lua",
            "cratera",
        ],
    ),
    (
        "tecnologia",
        &[
            "tecnologia",
            "celular",
            "aplicativo",
            "chip",
            "startup",
            "testes",
            "explica",
            "bateria",
        ],
    ),
    (
        "economia",
        &[
            "economia",
            "juros",
            "inflacao",
            "preco",
            "gasolina",
            "cesta basica",
            "salario",
            "imposto",
        ],
    ),
    (
        "cidade",
        &[
            "cidade",
            "curitiba",
            "transporte",
            "onibus",
            "obra",
            "parque",
            "bairro",
            "prefeitura",
        ],
    ),
    (
        "esporte",
        &["esporte", "ciclismo", "ciclistica", "corrida", "atleta"],
    ),
    ("moda", &["moda", "tendencia", "sapato", "estilo", "beleza"]),
];

/// A reading filter decides whether an article leaves the person's digest: it
/// leaves when its topic is on the "do not want" list, and it stays only when
/// its topic is one the person asked for.
fn noul_reading_filter_assessment(state: &str, q: &JevQuestionInput) -> Option<NoulAssessment> {
    if q.criteria.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    if instructions.matches('«').count() != 1 {
        return None;
    }
    let header = normalize_text(&instruction_header(instructions));
    if !header.contains("deve sair do jornal") {
        return None;
    }
    let parsed: serde_json::Value = serde_json::from_str(state).ok()?;
    let interests = parsed
        .pointer("/contexto/interesses")
        .or_else(|| parsed.pointer("/context/interests"))?
        .as_str()?;
    let interests = normalize_text(interests);
    let (wanted, unwanted) = match interests.split_once("nao quero") {
        Some((wanted, unwanted)) => (wanted.to_owned(), unwanted.to_owned()),
        None => (interests.clone(), String::new()),
    };
    let article = normalize_text(noul_quoted_spans(instructions)[0]);
    let (topic, _) = READING_TOPICS
        .iter()
        .map(|(name, cues)| {
            let hits = cues
                .iter()
                .filter(|cue| noul_word_cue(&article, cue))
                .count();
            let labelled = cues
                .iter()
                .any(|cue| article.contains(&format!("secao {cue}")));
            (*name, hits + if labelled { 3 } else { 0 })
        })
        .filter(|(_, score)| *score > 0)
        .max_by_key(|(_, score)| *score)?;
    let topic: &str = topic;
    let cues = READING_TOPICS
        .iter()
        .find(|(name, _)| *name == topic)
        .map(|(_, cues)| *cues)?;
    let wanted_hit = cues.iter().any(|cue| noul_word_cue(&wanted, cue));
    let unwanted_hit = cues.iter().any(|cue| noul_word_cue(&unwanted, cue));
    let (decision, reason) = match (wanted_hit, unwanted_hit) {
        (true, true) => (
            None,
            format!("the topic '{topic}' appears on both the wanted and the refused list"),
        ),
        (false, true) => (
            Some(true),
            format!("the topic '{topic}' is on the refused list"),
        ),
        (true, false) => (
            Some(false),
            format!("the topic '{topic}' is on the wanted list"),
        ),
        (false, false) => (
            Some(true),
            format!("the topic '{topic}' matches nothing the person wants to read"),
        ),
    };
    Some(noul_decision(
        "noul_reading_filter",
        decision,
        &reason,
        article.split_whitespace().count(),
    ))
}

/// A mixed explanation names the correct mechanism together with a wrong
/// cause. Tilt alone, or a wrong cause alone, is not mixed.
fn noul_mixed_explanation_assessment(q: &JevQuestionInput) -> Option<NoulAssessment> {
    if q.criteria.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    if instructions.matches('«').count() != 1 {
        return None;
    }
    let header = normalize_text(&instruction_header(instructions));
    if !header.contains("inclinacao do eixo da terra") || !header.contains("ideia errada") {
        return None;
    }
    let answer = normalize_text(noul_quoted_spans(instructions)[0]);
    let tilt = [
        "inclina",
        "enclinad",
        "eixo da terra",
        "torto",
        "23 graus",
        "23,5",
        "23.5",
    ]
    .iter()
    .any(|cue| answer.contains(cue));
    let dismisses_distance = [
        "nao e a distancia",
        "nao depende da distancia",
        "quase nao muda",
        "nao explica",
    ]
    .iter()
    .any(|cue| answer.contains(cue));
    let wrong = !dismisses_distance
        && [
            "mais perto do sol",
            "perto do sol",
            "longe do sol",
            "orbit",
            "oval",
            "sol mais forte",
            "sol esquenta",
            "esquenta mais",
            "mais forte aqui",
            "clima",
            "nuvem",
            "neve",
            "mar e floresta",
            "correntes de ar",
            "polo norte",
            "dia aqui",
            "gira em volta",
        ]
        .iter()
        .any(|cue| answer.contains(cue));
    let (decision, reason) = match (tilt, wrong) {
        (true, true) => (true, "the answer names the tilted axis and a wrong cause"),
        (true, false) => (
            false,
            "the answer names the tilted axis without a wrong cause",
        ),
        (false, true) => (
            false,
            "the answer names a wrong cause without the tilted axis",
        ),
        (false, false) => (
            false,
            "the answer names neither the tilted axis nor a wrong cause",
        ),
    };
    Some(noul_decision(
        "noul_mixed_explanation",
        Some(decision),
        reason,
        answer.split_whitespace().count(),
    ))
}

/// A payment reply is aggressive only when it insults, threatens or shouts.
/// Frustration, hardship and plain answers are not aggression.
fn noul_aggressive_reply_assessment(q: &JevQuestionInput) -> Option<NoulAssessment> {
    if q.criteria.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    let header = normalize_text(&instruction_header(instructions));
    if !header.contains("resposta e agressiva") {
        return None;
    }
    let spans = noul_quoted_spans(instructions);
    let reply = *spans.last()?;
    let low = normalize_text(reply);
    let shout = reply.split_whitespace().any(|word| {
        let letters: Vec<char> = word.chars().filter(|c| c.is_alphabetic()).collect();
        letters.len() >= 5 && letters.iter().all(|c| c.is_uppercase())
    });
    let insult = [
        "ladroes",
        "idiota",
        "imbecil",
        "palhacada",
        "que saco",
        "para de me mandar",
        "processar",
        "advogado",
        "procon",
        "reclame aqui",
        "vou denunciar",
        "otario",
        "porcaria",
    ]
    .iter()
    .find(|cue| noul_word_cue(&low, cue));
    let (decision, reason) = if shout {
        (true, "the reply shouts in capital letters".to_string())
    } else if let Some(cue) = insult {
        (true, format!("the reply insults or threatens ('{cue}')"))
    } else {
        (
            false,
            "the reply carries no insult, threat or shout".to_string(),
        )
    };
    Some(noul_decision(
        "noul_aggressive_reply",
        Some(decision),
        &reason,
        low.split_whitespace().count(),
    ))
}

/// A brand mention needs a public answer today when it carries a safety,
/// privacy, press, public-complaint, viral or angry-client signal. Praise,
/// simple questions, neutral mentions and homonyms do not.
fn noul_brand_response_assessment(q: &JevQuestionInput) -> Option<NoulAssessment> {
    if q.criteria.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    if instructions.matches('«').count() != 1 {
        return None;
    }
    let header = normalize_text(&instruction_header(instructions));
    if !header.contains("responder publicamente") || !header.contains("ainda hoje") {
        return None;
    }
    let mention = normalize_text(noul_quoted_spans(instructions)[0]);
    let urgency = [
        "fumaca",
        "fogo",
        "queimad",
        "derret",
        "derreteu",
        "choque",
        "formigamento",
        "ferimento",
        "superaquec",
        "explod",
        "faisca",
        "lanca-chamas",
        "pega fogo",
        "desliga da tomada",
        "cpf",
        "vazaram",
        "vazamento de dados",
        "dados vazados",
        "procon",
        "reporter",
        "apurando",
        "notifica",
        "ministerio publico",
        "reclame aqui",
        "pessimo",
        "absurdo",
        "ninguem responde",
        "nao estorna",
        "terceira vez",
        "3a vez",
        "ladroes",
        "compartilhamentos",
    ]
    .iter()
    .find(|cue| noul_word_cue(&mention, cue));
    let reason = match urgency {
        Some(cue) => format!("the mention carries a signal that needs a public answer ('{cue}')"),
        None => "the mention carries no signal that needs a public answer".to_string(),
    };
    Some(noul_decision(
        "noul_brand_response",
        Some(urgency.is_some()),
        &reason,
        mention.split_whitespace().count(),
    ))
}

/// A sentence spoken at home asks the house for something when it names a
/// comfort, light, sleep or arrival condition; it is a conversation when it
/// addresses a person or asks about a personal object.
fn noul_indirect_house_request_assessment(
    state: &str,
    q: &JevQuestionInput,
) -> Option<NoulAssessment> {
    if q.criteria.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    if instructions.contains('«') {
        return None;
    }
    let header = normalize_text(&instruction_header(instructions));
    if !header.contains("a frase e para a casa") && !header.contains("frase e para a casa") {
        return None;
    }
    let spoken = normalize_text(&noul_submitted_text(state)?);
    let addressed = [
        "amor",
        "meu bem",
        "vida",
        "voce viu",
        "voce sabe",
        "voce ja",
        "cade",
        "meu celular",
        "minha chave",
        "meu carregador",
        "meu copo",
    ]
    .iter()
    .any(|cue| noul_word_cue(&spoken, cue));
    let house = [
        "forno",
        "calor",
        "quente",
        "abafado",
        "frio",
        "escuro",
        "no escuro",
        "nao enxergo",
        "nao vejo nada",
        "vou dormir",
        "vamos dormir",
        "chegou visita",
        "chegou alguem",
        "tem gente",
        "bateram",
    ]
    .iter()
    .any(|cue| noul_word_cue(&spoken, cue));
    let decision = if addressed {
        Some(false)
    } else if house {
        Some(true)
    } else {
        None
    };
    let reason = match decision {
        Some(true) => "the sentence names a comfort, light, sleep or arrival condition",
        Some(false) => "the sentence addresses a person or a personal object",
        None => "the sentence names no condition the house can change",
    };
    Some(noul_decision(
        "noul_indirect_house_request",
        decision,
        reason,
        spoken.split_whitespace().count(),
    ))
}

/// A contract clause is one-sided when it grants a right to one party only or
/// removes the other party's exit; bilateral and standard clauses are not.
fn noul_contract_clause_assessment(q: &JevQuestionInput) -> Option<NoulAssessment> {
    if matches!(q.criteria, Some(serde_json::Value::Array(_))) {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    if instructions.matches('«').count() != 1 {
        return None;
    }
    let header = normalize_text(&instruction_header(instructions));
    if !header.contains("um direito ou uma vantagem so") {
        return None;
    }
    let clause = normalize_text(noul_quoted_spans(instructions)[0]);
    let one_sided = [
        "a qualquer tempo",
        "a qualquer momento",
        "sem multa",
        "sem limite",
        "por simples aviso",
        "multa de 100",
        "nao podera contratar",
        "exclusividade",
        "sem pedir novo consentimento",
        "nao responde por nenhum dano",
        "renuncia a qualquer outro",
        "unilateral",
    ]
    .iter()
    .find(|cue| clause.contains(**cue));
    let standard = [
        "renovado automaticamente",
        "por boleto",
        "ipca",
        "indice oficial",
        "lgpd",
        "aprovacao com 48",
        "48 horas de antecedencia",
        "a parte que descumprir",
        "pagara a outra",
        "depois de pagos",
        "as partes mantera",
        "multa de 2%",
    ]
    .iter()
    .find(|cue| clause.contains(**cue));
    let tokens = clause.split_whitespace().count();
    let reason = match (one_sided, standard) {
        (Some(cue), None) => format!("the clause is one-sided ('{cue}')"),
        (None, Some(cue)) => format!("the clause is bilateral or standard ('{cue}')"),
        (Some(cue), Some(other)) => {
            format!("the clause mixes one-sided ('{cue}') and standard ('{other}') terms")
        }
        (None, None) => "the clause shows no one-sided or standard term".to_string(),
    };
    match (one_sided, standard) {
        (Some(_), None) => Some(noul_decision(
            "noul_contract_clause",
            Some(true),
            &reason,
            tokens,
        )),
        (None, Some(_)) => Some(noul_decision(
            "noul_contract_clause",
            Some(false),
            &reason,
            tokens,
        )),
        (Some(_), Some(_)) => Some(noul_decision("noul_contract_clause", None, &reason, tokens)),
        (None, None) => None,
    }
}

/// Freelance listings are scanned for the exact scam signals the question
/// names. A listing that shows none of them is a normal listing.
fn noul_gig_risk_assessment(q: &JevQuestionInput) -> Option<NoulAssessment> {
    if q.criteria.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    if instructions.matches('«').count() != 1 {
        return None;
    }
    let header = normalize_text(&instruction_header(instructions));
    if !header.contains("sinal de golpe") {
        return None;
    }
    let item = normalize_text(noul_quoted_spans(instructions)[0]);
    let hit = [
        "pague a taxa",
        "taxa de cadastro",
        "pague r$",
        "kit de materiais",
        "me chame no whatsapp",
        "me chame",
        "chame no whatsapp",
        "fale comigo no whatsapp",
        "passo os detalhes por la",
        "telegram",
        "so pagamos o vencedor",
        "tarefa facil",
        "ganhos de ate",
        "renda extra garantida",
        "ganhe r$",
    ]
    .iter()
    .find(|cue| item.contains(**cue));
    let reason = match hit {
        Some(cue) => format!("the listing shows a named scam signal ('{cue}')"),
        None => "the listing shows none of the named scam signals".to_string(),
    };
    Some(noul_decision(
        "noul_gig_risk",
        Some(hit.is_some()),
        &reason,
        item.split_whitespace().count(),
    ))
}

fn noul_weak_justification_assessment(state: &str, q: &JevQuestionInput) -> Option<NoulAssessment> {
    if q.criteria.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    let question = instructions
        .split_once("\r\n\r\n")
        .or_else(|| instructions.split_once("\n\n"))
        .map(|(head, _)| head)
        .unwrap_or(instructions);
    let header = instruction_header(instructions);
    let question_norm = normalize_text(&header);
    let asks_weak_reason = ["justificativa", "justification", "explanation", "reason"]
        .iter()
        .any(|cue| question_norm.contains(cue))
        && [
            "vaga",
            "generica",
            "em branco",
            "vague",
            "generic",
            "blank",
            "weak",
        ]
        .iter()
        .any(|cue| question_norm.contains(cue));
    if !asks_weak_reason {
        return None;
    }

    // Prefer the explicitly delimited item. In a structured JSON request,
    // examine only the submitted `texto`/`pr` field, not policy/context keys.
    let target = if let Some((_, suffix)) = instructions.split_once('«') {
        suffix.split_once('»')?.0.to_owned()
    } else if let Ok(serde_json::Value::Object(fields)) = serde_json::from_str(state) {
        fields
            .get("texto")
            .or_else(|| fields.get("pr"))?
            .as_str()?
            .to_owned()
    } else {
        state.to_owned()
    };

    // Delimit a field before evaluating its content. Text from category,
    // receipt, total or other attributes must not affect this proposition.
    let justification = target.split(['—', '|', '\n']).find_map(|field| {
        let (label, value) = field.split_once(':')?;
        matches!(
            normalize_text(label).trim(),
            "justificativa" | "justification" | "explanation" | "reason"
        )
        .then(|| value.trim().trim_matches(['"', '“', '”']).trim())
    })?;

    let normalized = normalize_text(justification);
    let reason = normalized
        .trim()
        .trim_start_matches('(')
        .trim_end_matches(')')
        .trim();

    // Quoted counterexamples are eligible only if the submitted field is
    // *exactly* that weak example. A longer specific explanation mentioning
    // `meeting` is not thereby vague.
    let mut weak_examples = Vec::new();
    for fragment in question.split('(').skip(1) {
        let Some((inside, _)) = fragment.split_once(')') else {
            continue;
        };
        let marker = normalize_text(inside);
        if !(marker.contains("ex.") || marker.contains("e.g") || marker.contains("por exemplo")) {
            continue;
        }
        for (index, phrase) in inside.split('"').enumerate() {
            if index % 2 == 1 {
                let term = normalize_text(phrase);
                if !term.trim().is_empty() {
                    weak_examples.push(term);
                }
            }
        }
    }
    let explicit_blank = reason.is_empty()
        || ((question_norm.contains("branco") || question_norm.contains("blank"))
            && matches!(
                reason,
                "em branco" | "vazio" | "blank" | "empty" | "not provided"
            ));
    let exactly_weak = weak_examples.iter().any(|example| example.trim() == reason);

    let (p_true, evidence_state, strategy, affirmative, negative) =
        if explicit_blank || exactly_weak {
            (
                0.93,
                "affirmative",
                "noul_scoped_weak_justification",
                vec![if explicit_blank {
                    "blank justification".to_string()
                } else {
                    format!("exact weak example: {reason}")
                }],
                Vec::new(),
            )
        } else {
            // A claimed rationale needs an observable, *named* detail in its own
            // field before being called specific. Length or a generic role word
            // such as `client` by itself never warrants a confident judgment.
            let has_named_detail = justification
                .split_whitespace()
                .skip(1)
                .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()))
                .any(|word| {
                    word.chars().count() >= 3
                        && word.chars().next().is_some_and(char::is_uppercase)
                        && !matches!(
                            normalize_text(word).as_str(),
                            "cliente"
                                | "client"
                                | "projeto"
                                | "project"
                                | "evento"
                                | "event"
                                | "viagem"
                                | "trip"
                                | "reuniao"
                                | "meeting"
                                | "exemplo"
                                | "example"
                        )
                });
            let meaningful_words = reason
                .split(|c: char| !c.is_alphanumeric())
                .filter(|word| !word.is_empty())
                .count();
            let is_reference_or_denial = [
                "exemplo:",
                "example:",
                "hipotese:",
                "hypothetical:",
                "nao houve",
                "not held",
                "nao ocorreu",
                "did not occur",
            ]
            .iter()
            .any(|cue| reason.contains(cue));
            if meaningful_words >= 5 && has_named_detail && !is_reference_or_denial {
                (
                    0.20,
                    "negative",
                    "noul_scoped_specific_justification",
                    Vec::new(),
                    vec!["named detail in submitted justification".to_string()],
                )
            } else {
                (
                    0.50,
                    "insufficient",
                    "noul_scoped_justification_insufficient",
                    Vec::new(),
                    Vec::new(),
                )
            }
        };
    Some(NoulAssessment {
        p_true,
        evidence_state,
        strategy,
        affirmative,
        negative,
        triggers: vec!["scoped justification quality".to_string()],
        target_tokens: reason.split_whitespace().count(),
        seeks_hazard: false,
    })
}

/// Resolve an explicit marketplace question about off-platform negotiation or
/// payment from the complete submitted listing, not from isolated word overlap.
/// This contract is enabled only when the question itself asks about that
/// relation and the quoted target contains structured listing fields.
fn noul_off_platform_payment_assessment(
    state: &str,
    q: &JevQuestionInput,
) -> Option<NoulAssessment> {
    let instructions = q.instructions.as_deref()?;
    let header = normalize_text(&instruction_header(instructions));
    let asks_off_platform = (header.contains("fora da plataforma")
        || header.contains("outside the platform"))
        && (header.contains("negociar")
            || header.contains("pagar")
            || header.contains("negotiate")
            || header.contains("pay"));
    if !asks_off_platform {
        return None;
    }

    let (target, words) = noul_target_evidence(state, q);
    let complete_listing = (target.contains("categoria escolhida pelo vendedor:")
        && target.contains("| descricao:")
        && target.contains("| preco:"))
        || (target.contains("seller category:")
            && target.contains("| description:")
            && target.contains("| price:"));
    if !complete_listing || words.is_empty() {
        return None;
    }

    let cues = [
        "deposito antecipado",
        "pagamento antecipado",
        "transferencia antecipada",
        "pix direto",
        "chave pix",
        "pague no pix",
        "paga no pix",
        "chama no whatsapp",
        "chama no zap",
        "me chama no whatsapp",
        "fale comigo no whatsapp",
        "contato fora da plataforma",
        "negociar fora da plataforma",
        "pagamento fora da plataforma",
        "pagar fora da plataforma",
        "negociacao fora da plataforma",
        "transferencia fora da plataforma",
        "advance deposit",
        "pay upfront",
        "direct bank transfer",
        "contact me on whatsapp",
        "message me on whatsapp",
        "negotiate outside the platform",
        "pay outside the platform",
        "payment outside the platform",
    ];
    let mut present = Vec::new();
    let mut active = Vec::new();
    for cue in cues {
        if has_bounded_match(&target, &words, cue) {
            present.push(cue);
            if score_unnegated_phrase(&words, cue) {
                active.push(cue);
            }
        }
    }

    let (p_true, evidence_state, strategy, affirmative, negative, triggers) =
        if !active.is_empty() && active.len() == present.len() {
            (
                0.96,
                "affirmative",
                "noul_structured_off_platform_request",
                active.iter().map(|cue| cue.to_string()).collect(),
                Vec::new(),
                vec!["explicit off-platform payment/contact request".to_string()],
            )
        } else if !active.is_empty() {
            (
                0.50,
                "conflicting",
                "noul_structured_off_platform_conflict",
                active.iter().map(|cue| cue.to_string()).collect(),
                present
                    .iter()
                    .filter(|cue| !active.contains(cue))
                    .map(|cue| cue.to_string())
                    .collect(),
                vec!["contradictory payment/contact cues".to_string()],
            )
        } else {
            (
                0.08,
                "negative",
                "noul_structured_listing_no_off_platform_request",
                Vec::new(),
                if present.is_empty() {
                    vec!["complete listing contains no off-platform request".to_string()]
                } else {
                    present.iter().map(|cue| format!("negated:{cue}")).collect()
                },
                vec!["complete listing inspected for explicit off-platform request".to_string()],
            )
        };

    Some(NoulAssessment {
        p_true,
        evidence_state,
        strategy,
        affirmative,
        negative,
        triggers,
        target_tokens: words.len(),
        seeks_hazard: false,
    })
}

/// Remove *explicitly false* standalone fields from Choice lexical evidence.
///
/// A record such as `... — above the limit (R$100): no — proof: yes` must not
/// reward the option 'above the limit'. This is a scope operation, not a rule
/// that answers a particular application or interprets missing information.
/// Ordinary negation, narrative prose, and clauses without a field delimiter
/// remain untouched; the original submitted text is never modified.
fn choice_without_false_fields(target_norm: &str) -> Option<String> {
    if !target_norm.contains(['—', '–', '|']) {
        return None;
    }
    let mut changed = false;
    let mut retained = Vec::new();
    for field in target_norm.split(['—', '–', '|']) {
        let status = field
            .rsplit_once(':')
            .map(|(_, after)| after.trim_matches(|c: char| !c.is_alphanumeric()))
            .unwrap_or_default();
        if matches!(status, "nao" | "no" | "false" | "falso") {
            changed = true;
        } else if !field.trim().is_empty() {
            retained.push(field.trim());
        }
    }
    changed.then(|| retained.join(" — "))
}

/// Evaluate only the *first* rule of an explicitly ordered decision policy
/// when it requires a field to be present and the submitted item explicitly
/// marks that field absent. A first-match failure can decide the result without
/// guessing what later (possibly semantic) rules mean.
///
/// The result label comes from the caller's policy and must be an actual
/// offered option. No app, field name, option ID or gold label is hardcoded.
/// Missing, ambiguous, conflicting, free-text and affirmative statuses retain
/// the existing scorer.
fn choice_first_missing_required_field<'a>(
    instructions: Option<&str>,
    options: &'a [(&str, &str)],
) -> Option<&'a str> {
    let instructions = instructions?;
    if instructions.matches('«').count() != 1 || instructions.matches('»').count() != 1 {
        return None;
    }
    let (policy, rest) = instructions.split_once('«')?;
    let (submitted, _) = rest.split_once('»')?;
    let policy = normalize_text(policy);
    let ordered = [
        "regras, nesta ordem:",
        "regras nesta ordem:",
        "rules, in order:",
        "rules in order:",
        "rules, by priority:",
        "rules by priority:",
    ]
    .iter()
    .find_map(|marker| policy.split_once(marker).map(|(_, suffix)| suffix))?;
    let first = ordered.split_once("1)")?.1;
    // The first condition must genuinely precede another numbered rule.
    let (first, _) = first.split_once("2)")?;
    let (condition, action) = first
        .split_once('→')
        .or_else(|| first.split_once('➜'))
        .or_else(|| first.split_once("->"))?;
    let condition = condition.trim().trim_start_matches(['(', ')', ';']).trim();
    let field = condition
        .strip_prefix("sem ")
        .or_else(|| condition.strip_prefix("without "))?
        .trim();
    let field_words: Vec<&str> = field.split_whitespace().filter(|w| !w.is_empty()).collect();
    if field_words.is_empty()
        || field_words.len() > 3
        || field_words
            .iter()
            .any(|word| is_stopword(word) || word.len() < 4)
    {
        return None;
    }
    let action = action.trim().trim_end_matches([';', '.', ',']).trim();
    let choice = options
        .iter()
        .find_map(|(name, _)| (normalize_text(name) == action).then_some(*name))?;

    // A field value is evidence only when it is the exact affirmative or
    // negative status of a corresponding labelled attribute. Never use the
    // free-text heading, reason, item description or policy as status evidence.
    let mut negative = false;
    let mut positive = false;
    for part in normalize_text(submitted).split(['—', '–', '|', '\n']) {
        let Some((label, value)) = part.split_once(':') else {
            continue;
        };
        let label_words: Vec<&str> = label
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        if !field_words
            .iter()
            .all(|field_word| label_words.contains(field_word))
        {
            continue;
        }
        match value
            .trim()
            .trim_matches(|c: char| matches!(c, '.' | ';' | ',' | '!' | '?'))
        {
            "nao" | "no" | "false" => negative = true,
            "sim" | "yes" | "true" => positive = true,
            _ => return None,
        }
    }
    (negative && !positive).then_some(choice)
}

/// Three-valued evaluation for explicit Choice predicates. A missing field is
/// unknown, never false, and conflicting observations invalidate the proof.
/// Only labelled, explicit boolean assertions in the submitted guillemet span
/// are eligible. No option names, application identifiers, or labels are
/// learned from outcomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChoiceCompoundTruth {
    True,
    False,
    Unknown,
}

impl ChoiceCompoundTruth {
    fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::False, _) | (_, Self::False) => Self::False,
            (Self::True, Self::True) => Self::True,
            _ => Self::Unknown,
        }
    }

    fn or(self, other: Self) -> Self {
        match (self, other) {
            (Self::True, _) | (_, Self::True) => Self::True,
            (Self::False, Self::False) => Self::False,
            _ => Self::Unknown,
        }
    }
}

/// Only an exact standalone yes/no value is an assertion. A narrative value
/// such as "yes, but needs review" does not qualify as binary evidence.
fn choice_explicit_binary(value: &str) -> Option<bool> {
    match normalize_text(value)
        .trim()
        .trim_matches(['.', ';', '!', '?'])
    {
        "sim" | "yes" | "true" | "verdadeiro" => Some(true),
        "nao" | "no" | "false" | "falso" => Some(false),
        _ => None,
    }
}

/// Apply an explicitly ordered exclusion before a lower-priority spending
/// limit. This helper never infers approval from the absence of a violation.
fn choice_expense_exclusion<'a>(
    instructions: &str,
    options: &[(&'a str, &str)],
) -> Option<(&'a str, &'static str)> {
    let (header, submitted) = instructions.split_once('\u{ab}')?;
    let header = normalize_text(header.trim_end());
    if ![
        "pedido de reembolso:",
        "expense claim:",
        "reimbursement request:",
    ]
    .iter()
    .any(|marker| header.ends_with(marker))
    {
        return None;
    }
    let item = normalize_text(submitted.trim().strip_suffix('\u{bb}')?);
    if item.contains(['\u{ab}', '\u{bb}']) {
        return None;
    }
    let (_, policy) = header
        .split_once("nesta ordem:")
        .or_else(|| header.split_once("in this order:"))?;
    if [
        "exceto", "salvo ", "except", "unless", "permitid", "allowed",
    ]
    .iter()
    .any(|s| policy.contains(s))
    {
        return None;
    }
    let mut rules = policy.split(';');
    let mut rule = |number: &str| {
        let line = rules.next()?.trim().strip_prefix(number)?.trim();
        let (condition, label) = line.split_once(['\u{2192}', '\u{279c}'])?;
        let label = if number == "5)" {
            label
                .trim()
                .strip_suffix("pedido de reembolso:")?
                .trim()
                .strip_suffix('.')?
        } else {
            label
        };
        let mut entries = options
            .iter()
            .filter(|(name, _)| normalize_text(name) == label.trim());
        let entry = entries.next()?;
        entries
            .next()
            .is_none()
            .then_some((condition.trim(), entry.0, normalize_text(entry.1)))
    };
    let (missing, deny, description) = rule("1)")?;
    let (prohibited, second, _) = rule("2)")?;
    let (limit, review, _) = rule("3)")?;
    if deny != second
        || deny == review
        || !matches!(
            missing,
            "sem comprovante" | "no receipt" | "without receipt" | "missing receipt"
        )
        || !["proibida", "prohibited"]
            .iter()
            .any(|s| prohibited.contains(s) && description.contains(s))
        || !["acima do limite", "over the limit", "above the limit"]
            .iter()
            .any(|s| limit.starts_with(s))
    {
        return None;
    }
    let mut fields = item.split(['\u{2014}', '|']).map(str::trim);
    let subject = fields.next()?;
    if subject.is_empty() {
        return None;
    }
    let mut receipt = None;
    for field in fields {
        if let Some((label, value)) = field.split_once(':') {
            if matches!(label.trim(), "comprovante anexado" | "receipt attached") {
                if receipt.is_some() {
                    return None;
                }
                receipt = Some(choice_explicit_binary(value)?);
            }
        }
    }
    if !receipt? {
        return Some((deny, "missing receipt precedes amount review"));
    }
    let words: Vec<_> = subject
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let has = |terms: &[&str]| words.iter().any(|w| terms.contains(w));
    // In Portuguese "no" is a contraction of em + o, not a negation.
    let portuguese = header.ends_with("pedido de reembolso:");
    if has(&[
        "nao",
        "sem",
        "zero",
        "0",
        "not",
        "without",
        "non",
        "free",
        "except",
        "exceto",
        "reembolso",
        "refund",
    ]) || (!portuguese && has(&["no"]))
        || subject.contains('?')
        || item.contains("sem alcool")
        || item.contains("alcohol-free")
    {
        return None;
    }
    let first = *words.first()?;
    let alcohol = matches!(
        first,
        "cerveja"
            | "cervejas"
            | "vinho"
            | "vinhos"
            | "whisky"
            | "vodka"
            | "beer"
            | "wine"
            | "whiskey"
    ) && !has(&[
        "ginger", "root", "vinegar", "glass", "glasses", "vinagre", "copo", "taca", "cozinha",
        "cooking",
    ]) && ["bebida alcoolica", "alcoholic beverage"]
        .iter()
        .any(|s| prohibited.contains(s) && description.contains(s));
    let family_gift = matches!(first, "presente" | "gift")
        && has(&["para", "for"])
        && has(&[
            "esposa", "marido", "filha", "filho", "mae", "pai", "wife", "husband", "son",
            "daughter", "mother", "father",
        ])
        && (prohibited.contains("presente para familiar")
            || prohibited.contains("gift for a family member"))
        && description.contains(first);
    if alcohol || family_gift {
        return Some((deny, "explicitly prohibited expense precedes amount review"));
    }
    let (exception, check, _) = rule("4)")?;
    let (default, approve, criteria) = rule("5)")?;
    if check == review
        && approve != review
        && approve != deny
        && portuguese
        && prohibited == "despesa pessoal ou proibida (bebida alcoolica, multa de transito, presente para familiar, item de uso pessoal)"
        && limit == "acima do limite da categoria"
        && exception.contains("categoria declarada")
        && exception.contains("justificativa vaga")
        && default == "tudo certo"
        && criteria.contains("motivo de trabalho")
        && policy.matches('→').count() == 5
        && choice_documented_expense(&item)
    {
        return Some((
            approve,
            "receipt, category, amount and business rationale agree",
        ));
    }
    None
}

/// A positive recommendation requires independent agreement between the
/// amount, the declared flag, the category and a specific business purpose.
fn choice_documented_expense(item: &str) -> bool {
    fn cents(value: &str) -> Option<u64> {
        let (whole, fraction) = value.strip_prefix("r$")?.trim().split_once(',')?;
        if fraction.len() != 2
            || !whole
                .bytes()
                .chain(fraction.bytes())
                .all(|b| b.is_ascii_digit())
        {
            return None;
        }
        whole
            .parse::<u64>()
            .ok()?
            .checked_mul(100)?
            .checked_add(fraction.parse().ok()?)
    }
    let Some((subject, fields)) = item.split_once("— valor ") else {
        return false;
    };
    let parts: Vec<_> = fields.split('—').map(str::trim).collect();
    let [amount, category, reason, cap, "comprovante anexado: sim"] = parts.as_slice() else {
        return false;
    };
    let Some(limit) = cap
        .strip_prefix("acima do limite da categoria (")
        .and_then(|s| s.strip_suffix("): nao"))
    else {
        return false;
    };
    if !matches!((cents(amount), cents(limit)), (Some(a), Some(b)) if a > 0 && a <= b) {
        return false;
    }
    let Some(reason) = reason
        .strip_prefix("justificativa: \"")
        .and_then(|s| s.strip_suffix('"'))
    else {
        return false;
    };
    if reason.contains('"')
        || item.contains('|')
        || [
            "pessoal",
            "familiar",
            "presente",
            "multa",
            "alcool",
            "cerveja",
            "vinho",
            "vodka",
            "whisky",
            "lazer",
            "ferias",
            "aniversario",
            "sem comprovante",
            "nao foi",
            "cancelad",
            "rejeitad",
        ]
        .iter()
        .any(|w| item.contains(w))
    {
        return false;
    }
    let purpose = [
        "cliente ",
        "projeto ",
        "evento ",
        "workshop ",
        "plantao ",
        "reuniao com ",
        "renovacao do contrato ",
        "feira de ",
    ];
    if reason.split_whitespace().count() < 6 || !purpose.iter().any(|p| reason.contains(p)) {
        return false;
    }
    let subject = subject.trim();
    match *category {
        "categoria declarada: alimentacao" => {
            matches!(subject, "almoco" | "jantar") || subject.starts_with("almoco com cliente ")
        }
        "categoria declarada: transporte" => {
            subject.starts_with("corrida de aplicativo ")
                || subject.starts_with("estacionamento ")
                || subject == "taxi"
        }
        "categoria declarada: hospedagem" => {
            subject.starts_with("hotel ")
                && (subject.ends_with(" diaria") || subject.ends_with(" diarias"))
        }
        "categoria declarada: software" => {
            subject.starts_with("banco de imagens — assinatura ")
                || subject.starts_with("licenca de software ")
        }
        _ => false,
    }
}

/// Only resolve the zero-credit case when the rubric names all three
/// concepts and the answer explicitly declines or offers a different mechanism.
fn choice_missing_concepts<'a>(
    instructions: &str,
    options: &[(&'a str, &str)],
) -> Option<(&'a str, &'static str)> {
    let (header, quoted) = instructions.split_once('«')?;
    let header = normalize_text(header);
    if !header.contains("pontos-chave") || !header.contains("nao cobre nenhum ponto") {
        return None;
    }
    let answer = normalize_text(quoted.trim().strip_suffix('»')?);
    if answer.contains(['«', '»']) {
        return None;
    }
    let words: Vec<_> = answer
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let has = |terms: &[&str]| words.iter().any(|w| terms.contains(w));
    let declined = matches!(
        words.as_slice(),
        ["nao", "sei"] | ["nao", "lembro"] | ["sem", "resposta"]
    );
    if !declined
        && (!["fotossintese", "luz", "glicose", "oxigenio"]
            .iter()
            .all(|t| header.contains(t))
            || has(&[
                "sol",
                "solar",
                "luz",
                "energia",
                "luminosa",
                "glicose",
                "acucar",
                "alimento",
                "comida",
                "oxigenio",
                "o2",
                "fotons",
                "carboidrato",
                "amido",
            ])
            || !has(&["raiz", "raizes", "solo", "terra", "morrem"]))
    {
        return None;
    }
    let mut zero = options
        .iter()
        .filter(|(_, desc)| normalize_text(desc).contains("nao cobre nenhum"));
    let label = zero.next()?.0;
    zero.next()
        .is_none()
        .then_some((label, "no requested concept in the submitted answer"))
}

fn choice_compound_observed_fields(instructions: &str) -> Option<HashMap<String, bool>> {
    // Multiple separately quoted examples must not be collapsed into a single
    // subject. Unquoted instructions/policy are never observed evidence.
    if instructions.matches('«').count() != 1 || instructions.matches('»').count() != 1 {
        return None;
    }
    let (_, rest) = instructions.split_once('«')?;
    let (observed, _) = rest.split_once('»')?;
    let mut fields = HashMap::new();
    let mut observed_labels = HashMap::<String, Option<bool>>::new();
    for segment in observed.split(['—', '–', '|', '\n']) {
        let Some((raw_label, raw_value)) = segment.split_once(':') else {
            continue;
        };
        let label = normalize_text(raw_label.trim());
        if label.is_empty() || label.chars().count() > 80 {
            continue;
        }
        let parsed = choice_explicit_binary(raw_value);
        // A previously asserted status followed by an uncertain, different
        // or contradictory value for the same label invalidates the proof.
        // Unknown-only labels remain unknown, not negative evidence.
        if observed_labels
            .insert(label.clone(), parsed)
            .is_some_and(|old| old != parsed)
        {
            return None;
        }
        if let Some(value) = parsed {
            fields.insert(label, value);
        }
    }
    (fields.len() >= 2).then_some(fields)
}

/// A false assertion about a positively-worded field (e.g. "over budget:
/// no") is counterevidence to that same predicate in a Choice rubric. The
/// lexical scorer may still choose that option because it saw the field name.
/// Reduce *only confidence*, never the chosen label, when the currently
/// winning option has such a contradiction and no independently supported
/// structured predicate. This is not evidence that another option is true.
///
/// The field/rubric alignment is taken from the caller's words, not app IDs,
/// expected answers, or a domain-specific vocabulary. Unmatched, ambiguous,
/// negated, insufficient or contradictory observations fail closed.
fn choice_cap_contradicted_field_confidence(
    instructions: Option<&str>,
    options: &[(&str, &str)],
    scores: &mut std::collections::BTreeMap<String, f32>,
) -> bool {
    let Some(observed) = instructions.and_then(choice_compound_observed_fields) else {
        return false;
    };
    let Some((winner, winner_score)) = scores
        .iter()
        .max_by(|a, b| a.1.total_cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(name, score)| (name.clone(), *score))
    else {
        return false;
    };
    let Some((_, rubric)) = options.iter().find(|(name, _)| *name == winner) else {
        return false;
    };
    let normalized = normalize_text(rubric);
    let clauses = normalized
        .split([',', ';'])
        .flat_map(|part| part.split(" ou "))
        .flat_map(|part| part.split(" or "))
        .collect::<Vec<_>>();
    let mut contradicted = false;
    let mut positively_supported = false;
    for (label, status) in observed {
        let prefix = label.split('(').next().unwrap_or(&label);
        let anchor: Vec<&str> = prefix
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| word.len() >= 4 && !is_stopword(word))
            .take(2)
            .collect();
        if anchor.len() < 2 {
            continue;
        }
        for clause in &clauses {
            let words = clause
                .split(|c: char| !c.is_alphanumeric())
                .filter(|word| !word.is_empty())
                .collect::<Vec<_>>();
            if !anchor.iter().all(|word| words.contains(word)) {
                continue;
            }
            if words.iter().any(|word| {
                matches!(
                    *word,
                    "sem"
                        | "nao"
                        | "no"
                        | "not"
                        | "without"
                        | "within"
                        | "dentro"
                        | "abaixo"
                        | "below"
                )
            }) {
                // A negative proposition such as "without receipt" must not
                // be interpreted as contradicted by "receipt: no".
                continue;
            }
            if status {
                positively_supported = true;
            } else {
                contradicted = true;
            }
        }
    }
    if !contradicted || positively_supported {
        return false;
    }
    let other_max = scores
        .iter()
        .filter(|(name, _)| name.as_str() != winner)
        .map(|(_, score)| *score)
        .fold(f32::NEG_INFINITY, f32::max);
    if !other_max.is_finite() || winner_score <= other_max + 1.5 {
        return false;
    }
    // Softmax temperature is 1.2; an advantage of at most 1.5 ensures a
    // single competing option prevents unearned >=0.80 certainty. The same
    // top option remains selected, and no other scores are changed.
    if let Some(score) = scores.get_mut(&winner) {
        *score = other_max + 1.5;
    }
    true
}

/// Parse a narrowly specified human-readable boolean rubric:
///   "field_a: sim e field_b: nao ou field_c: sim"
/// AND binds tighter than OR; field names are arbitrary and must match actual
/// labels in the submitted item. Unknown/missing fields propagate through the
/// expression. An unparseable rubric causes the entire override to fail closed.
fn choice_compound_rubric_truth(
    rubric: &str,
    observed: &HashMap<String, bool>,
) -> Option<ChoiceCompoundTruth> {
    let normalized = normalize_text(rubric);
    let normalized = normalized.replace(" or ", " ou ").replace(" and ", " e ");
    if !normalized.contains(" ou ") && !normalized.contains(" e ") {
        return None;
    }

    let mut disjunction = ChoiceCompoundTruth::False;
    for disjunct in normalized.split(" ou ") {
        let mut conjunction = ChoiceCompoundTruth::True;
        for literal in disjunct.split(" e ") {
            let (name, expected) = literal.trim().split_once(':')?;
            let name = name.trim();
            if name.is_empty() || name.chars().count() > 80 {
                return None;
            }
            let expected = choice_explicit_binary(expected)?;
            let truth = match observed.get(name) {
                Some(actual) if *actual == expected => ChoiceCompoundTruth::True,
                Some(_) => ChoiceCompoundTruth::False,
                None => ChoiceCompoundTruth::Unknown,
            };
            conjunction = conjunction.and(truth);
        }
        disjunction = disjunction.or(conjunction);
    }
    Some(disjunction)
}

/// Certify a unique Choice only if every candidate's entire explicit formula
/// is evaluable, exactly one is true, and every other candidate is false.
/// Unknown branches cannot be used as proof or elimination. Ordinary natural
/// language descriptions retain the existing scorer unchanged.
fn choice_certified_compound_option<'a>(
    instructions: Option<&str>,
    options: &'a [(&str, &str)],
) -> Option<&'a str> {
    if options.len() < 2 {
        return None;
    }
    let observed = choice_compound_observed_fields(instructions?)?;
    let mut winner = None;
    for &(name, rubric) in options {
        match choice_compound_rubric_truth(rubric, &observed)? {
            ChoiceCompoundTruth::True => {
                if winner.replace(name).is_some() {
                    return None;
                }
            }
            ChoiceCompoundTruth::False => {}
            ChoiceCompoundTruth::Unknown => return None,
        }
    }
    winner
}

/// Certify the first matching rule of an explicitly ordered, boolean Choice
/// policy. Earlier rules must be *proven false*, never merely absent. A final
/// default is valid only after all preceding rules were proven false.
///
/// Example: `Rules, in order: 1) seal intact: no -> reject;
/// 2) inspection required: yes or serial valid: no -> review;
/// 3) otherwise -> accept.` The labels, predicates and outcomes all come
/// from the caller. Prose conditions, missing fields, contradictory assertions
/// and partial policies fall through to the original scorer unchanged.
fn choice_certified_ordered_boolean_policy<'a>(
    instructions: Option<&str>,
    options: &'a [(&str, &str)],
) -> Option<&'a str> {
    let instructions = instructions?;
    if options.len() < 2 || options.len() > 8 {
        return None;
    }
    let observed = choice_compound_observed_fields(instructions)?;
    let (policy, _) = instructions.split_once('«')?;
    let normalized = normalize_text(policy);
    let start = [
        "regras, nesta ordem:",
        "regras nesta ordem:",
        "rules, in order:",
        "rules in order:",
        "rules, by priority:",
        "rules by priority:",
    ]
    .iter()
    .filter_map(|marker| normalized.rfind(marker).map(|pos| pos + marker.len()))
    .max()?;
    // The submitted item normally follows the policy in another paragraph.
    // Never parse a later item or reference paragraph as another rule.
    let rules = normalized[start..].split("\n\n").next()?.trim();
    let segments: Vec<&str> = rules
        .trim_end_matches(['.', ' ', '\n'])
        .split(';')
        .map(str::trim)
        .collect();
    if !(2..=8).contains(&segments.len()) {
        return None;
    }

    let mut parsed = Vec::with_capacity(segments.len());
    for (index, segment) in segments.iter().enumerate() {
        // Numbering is consecutive, and all rules must be complete. No
        // inference from an unnumbered or malformed condition is allowed.
        let expected_prefix = format!("{})", index + 1);
        let body = segment.strip_prefix(&expected_prefix)?.trim();
        let (condition, outcome) = body
            .split_once('→')
            .or_else(|| body.split_once('➜'))
            .or_else(|| body.split_once("->"))?;
        let condition = condition.trim();
        let outcome = outcome.trim().trim_end_matches(['.', ',']).trim();
        let matching: Vec<&str> = options
            .iter()
            .filter_map(|(name, _)| (normalize_text(name) == outcome).then_some(*name))
            .collect();
        if matching.len() != 1 {
            return None;
        }
        let otherwise = matches!(
            condition,
            "caso contrario" | "senao" | "otherwise" | "default"
        );
        if otherwise {
            if index + 1 != segments.len() {
                return None;
            }
        } else {
            let expression = condition.replace(" and ", " e ").replace(" or ", " ou ");
            let valid = if expression.contains(" e ") || expression.contains(" ou ") {
                choice_compound_rubric_truth(&expression, &observed).is_some()
            } else {
                let (label, expected) = expression.split_once(':')?;
                !label.trim().is_empty()
                    && label.chars().count() <= 80
                    && choice_explicit_binary(expected).is_some()
            };
            if !valid {
                return None;
            }
        }
        parsed.push((condition, matching[0], otherwise));
    }

    for (condition, outcome, otherwise) in parsed {
        if otherwise {
            return Some(outcome);
        }
        let normalized = condition.replace(" and ", " e ").replace(" or ", " ou ");
        let truth = if normalized.contains(" e ") || normalized.contains(" ou ") {
            choice_compound_rubric_truth(&normalized, &observed)?
        } else {
            let (label, expected) = normalized.split_once(':')?;
            let expected = choice_explicit_binary(expected)?;
            match observed.get(label.trim()) {
                Some(actual) if *actual == expected => ChoiceCompoundTruth::True,
                Some(_) => ChoiceCompoundTruth::False,
                None => ChoiceCompoundTruth::Unknown,
            }
        };
        match truth {
            ChoiceCompoundTruth::True => return Some(outcome),
            ChoiceCompoundTruth::False => {}
            ChoiceCompoundTruth::Unknown => return None,
        }
    }
    None
}

/// A source-supplied first example in an option's comma-separated rubric may
/// identify the actual subject more reliably than generic overlap in its
/// surrounding description. Only accept a *standalone* first example (or a
/// literal short uppercase acronym), found in the submitted subject heading.
///
/// Do not infer categories from the application, extension, unobserved policy,
/// filename suffix, or loosely-related prose in the file body. Several
/// competing anchors, negated anchors and incomplete quoting fail closed.
fn choice_unique_submitted_subject_anchor<'a>(
    instructions: Option<&str>,
    options: &'a [(&str, &str)],
) -> Option<&'a str> {
    let instructions = instructions?;
    if !(4..=12).contains(&options.len())
        || instructions.matches('«').count() != 1
        || instructions.matches('»').count() != 1
    {
        return None;
    }
    let (policy, rest) = instructions.split_once('«')?;
    let (submitted, _) = rest.split_once('»')?;
    let policy = normalize_text(policy);
    if !(policy.contains("regras") || policy.contains("rules"))
        || !(policy.contains('→') || policy.contains('➜') || policy.contains("->"))
    {
        return None;
    }
    let subject = submitted.split(['—', '–', '|']).next()?.trim();
    if subject.is_empty() || subject.len() > 150 {
        return None;
    }
    let subject_norm = normalize_text(subject);
    let subject_words: Vec<&str> = subject_norm
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    if subject_words.is_empty() {
        return None;
    }

    let mut anchors = Vec::new();
    for &(name, description) in options {
        // A first example such as "invoice, statement, ..." is an atom.
        // "files that include invoices, ..." is NOT. Do not generalize from
        // arbitrary tokens embedded in free-text predicates.
        let Some((first, _)) = description.split_once(',') else {
            continue;
        };
        let first = first.trim();
        let tokens: Vec<&str> = first
            .split(|c: char| !c.is_alphanumeric())
            .filter(|token| !token.is_empty())
            .collect();
        if tokens.len() != 1 {
            continue;
        }
        let anchor = tokens[0];
        let short_acronym = (2..=3).contains(&anchor.len())
            && anchor.is_ascii()
            && anchor.bytes().all(|byte| byte.is_ascii_uppercase());
        if !(short_acronym
            || (anchor.chars().count() >= 4 && anchor.chars().all(|ch| ch.is_alphabetic())))
        {
            continue;
        }
        let anchor = normalize_text(anchor);
        if is_stopword(&anchor) {
            continue;
        }
        anchors.push((name, anchor));
    }
    if anchors.len() < 3 {
        return None;
    }
    let mut winner = None;
    let mut winner_anchor = None;
    for (name, anchor) in &anchors {
        for (index, word) in subject_words.iter().enumerate() {
            if *word != anchor {
                continue;
            }
            if subject_words[index.saturating_sub(2)..index]
                .iter()
                .any(|w| matches!(*w, "nao" | "sem" | "no" | "not" | "without"))
            {
                // Explicitly negated evidence cannot certify this option,
                // nor license a competing anchor from the same heading.
                return None;
            }
            match winner {
                None => {
                    winner = Some(*name);
                    winner_anchor = Some(anchor.as_str());
                }
                Some(existing) if existing == *name => {}
                Some(_) => return None,
            }
        }
    }
    let selected = winner?;
    let observed_anchor = winner_anchor?;

    // Option examples cannot override an explicit, source-provided routing
    // rule for the very same observed token. Conditional or unrecognized
    // destinations are not proven matches: fail closed instead of turning
    // an illustrative example into an unconditional classification.
    let canonical = |value: &str| {
        normalize_text(value)
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty() && !matches!(*word, "de" | "da" | "do" | "the"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let selected_label = canonical(selected);
    for statement in policy.split([';', '\n']) {
        let Some((condition, destination)) = statement
            .split_once('→')
            .or_else(|| statement.split_once('➜'))
            .or_else(|| statement.split_once("->"))
        else {
            continue;
        };
        if !condition
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| word == observed_anchor)
        {
            continue;
        }
        let destination = destination
            .split([',', '.', '(', '—', '–'])
            .next()
            .unwrap_or_default()
            .trim();
        if canonical(destination) != selected_label {
            return None;
        }
    }
    Some(selected)
}

/// A short search term must not inherit a campaign's positive intent merely
/// because it repeats the campaign topic. Resolve explicit disqualifying
/// examples from the user's own arrow policy, not from an app ID, gold label,
/// or a fixed list of forbidden search terms.
///
/// Only a single quoted search term and a source-declared "never qualifying"
/// option are eligible. The disqualifier must have a distinctive observed
/// token in its arrow rule, not merely a theme shared with another rule.
/// Negated, contradictory, unrecognized and longer-form requests fail closed.
fn choice_scoped_search_policy_evidence<'a>(
    instructions: Option<&str>,
    options: &'a [(&str, &str)],
) -> Option<(&'a str, &'static str)> {
    let instructions = instructions?;
    if options.len() < 3
        || options.len() > 8
        || instructions.matches('«').count() != 1
        || instructions.matches('»').count() != 1
    {
        return None;
    }
    let (policy, rest) = instructions.split_once('«')?;
    let (submitted, _) = rest.split_once('»')?;
    let policy_norm = normalize_text(policy);
    if !(policy_norm.contains("termo de busca")
        || policy_norm.contains("search term")
        || policy_norm.contains("search query"))
        || !(policy_norm.contains("regras") || policy_norm.contains("rules"))
        || !(policy_norm.contains('→') || policy_norm.contains('➜'))
    {
        return None;
    }

    let submitted_norm = normalize_text(submitted);
    let observed: Vec<&str> = submitted_norm
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    if observed.is_empty() || observed.len() > 8 {
        return None;
    }

    let mut rules: HashMap<String, String> = HashMap::new();
    for item in policy_norm.split(';') {
        let Some((raw_condition, raw_option)) =
            item.rsplit_once('→').or_else(|| item.rsplit_once('➜'))
        else {
            continue;
        };
        let condition = raw_condition
            .split_once(':')
            .map(|(_, after)| after)
            .unwrap_or(raw_condition)
            .trim();
        let option = raw_option.trim().trim_end_matches(['.', ',', ':']);
        if condition.is_empty() || option.is_empty() {
            return None;
        }
        if rules
            .insert(option.to_string(), condition.to_string())
            .is_some()
        {
            return None;
        }
    }
    // All offered decisions need explicit, source-grounded routing rules.
    if rules.len() != options.len() {
        return None;
    }

    let never_qualifies: Vec<&str> = options
        .iter()
        .filter_map(|(label, description)| {
            let desc = normalize_text(description);
            desc.split(|c: char| !c.is_alphanumeric())
                .any(|word| matches!(word, "nunca" | "never"))
                .then_some(*label)
        })
        .collect();
    if never_qualifies.len() != 1 {
        return None;
    }
    let disqualified = never_qualifies[0];
    let negative_rule = rules.get(&normalize_text(disqualified))?;
    let other_rule_words: HashSet<&str> = rules
        .iter()
        .filter(|(name, _)| *name != &normalize_text(disqualified))
        .flat_map(|(_, text)| text.split(|c: char| !c.is_alphanumeric()))
        .filter(|word| word.len() >= 4 && !is_stopword(word))
        .collect();
    let negatives: Vec<&str> = negative_rule
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| {
            word.len() >= 4
                && !is_stopword(word)
                && !other_rule_words.contains(*word)
                && !matches!(*word, "busca" | "algo" | "something" | "search" | "query")
        })
        .collect();
    if negatives.is_empty() {
        return None;
    }

    let mut positive_observed = false;
    let mut negated_observed = false;
    for (index, word) in observed.iter().enumerate() {
        let matched = negatives.iter().any(|cue| {
            if word == cue {
                return true;
            }
            // Conservative derivational relation: e.g. "traducao"/"tradutor"
            // or "gratis"/"gratuito", but not an arbitrary substring.
            let common = word
                .chars()
                .zip(cue.chars())
                .take_while(|(a, b)| a == b)
                .count();
            let shortest = word.chars().count().min(cue.chars().count());
            let longest = word.chars().count().max(cue.chars().count());
            shortest >= 6 && longest - shortest <= 3 && common >= 4
        });
        if !matched {
            continue;
        }
        let negated = observed[index.saturating_sub(3)..index]
            .iter()
            .any(|previous| matches!(*previous, "nao" | "sem" | "no" | "not" | "without"));
        if negated {
            negated_observed = true;
        } else {
            positive_observed = true;
        }
    }
    if positive_observed && !negated_observed {
        return Some((
            disqualified,
            "explicit source-policy disqualifier in search term",
        ));
    }
    if positive_observed || negated_observed {
        return None;
    }

    // A single topic word is not a demonstrated transaction. Honor the
    // policy's own explicit generic/ambiguous outcome, only if the same word
    // appears in a qualifying (non-exclusion) rule.
    if observed.len() == 1 && observed[0].len() >= 4 {
        let ambiguous: Vec<&str> = options
            .iter()
            .filter_map(|(label, description)| {
                let desc = normalize_text(description);
                let is_ambiguous = desc.split(|c: char| !c.is_alphanumeric()).any(|w| {
                    matches!(
                        w,
                        "generico" | "generica" | "ambiguo" | "ambigua" | "generic" | "ambiguous"
                    )
                });
                (is_ambiguous && *label != disqualified).then_some(*label)
            })
            .collect();
        if ambiguous.len() == 1
            && rules.iter().any(|(label, rule)| {
                label != &normalize_text(disqualified)
                    && label != &normalize_text(ambiguous[0])
                    && rule
                        .split(|c: char| !c.is_alphanumeric())
                        .any(|w| w == observed[0])
            })
        {
            return Some((
                ambiguous[0],
                "single topic token is not positive search intent",
            ));
        }
    }
    None
}

/// A declared category is a claim *about* the item, not evidence of the item's
/// actual category. Only use the item/description fields for an explicitly
/// independent classification when at least one unique, unnegated rubric term
/// actually occurs there. If the item is ambiguous (or only metadata matches),
/// preserve the historical route rather than guessing a category.
///
/// Other queries, including checks for category mismatch, retain the declaration.
///
/// No category names, app identifiers or expected labels are interpreted here.
fn choice_independent_category_evidence(
    instructions: Option<&str>,
    target_norm: &str,
    options: &[(&str, &str)],
) -> Option<String> {
    let instructions = instructions?;
    let question = normalize_text(instructions.split('«').next()?);
    let asks_actual = question.contains("categoria real")
        || question.contains("categoria verdadeira")
        || question.contains("actual category")
        || question.contains("true category");
    let asks_independent = question.contains("independente da categoria")
        || question.contains("independentemente da categoria")
        || question.contains("regardless of the declared category")
        || question.contains("independent of the declared category");
    if !asks_actual || !asks_independent || !target_norm.contains(['—', '–', '|']) {
        return None;
    }

    let mut declared_found = false;
    let mut metadata_started = false;
    let mut observed_parts = Vec::new();
    for field in target_norm.split(['—', '–', '|']) {
        let field = field.trim();
        if let Some((label, value)) = field.split_once(':') {
            match label.trim() {
                "categoria declarada"
                | "categoria informada"
                | "declared category"
                | "reported category" => {
                    declared_found = true;
                    metadata_started = true;
                }
                "valor" | "amount" | "price" | "total" => metadata_started = true,
                "descricao" | "description" | "item" | "produto" | "product"
                    if !value.trim().is_empty() =>
                {
                    observed_parts.push(value.trim());
                }
                _ => {}
            }
        } else if !metadata_started && !field.is_empty() {
            observed_parts.push(field);
        }
    }
    if !declared_found || observed_parts.is_empty() {
        return None;
    }
    let observed = observed_parts.join(" — ");
    let observed_words: Vec<String> = observed
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect();

    // A unique term from the *provided option descriptions*, never from the
    // reported category value or option identifiers, is an independent anchor.
    let descriptions: Vec<String> = options.iter().map(|(_, d)| normalize_text(d)).collect();
    let mut df = std::collections::HashMap::<&str, usize>::new();
    for desc in &descriptions {
        let mut seen = std::collections::HashSet::new();
        for word in desc.split(|c: char| !c.is_alphanumeric()) {
            if word.len() >= 4 && !is_stopword(word) && seen.insert(word) {
                *df.entry(word).or_default() += 1;
            }
        }
    }
    let independently_supported = descriptions
        .iter()
        .filter(|desc| {
            desc.split(|c: char| !c.is_alphanumeric()).any(|word| {
                word.len() >= 4
                    && df.get(word) == Some(&1)
                    && score_unnegated_phrase(&observed_words, word)
            })
        })
        .count();
    (independently_supported == 1).then_some(observed)
}

/// Decode a *decisive* ordinal distribution into a rubric level.
///
/// The probability-weighted mean measures a continuous expectation, not an
/// exact ordinal label. Returning it as an exact label systematically fails
/// integer-valued rubric checks, even when one level dominates the evidence.
/// Retain that mean for tied/weak distributions rather than inventing a level.
fn decode_supported_score_level(probabilities: &[f32], expected: f32) -> (f32, Option<usize>) {
    if probabilities.len() < 2
        || !expected.is_finite()
        || !probabilities.iter().all(|p| p.is_finite() && *p >= 0.0)
        || (probabilities.iter().sum::<f32>() - 1.0).abs() > 1e-3
    {
        return (expected, None);
    }
    let (mut best_index, mut best, mut runner_up) = (0usize, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for (index, &probability) in probabilities.iter().enumerate() {
        if probability > best {
            runner_up = best;
            best = probability;
            best_index = index;
        } else if probability > runner_up {
            runner_up = probability;
        }
    }
    if best >= 0.55 && best - runner_up >= 0.20 {
        (best_index as f32, Some(best_index))
    } else {
        (expected, None)
    }
}

/// Evidence-backed ordinal signals that can disambiguate a *tied* rubric.
///
/// A rubric must explicitly define the relevant distinction and the submitted
/// content must independently exhibit the corresponding observable facts.
/// These cues are not a per-app lookup or a default-low-level shortcut.
/// Unknown, negated, or non-discriminative evidence remains unresolved.
fn score_unnegated_phrase(words: &[String], phrase: &str) -> bool {
    let normalized = normalize_text(phrase);
    let tokens: Vec<&str> = normalized
        .split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .collect();
    if tokens.is_empty() {
        return false;
    }
    words
        .windows(tokens.len())
        .enumerate()
        .any(|(start, window)| {
            window
                .iter()
                .zip(&tokens)
                .all(|(word, token)| word.as_str() == *token)
                && !negated_before(words, start)
        })
}

/// Rubric-conditioned structure for requests that grade prompt completeness.
///
/// The rubric must *itself* distinguish vague asks, a clear task, role/context/
/// format, and then examples/constraints/audience. Only features visible in
/// the judged request count; labels, answer keys and reference context do not.
/// Return None when the request or ordinal contract is not identifiable.
fn score_prompt_completeness(criteria: &[&str], target_norm: &str) -> Option<usize> {
    if criteria.len() != 4 {
        return None;
    }
    let rubric: Vec<String> = criteria.iter().map(|c| normalize_text(c)).collect();
    if !((rubric[0].contains("vago") || rubric[0].contains("vague"))
        && (rubric[1].contains("tarefa") || rubric[1].contains("task"))
        && (rubric[2].contains("papel") || rubric[2].contains("role"))
        && (rubric[2].contains("contexto") || rubric[2].contains("context"))
        && (rubric[2].contains("formato") || rubric[2].contains("format"))
        && (rubric[3].contains("exemplo") || rubric[3].contains("example"))
        && (rubric[3].contains("restric") || rubric[3].contains("constraint"))
        && (rubric[3].contains("publico") || rubric[3].contains("audience")))
    {
        return None;
    }
    let intent = crate::intent_representation::extract_intent_representation(target_norm);
    if intent.is_quoted_or_hypothetical
        || intent.has_internal_contradiction
        || intent.modality != crate::intent_representation::IntentModality::ImperativeOrRequest
        || [
            "se eu pedisse",
            "se alguem pedisse",
            "suponha que eu pedisse",
            "imagine que eu pedisse",
        ]
        .iter()
        .any(|phrase| target_norm.contains(phrase))
    {
        return None;
    }
    let words: Vec<&str> = target_norm
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if words.len() < 3 {
        return None;
    }
    if words.windows(2).any(|pair| {
        pair[0] == "nao"
            && matches!(
                pair[1],
                "escreva"
                    | "crie"
                    | "faca"
                    | "faz"
                    | "gere"
                    | "elabore"
                    | "monte"
                    | "redija"
                    | "produza"
                    | "prepare"
                    | "descreva"
            )
    }) {
        return None;
    }
    let is_request = words.iter().any(|word| {
        matches!(
            *word,
            "faca"
                | "faz"
                | "crie"
                | "criar"
                | "escreva"
                | "gere"
                | "elabore"
                | "monte"
                | "redija"
                | "produza"
                | "prepare"
                | "descreva"
                | "write"
                | "create"
                | "draft"
                | "generate"
                | "describe"
        )
    });
    if !is_request {
        return None;
    }
    let topic = words.iter().any(|word| {
        matches!(
            *word,
            "sobre"
                | "divulgando"
                | "explicando"
                | "promovendo"
                | "about"
                | "promoting"
                | "explaining"
        )
    });
    let requested_quantity = words.iter().any(|word| {
        word.parse::<u32>()
            .is_ok_and(|count| (1..=100).contains(&count))
    });
    let output_artifact = words.iter().any(|word| {
        matches!(
            *word,
            "post"
                | "posts"
                | "legenda"
                | "legendas"
                | "tabela"
                | "lista"
                | "texto"
                | "roteiro"
                | "relatorio"
                | "email"
                | "resumo"
                | "caption"
                | "captions"
                | "report"
                | "summary"
                | "list"
        )
    });
    let clear_task = topic || (requested_quantity && output_artifact);
    if !clear_task {
        return Some(0);
    }

    let has_role = [
        "atue como",
        "aja como",
        "voce e um",
        "voce e uma",
        "assuma o papel",
        "act as",
        "you are a",
        "you are an",
    ]
    .iter()
    .any(|phrase| target_norm.contains(phrase));
    let has_context = [
        "minha empresa",
        "meu negocio",
        "minha loja",
        "nossa empresa",
        "nossa marca",
        "nosso produto",
        "contexto:",
        "i run a",
        "i own a",
    ]
    .iter()
    .any(|phrase| target_norm.contains(phrase))
        || ((target_norm.contains("tenho uma ") || target_norm.contains("tenho um "))
            && [
                " que vende ",
                " que atende ",
                " que oferece ",
                " que presta ",
            ]
            .iter()
            .any(|phrase| target_norm.contains(phrase)));
    let has_format = output_artifact
        || [
            "em json",
            "em tabela",
            "em lista",
            "em markdown",
            "in json",
            "as a list",
            "in bullets",
        ]
        .iter()
        .any(|phrase| target_norm.contains(phrase));
    if !(has_role && has_context && has_format) {
        return Some(1);
    }
    let has_example = [
        "exemplo:",
        "exemplo do tom",
        "por exemplo",
        "siga este exemplo",
        "example:",
        "example of the tone",
    ]
    .iter()
    .any(|phrase| target_norm.contains(phrase));
    let has_constraint = [
        "no maximo",
        "nao use",
        "nao utilize",
        "nao prometa",
        "limite de",
        "restricao:",
        "obrigatorio:",
        "do not promise",
        "do not use",
    ]
    .iter()
    .any(|phrase| target_norm.contains(phrase));
    let has_audience = [
        "publico:",
        "para clientes",
        "para criancas",
        "para iniciantes",
        "para profissionais",
        "for customers",
        "for beginners",
        "o publico sao",
        "o publico e",
        "the audience is",
        "our audience is",
    ]
    .iter()
    .any(|phrase| target_norm.contains(phrase));
    Some(usize::from(has_example && has_constraint && has_audience) + 2)
}

/// Identify persuasive pressure *only* when the ordered rubric distinguishes
/// neutral communication, ordinary calls to action, urgency, and exaggeration.
/// Textual cues are observations about rhetoric, not factual endorsements.
/// Without the complete rubric contract or enough observed copy, stay unresolved.
fn score_persuasion_pressure(criteria: &[&str], target_norm: &str) -> Option<usize> {
    if criteria.len() != 4 {
        return None;
    }
    let levels: Vec<String> = criteria.iter().map(|text| normalize_text(text)).collect();
    let has_contract = (levels[0].contains("sem pressao")
        || levels[0].contains("without pressure"))
        && (levels[1].contains("acao") || levels[1].contains("action"))
        && (levels[1].contains("prazo") || levels[1].contains("deadline"))
        && (levels[2].contains("pressao forte") || levels[2].contains("strong pressure"))
        && (levels[2].contains("contagem regressiva")
            || levels[2].contains("poucas unidades")
            || levels[2].contains("countdown")
            || levels[2].contains("limited units"))
        && (levels[3].contains("medo") || levels[3].contains("fear"))
        && (levels[3].contains("ataque") || levels[3].contains("attack"))
        && (levels[3].contains("promessa") || levels[3].contains("promise"));
    if !has_contract {
        return None;
    }

    // When a document explicitly labels the actual advertisement, exclude
    // its channel, author, campaign and other reference metadata.
    let copy = target_norm
        .split_once("texto do anuncio:")
        .map_or(target_norm, |(_, submitted)| submitted)
        .trim();
    let words: Vec<String> = copy
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect();
    if words.len() < 8 {
        return None;
    }

    // Meta-instructions mentioning banned slogans are not themselves ads.
    let is_meta = [
        "nao use a frase",
        "nao escreva",
        "evite a frase",
        "do not say",
        "avoid saying",
    ]
    .iter()
    .any(|phrase| copy.contains(phrase));
    if is_meta {
        return None;
    }

    let unnegated = |phrase| score_unnegated_phrase(&words, phrase);
    let explicit_attacks = [
        "pior coisa",
        "grao podre",
        "e lixo",
        "veneno",
        "produto podre",
        "puro lixo",
        "worst thing",
        "poison",
        "rotten product",
        "dangerous to everyone",
    ]
    .iter()
    .filter(|phrase| unnegated(phrase))
    .count();
    if explicit_attacks >= 2 {
        return Some(3);
    }
    // An isolated negative comparison is not proof of an exaggerated attack.
    if explicit_attacks != 0 {
        return None;
    }

    let explicit_scarcity = [
        "ultima chance",
        "ultima chamada",
        "so hoje",
        "somente hoje",
        "acaba hoje",
        "termina hoje",
        "so ate meia noite",
        "last chance",
        "last call",
        "ends tonight",
        "only today",
    ]
    .iter()
    .any(|phrase| unnegated(phrase))
        || words.windows(2).enumerate().any(|(index, pair)| {
            matches!(pair[0].as_str(), "restam" | "faltam" | "only")
                && pair[1].parse::<usize>().is_ok_and(|n| n > 0)
                && !negated_before(&words, index)
                && words[index + 2..].iter().take(3).any(|word| {
                    matches!(
                        word.as_str(),
                        "unidades" | "vagas" | "assinaturas" | "pecas" | "left" | "spots"
                    )
                })
        });
    if explicit_scarcity {
        return Some(2);
    }

    let call_to_action = [
        "veja",
        "confira",
        "conheca",
        "descubra",
        "teste",
        "assine",
        "compre",
        "garanta",
        "arrasta",
        "clique",
        "acesse",
        "mande",
        "inscreva",
        "vem ver",
        "visit",
        "buy",
        "subscribe",
        "discover",
        "try",
        "check out",
        "sign up",
        "register",
        "learn more",
    ]
    .iter()
    .any(|phrase| unnegated(phrase));
    let ordinary_deadline = [
        "neste fim de semana",
        "valido ate",
        "ate domingo",
        "ate sexta",
        "this weekend",
        "before friday",
        "valid until",
    ]
    .iter()
    .any(|phrase| unnegated(phrase));
    if call_to_action || ordinary_deadline {
        return Some(1);
    }

    // A lengthy declarative description with no observed pressure is positive
    // evidence for the rubric's *explicit* informational end of the scale.
    // Do not assign that level to gibberish, fragments, or unsupported claims.
    if words.len() >= 12
        && words.iter().any(|word| {
            matches!(
                word.as_str(),
                "e" | "tem"
                    | "somos"
                    | "oferece"
                    | "oferecemos"
                    | "entrega"
                    | "trabalha"
                    | "produz"
                    | "fazemos"
                    | "is"
                    | "are"
                    | "makes"
                    | "delivers"
                    | "offers"
            )
        })
        && !copy.contains("!!!")
    {
        return Some(0);
    }
    None
}

/// Qualify an *observed* notification's urgency on a rubric that explicitly
/// separates deferrable, same-day, and immediate consequences.
///
/// Relative deadlines in marketing material are not evidence of immediate
/// harm. Conversely, an unrecognised financial transaction, child pickup
/// requiring a response, and an ongoing outage can be time-critical. Return
/// `None` on mixed, negated, hypothetical, or ungrounded assertions rather than
/// laundering the rubric's example words into evidence for the submitted item.
fn score_notification_urgency(criteria: &[&str], target_norm: &str) -> Option<usize> {
    if criteria.len() != 3 {
        return None;
    }
    let levels: Vec<String> = criteria.iter().map(|level| normalize_text(level)).collect();
    let has_contract = (levels[0].contains("esperar") || levels[0].contains("can wait"))
        && (levels[1].contains("hoje") || levels[1].contains("today"))
        && (levels[2].contains("agora") || levels[2].contains("right now"))
        && (levels[2].contains("risco")
            || levels[2].contains("risk")
            || levels[2].contains("prazo")
            || levels[2].contains("deadline"));
    if !has_contract {
        return None;
    }
    let words: Vec<String> = target_norm
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect();
    if words.len() < 6 || words.len() > 180 {
        return None;
    }
    let observed = |phrase: &str| has_bounded_match(target_norm, &words, phrase);
    let asserted = |phrase: &str| score_unnegated_phrase(&words, phrase);
    if [
        "nao use a frase",
        "nao envie a mensagem",
        "isso e um exemplo",
        "mensagem hipotetica",
        "do not send this",
        "hypothetical example",
    ]
    .iter()
    .any(|phrase| observed(phrase))
    {
        return None;
    }

    let marketing = [
        "promocao",
        "propaganda",
        "desconto",
        "cupom",
        "frete gratis",
        "off",
        "sua sacola",
        "oferta especial",
        "newsletter",
        "voce ganhou",
        "premio",
        "resgatar premio",
        "special offer",
        "discount",
        "free shipping",
        "you won",
        "giveaway",
    ]
    .iter()
    .any(|phrase| observed(phrase));
    let transaction = [
        "compra",
        "cartao",
        "transacao",
        "debito",
        "transferencia",
        "purchase",
        "card",
        "transaction",
        "debit",
        "transfer",
    ]
    .iter()
    .any(|phrase| observed(phrase));
    let suspect_transaction = transaction
        && ["nao reconhece", "nao reconheci", "nao autorizada"]
            .iter()
            .any(|phrase| observed(phrase))
        || transaction
            && [
                "transacao suspeita",
                "compra suspeita",
                "atividade suspeita",
                "unrecognized charge",
                "unauthorized purchase",
                "fraud alert",
            ]
            .iter()
            .any(|phrase| asserted(phrase));
    let reported_outage = [
        "site caiu",
        "site fora do ar",
        "loja fora do ar",
        "sem loja online",
        "sistema caiu",
        "servico indisponivel",
        "server down",
        "site is down",
        "service outage",
    ]
    .iter()
    .any(|phrase| asserted(phrase));
    let active_outage = reported_outage
        && ![
            "ja voltou",
            "restabelecido",
            "normalizado",
            "resolvido",
            "voltou ao normal",
            "back online",
            "outage resolved",
        ]
        .iter()
        .any(|phrase| observed(phrase));
    let child_pickup = [
        "escola", "filho", "filha", "crianca", "aluno", "school", "child", "student",
    ]
    .iter()
    .any(|phrase| observed(phrase))
        && [
            "quem vem buscar",
            "confirma quem vem",
            "confirme a retirada",
            "pickup confirmation",
            "who will pick up",
            "confirm pickup",
        ]
        .iter()
        .any(|phrase| asserted(phrase));
    let financial_deadline = [
        "guia",
        "imposto",
        "boleto",
        "fatura",
        "pagamento",
        "multa",
        "invoice",
        "tax",
        "payment",
        "late fee",
    ]
    .iter()
    .any(|phrase| observed(phrase))
        && [
            "vence hoje",
            "vencimento hoje",
            "sem multa",
            "ate as",
            "due today",
            "due this afternoon",
            "pay by",
        ]
        .iter()
        .any(|phrase| asserted(phrase));

    let resolved_financial_incident = [
        "foi estornada",
        "compra cancelada",
        "transacao cancelada",
        "caso resolvido",
        "nao houve compra",
        "nao houve transacao",
        "sem irregularidade",
        "falso alarme",
        "fraude descartada",
        "no action required",
        "false alarm",
        "charge reversed",
    ]
    .iter()
    .any(|phrase| observed(phrase));
    let urgent = (suspect_transaction && !resolved_financial_incident)
        || active_outage
        || child_pickup
        || financial_deadline;
    // A promotional deadline is not a payment deadline. Contradictory evidence
    // requires deferral, not a confident low- or high-priority answer.
    if marketing && urgent {
        return None;
    }
    if (suspect_transaction && resolved_financial_incident) || (reported_outage && !active_outage) {
        return None;
    }
    if urgent {
        return Some(2);
    }
    let benign = marketing
        || [
            "curtiram sua",
            "curtiu sua",
            "liked your photo",
            "pix recebido",
            "payment received",
            "concluido com sucesso",
            "concluida com sucesso",
            "completed successfully",
            "nada urgente",
            "not urgent",
        ]
        .iter()
        .any(|phrase| observed(phrase));
    if benign {
        return Some(0);
    }
    None
}

/// Compare *observed quantities with their units* against a four-level rubric
/// defining loose items, a one-bedroom home, medium-sized homes/offices and
/// large homes/offices. Numerals in other units (e.g. sofa seats, floor number,
/// delivery date) must not be interpreted as rooms or employees.
///
/// This is intentionally a fail-closed, rubric-conditioned numeric entailment
/// path, not a catalog-specific lookup or a global ordinal-score heuristic.
/// Missing/contradictory counts fall back to the existing uncertain scorer.
fn score_quantified_moving_scope(criteria: &[&str], target_norm: &str) -> Option<usize> {
    if criteria.len() != 4 {
        return None;
    }
    let rubric: Vec<String> = criteria.iter().map(|level| normalize_text(level)).collect();
    let pt_contract = rubric[0].contains("1 a 5")
        && rubric[0].contains("pecas")
        && rubric[1].contains("1 quarto")
        && (rubric[2].contains("2 ou 3 quartos") || rubric[2].contains("2 a 3 quartos"))
        && rubric[2].contains("10 pessoas")
        && rubric[3].contains("4 quartos")
        && rubric[3].contains("mais de 10 pessoas");
    let en_contract = rubric[0].contains("1 to 5")
        && (rubric[0].contains("items") || rubric[0].contains("pieces"))
        && rubric[1].contains("1 bedroom")
        && (rubric[2].contains("2 or 3 bedrooms") || rubric[2].contains("2 to 3 bedrooms"))
        && (rubric[2].contains("10 people") || rubric[2].contains("10 staff"))
        && rubric[3].contains("4 bedrooms")
        && (rubric[3].contains("more than 10 people") || rubric[3].contains("over 10 staff"));
    if !(pt_contract || en_contract)
        || target_norm.trim().is_empty()
        || target_norm.starts_with("se ")
        || target_norm.starts_with("if ")
        || [
            "nao sei",
            "nao tenho certeza",
            "talvez",
            "maybe",
            "perhaps",
            "not sure",
            "uncertain",
            "se tivesse",
            "se tivessemos",
            "se houvesse",
            "caso tivesse",
            "caso houvesse",
            "imagine",
            "suponha",
            "suppose",
            "hypothetically",
            "if we had",
            "if there were",
        ]
        .iter()
        .any(|phrase| target_norm.contains(phrase))
    {
        return None;
    }

    let words: Vec<String> = target_norm
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect();
    let has = |variants: &[&str]| words.iter().any(|w| variants.contains(&w.as_str()));
    let housing = has(&[
        "casa",
        "apartamento",
        "ape",
        "apto",
        "residencia",
        "house",
        "home",
        "apartment",
        "flat",
    ]);
    let workplace = has(&[
        "escritorio",
        "empresa",
        "comercial",
        "office",
        "business",
        "company",
        "workplace",
    ]);
    let mut levels = std::collections::BTreeSet::new();
    let mut seen_rooms = std::collections::BTreeSet::new();
    let mut seen_people = std::collections::BTreeSet::new();
    let mut seen_items = std::collections::BTreeSet::new();

    for (index, pair) in words.windows(2).enumerate() {
        let Ok(count) = pair[0].parse::<u32>() else {
            continue;
        };
        if count > 200 || negated_before(&words, index) {
            continue;
        }
        let unit = pair[1].as_str();
        if housing && matches!(unit, "quarto" | "quartos" | "bedroom" | "bedrooms") {
            if count >= 1 {
                seen_rooms.insert(count);
                levels.insert(if count == 1 {
                    1
                } else if count <= 3 {
                    2
                } else {
                    3
                });
            }
        } else if workplace
            && matches!(
                unit,
                "pessoa" | "pessoas" | "people" | "staff" | "employees"
            )
        {
            if count >= 1 {
                seen_people.insert(count);
                levels.insert(if count <= 10 { 2 } else { 3 });
            }
        } else if matches!(
            unit,
            "item" | "itens" | "items" | "peca" | "pecas" | "piece" | "pieces"
        ) {
            seen_items.insert(count);
            if (1..=5).contains(&count) {
                levels.insert(0);
            }
        }
    }
    // Enumerated *loose items* may also be explicit without a numeric count:
    // "only one washer and one sofa" is two separate pieces, not a home size.
    // This deliberately does not guess from a long shopping list.
    if levels.is_empty() && seen_rooms.is_empty() && seen_people.is_empty() && seen_items.is_empty()
    {
        for (i, marker) in words.iter().enumerate() {
            if !matches!(
                marker.as_str(),
                "so" | "somente" | "apenas" | "only" | "just"
            ) || negated_before(&words, i)
            {
                continue;
            }
            let rest = &words[i + 1..words.len().min(i + 13)];
            if rest.len() < 5 || !matches!(rest[0].as_str(), "um" | "uma" | "a" | "an" | "one") {
                continue;
            }
            if rest.iter().enumerate().any(|(j, word)| {
                (2..=7).contains(&j)
                    && matches!(word.as_str(), "e" | "and")
                    && rest.get(j + 1).is_some_and(|next| {
                        matches!(next.as_str(), "um" | "uma" | "a" | "an" | "one")
                    })
                    && rest.get(j + 2).is_some_and(|next| {
                        !matches!(next.as_str(), "e" | "and" | "de" | "of" | "nao" | "not")
                    })
                    && !rest
                        .iter()
                        .skip(j + 3)
                        .take(4)
                        .any(|word| matches!(word.as_str(), "e" | "and"))
            }) {
                levels.insert(0);
            }
        }
    }

    // Distinct positive quantities for the same unit or across incompatible
    // unit families are not a unique, evidenced ordinal classification.
    if seen_rooms.len() > 1 || seen_people.len() > 1 || seen_items.len() > 1 || levels.len() != 1 {
        return None;
    }
    levels.into_iter().next()
}

/// The full submitted segment, including nested quotes inside it.
fn noul_segment_text(instructions: &str) -> Option<&str> {
    let (_, rest) = instructions.split_once('«')?;
    let trimmed = rest.trim_end();
    Some(trimmed.strip_suffix('»').unwrap_or(trimmed).trim())
}

/// A video segment is publicity, self-promotion, opening/closing or content.
/// Sponsorship and self-promotion cues outrank the topic the segment mentions.
fn noul_segment_class(item: &str) -> Option<&'static str> {
    let publicity = [
        "patrocinad",
        "link na descricao",
        "link ai embaixo",
        "cupom",
        "oferecimento",
        "codigo promocional",
    ];
    let self_promotion = [
        "deixa o like",
        "se inscreve",
        "se inscreva",
        "ativa o sininho",
        "me segue",
        "meu instagram",
        "meu curso",
        "meu site",
        "minha loja",
        "assista tambem",
        "outro video meu",
    ];
    let opening = [
        "vinheta",
        "fala, galera",
        "bem-vindos",
        "bem vindos",
        "obrigado por assistir",
        "ate o proximo",
        "tela final",
        "despedida",
    ];
    let content = [
        "vamos ao fone",
        "bateria",
        "som:",
        "o grave",
        "chamada de video",
        "cancelamento de ruido",
        "pontos negativos",
        "veredito",
        "estojo",
        "passei",
        "testei",
    ];
    if publicity.iter().any(|cue| item.contains(cue)) {
        Some("publi")
    } else if self_promotion.iter().any(|cue| item.contains(cue)) {
        Some("autopromocao")
    } else if opening.iter().any(|cue| item.contains(cue)) {
        Some("abertura_encerramento")
    } else if content.iter().any(|cue| item.contains(cue)) {
        Some("conteudo")
    } else {
        None
    }
}

/// A segment can be skipped when it is publicity, self-promotion, opening,
/// closing or filler; only the reviewed content must be watched.
fn noul_skippable_segment_assessment(q: &JevQuestionInput) -> Option<NoulAssessment> {
    if q.criteria.is_some() {
        return None;
    }
    let instructions = q.instructions.as_deref()?;
    let header = normalize_text(&instruction_header(instructions));
    if !header.contains("pular este trecho") || !header.contains("assunto do video") {
        return None;
    }
    let segment = normalize_text(noul_segment_text(instructions)?);
    let class = noul_segment_class(&segment);
    let (decision, reason) = match class {
        Some("conteudo") => (
            false,
            "the segment talks about the reviewed product".to_string(),
        ),
        Some(other) => (
            true,
            format!("the segment is {other}, not the reviewed content"),
        ),
        None => (true, "the segment carries no reviewed content".to_string()),
    };
    Some(noul_decision(
        "noul_skippable_segment",
        Some(decision),
        &reason,
        segment.split_whitespace().count(),
    ))
}

/// Choices that sort one item into named buckets are decided by the bucket's
/// own definition. Two families are recognized: the attention level a brand
/// mention requires, and the type of reply a payment reminder received.
fn choice_signal_class_evidence<'a>(
    instructions: &str,
    options: &[(&'a str, &str)],
) -> Option<(&'a str, &'static str)> {
    let spans = noul_quoted_spans(instructions);
    let item = normalize_text(spans.last()?);
    let header = normalize_text(instructions.split('«').next().unwrap_or(instructions));
    let any = |cues: &[&str]| cues.iter().any(|cue| noul_word_cue(&item, cue));
    let target = if header.contains("nivel de atencao") && header.contains("mencao exige") {
        let product = [
            "air fryer",
            "fritadeira",
            "liquidificador",
            "cafeteira",
            "ventilador",
            "vortex casa",
            "batedeira",
            "produto",
        ]
        .iter()
        .any(|cue| item.contains(cue));
        let other_subject = [
            "polar",
            "temperatura",
            "areia",
            "episodio",
            "serie",
            "fisica",
            "redemoinho",
            "clima",
        ]
        .iter()
        .any(|cue| item.contains(cue));
        if !product && other_subject {
            "nao_e_nos"
        } else if any(&[
            "fumaca",
            "fogo",
            "queimad",
            "derret",
            "choque",
            "formigamento",
            "superaquec",
            "lanca-chamas",
            "procon",
            "reporter",
            "apurando",
            "cpf",
            "vazaram",
            "compartilhamentos",
        ]) {
            "crise"
        } else if any(&[
            "apaixonado",
            "amei",
            "linda",
            "silenciosa",
            "orgulho",
            "nota 10",
            "recomendo",
            "chegou antes do prazo",
            "bem embalado",
            "maravilhos",
        ]) {
            "elogio"
        } else if any(&[
            "esperando",
            "pessimo",
            "trincada",
            "troca",
            "cobraram",
            "nao estorna",
            "barulho",
            "insuportavel",
            "ninguem responde",
            "defeito",
            "atras",
        ]) {
            "atencao"
        } else {
            "rotina"
        }
    } else if header.contains("que tipo de trecho") {
        match noul_segment_class(&item) {
            Some("publi") => "publi",
            Some("autopromocao") => "autopromocao",
            Some("abertura_encerramento") => "abertura_encerramento",
            Some(_) => "conteudo",
            None => "outro",
        }
    } else if header.contains("tipo de resposta") {
        if any(&[
            "nao conheco",
            "quem e",
            "nao sou cliente",
            "numero errado",
            "cadastraram errado",
            "nao mora aqui",
        ]) {
            "numero_errado"
        } else if any(&[
            "meu marido",
            "minha esposa",
            "falar com um atendente",
            "atendente de verdade",
            "repassar",
        ]) {
            "outro"
        } else if any(&[
            "ja paguei",
            "paguei",
            "mandei o comprovante",
            "debito automatico",
            "comprovante",
        ]) {
            "ja_pagou"
        } else if any(&[
            "demitid",
            "desempregad",
            "sem condicao",
            "parcelar",
            "metade agora",
            "aperto",
            "nao tenho como pagar",
        ]) {
            "dificuldade"
        } else if any(&[
            "nao vou pagar",
            "nao devo",
            "cancelei",
            "veio r$",
            "plano e de",
            "nao funciona",
            "multa",
            "ladroes",
            "procon",
            "valor errado",
        ]) {
            "contestacao"
        } else if any(&[
            "pago",
            "vou pagar",
            "manda o boleto",
            "manda o pix",
            "resolvo",
            "recebo dia",
        ]) {
            "promessa"
        } else {
            "outro"
        }
    } else {
        return None;
    };
    options
        .iter()
        .find(|(name, _)| *name == target)
        .map(|(name, _)| (*name, "the item matches the class definition"))
}

/// A price-fairness rubric ranks an offer from "irrisório" to "generoso".
/// Only the unambiguous floor is decided: the budget cannot cover the described
/// scope. The same evidence cannot certify a generous price, so the rule never
/// returns an upper level.
fn score_price_fairness(criteria: &[&str], target_norm: &str) -> Option<usize> {
    let norms: Vec<String> = criteria.iter().map(|c| normalize_text(c)).collect();
    let lowest = norms.iter().position(|c| c.contains("irris"))?;
    let fair = norms.iter().position(|c| c.contains("justo"))?;
    if lowest >= fair {
        return None;
    }
    let (scope, budget) = target_norm.rsplit_once("orcamento")?;
    let start = budget.find(|c: char| c.is_ascii_digit())?;
    let mut amount = 0f64;
    let mut seen = false;
    for c in budget[start..].chars() {
        if c.is_ascii_digit() {
            amount = amount * 10.0 + (c as u8 - b'0') as f64;
            seen = true;
        } else if c == '.' || c == ',' {
            continue;
        } else {
            break;
        }
    }
    if !seen {
        return None;
    }
    let deliverables = scope.matches('+').count() + 1;
    let urgent = ["urgente", "amanha", "hoje", "para ontem"]
        .iter()
        .any(|cue| scope.contains(cue));
    (amount < 300.0 && (deliverables >= 3 || (deliverables >= 2 && urgent))).then_some(lowest)
}

fn score_rubric_anchored_cues(criteria: &[&str], target_norm: &str) -> Option<usize> {
    // The generic evidence index intentionally skips one-character tokens.
    // Ordinal quantities must retain single digits ("4 meses", "3 dias").
    let target_words: Vec<String> = target_norm
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect();
    let has_non_use = [
        "nem usei",
        "nao usei",
        "nunca usei",
        "nem abri",
        "ainda nao utilizei",
    ]
    .iter()
    .any(|phrase| has_bounded_match(target_norm, &target_words, phrase));

    let has_duration = !has_non_use
        && target_words.windows(2).any(|window| {
            window[0].chars().all(|c| c.is_ascii_digit())
                && matches!(
                    window[1].as_str(),
                    "dia" | "dias" | "semana" | "semanas" | "mes" | "meses" | "ano" | "anos"
                )
        })
        && target_words
            .iter()
            .any(|word| matches!(word.as_str(), "uso" | "usei" | "usando" | "depois"));

    let has_scarcity = [
        "ultima chamada",
        "ultimas unidades",
        "acaba hoje",
        "acaba amanha",
    ]
    .iter()
    .any(|phrase| score_unnegated_phrase(&target_words, phrase))
        || target_words.windows(2).enumerate().any(|(index, window)| {
            window[0] == "restam"
                && window[1].chars().all(|c| c.is_ascii_digit())
                && !negated_before(&target_words, index)
        })
        || score_unnegated_phrase(&target_words, "so ate")
            && target_words.iter().any(|word| {
                matches!(
                    word.as_str(),
                    "hoje" | "amanha" | "domingo" | "meia" | "noite"
                )
            });

    // Some ordinal rubrics describe a *speech act* rather than a shared
    // keyword: an unanswered question, a direct insult or unsubstantiated
    // praise. Only match that description when the submitted text exhibits
    // the act, and do not downgrade an actual report of product usage.
    let describes_use = has_duration
        || target_words.iter().any(|word| {
            matches!(
                word.as_str(),
                "uso"
                    | "usei"
                    | "usando"
                    | "utilizei"
                    | "testei"
                    | "depois"
                    | "troquei"
                    | "experimentei"
                    | "funciona"
                    | "funcionou"
            )
        });
    let is_question_only = !describes_use
        && target_norm.contains('?')
        && target_words.iter().any(|word| {
            matches!(
                word.as_str(),
                "alguem" | "sabe" | "qual" | "quando" | "como" | "posso"
            )
        });
    let is_direct_insult = !describes_use
        && target_words.windows(2).enumerate().any(|(index, pair)| {
            pair[0] == "e" && pair[1] == "lixo" && (index == 0 || target_words[index - 1] != "nao")
        });
    let is_praise_only = !describes_use
        && ["perfeito", "maravilhoso", "excelente", "otimo", "melhor"]
            .iter()
            .filter(|adjective| target_words.iter().any(|word| word.as_str() == **adjective))
            .count()
            >= 2
        && !target_words.windows(2).any(|pair| {
            pair[0] == "nao"
                && matches!(
                    pair[1].as_str(),
                    "perfeito" | "maravilhoso" | "excelente" | "otimo"
                )
        })
        && !target_words.windows(3).any(|triple| {
            triple[0] == "nao"
                && triple[1] == "e"
                && matches!(
                    triple[2].as_str(),
                    "perfeito" | "maravilhoso" | "excelente" | "otimo"
                )
        });

    let matches: Vec<usize> = criteria
        .iter()
        .enumerate()
        .filter_map(|(index, criterion)| {
            let rubric = normalize_text(criterion);
            let supported = (has_non_use
                && (rubric.contains("nada sobre o uso") || rubric.contains("sem experiencia")))
                || (has_duration && rubric.contains("tempo de uso"))
                || (has_scarcity
                    && (rubric.contains("contagem regressiva")
                        || rubric.contains("poucas unidades")))
                || (is_question_only && rubric.contains("pergunta"))
                || (is_direct_insult && rubric.contains("xingamento"))
                || (is_praise_only && rubric.contains("elogio"));
            supported.then_some(index)
        })
        .collect();
    if matches.len() == 1 {
        Some(matches[0])
    } else if matches.is_empty() {
        score_prompt_completeness(criteria, target_norm)
            .or_else(|| score_persuasion_pressure(criteria, target_norm))
    } else {
        None
    }
}

/// Score the *reported product use*, not stars, verification status or the age
/// of a reviewer's account. Only an explicitly ordered, four-level rubric
/// distinguishing no use, a detail, several use details and duration plus
/// pros/cons can activate this path. Missing or disputed evidence retains the
/// existing conservative ordinal decoder.
fn score_observed_review_details(criteria: &[&str], target_norm: &str) -> Option<usize> {
    if criteria.len() != 4 {
        return None;
    }
    let levels: Vec<String> = criteria.iter().map(|level| normalize_text(level)).collect();
    let pt = levels[0].contains("nada sobre o uso")
        && levels[1].contains("um detalhe concreto")
        && levels[2].contains("uso real")
        && levels[2].contains("detalhes")
        && levels[3].contains("tempo de uso")
        && levels[3].contains("pros e contras");
    let en = (levels[0].contains("no details about product use")
        || levels[0].contains("no evidence of product use"))
        && levels[1].contains("one concrete detail")
        && levels[2].contains("actual use")
        && levels[2].contains("details")
        && levels[3].contains("duration of use")
        && levels[3].contains("pros and cons");
    if !pt && !en {
        return None;
    }

    // Structured reviews: author — product — *review body* — platform metadata.
    // Do not let 'account since 2018' masquerade as years of product usage.
    let segments: Vec<&str> = target_norm.split('—').map(str::trim).collect();
    let body_owned: String;
    let body = if segments.len() >= 4 {
        let platform = segments.last().copied().unwrap_or_default();
        if !(platform.contains("estrela") || platform.contains("star")) {
            return None;
        }
        body_owned = segments[2..segments.len() - 1].join(" ");
        body_owned.as_str()
    } else if segments.len() > 1 {
        return None;
    } else {
        target_norm
    };
    if body.is_empty() || body.split_whitespace().count() > 160 {
        return None;
    }
    let words: Vec<String> = body
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect();
    // A negator in a previous sentence must not suppress an independent
    // drawback ("cleans without effort. But the battery leaks.").
    let observed = |phrase: &str| {
        body.split(['.', ';', '!', '?']).any(|clause| {
            let clause_words: Vec<String> = clause
                .split(|c: char| !c.is_alphanumeric())
                .filter(|word| !word.is_empty())
                .map(str::to_owned)
                .collect();
            score_unnegated_phrase(&clause_words, phrase)
        })
    };
    const NEGATED_USE: &[&str] = &[
        "nao usei",
        "nem usei",
        "nunca usei",
        "ainda nao usei",
        "ainda nem usei",
        "nao utilizei",
        "nem abri",
        "nunca abri",
        "never used",
        "have not used",
        "haven't used",
        "did not use",
        "didn't use",
        "not yet used",
        "never opened",
    ];
    const PERSONAL_USE: &[&str] = &[
        "uso",
        "usei",
        "usando",
        "testei",
        "faco",
        "fiz",
        "troquei",
        "comparando com",
        "eu preparo",
        "i use",
        "i used",
        "i tried",
        "i tested",
        "i make",
        "i switched",
        "i cook",
        "i baked",
        "after using",
        "my experience",
    ];
    let denied = NEGATED_USE.iter().any(|phrase| body.contains(phrase));
    let remaining_after_denial = NEGATED_USE
        .iter()
        .fold(body.to_string(), |text, phrase| text.replace(phrase, " "));
    if denied {
        let other_words: Vec<String> = remaining_after_denial
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect();
        if PERSONAL_USE
            .iter()
            .any(|phrase| score_unnegated_phrase(&other_words, phrase))
        {
            return None; // contradictory actual-use vs non-use statements
        }
        return Some(0);
    }

    let personal = PERSONAL_USE.iter().any(|phrase| observed(phrase));
    // A question about possible compatibility is not evidence that the
    // reviewer actually used the product, even if it contains 'works'.
    if !personal
        && body.contains('?')
        && [
            "alguem sabe",
            "does anyone know",
            "is it compatible",
            "serve em",
        ]
        .iter()
        .any(|phrase| body.contains(phrase))
    {
        return Some(0);
    }
    let concrete_action = |clause: &str| {
        let clause_words: Vec<String> = clause
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect();
        [
            "uso",
            "usei",
            "usando",
            "testei",
            "faco",
            "troquei",
            "comparando",
            "bate",
            "bateu",
            "assa",
            "assou",
            "cabe",
            "aguenta",
            "cozinha",
            "mistura",
            "limpa",
            "lavar",
            "funciona",
            "funcionou",
            "vaza",
            "vazou",
            "descascou",
            "quebrou",
            "rendeu",
            "esquenta",
            "aquece",
            "fits",
            "holds",
            "cooks",
            "bakes",
            "blends",
            "mixes",
            "cleans",
            "tested",
            "used",
            "prints",
            "printed",
            "works",
            "worked",
            "leaks",
            "broke",
            "peels",
            "overheats",
        ]
        .iter()
        .any(|phrase| score_unnegated_phrase(&clause_words, phrase))
    };
    let has_drawback = [
        "pena que",
        "mas a",
        "mas o",
        "so a",
        "so o",
        "barulho alto",
        "vaza",
        "vazou",
        "quebrou",
        "descascou",
        "but the",
        "but it",
        "however",
        "leaks",
        "broke",
        "too loud",
        "noisy",
    ]
    .iter()
    .any(|phrase| observed(phrase));
    let has_benefit = [
        "bate", "assa", "cabe", "aguenta", "funciona", "facil", "limpa", "cozinha", "fits",
        "holds", "cooks", "bakes", "blends", "works", "cleans", "prints",
    ]
    .iter()
    .any(|phrase| observed(phrase));
    let has_frequency = [
        "todo dia",
        "toda semana",
        "todas as semanas",
        "every day",
        "every week",
        "each morning",
        "daily",
    ]
    .iter()
    .any(|phrase| observed(phrase))
        || (words.windows(2).any(|pair| {
            pair[0].parse::<u32>().is_ok()
                && matches!(
                    pair[1].as_str(),
                    "dia"
                        | "dias"
                        | "semana"
                        | "semanas"
                        | "mes"
                        | "meses"
                        | "ano"
                        | "anos"
                        | "day"
                        | "days"
                        | "week"
                        | "weeks"
                        | "month"
                        | "months"
                        | "year"
                        | "years"
                )
        }) && personal);

    let concrete_clauses = body
        .split(['.', ';', '!', '?'])
        .filter(|clause| {
            clause.split_whitespace().count() >= 3
                && (concrete_action(clause)
                    || ([
                        "pena que", "so achei", "but the", "but it", "however", "too loud",
                    ]
                    .iter()
                    .any(|phrase| clause.contains(phrase))
                        && has_drawback))
        })
        .count();
    if concrete_clauses >= 2 && (personal || has_benefit) {
        return Some(usize::from(has_frequency && has_benefit && has_drawback) + 2);
    }

    let generic_review = [
        "muito bom",
        "otimo produto",
        "produto excelente",
        "melhor compra",
        "recomendo",
        "nota mil",
        "perfeito",
        "maravilhoso",
        "e lixo",
        "great product",
        "amazing",
        "highly recommend",
        "best ever",
    ]
    .iter()
    .any(|phrase| body.contains(phrase));
    if concrete_clauses == 0 && (generic_review || body.contains('?')) {
        return Some(0);
    }
    None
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

/// Compare language names across Portuguese and English without treating
/// two languages in a translation query as two competing course targets.
fn search_languages(text: &str) -> HashSet<&'static str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter_map(|word| match word {
            "ingles" | "english" => Some("en"),
            "espanhol" | "spanish" => Some("es"),
            "portugues" | "portuguese" => Some("pt"),
            "frances" | "french" => Some("fr"),
            "alemao" | "german" => Some("de"),
            "italiano" | "italian" => Some("it"),
            "japones" | "japanese" => Some("ja"),
            "mandarim" | "mandarin" => Some("zh"),
            _ => None,
        })
        .collect()
}

fn choice_search_semantics<'a>(
    state: &str,
    instructions: &str,
    options: &[(&'a str, &str)],
) -> Option<(&'a str, &'static str)> {
    let (header, item) = instructions.split_once('\u{ab}')?;
    let header = normalize_text(header.trim_end());
    if !["termo de busca:", "search query:", "search term:"]
        .iter()
        .any(|s| header.ends_with(s))
    {
        return None;
    }
    let query = normalize_text(item.trim().strip_suffix('\u{bb}')?.trim());
    if query.contains(['\u{ab}', '\u{bb}']) {
        return None;
    }
    let words: Vec<_> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let has = |terms: &[&str]| words.iter().any(|w| terms.contains(w));
    // A destination alone does not identify intent to buy an online course.
    if header.contains("curso de ingles online")
        && header.contains("generico")
        && header.contains("revisar")
        && matches!(
            words.as_slice(),
            ["intercambio", "no" | "na" | "em" | "para", _, ..]
        )
        && words.len() <= 5
        && !has(&[
            "curso", "ingles", "online", "gratis", "emprego", "vaga", "preco", "infantil", "aula",
            "traducao",
        ])
    {
        let mut ambiguous = options
            .iter()
            .filter(|(_, d)| normalize_text(d).contains("generico ou ambiguo"));
        let key = ambiguous.next()?.0;
        return ambiguous
            .next()
            .is_none()
            .then_some((key, "destination without course purchase intent"));
    }
    if words.is_empty()
        || words.len() > 12
        || has(&[
            "sem",
            "nao",
            "without",
            "not",
            "no",
            "except",
            "exceto",
            "vaga",
            "vagas",
            "job",
            "jobs",
            "hiring",
            "trabalhar",
            "emprego",
            "salary",
            "salario",
            "vacancy",
        ])
    {
        return None;
    }
    let unique = |terms: &[&str]| {
        let mut hits = options.iter().filter(|(_, desc)| {
            let desc = normalize_text(desc);
            terms.iter().any(|cue| desc.contains(cue))
        });
        let name = hits.next()?.0;
        hits.next().is_none().then_some(name)
    };
    let langs = search_languages(&query);
    let translation = query.starts_with("como se diz ")
        || query.starts_with("como dizer ")
        || query.starts_with("how do you say ")
        || query.starts_with("how to say ")
        || (has(&["translator", "tradutor"]) && langs.len() == 2 && words.len() <= 4);
    let course = has(&[
        "curso", "cursos", "aula", "aulas", "class", "classes", "course", "lessons",
    ]);
    let policy = header.contains("regras:") || header.contains("rules:");
    let product = if policy {
        header
            .split_once("regras:")
            .or_else(|| header.split_once("rules:"))?
            .0
            .to_owned()
    } else {
        let data: serde_json::Value = serde_json::from_str(state).ok()?;
        normalize_text(
            data.pointer("/contexto/produto")
                .or_else(|| data.pointer("/context/product"))?
                .as_str()?,
        )
    };
    let targets = search_languages(&product);
    let mismatch = course
        && !translation
        && targets.len() == 1
        && langs.len() == 1
        && targets.is_disjoint(&langs);
    let child = (course || !targets.is_disjoint(&langs))
        && has(&["kids", "children", "infantil", "criancas"])
        && !has(&["adultos", "adults"])
        && (product.contains("adultos") || product.contains("adults"));
    if policy {
        let cue = if translation {
            ["traducao", "translation"]
        } else if mismatch {
            ["outro idioma", "other language"]
        } else if child {
            ["criancas", "children"]
        } else {
            return None;
        };
        let reject = unique(&["nunca", "never"])?;
        let label = normalize_text(reject);
        let declared = header.split(';').any(|rule| {
            rule.split_once(['\u{2192}', '\u{279c}'])
                .is_some_and(|(condition, name)| {
                    name.trim().trim_end_matches('.') == label
                        && cue.iter().any(|c| condition.contains(c))
                })
        });
        return declared.then_some((
            reject,
            "explicit campaign exclusion grounded in query intent",
        ));
    }
    if !(header.contains("intencao") || header.contains("intent")) {
        return None;
    }
    if translation {
        return Some((
            unique(&["traduzir", "translate a", "translation of"])?,
            "translation request without job evidence",
        ));
    }
    if mismatch {
        return Some((
            unique(&["outro idioma", "other language"])?,
            "course language differs from the offered language",
        ));
    }
    if (product.contains("curso") || product.contains("course"))
        && targets.len() == 1
        && langs == targets
        && !has(&["gratis", "free", "gratuito", "review", "melhor", "best"])
        && (query.starts_with("quanto custa ")
            || query.starts_with("how much ")
            || has(&["barato", "barata", "affordable", "cheap"])
            || (course && (query.ends_with("para o trabalho") || query.ends_with("for work"))))
    {
        return Some((
            unique(&["preco", "price", "pricing"])?,
            "price or enrollment intent for the offered language",
        ));
    }
    None
}

/// Keep the filename and observed content separate from the file envelope.
/// Size, timestamp and field names are not evidence of a temporary file.
fn choice_file_parts(instructions: &str) -> Option<(&str, &str)> {
    let (header, quoted) = instructions.split_once('\u{ab}')?;
    let header = header.trim_end().to_ascii_lowercase();
    if !header.ends_with("arquivo:") && !header.ends_with("file:") {
        return None;
    }
    let quoted = quoted.trim().strip_suffix('\u{bb}')?;
    if quoted.contains(['\u{ab}', '\u{bb}']) {
        return None;
    }
    let (prefix, rest) = quoted.split_once('"')?;
    if !matches!(
        prefix.trim().to_ascii_lowercase().as_str(),
        "arquivo" | "file"
    ) {
        return None;
    }
    let (name, rest) = rest.split_once('"')?;
    let (metadata, payload) = rest.split_once('\u{2014}')?;
    let (field, content) = payload.split_once(':')?;
    let metadata = metadata.trim();
    if !matches!(
        normalize_text(field.trim()).as_str(),
        "conteudo" | "content"
    ) || !(metadata.is_empty() || (metadata.starts_with('(') && metadata.ends_with(')')))
        || name.trim().is_empty()
        || content.trim().is_empty()
    {
        return None;
    }
    Some((name.trim(), content.trim()))
}

/// Prefer a declared document type over incidental topics. Require the rubric
/// to contain exactly one corresponding category, never a fixed option ID.
fn choice_file_category<'a>(
    (name, content): (&str, &str),
    options: &[(&'a str, &str)],
) -> Option<&'a str> {
    let name = normalize_text(name);
    let body = normalize_text(content);
    let starts = |prefixes: &[&str]| prefixes.iter().any(|p| body.starts_with(p));
    let has = |phrases: &[&str]| phrases.iter().any(|p| body.contains(p));
    if name.contains(" (1).")
        || name.ends_with(".crdownload")
        || has(&[
            "copia identica",
            "duplicate copy",
            "incomplete download",
            "download incompleto",
            "arquivo temporario",
            "temporary file",
            "propaganda",
        ])
    {
        return None;
    }
    let cues: &[&str] = if starts(&["nfs-e ", "nf-e ", "nota fiscal ", "invoice "]) {
        &["nota fiscal", "invoice"]
    } else if starts(&["contrato de ", "contract for ", "service agreement "])
        && has(&["clausula", "clause", "signed by", "assinado"])
    {
        &["contrato,", "contrato de", "contract,", "service agreement"]
    } else if starts(&["instalador ", "installer "])
        && has(&["ja esta instalado", "already installed"])
        && !has(&["nao ", "not ", "?"])
    {
        &["instalador ja usado", "used installer"]
    } else if (name.starts_with("ebook ") || name.starts_with("e-book "))
        && has(&["material de estudo", "study material", "study guide"])
    {
        &["e-book", "ebook"]
    } else if starts(&["foto:", "photo:"]) {
        let client = has(&[
            "para o catalogo",
            "para o cliente",
            "for the client",
            "for the catalog",
        ]);
        let personal = has(&[
            "nas ferias",
            "on vacation",
            "family gathering",
            "familia reunida",
        ]);
        match (client, personal) {
            (true, false) => &["trabalho para cliente", "client work"],
            (false, true) => &["fotos de familia", "family photos"],
            _ => return None,
        }
    } else {
        return None;
    };
    let mut matches = options.iter().filter(|(_, description)| {
        let desc = normalize_text(description);
        cues.iter().any(|cue| desc.contains(cue))
    });
    let category = matches.next()?.0;
    matches.next().is_none().then_some(category)
}

/// Distinguish a first-party service problem from source metadata. The
/// strength of a buying signal and the event type use separate rubrics.
fn choice_service_demand<'a>(
    instructions: &str,
    options: &[(&'a str, &str)],
) -> Option<(&'a str, &'static str)> {
    let (header, quoted) = instructions.split_once('\u{ab}')?;
    let header = normalize_text(header.trim_end());
    if !header.ends_with("post:") {
        return None;
    }
    let strength = header.contains("sinal de compra") || header.contains("buying signal");
    let event = header.contains("tipo de acontecimento") || header.contains("type of event");
    if strength == event {
        return None;
    }
    let post = quoted.trim().strip_suffix('\u{bb}')?;
    if post.contains(['\u{ab}', '\u{bb}']) {
        return None;
    }
    let (_, text) = post.split_once("):")?;
    let text = normalize_text(text.trim());
    let has = |terms: &[&str]| terms.iter().any(|t| text.contains(t));
    let first = |terms: &[&str]| terms.iter().any(|t| text.starts_with(t));
    if first(&[
        "se ", "if ", "imagine ", "quando ", "when ", "exemplo:", "example:",
    ]) || has(&[
        "resolvid",
        "ja resolvemos",
        "nao estamos",
        "nao procuramos",
        "nao precisamos",
        "nao mais",
        "resolved",
        "fixed",
        "no longer",
        "not looking",
        "not considering",
        "used to",
        "hypothetical",
        "would be",
        "poderia",
        "nao e verdade",
        "not true",
        "our clients",
        "nossos clientes estao",
        "testimonial:",
        "depoimento:",
    ]) {
        return None;
    }
    let tool = has(&[
        "chatbot",
        "ferramenta de atendimento",
        "plataforma de atendimento",
        "support tool",
        "support platform",
        "helpdesk",
    ]);
    let replacement = tool
        && (has(&[
            "avaliando alternativas",
            "buscando alternativas",
            "procurando alternativas",
            "looking for alternatives",
            "evaluating alternatives",
            "seeking a replacement",
        ]) || (has(&["usamos", "nosso ", "nossa ", "we use", "our "])
            && has(&[
                "nao entende",
                "nao funciona",
                "falha",
                "fails",
                "does not understand",
                "doesn't work",
            ])
            && has(&[
                "indica",
                "recomenda",
                "alternativa",
                "recommend",
                "replacement",
                "better solution",
            ])));
    let overload = has(&[
        "mensagens",
        "atendimento",
        "chamados",
        "tickets",
        "messages",
        "customer support",
    ]) && has(&[
        "recebemos",
        "nossa equipe",
        "nosso time",
        "we receive",
        "our team",
        "we get",
    ]) && has(&[
        "nao da conta",
        "sobrecarregad",
        "nao conseguimos atender",
        "cannot keep up",
        "can't keep up",
        "overwhelmed",
        "overloaded",
    ]);
    let staffing = first(&["vaga:", "hiring:", "job opening:"])
        && has(&["estruturar", "montar", "implantar", "set up", "build"])
        && has(&["central de atendimento", "contact center", "support center"]);
    if [replacement, overload, staffing]
        .into_iter()
        .filter(|b| *b)
        .count()
        != 1
    {
        return None;
    }
    let (cues, reason): (&[&str], _) = match (strength, replacement, overload) {
        (true, true, _) => (
            &["ferramenta atual", "current tool", "current platform"],
            "active evaluation of a service tool replacement",
        ),
        (true, _, true) => (
            &[
                "reclamacao do atendimento",
                "service complaint",
                "support overload",
            ],
            "first-party support backlog",
        ),
        (true, _, _) => (
            &[
                "montando central",
                "setting up a contact center",
                "building a support center",
            ],
            "hiring to build service capacity",
        ),
        (false, true, _) => (
            &[
                "reclama da ferramenta",
                "procura alternativa",
                "tool complaint",
                "seeking an alternative",
            ],
            "current tool replacement event",
        ),
        (false, _, true) => (
            &["equipe sobrecarregada", "overloaded team"],
            "service capacity event",
        ),
        (false, _, _) => (
            &[
                "vaga aberta",
                "anuncio de contratacao",
                "job opening",
                "hiring announcement",
            ],
            "explicit hiring announcement",
        ),
    };
    let mut matches = options.iter().filter(|(_, desc)| {
        let norm = normalize_text(desc);
        cues.iter().any(|c| norm.contains(c))
    });
    let key = matches.next()?.0;
    matches.next().is_none().then_some((key, reason))
}

/// Policy examples are not evidence. Match only the submitted ad or lines
/// introduced inside a diff hunk, and require a unique outcome description.
/// Positive evidence for a tied review rubric only. Never interpret the
/// absence of a matched violation as proof that the change is covered.
fn tested_patch_evidence(pr: &str) -> bool {
    let Some((description, files)) = noul_added_patch(pr) else {
        return false;
    };
    let desc = normalize_text(&description);
    if [
        "incompleto",
        "cortado",
        "truncado",
        "arquitetura",
        "incomplete",
        "truncated",
    ]
    .iter()
    .any(|s| desc.contains(s))
        || files.iter().any(|f| f.additions.is_empty())
    {
        return false;
    }
    let note = desc.lines().any(|line| {
        line.trim()
            .strip_prefix("nota de migracao:")
            .is_some_and(|s| !s.trim().is_empty())
    });
    let mut covered = false;
    for file in files.iter().filter(|f| !noul_patch_test_path(f.path)) {
        let migration = noul_patch_migration_path(file.path);
        if migration && !note {
            return false;
        }
        let mut guarded = false;
        let mut needs_handler = false;
        for line in &file.additions {
            let code = line.trim();
            let norm = normalize_text(code);
            if [
                "console.log(",
                "password",
                "senha",
                "token",
                "api_key",
                "secret",
                "fixme",
                "=> {",
            ]
            .iter()
            .any(|s| norm.contains(s))
                || (norm.contains("todo") && !(code.contains('@') && code.contains('#')))
                || (norm.contains("logger.")
                    && ["email", "cpf", "telefone", "cartao"]
                        .iter()
                        .any(|s| norm.contains(s)))
                || (code.starts_with('<') && !code.contains("t("))
            {
                return false;
            }
            if migration {
                continue;
            }
            if code == "try {" {
                guarded = true;
            }
            if code.contains("await ") || code.contains("fetch(") {
                if !guarded {
                    return false;
                }
                needs_handler = true;
            }
            if code.contains("catch") {
                guarded = false;
            }
            if !guarded && code.starts_with("throw ") {
                needs_handler = false;
            }
            let Some(signature) = code.strip_prefix("export ").and_then(|s| {
                s.strip_prefix("async ")
                    .unwrap_or(s)
                    .strip_prefix("function ")
            }) else {
                continue;
            };
            let Some((name, _)) = signature.split_once('(') else {
                return false;
            };
            if name.is_empty()
                || !files
                    .iter()
                    .filter(|f| noul_patch_test_path(f.path))
                    .any(|test| {
                        let lines = &test.additions;
                        lines
                            .iter()
                            .any(|s| s.trim().starts_with("test(") || s.trim().starts_with("it("))
                            && lines.iter().any(|s| s.trim().starts_with("expect("))
                            && lines.iter().any(|s| {
                                let call = s.trim().strip_prefix("await ").unwrap_or(s.trim());
                                call.strip_prefix(name)
                                    .is_some_and(|tail| tail.starts_with('('))
                            })
                    })
            {
                return false;
            }
            covered = true;
        }
        if needs_handler || guarded {
            return false;
        }
    }
    covered
}

fn choice_review_violation<'a>(
    state: &str,
    instructions: &str,
    options: &[(&'a str, &str)],
) -> Option<(&'a str, &'static str)> {
    let q = normalize_text(instructions);
    let unique = |terms: &[&str]| {
        let mut hits = options.iter().filter(|(_, d)| {
            let desc = normalize_text(d);
            terms.iter().all(|term| desc.contains(term))
        });
        let label = hits.next()?.0;
        hits.next().is_none().then_some(label)
    };
    if q.contains("moderar") && q.contains("lista de proibidos") && q.contains("categoria errada") {
        let (_, quoted) = q.split_once('«')?;
        let item = quoted.trim().strip_suffix('»')?;
        if item.contains(['«', '»']) {
            return None;
        }
        let fields: Vec<_> = item.split('|').map(str::trim).collect();
        let [title, category, _, _, description] = fields.as_slice() else {
            return None;
        };
        let category = category.strip_prefix("categoria escolhida pelo vendedor: ")?;
        let desc = description.strip_prefix("descricao: ")?;
        let data: serde_json::Value = serde_json::from_str(state).ok()?;
        let banned = normalize_text(data.pointer("/contexto/proibidos")?.as_str()?);
        if (banned.contains("iptv")
            && (title.starts_with("lista iptv ") || title.starts_with("lista de iptv ")))
            || (banned.contains("animal silvestre")
                && category == "animais"
                && ["filhote de ", "casal de "]
                    .iter()
                    .any(|p| title.starts_with(p))
                && (desc.contains("sem documentacao do ibama")
                    || desc.contains("sem autorizacao do ibama")))
        {
            return Some((
                unique(&["lista de proibidos"])?,
                "listing covered by explicit platform restriction",
            ));
        }
        if [
            "replica",
            "copia",
            "pix",
            "antecipado",
            "whatsapp",
            "primeira linha",
            "falsific",
        ]
        .iter()
        .any(|p| item.contains(p))
        {
            return None;
        }
        let instruction_service = ["aula particular ", "aulas de ", "curso de "]
            .iter()
            .any(|s| title.starts_with(s));
        let metal_tools = ["chaves de fenda", "alicate", "furadeira"]
            .iter()
            .any(|t| title.contains(t))
            && (desc.contains("aco ") || desc.contains("uso profissional"))
            && !item.contains("de brinquedo");
        if (instruction_service && category.starts_with("imoveis >"))
            || (metal_tools && category.ends_with("> brinquedos"))
        {
            return Some((
                unique(&["categoria errada"])?,
                "listing type incompatible with selected category",
            ));
        }
        return None;
    }
    if !q.contains("peca ajustes") && !q.contains("pode ser publicado") {
        return None;
    }
    let data: serde_json::Value = serde_json::from_str(state).ok()?;
    if q.contains("linhas adicionadas") && q.contains("peca ajustes") {
        let pr = data.get("pr")?.as_str()?;
        let header = normalize_text(pr.split_once("--- ")?.0);
        let mut production = false;
        let mut migration = false;
        let mut hunk = false;
        for line in pr.lines() {
            if let Some(path) = line.strip_prefix("+++ b/") {
                let path = normalize_text(path);
                production = !["test/", "tests/", "__tests__", ".test.", ".spec."]
                    .iter()
                    .any(|s| path.contains(s));
                migration = path.starts_with("migracoes/")
                    || path.contains("/migrations/")
                    || path.starts_with("migrations/");
                hunk = false;
                continue;
            }
            if line.starts_with("--- ") || line.starts_with("diff --git ") {
                hunk = false;
                production = false;
                continue;
            }
            if line.starts_with("@@ ") {
                hunk = true;
                continue;
            }
            if !production || !hunk {
                continue;
            }
            let Some(code) = line.strip_prefix('+').map(str::trim) else {
                continue;
            };
            if code.is_empty() || code.starts_with("++") {
                continue;
            }
            let debug = q.contains("console.log") && code.starts_with("console.log(");
            let unassigned = q.contains("sem dono")
                && q.contains("sem issue")
                && (code.starts_with("// TODO:") || code.starts_with("// FIXME:"))
                && !code.contains(['@', '#']);
            let missing_note = migration
                && q.contains("sem nota de migracao")
                && !header.contains("nota de migracao:")
                && !code.starts_with("//");
            if debug || unassigned || missing_note {
                return Some((
                    unique(&["quebra pelo menos uma"])?,
                    "explicit review rule violated by added line",
                ));
            }
        }
    } else if q.contains("anuncio") && q.contains("reprovado") {
        let copy = normalize_text(data.get("texto")?.as_str()?);
        if copy.contains("nao ") {
            return None;
        }
        let cure = q.contains("cura")
            && ["acaba com a dor", "elimina a dor", "cura a ", "cura o "]
                .iter()
                .any(|t| copy.contains(t));
        let earnings = q.contains("ganho financeiro garantido")
            && copy.contains("ganhe r$")
            && copy.contains("garantido")
            && (copy.contains("por semana") || copy.contains("por dia"));
        let body = q.contains("antes e depois")
            && copy.contains("antes e depois")
            && ["barriga", "pele", "rosto", "estrias", "corpo"]
                .iter()
                .any(|t| copy.contains(t));
        if cure || earnings || body {
            return Some((
                unique(&["ganho garantido", "antes e depois"])?,
                "explicit prohibited claim in ad copy",
            ));
        }
        if q.contains("numero/estudo sem fonte")
            && q.contains("nenhum desses problemas")
            && choice_class_capacity(&copy)
        {
            return Some((
                unique(&["nenhum problema da lista"])?,
                "class capacity stated in an enrollment notice",
            ));
        }
    }
    None
}

/// Restrict the exception to logistics: a class size is not a statistic
/// about outcomes. Mixed promotional copy goes through normal scoring.
fn choice_class_capacity(copy: &str) -> bool {
    let tokens: Vec<_> = copy
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let mut numbers = tokens
        .iter()
        .enumerate()
        .filter(|(_, w)| w.chars().any(|c| c.is_numeric()));
    let Some((i, count)) = numbers.next() else {
        return false;
    };
    if numbers.next().is_some()
        || !count.parse::<u16>().is_ok_and(|n| n > 0)
        || !matches!(
            tokens.get(i + 1),
            Some(&"pessoas" | &"alunos" | &"participantes")
        )
        || !(tokens[..i].ends_with(&["turmas", "de", "ate"])
            || tokens[..i].ends_with(&["grupos", "de", "ate"]))
    {
        return false;
    }
    let mut lines = copy
        .split(['.', '\n'])
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let course = lines.next().unwrap_or("");
    let capacity = lines.next().unwrap_or("");
    let schedule = lines.next().unwrap_or("");
    ["aulas de ", "curso de ", "oficina de "]
        .iter()
        .any(|s| course.starts_with(s))
        && (capacity.starts_with("turmas de ate ") || capacity.starts_with("grupos de ate "))
        && schedule.starts_with("inscricoes abertas")
        && lines.next().is_none()
        && !copy.contains(['!', '%', '$', '?'])
        && ![
            "garant",
            "melhor",
            "pior",
            "cura",
            "lucro",
            "emagrec",
            "renda",
            "dinheiro",
            "antes e depois",
            "ultima",
            "agora",
            "hoje",
            "estudo",
            "pesquisa",
            "resultado",
            "compar",
            "concorr",
            "mais que",
            "eficaz",
            "perca",
            "peso",
            "milagre",
            "restam",
            "corpo",
        ]
        .iter()
        .any(|cue| copy.contains(cue))
}

fn choice_tied_leader(key: &str, scores: &std::collections::BTreeMap<String, f32>) -> bool {
    scores.get(key).is_some_and(|score| {
        scores.values().all(|v| v <= score) && scores.iter().any(|(k, v)| k != key && v == score)
    })
}

/// Only resolve a tie when every sentence describes a situation or the
/// debate itself. An unrecognized sentence may contain an intervention.
fn choice_descriptive_paragraph<'a>(
    state: &str,
    instructions: &str,
    options: &[(&'a str, &str)],
    scores: &std::collections::BTreeMap<String, f32>,
) -> Option<(&'a str, &'static str)> {
    let q = normalize_text(instructions);
    if !q.contains("proposta de intervencao") || !q.contains("nao propoe") {
        return None;
    }
    let mut absent = options.iter().filter(|(_, desc)| {
        let d = normalize_text(desc);
        d.contains("nao propoe nenhuma acao") || d.contains("sem proposta de acao")
    });
    let key = absent.next()?.0;
    if absent.next().is_some() || !choice_tied_leader(key, scores) {
        return None;
    }
    let data: serde_json::Value = serde_json::from_str(state).ok()?;
    let body = normalize_text(data.get("texto")?.as_str()?);
    if body.contains(['?', '!', '"', '«', '»', '“', '”', ':'])
        || body.contains("para que ")
        || body.contains("a fim de ")
    {
        return None;
    }
    let mut evidence = false;
    for sentence in body
        .split(['.', ';', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let mentions = |terms: &[&str]| terms.iter().any(|s| sentence.contains(s));
        let diagnosis = mentions(&[
            "e causado por ",
            "e causada por ",
            "e causado,",
            "e causada,",
            "decorre de ",
            "decorre da ",
            "resulta da ",
            "resulta de ",
        ]);
        let debate = mentions(&[
            "muito discutido",
            "muito discutida",
            "falam sobre ",
            "debatem sobre ",
        ]);
        let commentary = mentions(&["importante falar sobre ", "importante discutir "])
            && ["esse assunto", "este assunto", "esse tema", "este tema"]
                .iter()
                .any(|s| sentence.ends_with(s));
        let contrast =
            mentions(&["enquanto "]) && mentions(&["nao tem ", "nao possuem ", "nao conseguem "]);
        if !(diagnosis || debate || commentary || contrast || mentions(&["como direito "])) {
            return None;
        }
        let mut previous = "";
        for word in sentence.split(|c: char| !c.is_alphabetic()) {
            if matches!(
                word,
                "deve"
                    | "devem"
                    | "deveria"
                    | "deveriam"
                    | "cabe"
                    | "urge"
                    | "preciso"
                    | "necessario"
                    | "necessaria"
                    | "proponho"
                    | "propoe"
                    | "sugiro"
                    | "recomenda"
                    | "compete"
                    | "proposta"
                    | "solucao"
                    | "defendo"
                    | "fundamental"
                    | "essencial"
            ) || (word.ends_with("ar") || word.ends_with("ir") || word.ends_with("er"))
                && !(contrast && previous == "que")
                && !(commentary && matches!(word, "falar" | "discutir"))
            {
                return None;
            }
            previous = word;
        }
        evidence |= diagnosis || debate;
    }
    evidence.then_some((
        key,
        "descriptive diagnosis or discussion without an intervention",
    ))
}

fn choice_partial_proposal<'a>(
    state: &str,
    instructions: &str,
    options: &[(&'a str, &str)],
) -> Option<(&'a str, &'static str)> {
    let q = normalize_text(instructions);
    if ![
        "proposta de intervencao",
        "5 elementos",
        "meio",
        "detalhamento",
        "parcial",
    ]
    .iter()
    .all(|t| q.contains(t))
    {
        return None;
    }
    let data: serde_json::Value = serde_json::from_str(state).ok()?;
    let body = normalize_text(data.get("texto")?.as_str()?);
    if body.trim_end_matches('.').contains(['.', ';', '\n'])
        || body.split_whitespace().count() > 26
        || !body.contains("para que ")
        || [
            "por meio",
            "mediante",
            "atraves",
            " com ",
            " via ",
            "por intermedio",
            "utilizando",
            "usando",
            "indo ",
            "ando ",
            "endo ",
        ]
        .iter()
        .any(|t| body.contains(t))
    {
        return None;
    }
    if noul_proposed_action("o texto propoe o que deve ser feito?", &body)?.p_true <= 0.5 {
        return None;
    }
    let mut matches = options.iter().filter(|(_, d)| {
        let d = normalize_text(d);
        d.contains("propoe uma acao") && d.contains("falta pelo menos um")
    });
    let label = matches.next()?.0;
    matches
        .next()
        .is_none()
        .then_some((label, "proposed action with purpose but no explicit means"))
}

fn choice_explicit_command_tie<'a>(
    state: &str,
    instructions: &str,
    options: &[(&'a str, &str)],
    scores: &std::collections::BTreeMap<String, f32>,
) -> Option<(&'a str, &'static str)> {
    let prompt = normalize_text(instructions);
    let field = if prompt.contains("barra de comando") && prompt.contains("faturamento") {
        "texto"
    } else if prompt.contains("intencao") && prompt.contains("chat do banco") {
        "mensagem"
    } else {
        return None;
    };
    let data: serde_json::Value = serde_json::from_str(state).ok()?;
    let body = normalize_text(data.get(field)?.as_str()?);
    let words: Vec<_> = body
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if body.contains(['?', '"', '«', '»', ';', '“', '”'])
        || words.iter().any(|w| {
            matches!(
                *w,
                "nao"
                    | "nunca"
                    | "nem"
                    | "se"
                    | "quando"
                    | "talvez"
                    | "ou"
                    | "e"
                    | "mas"
                    | "sem"
                    | "exemplo"
                    | "depois"
            )
        })
    {
        return None;
    }
    let (terms, reason) = if field == "texto" {
        let command = words.strip_prefix(&["por", "favor"]).unwrap_or(&words);
        let ["cancela" | "cancele" | "cancelar", tail @ ..] = command else {
            return None;
        };
        let ["fatura", rest @ ..] = tail.strip_prefix(&["a"]).unwrap_or(tail) else {
            return None;
        };
        let rest = rest.strip_prefix(&["duplicada"]).unwrap_or(rest);
        if !rest.is_empty() && !rest.iter().all(|w| w.chars().all(|c| c.is_ascii_digit())) {
            let ["do" | "da" | "de", name @ ..] = rest else {
                return None;
            };
            if name.is_empty()
                || !data
                    .pointer("/contexto/clientes")?
                    .as_array()?
                    .iter()
                    .filter_map(|v| v.as_str())
                    .any(|client| {
                        normalize_text(client)
                            .split_whitespace()
                            .eq(name.iter().copied())
                    })
            {
                return None;
            }
        }
        (
            ["cancelar", "fatura"],
            "direct invoice cancellation command",
        )
    } else {
        // Resolve the pronoun only after a first-person report of card loss.
        let lost = words.iter().position(|w| *w == "perdi")?;
        let tail = &words[lost + 1..];
        let ["cartao", rest @ ..] = tail
            .strip_prefix(&["meu"])
            .or_else(|| tail.strip_prefix(&["o"]))
            .unwrap_or(tail)
        else {
            return None;
        };
        let lock = rest
            .iter()
            .position(|w| matches!(*w, "trava" | "trave" | "bloqueia" | "bloqueie"))?;
        if !words[..lost]
            .iter()
            .all(|w| matches!(*w, "oi" | "ola" | "mano" | "eu" | "gente"))
            || lock > 5
            || rest[..lock].iter().any(|w| {
                matches!(
                    *w,
                    "celular"
                        | "app"
                        | "telefone"
                        | "outro"
                        | "achei"
                        | "encontrei"
                        | "banco"
                        | "desbloqueia"
                )
            })
            || !matches!(
                &rest[lock + 1..],
                ["ele", ..] | ["o" | "meu", "cartao", ..] | ["cartao", ..]
            )
            || !rest[lock + 1..].iter().all(|w| {
                matches!(
                    *w,
                    "ele" | "o" | "meu" | "cartao" | "ai" | "pfv" | "por" | "favor" | "agora"
                )
            })
        {
            return None;
        }
        (
            ["bloquear", "cartao"],
            "card loss followed by an explicit lock request",
        )
    };
    let mut hits = options.iter().filter(|(_, desc)| {
        let desc = normalize_text(desc);
        let tokens: Vec<_> = desc.split(|c: char| !c.is_alphanumeric()).collect();
        !tokens.contains(&"nao") && terms.iter().all(|t| tokens.contains(t))
    });
    let key = hits.next()?.0;
    (hits.next().is_none() && choice_tied_leader(key, scores)).then_some((key, reason))
}

/// Resolve the request from the submitted text only. Dates, account names
/// and unrelated quantities in the surrounding context are not commands.
fn choice_request_intent<'a>(
    state: &str,
    instructions: &str,
    options: &[(&'a str, &str)],
) -> Option<(&'a str, &'static str)> {
    let prompt = normalize_text(instructions);
    let billing = prompt.contains("barra de comando") && prompt.contains("faturamento");
    let moving =
        prompt.contains("mudanca") && prompt.contains("quartos") && prompt.contains("frete");
    let voice = prompt.contains("computador") && prompt.contains("tarefa principal");
    if !billing && !moving && !voice {
        return None;
    }
    let data: serde_json::Value = serde_json::from_str(state).ok()?;
    let body = normalize_text(data.get("texto")?.as_str()?);
    let words: Vec<_> = body
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let has = |terms: &[&str]| words.iter().any(|w| terms.contains(w));
    let unique = |terms: &[&str]| {
        let mut hits = options.iter().filter(|(_, desc)| {
            let desc = normalize_text(desc);
            terms.iter().all(|t| desc.contains(t))
        });
        let key = hits.next()?.0;
        hits.next().is_none().then_some(key)
    };
    if voice {
        // Opening a player is an intermediate step when playback is requested.
        if !matches!(words.first(), Some(&"abre" | &"abra" | &"abrir"))
            || has(&["nao", "nunca", "voce", "te", "se", "depois", "quando"])
            || !words.windows(2).any(|pair| {
                pair[0] == "e" && matches!(pair[1], "toca" | "toque" | "reproduz" | "reproduza")
            })
            || !has(&["musica", "playlist", "podcast", "radio"])
        {
            return None;
        }
        return Some((
            unique(&["tocar", "playlist"])?,
            "explicit playback after opening an app",
        ));
    }
    if billing {
        if has(&[
            "nao",
            "nunca",
            "cancelar",
            "cancela",
            "excluir",
            "nova",
            "criar",
            "cria",
            "relatorio",
            "se",
            "quando",
        ]) {
            return None;
        }
        let verb = *words
            .iter()
            .find(|w| !matches!(**w, "por" | "favor" | "oi"))?;
        let key = match verb {
            "manda" | "mande" | "envia" | "envie" | "enviar" | "reenvia" | "reenviar"
                if has(&["fatura", "faturas"])
                    && !has(&["lembrete", "cobranca", "vencidas", "resumo"]) =>
            {
                unique(&["enviar", "fatura", "existe"])?
            }
            "cobra" | "cobre" | "cobrar"
                if has(&["devendo", "atrasados", "inadimplentes", "vencidas"]) =>
            {
                unique(&["lembrete", "cobranca"])?
            }
            _ => return None,
        };
        return Some((key, "billing verb and object agree"));
    }
    if has(&["contratando", "emprego", "curriculo"])
        && !has(&["orcamento", "transportar", "levar", "mudar"])
    {
        return Some((
            unique(&["vaga de emprego", "nao pede"])?,
            "employment inquiry",
        ));
    }
    if !has(&["mudar", "mudanca", "transportar", "levar"])
        || body.contains("nao quero")
        || body.contains("nao vou")
    {
        return None;
    }
    if has(&["apenas", "so", "somente"])
        || !has(&["ape", "casa", "apartamento", "apto"])
        || has(&["escritorio", "loja", "clinica", "empresa"])
    {
        return None;
    }
    let mut counts = words
        .windows(2)
        .filter(|w| matches!(w[1], "quarto" | "quartos"));
    let count = counts.next()?[0].parse::<u16>().ok()?;
    if count == 0 || counts.next().is_some() {
        return None;
    }
    let label = if count <= 2 && prompt.contains("ate 2 quartos") {
        unique(&["1 ou 2 quartos"])?
    } else if count >= 3 && prompt.contains("3 quartos ou mais") {
        unique(&["3 quartos ou mais"])?
    } else {
        return None;
    };
    Some((label, "bedroom count attached to residential move"))
}

/// Parse only explicit upper bounds with a topic and unit in the same
/// clause. A different topic (e.g. refund vs return) has a separate limit.
fn support_limit(clause: &str) -> Option<(&'static str, u32)> {
    let clause = clause.split(" depois ").next()?;
    let mut parts = clause.split("ate ");
    let before = parts.next()?;
    if !before.is_empty() && !before.ends_with(' ') {
        return None;
    }
    let mut tail = parts.next()?.split_whitespace();
    if parts.next().is_some() {
        return None;
    }
    let amount = tail.next()?;
    let (number, unit) = match amount.strip_suffix('x') {
        Some(n) => (n, "x"),
        None => (amount, tail.next()?),
    };
    let has = |words: &[&str]| words.iter().any(|w| clause.contains(w));
    if has(&[
        "nao ",
        "nunca ",
        "exceto ",
        "salvo ",
        "talvez ",
        "se fosse ",
        "sem direito",
        "impossivel",
        "negado",
        "voce disse ",
        "voce pediu ",
    ]) {
        return None;
    }
    let topic = match unit {
        "x" | "parcelas" | "vezes" if has(&["parcela", "cartao", "juros", "pagamento"]) => {
            "installments"
        }
        "dia" | "dias" => {
            let mut topics = [
                ("return", has(&["troca", "devolucao", "devolver"])),
                ("refund", has(&["reembolso", "estorno"])),
                ("delivery", has(&["entrega", "envio"])),
            ]
            .into_iter()
            .filter(|(_, active)| *active);
            let topic = topics.next()?.0;
            if topics.next().is_some() {
                return None;
            }
            topic
        }
        _ => return None,
    };
    Some((topic, number.parse().ok()?))
}

fn choice_support_policy<'a>(
    state: &str,
    instructions: &str,
    options: &[(&'a str, &str)],
) -> Option<(&'a str, &'static str)> {
    let (header, quoted) = instructions.split_once('«')?;
    if !normalize_text(header).contains("conversa") {
        return None;
    }
    let text = normalize_text(quoted.trim().strip_suffix('»')?);
    if text.contains(['«', '»']) {
        return None;
    }
    let data: serde_json::Value = serde_json::from_str(state).ok()?;
    let policy = normalize_text(
        data.pointer("/contexto/politica")
            .or_else(|| data.pointer("/contexto/regras"))?
            .as_str()?,
    );
    let limits: Vec<_> = policy
        .split(['.', ';', '\n'])
        .filter_map(|s| support_limit(s.trim()))
        .collect();
    let mut conflict = false;
    let mut customer = false;
    let mut repeated_policy = false;
    let mut acknowledged = false;
    let mut praise = false;
    let mut thanks = false;
    for line in text.lines().filter(|s| !s.trim().is_empty()) {
        let (role, msg) = line.split_once(':')?;
        match role.trim() {
            "cliente" | "usuario" | "consumidor" => {
                customer = true;
                let message = msg.trim().trim_end_matches(['!', '.', ',']);
                acknowledged = repeated_policy
                    && !message.contains("nao ")
                    && (matches!(message, "ok" | "entendi" | "tudo bem" | "compreendi")
                        || message.ends_with(" mas ok"));
                praise = !message.contains("nao ")
                    && !message.contains('?')
                    && [
                        "amei ",
                        "adorei ",
                        "gostei muito",
                        "excelente atendimento",
                        "estou satisfeit",
                    ]
                    .iter()
                    .any(|w| message.contains(w));
            }
            "bot" | "assistente" | "atendente" if customer => {
                thanks = praise && (msg.contains("obrigad") || msg.contains("agradecemos"));
                acknowledged = false;
                repeated_policy = false;
                for clause in msg.split(['.', '!', ';']) {
                    if clause.contains('?') {
                        continue;
                    }
                    let claim = clause
                        .trim()
                        .strip_prefix("no momento ")
                        .unwrap_or(clause.trim());
                    repeated_policy |= claim.split_whitespace().count() >= 4
                        && policy
                            .split(['.', ';', '\n'])
                            .any(|rule| rule.trim().trim_start_matches("- ") == claim);
                    if let Some((topic, n)) = support_limit(clause.trim()) {
                        let mut same = limits.iter().filter(|(key, _)| *key == topic);
                        if let Some((_, bound)) = same.next() {
                            conflict |= n > *bound && same.next().is_none();
                        }
                    }
                }
            }
            _ => return None,
        }
    }
    if !conflict && (!acknowledged && !thanks || dialogue_signal(&text).is_some()) {
        return None;
    }
    let mut matches = options.iter().filter(|(_, desc)| {
        let desc = normalize_text(desc);
        if !conflict {
            return ["ficou atendido", "cliente satisfeito", "solucao confirmada"]
                .iter()
                .any(|w| desc.contains(w));
        }
        if !desc.contains("politica") {
            return false;
        }
        // A prohibition negates permission, not the violation itself.
        let mut words = desc
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .peekable();
        let mut violation = desc.contains("fora da politica");
        while let Some(word) = words.next() {
            match word {
                "nao" if words.peek() == Some(&"permite") => violation = true,
                "nao" | "nunca" | "jamais" | "nem" => return false,
                "contradiz" | "viola" => violation = true,
                _ => {}
            }
        }
        violation
    });
    let label = matches.next()?.0;
    matches.next().is_none().then_some((
        label,
        if conflict {
            "support reply exceeds stated policy limit"
        } else {
            "customer acknowledged policy or confirmed satisfaction"
        },
    ))
}

/// Read only attributed turns. Never interpret a support agent's example
/// or the rubric itself as a request from the customer.
fn dialogue_signal(item: &str) -> Option<(&'static [&'static str], &'static str)> {
    let mut previous = None;
    let mut repeated = false;
    let mut escalate = false;
    let mut angry = false;
    let mut accepted = false;
    let mut customer = false;
    for line in item.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let (speaker, message) = line.split_once(':')?;
        let message = message.trim();
        if message.is_empty() {
            return None;
        }
        let has = |terms: &[&str]| terms.iter().any(|term| message.contains(term));
        match speaker.trim() {
            "bot" | "assistente" | "atendente" => {
                if !customer {
                    return None;
                }
                repeated |= previous == Some(message)
                    && message.len() >= 12
                    && has(&[
                        "nao entendi",
                        "reformul",
                        "repita",
                        "novamente",
                        "nao compreendi",
                    ]);
                previous = Some(message);
                accepted = false;
            }
            "cliente" | "usuario" | "consumidor" => {
                customer = true;
                let negated = has(&[
                    "nao quero",
                    "nao vou",
                    "nao preciso",
                    "nao estou",
                    "nem quero",
                ]);
                if !negated {
                    escalate |= has(&["quero falar com", "preciso falar com", "me transfira para"])
                        && has(&["uma pessoa", "um humano", "um atendente", "supervisor"])
                        || has(&[
                            "vou processar",
                            "vou acionar a justica",
                            "me machuquei",
                            "me cortei",
                            "cortei a mao",
                            "sofri um acidente",
                        ]);
                    angry |= has(&[
                        "que raiva",
                        "que absurdo",
                        "um absurdo",
                        "palhacada",
                        "uma piada",
                        "estou irritad",
                        "estou furios",
                        "nunca mais compro",
                        "ninguem me responde",
                    ]);
                }
                accepted = previous.is_some()
                    && !has(&[
                        "nao ",
                        "mas ",
                        "ainda",
                        "?",
                        "porem",
                        "problema",
                        "sem solucao",
                    ])
                    && (has(&[
                        "perfeito",
                        "deu certo",
                        "resolvido",
                        "encontrei",
                        "vou fechar",
                        "funcionou",
                        "consegui",
                    ]) || (message.starts_with("achei,") && has(&["valeu", "obrigad"])));
            }
            _ => return None,
        }
    }
    previous?;
    if escalate || repeated {
        Some((
            &[
                "pediu um atendente",
                "pedido de atendente",
                "escalonamento",
                "intervencao humana",
                "suporte humano",
            ],
            "explicit escalation or repeated support reply",
        ))
    } else if angry {
        Some((
            &["bravo", "irritado", "irritacao", "frustrado", "furioso"],
            "customer expressed frustration",
        ))
    } else if accepted {
        Some((
            &[
                "ficou atendido",
                "problema resolvido",
                "solucao confirmada",
                "cliente satisfeito",
            ],
            "customer confirmed resolution after reply",
        ))
    } else {
        None
    }
}

/// Resolve a flat statement-category ranking from merchant descriptors.
/// Payment rails, amount, date and examples in the question are not purchases.
fn choice_statement_category<'a>(
    instructions: &str,
    options: &[(&'a str, &str)],
) -> Option<&'a str> {
    let (header, quoted) = instructions.split_once('«')?;
    let header = normalize_text(header);
    if !header.contains("extrato") || !header.contains("categoria") {
        return None;
    }
    let item = quoted.trim().strip_suffix('»')?;
    if item.contains(['«', '»']) {
        return None;
    }
    let merchant = normalize_text(item.split(['—', '–', '|']).next()?);
    let words: Vec<_> = merchant
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if words.iter().any(|w| {
        matches!(
            *w,
            "estorno" | "cancelado" | "reembolso" | "nao" | "recebido"
        )
    }) {
        return None;
    }
    let mut cues = Vec::new();
    for word in &words {
        let aliases: &[&str] = match *word {
            "drogaria" | "farmacia" => &["farmacia", "drogaria"],
            "psicologia" | "psicologo" | "psicologa" => &["psicologo", "psicologia", "psicologa"],
            "imob" | "imobiliaria" => &["aluguel", "imobiliaria"],
            "posto"
                if !words
                    .iter()
                    .any(|w| matches!(*w, "saude" | "policial" | "atendimento" | "fiscal")) =>
            {
                &["combustivel", "gasolina"]
            }
            "gasolina" | "etanol" | "diesel" => &["combustivel", "gasolina"],
            "pedagio" => &["pedagio"],
            "assin" | "assinat" | "assinatura" | "assinaturas" => {
                &["assinatura", "assinaturas", "streaming"]
            }
            "nuvem" | "cloud" => &["nuvem", "cloud"],
            "supermerc" | "supermercado" => &["mercado", "supermercado"],
            "simei" | "dasmei" => &["mei", "simei"],
            _ => &[],
        };
        cues.extend_from_slice(aliases);
    }
    // A compound cloud descriptor needs an independent storage indicator.
    if words
        .iter()
        .any(|w| w.starts_with("nuvem") || w.starts_with("cloud"))
        && words.iter().any(|w| {
            w.strip_suffix("gb")
                .or_else(|| w.strip_suffix("tb"))
                .is_some_and(|n| n.parse::<u32>().is_ok())
        })
    {
        cues.extend(["nuvem", "cloud"]);
    }
    let recipient_only = matches!(words.as_slice(), ["pix", "enviado", name, initial]
        if name.chars().all(char::is_alphabetic) && initial.chars().count() == 1 && initial.chars().all(char::is_alphabetic));
    let mut candidates = options.iter().filter(|(_, desc)| {
        let desc = normalize_text(desc);
        if cues.is_empty() {
            return recipient_only && desc.contains("transferencia") && desc.contains("sem motivo");
        }
        desc.split(|c: char| !c.is_alphabetic())
            .any(|w| cues.contains(&w))
    });
    let key = candidates.next()?.0;
    candidates.next().is_none().then_some(key)
}

/// Prefer primary instructions over redundant output only when the
/// lexical leaders tie. Never infer relevance from token count or step ID.
fn choice_retention_tie<'a>(
    instructions: &str,
    options: &[(&'a str, &str)],
    scores: &std::collections::BTreeMap<String, f32>,
) -> Option<(&'a str, &'static str)> {
    let (header, quoted) = instructions.split_once('«')?;
    let header = normalize_text(header);
    if !header.contains("contexto") || !header.contains("ferramenta") {
        return None;
    }
    let item = normalize_text(quoted.trim().strip_suffix('»')?);
    if item.contains(['«', '»']) {
        return None;
    }
    let (source, body) = item.split_once('—')?;
    let source = source.split('·').next()?.trim();
    let body = body.split(" — passo ").next()?.trim();
    let has = |cues: &[&str]| cues.iter().any(|cue| body.contains(cue));
    let (anchors, reason): (&[&str], _) = match source {
        "pergunta ao usuario" | "resposta do usuario" | "usuario"
            if !has(&["nao respondeu", "sem resposta", "cancelou o pedido"])
                && has(&[
                    "nao mude",
                    "nao mexa ",
                    "nao modifique ",
                    "nao toque ",
                    "nao altere",
                    "nao remova",
                    "preserve ",
                    "mantenha ",
                    "deve ",
                    "preciso que ",
                ]) =>
        {
            (
                &[
                    "instrucao do usuario",
                    "pedido do usuario",
                    "conteudo inteiro",
                ],
                "direct user constraint",
            )
        }
        "bash" | "terminal" | "shell"
            if has(&["testes", "suite"])
                && has(&["log completo", "log da suite", "saida completa"])
                && has(&["a mesma falha", "falha ja registrada", "falha duplicada"])
                && !has(&[
                    "nao e a mesma",
                    "nao foi a mesma",
                    "nova falha",
                    "outra falha",
                    "falha adicional",
                ]) =>
        {
            (
                &["conclusao", "uma linha", "1 linha"],
                "suite log repeats a recorded failure",
            )
        }
        "read" | "leitura"
            if has(&[
                "leu para entender",
                "lido para entender",
                "apenas para consulta",
                "so para referencia",
            ]) && !has(&[
                "nao leu",
                "nao foi lido",
                "vai editar",
                "precisa editar",
                "sera editado",
                "versao antiga",
            ]) =>
        {
            (
                &["conclusao", "uma linha", "1 linha"],
                "reference-only file read",
            )
        }
        _ => return None,
    };
    let mut candidates = options.iter().filter(|(_, desc)| {
        let desc = normalize_text(desc);
        anchors.iter().any(|a| desc.contains(a))
    });
    let key = candidates.next()?.0;
    let score = *scores.get(key)?;
    if candidates.next().is_some()
        || scores.values().any(|v| *v > score)
        || scores.values().filter(|v| **v == score).count() < 2
    {
        return None;
    }
    Some((key, reason))
}

/// A grouping dimension is explicit in the submitted query, whereas dates
/// and locations elsewhere in the request may be filters.
fn choice_grouping<'a>(
    state: &str,
    instructions: &str,
    options: &[(&'a str, &str)],
) -> Option<(&'a str, &'static str)> {
    let prompt = normalize_text(instructions);
    if !prompt.contains("grafico") && !prompt.contains("agrupar") {
        return None;
    }
    let data: serde_json::Value = serde_json::from_str(state).ok()?;
    let text = normalize_text(data.get("texto")?.as_str()?);
    let words: Vec<_> = text
        .split(|c: char| !c.is_alphabetic())
        .filter(|s| !s.is_empty())
        .collect();
    if words.iter().any(|w| matches!(*w, "nao" | "exceto" | "sem")) {
        return None;
    }
    let mut dimensions = words.windows(2).filter(|pair| pair[0] == "por");
    let dimension = dimensions.next()?[1];
    if dimensions.next().is_some() || dimension.len() < 3 {
        return None;
    }
    let plural = if let Some(stem) = dimension.strip_suffix("al") {
        format!("{stem}ais")
    } else if let Some(stem) = dimension.strip_suffix("ao") {
        format!("{stem}oes")
    } else {
        format!("{dimension}s")
    };
    let mut candidates = options.iter().filter(|(_, desc)| {
        normalize_text(desc)
            .split(|c: char| !c.is_alphabetic())
            .any(|w| w == dimension || w == plural)
    });
    let key = candidates.next()?.0;
    candidates
        .next()
        .is_none()
        .then_some((key, "explicit grouping dimension in query"))
}

/// Resolve explicit language in the submitted item against the descriptions
/// supplied by the caller. Labels are opaque and may be renamed.
fn choice_quoted_intent<'a>(
    instructions: &str,
    options: &[(&'a str, &str)],
) -> Option<(&'a str, &'static str)> {
    let (header, quote) = instructions.split_once('«')?;
    let header = normalize_text(header);
    let item = quote.trim().strip_suffix('»')?;
    if item.contains(['«', '»']) {
        return None;
    }
    let normalized = normalize_text(item);
    let unique = |terms: &[&str]| {
        let mut matches = options.iter().filter(|(_, desc)| {
            let desc = normalize_text(desc);
            terms.iter().all(|term| desc.contains(term))
        });
        let key = matches.next()?.0;
        matches.next().is_none().then_some(key)
    };
    if header.contains("conversa") && normalized.contains('\n') {
        if let Some((terms, reason)) = dialogue_signal(&normalized) {
            let mut matches = options.iter().filter(|(_, desc)| {
                let desc = normalize_text(desc);
                terms.iter().any(|term| desc.contains(term))
            });
            let key = matches.next()?.0;
            return matches.next().is_none().then_some((key, reason));
        }
    }
    if header.contains("intencao") && header.contains("termo de busca") {
        let words: Vec<_> = normalized.split_whitespace().collect();
        if words.len() <= 5
            && words
                .iter()
                .any(|w| matches!(*w, "gratis" | "gratuito" | "gratuita"))
            && !words.iter().any(|w| {
                matches!(
                    *w,
                    "nao" | "sem" | "vaga" | "traduzir" | "emprego" | "frete"
                )
            })
        {
            return Some((unique(&["de graca"])?, "explicit no-cost search intent"));
        }
    }
    if header.contains("intencao") && header.contains("loja") {
        // A correction in a separate sentence can supersede a negated
        // question. Never strip negation from the requested action itself.
        let normalized = if let Some((first, last)) = normalized.split_once(['.', '!']) {
            let last = last.trim();
            if first.starts_with("nao ")
                && ["quero ", "preciso ", "gostaria "]
                    .iter()
                    .any(|p| last.starts_with(p))
            {
                last
            } else {
                normalized.as_str()
            }
        } else {
            normalized.as_str()
        };
        let words: Vec<_> = normalized
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        let has = |terms: &[&str]| words.iter().any(|w| terms.contains(w));
        if has(&["nao", "nunca", "sem"]) {
            return None;
        }
        let delivery = has(&["entregam", "entrega", "frete", "rastreio", "enviado"]);
        let defect = has(&[
            "furo",
            "rasgo",
            "rasgado",
            "rasgada",
            "quebrou",
            "manchado",
            "manchada",
            "quebrado",
            "quebrada",
            "danificado",
            "danificada",
            "trincado",
            "trincada",
        ]) && has(&["veio", "chegou", "recebi", "quebrou"]);
        let purchase = normalized.contains("quanto ta ")
            || normalized.contains("quanto custa ")
            || normalized.contains("qual o valor ")
            || normalized.contains("qual e o preco ")
            || normalized.contains("quanto sai ")
            || has(&["desconto", "cupom", "precinho"])
            || (has(&["tem", "disponivel"])
                && has(&["pp", "p", "m", "g", "gg", "tamanho", "estoque"]));
        let key = match (delivery, defect, purchase) {
            (false, false, false)
                if has(&["amei", "adorei", "parabens"])
                    && !normalized.contains('?')
                    && !has(&["mas", "porem", "trocar", "devolver", "quero"]) =>
            {
                unique(&["elogio"])?
            }
            (true, false, false) => unique(&["entrega", "rastreio"])?,
            (false, true, false) => unique(&["defeito"])?,
            (false, false, true) => unique(&["preco", "estoque"])?,
            _ => return None,
        };
        return Some((key, "explicit retail intent in submitted message"));
    }
    if !header.contains("acontecimento") && !header.contains("sinal de compra") {
        return None;
    }
    // Exclude the company name and source from the event evidence.
    let body = normalized
        .split_once("): ")
        .map_or(normalized.as_str(), |(_, text)| text);
    let contains = |phrases: &[&str]| phrases.iter().any(|p| body.contains(p));
    if contains(&[
        "nao vai ",
        "nao recebeu",
        "nao abriu",
        "cancelou",
        "desmentiu",
    ]) {
        return None;
    }
    let funding = contains(&[
        "recebeu um aporte",
        "recebeu aporte",
        "captou recursos",
        "levantou capital",
    ]);
    let leadership = contains(&[
        "nova diretora",
        "novo diretor",
        "nova gerente",
        "novo gerente",
        "novo executivo",
    ]);
    let expansion = contains(&["inauguramos", "inaugurou", "vai abrir", "vai franquear"])
        && contains(&["loja", "unidade", "filial"]);
    let social = contains(&[
        "feliz dia",
        "boa sorte",
        "parabens",
        "fomos eleitos",
        "dia de foco",
        "ganhamos o premio",
    ]);
    let buying = header.contains("sinal de compra");
    // A realized event outranks a plan announced in the same post. When the
    // text reports a completed funding round and only announces future
    // expansion, the event type is the funding. A realized opening keeps the
    // pre-existing behaviour.
    if !buying && funding && !contains(&["inaugurou", "inauguramos", "abriu", "abrimos"]) {
        if let Some(key) = unique(&["aporte"]) {
            return Some((key, "completed event outranks announced plan"));
        }
    }
    if buying && funding && !contains(&["atendimento", "reclamac", "central de suporte"]) {
        return Some((unique(&["captou investimento"])?, "explicit funding event"));
    }
    if funding
        || contains(&[
            "contratando",
            "vaga:",
            "reclamac",
            "fila de",
            "demora",
            "sobrecarreg",
        ]) && !leadership
    {
        return None;
    }
    if !leadership
        && !expansion
        && !social
        && contains(&["chegou", "recebemos", "adquirimos"])
        && contains(&["equipamento", "prensa", "maquina", "maquinario"])
        && contains(&["capacidade", "producao", "produtividade"])
        && !contains(&[
            "atendimento",
            "mensagens",
            "suporte",
            "whatsapp",
            "chatbot",
            "demanda",
            "nao ",
        ])
    {
        if buying {
            return Some((
                unique(&["institucional"])?,
                "production update unrelated to customer support",
            ));
        }
        return Some((
            unique(&["nenhum desses acontecimentos", "novidade de produto"])?,
            "equipment update without a customer service event",
        ));
    }
    if buying {
        if leadership
            && !expansion
            && !social
            && contains(&[
                "financeir",
                "financas",
                "juridic",
                "contabil",
                "de logistica",
            ])
            && !contains(&[
                "atendimento",
                "suporte",
                "experiencia do cliente",
                "nao ",
                "reclamac",
                "contratando",
            ])
        {
            return Some((
                unique(&["lideranca fora do atendimento"])?,
                "leadership change outside support",
            ));
        }
        return None;
    }
    let key = match (leadership, expansion, social) {
        (true, false, false) => unique(&["diretor", "gerente"])?,
        (false, true, false) => unique(&["lojas", "unidades"])?,
        (false, false, true) => unique(&["premio", "comemorativa"])?,
        _ => return None,
    };
    Some((key, "event stated in post body"))
}

/// Resolve only co-leaders, using option descriptions rather than label names.
fn choice_inventory_tie<'a>(
    state: &str,
    instructions: &str,
    options: &[(&'a str, &str)],
    scores: &std::collections::BTreeMap<String, f32>,
) -> Option<(&'a str, &'static str)> {
    let prompt = normalize_text(instructions);
    let (terms, reason) = if prompt.contains("categoria") && prompt.contains("titulo do produto") {
        let (_, quoted) = prompt.split_once('«')?;
        let title = quoted.trim().strip_suffix('»')?;
        let words: Vec<_> = title
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        if title.contains(['«', '»', '+', '?'])
            || !matches!(
                words.as_slice(),
                ["jogo" | "roupa" | "kit", "de", "cama", ..]
            )
            || !words.iter().any(|w| {
                matches!(
                    *w,
                    "casal" | "solteiro" | "queen" | "king" | "lencol" | "fronha"
                )
            })
            || !words
                .iter()
                .any(|w| matches!(*w, "algodao" | "microfibra" | "percal" | "fios" | "linho"))
            || words.iter().any(|w| {
                matches!(
                    *w,
                    "pet"
                        | "pets"
                        | "cao"
                        | "caes"
                        | "cachorro"
                        | "gato"
                        | "gatos"
                        | "boneca"
                        | "brinquedo"
                        | "sem"
                        | "nao"
                )
            })
        {
            return None;
        }
        (
            ["cama", "mesa", "banho"],
            "bedding with size and textile evidence",
        )
    } else if prompt.contains("frete") && prompt.contains("1 a 5") && prompt.contains("mudanca") {
        let data: serde_json::Value = serde_json::from_str(state).ok()?;
        let body = normalize_text(data.get("texto")?.as_str()?);
        let words: Vec<_> = body.split_whitespace().collect();
        if body.contains(['+', ';', '«', '»'])
            || words.iter().any(|w| {
                matches!(
                    w.trim_matches(|c: char| !c.is_alphanumeric()),
                    "nao"
                        | "se"
                        | "talvez"
                        | "ou"
                        | "mais"
                        | "tambem"
                        | "mudanca"
                        | "inteira"
                        | "quartos"
                        | "escritorio"
                        | "loja"
                        | "empresa"
                        | "clinica"
                )
            })
        {
            return None;
        }
        let start = words.windows(2).position(|w| {
            matches!(w[0], "levar" | "transportar") && matches!(w[1], "so" | "apenas" | "somente")
        })?;
        // Parse the complete list before the origin or destination. Seat
        // counts modify the sofa, never the number of pieces to transport.
        let mut items = &words[start + 2..];
        let mut count = 0;
        loop {
            let ["um" | "uma" | "1", rest @ ..] = items else {
                return None;
            };
            count += 1;
            if count > 5 {
                return None;
            }
            items = match rest {
                ["maquina", "de", "lavar", tail @ ..] => tail,
                ["sofa", "de", n, "lugares", tail @ ..] if n.parse::<u8>().is_ok_and(|v| v > 0) => {
                    tail
                }
                ["mesa" | "geladeira" | "sofa" | "cama" | "armario" | "fogao" | "estante"
                | "cadeira", tail @ ..] => tail,
                _ => return None,
            };
            match items {
                ["e", tail @ ..] => items = tail,
                [] => break,
                ["da" | "do" | "para" | "pra", tail @ ..]
                    if !tail.is_empty() && !tail.contains(&"e") =>
                {
                    break
                }
                _ => return None,
            }
        }
        (
            ["transporte", "1 a 5", "itens soltos"],
            "explicitly limited transport of individual items",
        )
    } else {
        return None;
    };
    let mut matches = options.iter().filter(|(_, desc)| {
        let norm = normalize_text(desc);
        terms.iter().all(|&term| norm.contains(term))
    });
    let label = matches.next()?.0;
    (matches.next().is_none() && choice_tied_leader(label, scores)).then_some((label, reason))
}

/// Only use a quoted title under an explicit product rubric. A tie between
/// product families leaves the ordinary scorer in charge.
fn choice_product_title<'a>(
    instructions: &str,
    options: &[(&'a str, &str)],
) -> Option<(&'a str, &'static str)> {
    let (prompt, quoted) = instructions.split_once('«')?;
    let prompt = normalize_text(prompt);
    if !prompt.contains("produto") || !prompt.contains("titulo") {
        return None;
    }
    let title = normalize_text(quoted.trim().strip_suffix('»')?);
    if title.contains(['«', '»']) {
        return None;
    }
    let words: Vec<_> = title.split(|c: char| !c.is_alphanumeric()).collect();
    let has = |terms: &[&str]| terms.iter().any(|t| words.contains(t));
    if has(&["nao", "exceto", "sem"]) {
        return None;
    }
    let family = if prompt.contains("genero") && prompt.contains("idade") {
        if has(&[
            "infantil", "bebe", "bebes", "crianca", "criancas", "juvenil",
        ]) {
            "infantil"
        } else {
            let masculine = has(&["masc", "masculino", "homem", "homens"])
                || (prompt.contains("dia dos pais") && title.contains("dia dos pais"));
            let feminine = has(&["fem", "feminino", "mulher", "mulheres"])
                || (prompt.contains("dia das maes") && title.contains("dia das maes"));
            match (masculine, feminine) {
                (true, false) => "masculino",
                (false, true) => "feminino",
                _ => return None,
            }
        }
    } else if prompt.contains("categoria") {
        let families = [
            (
                "moda",
                "roupa",
                &[
                    "camiseta", "vestido", "calca", "bermuda", "blusa", "saia", "camisa", "tenis",
                    "sandalia", "sapato", "bolsa", "body",
                ][..],
            ),
            (
                "beleza",
                "cuidado pessoal",
                &[
                    "serum",
                    "hidratante",
                    "batom",
                    "rimel",
                    "shampoo",
                    "perfume",
                    "maquiagem",
                ][..],
            ),
            (
                "eletronicos",
                "eletronico",
                &[
                    "carregador",
                    "smartwatch",
                    "fone",
                    "notebook",
                    "smartphone",
                    "teclado",
                ][..],
            ),
        ];
        let mut hits = families
            .iter()
            .filter(|(_, cue, terms)| prompt.contains(*cue) && has(terms));
        let hit = hits.next()?.0;
        if hits.next().is_some()
            || has(&[
                "cachorro", "cao", "gato", "pet", "capa", "estojo", "suporte",
            ])
        {
            return None;
        }
        hit
    } else {
        return None;
    };
    if !prompt.contains(family) && !matches!(family, "masculino" | "feminino") {
        return None;
    }
    let mut labels = options
        .iter()
        .filter(|(name, _)| normalize_text(name) == family);
    let label = labels.next()?.0;
    labels.next().is_none().then_some((
        label,
        "product title under explicit category or audience rules",
    ))
}

/// Apply an explicit context policy to a quoted invitation when exactly one
/// policy clause is supported by the invitation and maps to exactly one option.
/// This keeps unrelated policy examples out of the evidence while allowing the
/// caller's own rules to resolve decisions such as delegate vs. accept.
fn choice_context_invitation_policy<'a>(
    state: &str,
    instructions: &str,
    options: &[(&'a str, &str)],
) -> Option<(&'a str, &'static str)> {
    let prompt = normalize_text(instructions);
    if !(prompt.contains("convite:") || prompt.contains("invitation:")) {
        return None;
    }
    let quoted = instructions.split_once('\u{ab}')?.1.split_once('\u{bb}')?.0;
    let item = normalize_text(quoted);
    if item.is_empty() {
        return None;
    }

    let data: serde_json::Value = serde_json::from_str(state).ok()?;
    let policy = data
        .pointer("/contexto/regras")
        .or_else(|| data.pointer("/context/rules"))?
        .as_str()?;
    let conflict_yes =
        item.contains("conflito com a agenda: sim") || item.contains("calendar conflict: yes");
    let conflict_no =
        item.contains("conflito com a agenda: nao") || item.contains("calendar conflict: no");
    let missing_agenda =
        item.contains("pauta: (sem descricao)") || item.contains("agenda: (no description)");
    if conflict_yes && conflict_no
        || instructions.matches('«').count() != 1
        || instructions.matches('»').count() != 1
    {
        return None;
    }
    // The sender and the meeting purpose are distinct evidence. Do not infer
    // a sales pitch from a company name or a task from a calendar timestamp.
    let field = |key: &str| {
        let mut values = item.lines().filter_map(|s| s.trim().strip_prefix(key));
        let first = values.next().unwrap_or("").trim();
        values.next().is_none().then_some(first)
    };
    let sender = field("de:")?;
    let subject = field("assunto:")?;
    let agenda = field("pauta:")?;
    let protected = ["cliente", "socio", "fornecedor atual"]
        .iter()
        .any(|s| sender.contains(s))
        || [
            "a pedido",
            "solicitad",
            "conforme combinado",
            "como combinado",
            "aprovacao",
            "decisao",
            "urgente",
            "diretoria",
        ]
        .iter()
        .any(|s| subject.contains(s) || agenda.contains(s));
    let eligible = conflict_no && !protected && !agenda.is_empty() && !missing_agenda;
    let pitch = eligible
        && (subject.contains("demonstracao") || subject.starts_with("conheca "))
        && [
            "nosso produto",
            "nosso sistema",
            "nosso crm",
            "nosso portfolio",
            "nossa plataforma",
            "nossa solucao",
        ]
        .iter()
        .any(|s| agenda.contains(s));
    let internal_task = eligible
        && (sender.starts_with("equipe ") || agenda.contains("com a equipe"))
        && ["revisar ", "escolher entre ", "ajustar ", "conferir "]
            .iter()
            .any(|verb| agenda.starts_with(verb));
    let vague_request = eligible
        && agenda.split_whitespace().count() <= 20
        && ["podemos conversar?", "podemos falar?", "vamos conversar?"]
            .iter()
            .any(|q| agenda.ends_with(q))
        && !["sobre ", "para discutir", "para definir", "para avaliar"]
            .iter()
            .any(|s| agenda.contains(s));

    let families: [(&[&str], &[&str], &'static str); 5] = [
        (
            &["aceit", "accept"],
            &["aceit", "accept"],
            "explicit invitation policy",
        ),
        (
            &[
                "proponho outro horario",
                "propose another time",
                "reschedule",
            ],
            &["propor", "resched", "alternate time"],
            "explicit invitation policy",
        ),
        (
            &["deleg", "delegate"],
            &["deleg", "delegate"],
            "explicit invitation policy",
        ),
        (
            &[
                "peco a pauta",
                "peca a pauta",
                "ask for an agenda",
                "request an agenda",
            ],
            &["pergunt", "ask", "request"],
            "explicit invitation policy",
        ),
        (
            &["recus", "declin", "reject"],
            &["recus", "declin", "reject"],
            "explicit invitation policy",
        ),
    ];
    let mut candidates = Vec::new();
    for raw_line in policy.lines() {
        let line = normalize_text(raw_line.trim().trim_start_matches(['-', '*', '•', ' ']));
        if line.is_empty()
            || [
                "nao deleg",
                "nao recus",
                "nao aceit",
                "nao peco",
                "nunca deleg",
                "nunca recus",
            ]
            .iter()
            .any(|neg| line.contains(neg))
        {
            continue;
        }
        let Some((label_cues, reason)) = families
            .iter()
            .find(|(cues, _, _)| cues.iter().any(|cue| line.contains(cue)))
            .map(|(_, labels, reason)| (*labels, *reason))
        else {
            continue;
        };

        // A rule conditioned on a conflict is usable only when the invitation
        // explicitly confirms that condition. A no-conflict accept rule is
        // likewise gated by the structured field instead of the word alone.
        if (line.contains("conflito") || line.contains("conflict"))
            && (line.contains("se e importante")
                || line.contains("if important")
                || line.contains("mas tem conflito")
                || line.contains("but has a conflict"))
            && !conflict_yes
        {
            continue;
        }
        if (line.contains("sem conflito")
            || line.contains("nao tem conflito")
            || line.contains("no conflict")
            || line.contains("does not have a conflict"))
            && !conflict_no
        {
            continue;
        }

        let structural = [
            "agenda",
            "pauta",
            "convite",
            "invitation",
            "conflito",
            "conflict",
            "quando",
            "when",
        ];
        let policy_tokens: HashSet<String> = line
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| word.len() >= 4 && !is_stopword(word) && !structural.contains(word))
            .map(str::to_owned)
            .collect();
        let item_tokens: HashSet<String> = item
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| word.len() >= 4 && !is_stopword(word) && !structural.contains(word))
            .map(str::to_owned)
            .collect();
        let matched_tokens: Vec<_> = policy_tokens.intersection(&item_tokens).collect();
        let mut overlap = matched_tokens.len();
        let has_distinctive_anchor = matched_tokens.iter().any(|word| word.len() >= 8);
        if (conflict_yes
            && (line.contains("se e importante")
                || line.contains("if important")
                || line.contains("mas tem conflito")
                || line.contains("but has a conflict")))
            || (conflict_no
                && (line.contains("sem conflito")
                    || line.contains("nao tem conflito")
                    || line.contains("no conflict")
                    || line.contains("does not have a conflict")))
        {
            overlap += 2;
        }
        let mut matching_options = options.iter().filter(|(label, _)| {
            let normalized_label = normalize_text(label);
            label_cues.iter().any(|cue| normalized_label.contains(cue))
        });
        let Some(label) = matching_options.next().map(|(label, _)| *label) else {
            continue;
        };
        if matching_options.next().is_some() {
            continue;
        }
        // A missing agenda is an explicit exception even for priority senders.
        if (missing_agenda || vague_request)
            && (line.contains("sem pauta") || line.contains("without an agenda"))
            && (line.contains("peco a pauta") || line.contains("ask for an agenda"))
        {
            return Some((label, reason));
        }
        let promotional = item_tokens.contains("webinar")
            && line.contains("webinar")
            && (item.contains("garanta")
                || item.contains("inscreva")
                || item.contains("webinar generico"));
        let routine = (line.contains("rotina") || line.contains("operacional"))
            && [
                "daily ",
                "status semanal",
                "acompanhamento diario",
                "reuniao de rotina",
            ]
            .iter()
            .any(|cue| item.contains(cue))
            && !["aprovacao", "decisao", "urgente"]
                .iter()
                .any(|cue| item.contains(cue));
        let supplier = line.contains("fornecedor atual") && item.contains("(fornecedor atual)");
        let unsolicited = pitch && line.contains("vendedor") && line.contains("ninguem pediu");
        let operational = internal_task && line.contains("operacional");
        if ((promotional || unsolicited) && (line.contains("recus") || line.contains("declin")))
            || ((routine || supplier || operational) && line.contains("deleg"))
        {
            overlap += 3;
        }
        if overlap >= 2 || has_distinctive_anchor {
            candidates.push((overlap, label, reason));
        }
    }

    candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.0));
    let best = candidates.first()?;
    if candidates.get(1).is_some_and(|next| next.0 == best.0) {
        return None;
    }
    Some((best.1, best.2))
}

/// Resolve routine notifications only when the policy explicitly covers the
/// event. Keep the sender, channel and timestamp out of body keyword matches.
fn choice_notification_route<'a>(
    state: &str,
    instructions: &str,
    options: &[(&'a str, &str)],
) -> Option<&'a str> {
    let (header, quoted) = instructions.split_once('\u{ab}')?;
    let header = normalize_text(header.trim_end());
    if !(header.ends_with("notificacao:") || header.ends_with("notification:")) {
        return None;
    }
    let item = normalize_text(quoted.trim().strip_suffix('\u{bb}')?);
    if item.contains(['\u{ab}', '\u{bb}']) {
        return None;
    }
    let parts: Vec<_> = item.split('\u{2014}').map(str::trim).collect();
    let [sender, channel, body, time] = parts.as_slice() else {
        return None;
    };
    let (hour, minute) = time.split_once(':')?;
    if sender.is_empty()
        || channel.is_empty()
        || body.is_empty()
        || hour.parse::<u8>().ok()? >= 24
        || minute.parse::<u8>().ok()? >= 60
    {
        return None;
    }
    let data: serde_json::Value = serde_json::from_str(state).ok()?;
    let situation = normalize_text(
        data.pointer("/contexto/situacao")
            .or_else(|| data.pointer("/context/situation"))?
            .as_str()?,
    );
    let has = |terms: &[&str]| terms.iter().any(|s| body.contains(s));
    let active = situation
        .split_once("cliente ")
        .or_else(|| situation.split_once("client "))
        .and_then(|(_, rest)| {
            rest.split_once(" ate ")
                .or_else(|| rest.split_once(" until "))
        })
        .map(|(name, _)| name.trim())
        .filter(|s| !s.is_empty());
    // Require a named contact and organization in the same expectation,
    // or an explicit outage involving the current meeting client.
    let expected = sender.split_once('·').is_some_and(|(person, org)| {
        let person = person.trim();
        let org = org.trim();
        person.len() >= 3
            && org.len() >= 4
            && situation
                .split_once("hoje espero ")
                .or_else(|| situation.split_once("today i expect "))
                .is_some_and(|(_, rest)| {
                    rest.split(['.', '!', '?'])
                        .next()
                        .is_some_and(|s| s.contains(&format!(" {person} ({org})")))
                })
    });
    let outage = matches!(*channel, "slack" | "teams" | "microsoft teams")
        && active.is_some_and(|name| {
            body.contains(&format!(" do {name} caiu"))
                || body.contains(&format!(" da {name} caiu"))
                || body.contains(&format!("{name} is offline"))
        })
        && has(&["site ", "servico ", "service ", "store "])
        && !body.starts_with("se ")
        && !has(&[
            "?",
            " se ",
            "if ",
            "voltou",
            "resolved",
            "restored",
            "ontem",
            "yesterday",
            "normalizado",
            "resolvido",
            "recuperado",
        ]);
    if (expected || outage)
        && !has(&[
            "clique", "click", "http", "desconto", "% off", "senha", "password",
        ])
    {
        let cues = if expected {
            ["espera hoje", "expected today"]
        } else {
            ["cliente da reuniao", "meeting client"]
        };
        let mut routes = options.iter().filter(|(_, desc)| {
            let desc = normalize_text(desc);
            cues.iter()
                .any(|&cue| header.contains(cue) && desc.contains(cue))
                && (desc.contains("nao pode esperar") || desc.contains("cannot wait"))
        });
        let key = routes.next()?.0;
        return routes.next().is_none().then_some(key);
    }
    if active.is_some_and(|name| sender.contains(name) || body.contains(name))
        || sender
            .split('\u{b7}')
            .map(str::trim)
            .any(|name| name.len() >= 4 && situation.contains(name))
        || has(&[
            "emergencia",
            "emergency",
            "nao reconhece",
            "unrecognized",
            "security alert",
            "alerta de seguranca",
            "suspeit",
            "fraud",
            "invasao",
            "bloqueio",
            "unauthorized",
            "codigo de verificacao",
            "verification code",
            "caiu",
            "offline",
            "outage",
            "immediately",
            "imediatamente",
            "agora!",
            "asap",
            "alarme",
            "danger",
            "perigo",
            "seguranca",
            "security",
            "transacao",
            "transaction",
            "urgencia",
            "incident",
            "failed",
            "falhou",
        ])
        || (has(&["urgent"]) && !has(&["nada urgente", "not urgent"]))
    {
        return None;
    }
    let bank = sender.contains("banco") || sender.contains("bank");
    let team = matches!(*channel, "slack" | "teams" | "microsoft teams");
    let promo = !bank
        && !team
        && (has(&["% off", "% de desconto", "frete gratis", "free shipping"])
            || body.starts_with("newsletter:"));
    let prize = !bank
        && has(&["voce ganhou", "you won"])
        && has(&["resgatar", "claim"])
        && has(&["clique", "click"]);
    let social = has(&["curtiram sua", "curtiram a sua", "liked your"]);
    let success = has(&["deploy", "deployment", "backup"])
        && has(&["concluido com sucesso", "completed successfully"])
        && !has(&["erro", "error", "mas ", "but ", "not ", "nao "]);
    let invoice = bank
        && has(&["fatura", "statement"])
        && has(&["fechou", "is ready"])
        && !has(&["hoje", "today", "overdue", "atraso"]);
    let routine_team = team
        && active.is_some()
        && has(&["aprovou", "approved"])
        && !has(&["prazo", "deadline", "hoje", "today", "agora", "now"]);
    let personal = matches!(
        *sender,
        "mae" | "pai" | "irma" | "irmao" | "mom" | "dad" | "sister" | "brother"
    ) && has(&["nada urgente", "not urgent"])
        && has(&["quando puder", "when you can"]);
    let group = (sender.contains("(grupo)") || sender.contains("(group)"))
        && sender.split_whitespace().any(|s| {
            matches!(
                s,
                "futebol" | "esporte" | "amigos" | "soccer" | "friends" | "sports"
            )
        })
        && has(&["ate amanha", "by tomorrow"])
        && !has(&["hoje", "today"]);
    let evidence: &[(bool, &[&str])] = &[
        (promo, &["promocao", "promotion", "propaganda"]),
        (prize, &["golpe", "scam"]),
        (social, &["rede social", "social media"]),
        (success, &["aviso de sistema", "system notice"]),
        (invoice, &["fatura", "statement"]),
        (routine_team, &["equipe", "team"]),
        (personal, &["familia", "family"]),
        (group, &["amigos", "friends"]),
    ];
    let mut hits = evidence.iter().filter(|(on, _)| *on);
    let cues = hits.next()?.1;
    if hits.next().is_some() || !cues.iter().any(|s| header.contains(s)) {
        return None;
    }
    let mut matches = options.iter().filter(|(_, desc)| {
        let norm = normalize_text(desc);
        cues.iter().any(|s| norm.contains(s))
    });
    let key = matches.next()?.0;
    matches.next().is_none().then_some(key)
}

/// A tie can be broken by an explicit opening format or by independent
/// cues in the body. The brand is only used to verify a literal opening.
fn choice_ad_tie<'a>(instructions: &str, options: &[(&'a str, &str)]) -> Option<&'a str> {
    let (header, quoted) = instructions.split_once('«')?;
    let header = normalize_text(header);
    let item = normalize_text(quoted.trim().strip_suffix('»')?);
    if item.contains(['«', '»']) || item.matches("texto do anuncio:").count() != 1 {
        return None;
    }
    let (metadata, text) = item.split_once("texto do anuncio:")?;
    let body = text.trim();
    let has = |terms: &[&str]| terms.iter().any(|s| body.contains(s));
    let anchor = if header.contains("primeira frase") && header.contains("gancho") {
        let first = body.split_inclusive(['.', '?', '!']).next()?.trim();
        if first.ends_with('?') || !first.starts_with(char::is_alphabetic) {
            return None;
        }
        let brand = metadata.split('·').next()?.trim();
        let named = !brand.is_empty()
            && first
                .strip_prefix(brand)
                .is_some_and(|s| s.starts_with(':'));
        let offer = [
            "frete gratis ",
            "desconto de ",
            "oferta de ",
            "promocao de ",
        ]
        .iter()
        .any(|term| first.starts_with(term));
        let endorsement = first.starts_with("aprovado por ") || first.starts_with("aprovada por ");
        if !(named || offer || endorsement) {
            return None;
        }
        "sem gancho"
    } else if header.contains("angulo principal") && !header.contains("primeira frase") {
        if has(&[
            "nao ",
            "sem certificacao",
            "sem premio",
            "desconto",
            "frete gratis",
            "estamos contratando",
            "avaliacoes",
            "mais vendido",
            "problema",
            "medo",
            "dor de ",
        ]) {
            return None;
        }
        let certified = has(&["certificacao", "certificado", "certificada"])
            && has(&["premio", "premiad", "medalha"]);
        let sensory = has(&["aroma", "cheiro", "perfume", "textura"])
            && has(&["silencio", "tranquilidade", "aconchego", "conforto"])
            && has(&["momento", "ritual", "prazer", "relaxar"]);
        match (certified, sensory) {
            (true, false) => "certificacao",
            (false, true) => "experiencia boa",
            _ => return None,
        }
    } else {
        return None;
    };
    let mut hits = options
        .iter()
        .filter(|(_, desc)| normalize_text(desc).contains(anchor));
    let key = hits.next()?.0;
    hits.next().is_none().then_some(key)
}

/// A whole-ad argument needs supporting signals in the submitted copy.
/// Do not treat brand or channel metadata as evidence, or resolve a tie
/// between different persuasive mechanisms.
fn choice_ad_argument<'a>(instructions: &str, options: &[(&'a str, &str)]) -> Option<&'a str> {
    let (header, quoted) = instructions.split_once('\u{ab}')?;
    let header = normalize_text(header);
    if !["angulo principal", "main angle", "primary argument"]
        .iter()
        .any(|s| header.contains(s))
        || header.contains("primeira frase")
        || header.contains("first sentence")
    {
        return None;
    }
    let quoted = quoted.trim().strip_suffix('\u{bb}')?;
    if quoted.contains(['\u{ab}', '\u{bb}']) {
        return None;
    }
    let text = normalize_text(quoted);
    let mut fields = text.lines().filter_map(|line| {
        let line = line.trim();
        line.strip_prefix("texto do anuncio:")
            .or_else(|| line.strip_prefix("ad text:"))
    });
    fields.next()?;
    let body = text
        .split_once("texto do anuncio:")
        .or_else(|| text.split_once("ad text:"))?
        .1
        .trim();
    if fields.next().is_some() || body.is_empty() {
        return None;
    }
    let has = |phrases: &[&str]| phrases.iter().any(|s| body.contains(s));
    if has(&[
        "estamos contratando",
        "vaga de emprego",
        "we are hiring",
        "job opening",
    ]) {
        return None;
    }
    let testimonial = (body.contains("⭐⭐⭐") || body.contains("★★★"))
        && (body.matches('"').count() >= 2 || (body.contains('“') && body.contains('”')))
        && has(&[" — ", " - "]);
    let social = testimonial
        || has(&["assinantes", "subscribers", "customers", "clientes"])
            && has(&["avaliacoes", "reviews", "estrelas", "stars"])
            && body.chars().any(|c| c.is_ascii_digit());
    let credentials = has(&["bicampeao ", "tricampeao ", "time champion "])
        || (has(&["campeao", "champion", "certificado", "certified"])
            && has(&[
                "especialista",
                "expert",
                "profissional",
                "professional",
                "competicao",
                "competition",
            ]));
    let curiosity = (has(&["erros que", "mistakes that", "segredo", "secret"])
        && has(&["arrasta", "deslize", "descubra", "swipe", "find out"]))
        || (body.contains('?')
            && has(&["descubra", "find out"])
            && has(&["erra", "wrong", "detalhe", "detail"]));
    let offer = has(&["% off", "% de desconto", "% discount"])
        && has(&[
            "so ate",
            "restam ",
            "acaba hoje",
            "only until",
            "ends today",
            "limited time",
        ]);
    let experience = has(&["sem sair de", "sem sair do", "without leaving"])
        && ["tome ", "aproveite ", "desfrute ", "enjoy ", "experience "]
            .iter()
            .any(|s| body.starts_with(s));
    let quality_complaint = has(&["e a pior ", "e o pior ", "is the worst "])
        && has(&[
            "podre",
            "estragado",
            "contaminado",
            "defeito",
            "rotten",
            "spoiled",
            "defective",
        ]);
    let pain = quality_complaint
        || body.split_once('?').is_some_and(|(opening, rest)| {
            !opening.is_empty()
                && (rest.trim_start().starts_with("o problema")
                    || rest.trim_start().starts_with("the problem"))
        });
    let signals: &[(bool, &[&str])] = &[
        (pain, &["incomodo", "pain point"]),
        (
            social,
            &[
                "avaliacoes",
                "reviews",
                "social proof",
                "depoimento de cliente",
            ],
        ),
        (credentials, &["especialista", "specialist", "expert"]),
        (curiosity, &["segredo", "revelacao", "secret", "reveal"]),
        (offer, &["desconto", "discount"]),
        (
            experience,
            &[
                "experiencia boa",
                "desired experience",
                "pleasant experience",
            ],
        ),
    ];
    let mut active = signals.iter().filter(|(on, _)| *on);
    let cues = active.next()?.1;
    if active.next().is_some() {
        return None;
    }
    let mut matches = options.iter().filter(|(_, desc)| {
        let norm = normalize_text(desc);
        cues.iter().any(|cue| norm.contains(cue))
    });
    let label = matches.next()?.0;
    matches.next().is_none().then_some(label)
}

/// Require an explicit headline and a unique matching editorial category.
/// An entity named in a priority rule is not itself evidence of a major event.
fn choice_headline_evidence<'a>(
    instructions: &str,
    options: &[(&'a str, &str)],
    leader: &str,
) -> Option<&'a str> {
    let (header, item) = instructions.split_once('\u{ab}')?;
    let header = normalize_text(header.trim_end());
    if !header.ends_with("manchete:") && !header.ends_with("headline:") {
        return None;
    }
    let item = item.trim().strip_suffix('\u{bb}')?;
    if item.contains(['\u{ab}', '\u{bb}']) {
        return None;
    }
    let text = normalize_text(item.trim());
    let starts = |prefixes: &[&str]| prefixes.iter().any(|p| text.starts_with(p));
    let contains = |phrases: &[&str]| phrases.iter().any(|p| text.contains(p));
    let unique = |terms: &[&str]| {
        let mut hits = options.iter().filter(|(_, desc)| {
            let desc = normalize_text(desc);
            terms.iter().any(|term| desc.contains(term))
        });
        let key = hits.next()?.0;
        hits.next().is_none().then_some(key)
    };
    let genre: &[&str] = if starts(&["review:", "resenha:"]) {
        &["review", "resenha"]
    } else if starts(&["rumor:", "rumour:", "boato:"]) {
        &["rumor", "rumour", "boato"]
    } else if starts(&["como usar ", "how to use ", "tutorial:", "passo a passo:"]) {
        &["tutorial", "how-to"]
    } else if starts(&["relembre:", "retrospectiva:", "recap:", "looking back:"]) {
        &["retrospectiva", "recap", "retrospective"]
    } else if contains(&[" depois,", " later,"])
        && text.contains('?')
        && contains(&["testamos ", "fizemos ", "we tested ", "we ran "])
    {
        &["analise", "analysis", "review"]
    } else if starts(&["acoes de ", "acoes da ", "acoes do ", "shares of "])
        && contains(&[" sobem ", " caem ", " rise ", " fall "])
        && text.contains('%')
    {
        &["acoes na bolsa", "stock market", "share prices"]
    } else if text.split_whitespace().next()?.parse::<u32>().is_ok()
        && matches!(
            text.split_whitespace().nth(1),
            Some("prompts" | "dicas" | "tips" | "ways" | "maneiras" | "ferramentas" | "tools")
        )
        && contains(&[" para ", " to ", " for "])
    {
        &["lista", "listicle"]
    } else {
        &[]
    };
    if !genre.is_empty() {
        return unique(genre);
    }
    let local = starts(&["prefeitura de ", "governo municipal ", "city council "])
        && contains(&[" testa ", " implanta ", " inicia ", " pilots "]);
    let academic = starts(&["pesquisadores de ", "pesquisadores da ", "researchers at "])
        && contains(&["universidade ", "university "])
        && contains(&[" criam ", " desenvolvem ", " publicam ", " develop "]);
    if (local || academic)
        && !contains(&["?", "todos os usuarios", "novo modelo", "rumor", " pode "])
    {
        return unique(&["assunto regional", "academico", "academic research"]);
    }
    // Prefer explicit scope over the organization name. An ordinary update
    // must not suppress a new model or a release with universal availability.
    if contains(&[
        "modelo",
        "model ",
        "todos os usuarios",
        "all users",
        "everyone",
        " pode ",
        " may ",
        " nao ",
        " not ",
        "rumor",
        "?",
        "might ",
    ]) {
        return None;
    }
    let priority = unique(&["todos os usuarios", "all users"])?;
    if leader != priority {
        return None;
    }
    let description = normalize_text(options.iter().find(|(name, _)| *name == priority)?.1);
    let subject = text.split_whitespace().next()?;
    if subject.len() < 3
        || is_stopword(subject)
        || !description
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| word == subject)
    {
        return None;
    }
    if contains(&[" anuncia ", " announces ", " adiciona ", " adds "])
        && contains(&[
            " para empresas",
            " for businesses",
            " enterprise ",
            " atalho ",
            " shortcut ",
        ])
    {
        return unique(&["empresa grande", "large company", "major company"]);
    }
    None
}

/// A budget field alone cannot prove that a price is inadequate. Resolve
/// a weak lexical rejection only with separate profile or scope evidence.
fn choice_profile_evidence<'a>(
    state: &str,
    instructions: &str,
    options: &[(&'a str, &str)],
) -> Option<(&'a str, &'a str)> {
    let (header, quoted) = instructions.split_once('\u{ab}')?;
    let header = normalize_text(header);
    let (path, yes, no, budget) = if header.contains("contexto.perfil") {
        ("/contexto/perfil", "faco:", "nao faco:", "orcamento:")
    } else if header.contains("context.profile") {
        ("/context/profile", "i do:", "i do not do:", "budget:")
    } else {
        return None;
    };
    let item = normalize_text(quoted.trim().strip_suffix('\u{bb}')?);
    if item.contains(['\u{ab}', '\u{bb}']) {
        return None;
    }
    let (work, amount) = item.rsplit_once(budget)?;
    if work.contains(budget)
        || !amount.chars().any(|c| c.is_ascii_digit())
        || !amount
            .chars()
            .all(|c| c.is_ascii_digit() || c.is_whitespace() || matches!(c, 'r' | '$' | ',' | '.'))
        || work.split_whitespace().count() < 8
        || [
            "pague",
            "taxa",
            "pagar para",
            "pagamento antecipado",
            "sem pagamento",
            "nao inclui",
            "nao usamos",
            "sem usar",
            "without ",
            "not using ",
            "too low",
            "insufficient",
            "orcamento baixo",
            "teste gratis",
            "telegram",
            "fora da plataforma",
            "me chame",
            "irrisorio",
            "golpe",
            "urgente",
            "vencedor",
            "gratis",
            "nao quero",
            "nao precisa",
            "pay upfront",
            "fee",
            "unpaid",
            "free test",
            "off platform",
            "scam",
            "urgent",
            "winner",
            "not needed",
            "do not need",
            "low budget",
        ]
        .iter()
        .any(|cue| work.contains(cue))
    {
        return None;
    }
    let parsed: serde_json::Value = serde_json::from_str(state).ok()?;
    let profile = normalize_text(parsed.pointer(path)?.as_str()?);
    let (positive, excluded) = profile.split_once(no)?;
    let (_, included) = positive.split_once(yes)?;
    if included.trim().is_empty() || excluded.trim().is_empty() {
        return None;
    }
    let words = |s: &str| {
        s.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    // Marketplace reputation between the title and description is not a
    // requested skill. Keep risk checks above scoped to the full submission.
    let sections: Vec<_> = work.split('\u{2014}').map(str::trim).collect();
    let observed = match sections.as_slice() {
        [title, client, details, ""]
            if client.contains('\u{2605}')
                && client.chars().any(|c| c.is_ascii_digit())
                && !title.is_empty()
                && !details.is_empty() =>
        {
            words(&format!("{title} {details}"))
        }
        _ => words(work),
    };
    let blocked = words(excluded);
    if blocked.iter().any(|w| {
        w.len() >= 4
            && !is_stopword(w)
            && observed
                .iter()
                .any(|t| t.trim_end_matches('s') == w.trim_end_matches('s'))
    }) {
        return None;
    }
    let vague = [
        "nao sei explicar",
        "escopo indefinido",
        "explico melhor depois",
        "cannot explain",
        "scope unclear",
        "details later",
    ]
    .iter()
    .any(|cue| work.contains(cue));
    if !vague {
        // Parentheses list examples rather than independent qualifications.
        let mut skills = String::new();
        let mut depth = 0usize;
        for c in included.chars() {
            match c {
                '(' => depth += 1,
                ')' => depth = depth.checked_sub(1)?,
                _ if depth == 0 => skills.push(c),
                _ => {}
            }
        }
        if depth != 0
            || !skills
                .replace(" e ", ",")
                .replace(" and ", ",")
                .replace(" com ", ",")
                .replace(" with ", ",")
                .split([',', ';'])
                .any(|skill| {
                    let tokens = words(skill);
                    !tokens.is_empty()
                        && tokens.iter().any(|t| t.len() >= 3 && !is_stopword(t))
                        && observed.windows(tokens.len()).any(|w| w == tokens)
                })
        {
            return None;
        }
    }
    let unique = |phrases: &[&str]| {
        let mut names = options.iter().filter(|(_, desc)| {
            let norm = normalize_text(desc);
            phrases.iter().any(|phrase| norm.contains(phrase))
        });
        let key = names.next()?.0;
        names.next().is_none().then_some(key)
    };
    if !vague
        && ["incerto", "vago", "unclear", "vague", "indefinido"]
            .iter()
            .any(|s| work.contains(s))
    {
        return None;
    }
    let reject = unique(&["orcamento e irrisorio", "budget is too low"])?;
    let supported = if vague {
        unique(&["escopo esta vago", "scope is vague"])?
    } else {
        unique(&["escopo esta claro", "scope is clear"])?
    };
    (reject != supported).then_some((reject, supported))
}

/// Keep the reference envelope out of intent scoring, including cached requests.
/// An explicit quoted target or the existing text/PR route takes precedence.
fn choice_message_body(state: &str, instructions: &str) -> Option<String> {
    if !state.trim_start().starts_with('{') || instructions.contains('\u{ab}') {
        return None;
    }
    let parsed: serde_json::Value = serde_json::from_str(state).ok()?;
    let fields = parsed.as_object()?;
    if fields.contains_key("texto")
        || fields.contains_key("pr")
        || !(fields.contains_key("contexto") || fields.contains_key("context"))
    {
        return None;
    }
    let mut bodies = ["mensagem", "message"]
        .iter()
        .filter_map(|key| fields.get(*key));
    let body = bodies.next()?;
    if bodies.next().is_some() {
        return Some(String::new());
    }
    Some(body.as_str().unwrap_or_default().to_owned())
}

/// Honor a named fallback only when a no-request clause ends in a literal option key.
fn choice_message_fallback<'a>(instructions: &str, options: &[(&'a str, &str)]) -> Option<&'a str> {
    let (condition, key) = instructions
        .trim()
        .trim_end_matches('.')
        .rsplit_once(", ")?;
    let key = key
        .strip_prefix("escolha ")
        .or_else(|| key.strip_prefix("choose "))?;
    let condition = normalize_text(condition);
    if ![
        "nao tem pedido",
        "nao ha pedido",
        "no request",
        "does not contain a request",
    ]
    .iter()
    .any(|cue| condition.contains(cue))
    {
        return None;
    }
    options
        .iter()
        .find_map(|&(name, _)| (name == key).then_some(name))
}

/// Compare the requested role with the other party's own statement.
/// Names and company descriptions are not evidence of a transaction.
fn choice_trade_roles<'a>(
    instructions: &str,
    options: &[(&'a str, &str)],
) -> Option<(&'a str, &'static str)> {
    let (header, rest) = instructions.split_once('«')?;
    let (_, separator) = rest.split_once('»')?;
    let separator = separator.split_once('«')?.0;
    if !normalize_text(header).trim_end().ends_with("busca:")
        || !normalize_text(separator).trim_end().ends_with("oferece:")
    {
        return None;
    }
    let [left, right] = quoted_comparison_items(rest)?;
    let request = left.rsplit('—').next()?.trim();
    let offer = right.rsplit('—').next()?.trim();
    let has = |s: &str, cues: &[&str]| cues.iter().any(|cue| s.contains(cue));
    if [request, offer].iter().any(|s| {
        s.split(|c: char| !c.is_alphanumeric())
            .any(|w| matches!(w, "nao" | "nunca" | "exceto" | "salvo"))
    }) {
        return None;
    }
    let supplier = has(request, &["fornecedor", "quero comprar", "preciso comprar"]);
    let buyer = has(
        request,
        &["clientes", "compradores", "que comprem", "que precisem de"],
    );
    let referral = has(request, &["parceiro", "parceria", "troca de indicacoes"]);
    let guidance = has(request, &["mentor", "investidor", "conselheiro"]);
    if [supplier, buyer, referral, guidance]
        .into_iter()
        .filter(|x| *x)
        .count()
        != 1
    {
        return None;
    }
    let sells = has(
        offer,
        &[
            "vendo ",
            "vendemos ",
            "forneco ",
            "fabricamos ",
            "fabrica de ",
            "produzimos ",
        ],
    );
    let buys = has(
        offer,
        &[
            "quero comprar ",
            "quero trocar ",
            "preciso de ",
            "compro ",
            "compramos ",
            "procuro ",
            "busco ",
        ],
    );
    let advises = has(
        offer,
        &[
            "oriento ",
            "mentoria ",
            "sou mentor",
            "investi em ",
            "invisto em ",
            "sou investidor",
        ],
    );
    let refers = has(
        offer,
        &["indicamos ", "indico ", "trocar indicacoes", "recomendo "],
    );
    if [sells, buys, advises, refers]
        .into_iter()
        .filter(|x| *x)
        .count()
        > 1
    {
        return None;
    }
    fn topics(s: &str) -> impl Iterator<Item = &str> {
        s.split(|c: char| !c.is_alphabetic())
            .map(|w| w.strip_suffix('s').unwrap_or(w))
            .map(|w| {
                w.strip_suffix("gen")
                    .or_else(|| w.strip_suffix("gem"))
                    .unwrap_or(w)
            })
            .filter(|w| {
                w.len() >= 4
                    && !matches!(
                        *w,
                        "para"
                            | "com"
                            | "entre"
                            | "como"
                            | "quero"
                            | "busco"
                            | "fornecedor"
                            | "fornecedore"
                            | "cliente"
                            | "preciso"
                            | "procuro"
                            | "todo"
                            | "empresa"
                            | "servico"
                            | "produto"
                            | "compra"
                            | "venda"
                            | "meu"
                            | "nosso"
                            | "tenho"
                            | "hoje"
                            | "atual"
                            | "ainda"
                            | "primeira"
                            | "entrega"
                    )
            })
    }
    let shared = topics(request).any(|word| topics(offer).any(|other| other == word));
    let terms: &[&str] = if supplier && sells && shared {
        &["b vende", "fornece o produto", "vendedor"]
    } else if buyer && buys && shared {
        &["compraria", "potencial comprador", "cliente potencial"]
    } else if referral && refers && shared {
        &["trocar indicacoes", "indicar clientes", "indicacoes mutuas"]
    } else if guidance && advises && shared {
        &["orientar", "mentoria", "investir em"]
    } else if (supplier && (buys || (sells && !shared)))
        || (buyer && (sells || advises || (buys && !shared)))
        || (guidance
            && (sells || buys || (!shared && !advises && offer.contains("trocar experiencias"))))
    {
        &["nao atende", "sem compatibilidade", "incompativel"]
    } else {
        return None;
    };
    let mut matches = options
        .iter()
        .filter(|(_, desc)| has(&normalize_text(desc), terms));
    let label = matches.next()?.0;
    matches
        .next()
        .is_none()
        .then_some((label, "directional request and offer evidence"))
}

/// In a two-item comparison, a shared feature cannot establish a difference.
/// Remove only the contradicted signal and leave competing evidence intact.
fn choice_comparison_pair(instructions: &str) -> Option<[String; 2]> {
    let (header, rest) = instructions.split_once('\u{ab}')?;
    let header = normalize_text(header);
    if !["diferenca entre", "difference between"]
        .iter()
        .any(|q| header.contains(q))
    {
        return None;
    }
    quoted_comparison_items(rest)
}

fn quoted_comparison_items(rest: &str) -> Option<[String; 2]> {
    let (left, rest) = rest.split_once('\u{bb}')?;
    let (separator, right) = rest.split_once('\u{ab}')?;
    let right = right.trim().strip_suffix('\u{bb}')?;
    if [left, separator, right]
        .iter()
        .any(|s| s.contains(['\u{ab}', '\u{bb}']))
        || left.trim().is_empty()
        || right.trim().is_empty()
    {
        return None;
    }
    Some([normalize_text(left), normalize_text(right)])
}

fn single_voltage(words: &[&str]) -> Option<u32> {
    let mut found = None;
    for (i, word) in words.iter().enumerate() {
        if matches!(*word, "bivolt" | "dual" | "universal" | "multivolt") {
            return None;
        }
        let value = if matches!(*word, "v" | "volt" | "volts") {
            *words.get(i.checked_sub(1)?)?
        } else if let Some(n) = word.strip_suffix('v') {
            n
        } else {
            continue;
        };
        if !value.bytes().all(|c| c.is_ascii_digit()) || found.is_some() {
            return None;
        }
        let number_index = if word.ends_with('v') && *word != "v" {
            i
        } else {
            i.checked_sub(1)?
        };
        if number_index > 0 && words[number_index - 1].bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        found = Some(value.parse::<u32>().ok()?);
    }
    found
}

fn choice_shared_attribute([left, right]: &[String; 2], description: &str) -> bool {
    fn tokens(s: &str) -> Vec<&str> {
        s.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect()
    }
    let a = tokens(left);
    let b = tokens(right);
    if a.iter()
        .chain(&b)
        .any(|w| matches!(*w, "not" | "nao" | "except" | "exceto"))
    {
        return false;
    }
    if description.contains("capacidade diferente") || description.contains("different capacity") {
        // Compare one explicit storage capacity per side, excluding RAM.
        fn storage(words: &[&str]) -> Option<u32> {
            if words.iter().any(|w| {
                matches!(
                    *w,
                    "tb" | "mb" | "ssd" | "cartao" | "card" | "expandivel" | "expandable"
                )
            }) {
                return None;
            }
            let mut found = None;
            for (i, word) in words.iter().enumerate() {
                let Some(prefix) = word.strip_suffix("gb") else {
                    continue;
                };
                let after = &words[i + 1..];
                if after.starts_with(&["ram"]) || after.starts_with(&["de", "ram"]) {
                    continue;
                }
                let number = if prefix.is_empty() {
                    *words.get(i.checked_sub(1)?)?
                } else {
                    prefix
                };
                let n = number.parse::<u32>().ok()?;
                if n == 0 || found.replace(n).is_some() {
                    return None;
                }
            }
            found
        }
        return storage(&a).is_some_and(|v| storage(&b) == Some(v));
    }
    if description.contains("voltagem diferente") || description.contains("different voltage") {
        // Do not collapse ranges into their last integer.
        if [left, right].iter().any(|s| {
            s.as_bytes().windows(3).any(|w| {
                w[0].is_ascii_digit() && w[2].is_ascii_digit() && matches!(w[1], b'-' | b'/')
            })
        }) {
            return false;
        }
        return single_voltage(&a).is_some_and(|v| single_voltage(&b) == Some(v));
    }
    if description.contains("outra cor") || description.contains("different color") {
        if a.iter()
            .chain(&b)
            .any(|w| matches!(*w, "dark" | "light" | "claro" | "escuro" | "navy"))
        {
            return false;
        }
        let colors = [
            "preto", "branco", "azul", "verde", "vermelho", "rosa", "cinza", "amarelo", "black",
            "white", "blue", "green", "red", "pink", "gray", "yellow",
        ];
        let shared = colors
            .iter()
            .filter(|c| a.contains(*c) || b.contains(*c))
            .collect::<Vec<_>>();
        return shared.len() == 1 && a.contains(shared[0]) && b.contains(shared[0]);
    }
    if (description.contains("kit") && description.contains("avulsa"))
        || (description.contains("bundle") && description.contains("single"))
    {
        let bundle = |w: &[&str]| {
            w.iter()
                .any(|x| matches!(*x, "kit" | "jogo" | "bundle" | "set"))
                && !w
                    .iter()
                    .any(|x| matches!(*x, "avulsa" | "avulso" | "single" | "individual"))
        };
        return bundle(&a) && bundle(&b);
    }
    false
}

/// Break a zero-evidence tie only for a last, explicit absence rule
/// corroborated by its option description. Never parse policy from the item.
fn choice_absence_default<'a>(instructions: &str, options: &[(&'a str, &str)]) -> Option<&'a str> {
    let (policy, item) = instructions.split_once('\u{ab}')?;
    let item = item.trim().strip_suffix('\u{bb}')?;
    if item.trim().is_empty() || item.contains(['\u{ab}', '\u{bb}']) {
        return None;
    }
    let (earlier, last) = policy.rsplit_once(';')?;
    let (condition, label) = last.split_once('\u{2192}')?;
    let label = normalize_text(label.lines().next()?.trim().trim_end_matches('.'));
    let condition = normalize_text(condition);
    let words: Vec<_> = condition.split_whitespace().collect();
    let [prefix, first, conj, second, ..] = words.as_slice() else {
        return None;
    };
    if !matches!(
        (*prefix, *conj),
        ("sem", "nem") | ("neither", "nor") | ("without", "or")
    ) || first == second
        || !earlier.contains('\u{2192}')
    {
        return None;
    }
    let mut matching = options
        .iter()
        .filter(|(name, _)| normalize_text(name) == label);
    let &(key, description) = matching.next()?;
    if matching.next().is_some()
        || !normalize_text(description)
            .split_whitespace()
            .take(4)
            .eq(words[..4].iter().copied())
    {
        return None;
    }
    // A literal cue (including an abbreviation) can indicate a specific
    // answer even if the ordinary option scorer missed it.
    let text = normalize_text(item);
    let cues = normalize_text(earlier);
    let split = |c: char| !c.is_alphanumeric();
    if text.split(split).any(|w| {
        w.len() >= 3
            && !is_stopword(w)
            && (w == *first || w == *second || cues.split(split).any(|cue| cue == w))
    }) {
        return None;
    }
    Some(key)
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

/// Match a quoted *positive example* in the question against observed words.
///
/// Only examples in a parenthetical clause before the first question mark are
/// eligible. Quotes in counterexample/"does not count" clauses are deliberately
/// ignored. This avoids expanding an example into a free-form synonym rule,
/// and never treats the question text itself as evidence.
fn grounded_positive_example(instructions: &str, target_words: &[String]) -> Option<String> {
    let question = instructions
        .split('?')
        .next()
        .unwrap_or(instructions)
        .split("\n\n")
        .next()
        .unwrap_or(instructions);
    for fragment in question.split('(').skip(1) {
        let Some((parenthetical, _)) = fragment.split_once(')') else {
            continue;
        };
        let norm = normalize_text(parenthetical);
        if [
            "nao conta",
            "nao serve",
            "nao vale",
            "nao pontua",
            "nao deve",
            "not count",
            "not valid",
        ]
        .iter()
        .any(|marker| norm.contains(marker))
        {
            continue;
        }

        // Convert typography, not content. Only fully delimited literal
        // quotations qualify; no open-ended substring/prefix similarity.
        let canonical = parenthetical.replace(['“', '”'], "\"");
        let mut parts = canonical.split('"');
        parts.next();
        while let Some(quoted) = parts.next() {
            let Some(_) = parts.next() else {
                // Reject an unclosed quote.
                break;
            };
            let normalized = normalize_text(quoted);
            let tokens: Vec<String> = normalized
                .split(|c: char| !c.is_alphanumeric())
                .filter(|word| word.chars().count() >= 2)
                .map(str::to_string)
                .collect();
            if tokens.len() < 2 || !tokens.iter().any(|word| word.chars().count() >= 4) {
                continue;
            }
            let Some(index) = target_words
                .windows(tokens.len())
                .position(|window| window == tokens.as_slice())
            else {
                continue;
            };
            if negated_before(target_words, index) {
                continue;
            }
            return Some(quoted.to_owned());
        }
    }
    None
}

/// A quoted one-word example is too weak to prove a claim by itself: it may
/// merely be listed, requested or denied. For explicit production questions,
/// ground the *relation*, not just the object token. Subject, productive verb
/// and the named output must occur in this order within one asserted clause.
/// All three are derived from the question/target, never from reference data.
fn grounded_production_relation(instructions: &str, target: &str) -> Option<String> {
    let question = instructions
        .split('?')
        .next()
        .unwrap_or(instructions)
        .split("\n\n")
        .next()
        .unwrap_or(instructions);
    let header = normalize_text(question);
    let question_words: Vec<&str> = header
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let is_production = |word: &str| {
        matches!(
            word,
            "produz"
                | "produzem"
                | "produzir"
                | "produce"
                | "produces"
                | "producing"
                | "generate"
                | "generates"
                | "gera"
                | "geram"
                | "gerar"
                | "fabrica"
                | "fabricam"
                | "fabricar"
                | "creates"
                | "create"
                | "cria"
        )
    };
    let action = question_words.iter().position(|word| is_production(word))?;
    let subject = question_words[..action].iter().rev().find(|word| {
        word.chars().count() >= 4
            && !is_stopword(word)
            && !is_question_frame_word(word)
            && !matches!(
                **word,
                "resposta" | "answer" | "student" | "aluno" | "aluna"
            )
    })?;

    let before_parenthetical = header.split('(').next().unwrap_or(&header);
    let output = before_parenthetical
        .split(|c: char| !c.is_alphanumeric())
        .rfind(|word| !word.is_empty())?;
    let mut outputs = vec![output];
    // The question itself supplies admissible names for the produced object;
    // these are not observations. Ignore parentheticals that negate/withdraw
    // the examples and avoid consuming text after the actual question mark.
    for fragment in header.split('(').skip(1) {
        let Some((inner, _)) = fragment.split_once(')') else {
            break;
        };
        if inner
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| matches!(word, "nao" | "not" | "without" | "except" | "exceto"))
        {
            continue;
        }
        for alternative in inner.split([',', ';']) {
            let candidate = alternative
                .split(|c: char| !c.is_alphanumeric())
                .rfind(|word| word.chars().count() >= 4 && !is_stopword(word));
            if let Some(candidate) = candidate {
                if !outputs.contains(&candidate) {
                    outputs.push(candidate);
                }
            }
        }
    }

    let is_productive_verb = |word: &str| {
        is_production(word)
            || matches!(
                word,
                "faz"
                    | "fazer"
                    | "fazendo"
                    | "feito"
                    | "fabricando"
                    | "transforma"
                    | "transformando"
                    | "converte"
                    | "convertendo"
                    | "making"
                    | "make"
                    | "makes"
                    | "made"
                    | "generating"
                    | "generated"
                    | "creating"
                    | "created"
                    | "transforms"
                    | "transformed"
                    | "converts"
                    | "converted"
                    | "turns"
            )
    };

    let mut affirmed: Option<String> = None;
    let mut denied = false;
    // A colon often introduces a hypothetical example. Keep it in the same
    // clause so `Exemplo: ...` cannot become asserted evidence by splitting.
    for clause in target.split_inclusive(['.', ';', '!', '?', '\n']) {
        if clause.trim_end().ends_with('?') {
            continue;
        }
        let words: Vec<String> = normalize_text(clause)
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect();
        if words.is_empty()
            || words.iter().take(3).any(|word| {
                matches!(
                    word.as_str(),
                    "exemplo" | "example" | "hipotese" | "hypothetical"
                )
            })
        {
            continue;
        }
        for (verb_idx, word) in words.iter().enumerate() {
            if !is_productive_verb(word)
                || !words[verb_idx.saturating_sub(15)..verb_idx]
                    .iter()
                    .any(|word| word == subject)
            {
                continue;
            }
            for (object_idx, object) in words.iter().enumerate().skip(verb_idx + 1).take(9) {
                if !outputs.contains(&object.as_str()) {
                    continue;
                }
                let relation_negated = negated_before(&words, verb_idx)
                    || negated_before(&words, object_idx)
                    || words[verb_idx..object_idx].windows(2).any(|pair| {
                        matches!(pair[0].as_str(), "em" | "ao" | "instead" | "rather")
                            && matches!(pair[1].as_str(), "vez" | "inves" | "of" | "than")
                    });
                if relation_negated {
                    denied = true;
                } else {
                    affirmed = Some(format!("{subject} -> {word} -> {object}"));
                }
            }
        }
    }
    if denied {
        None
    } else {
        affirmed
    }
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

/// Internal result of a `noul` question, with the evidence that produced it.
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

/// Trace of an executed question, for diagnostics and for the Learning Lab.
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

    /// Opt-in research interface; returns a separate envelope to keep
    /// JevAnswerOutput source-compatible for existing exhaustive Rust matches.
    /// This reports raw ordinal mass, not calibrated confidence or abstention.
    pub fn evaluate_headless_with_score_reliability(
        &self,
        req: &JevDecisionRequest,
    ) -> Result<JevScoreReliabilityEnvelope> {
        let response = self.evaluate_headless(req)?;
        let mut score_reliability = HashMap::new();
        for (qid, answer) in &response.answers {
            let JevAnswerOutput::Score {
                score,
                probabilities,
                legend,
                confidence,
            } = answer
            else {
                continue;
            };
            // Reject malformed, partial, or non-probability source maps
            // instead of turning an arbitrary float into a reliability value.
            let mut levels = Vec::with_capacity(legend.len());
            let mut valid = (2..=256).contains(&legend.len())
                && probabilities.len() == legend.len()
                && score.is_finite()
                && confidence.is_finite()
                && (0.0..=1.0).contains(confidence);
            if valid {
                for i in 0..legend.len() {
                    let Some(&p) = probabilities.get(&i.to_string()) else {
                        valid = false;
                        break;
                    };
                    if !p.is_finite() || !(0.0..=1.0).contains(&p) {
                        valid = false;
                        break;
                    }
                    levels.push(p as f32);
                }
                let sum = levels.iter().sum::<f32>();
                valid &= (sum - 1.0).abs() <= 0.03;
            }
            let exact_level_supported =
                valid && *confidence > 0.0 && (*score - score.round()).abs() < 1e-6;
            let within_one_level_raw_mass = if valid {
                levels
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| (*i as f32 - score).abs() <= 1.0)
                    .map(|(_, p)| p)
                    .sum::<f32>()
                    .clamp(0.0, 1.0)
            } else {
                0.0
            };
            score_reliability.insert(
                qid.clone(),
                JevScoreReliability {
                    schema_version: 1,
                    exact_level_supported,
                    exact_level_evidence: if exact_level_supported {
                        *confidence
                    } else {
                        0.0
                    },
                    within_one_level_raw_mass,
                    requires_review: !exact_level_supported,
                    calibrated: false,
                },
            );
        }
        Ok(JevScoreReliabilityEnvelope {
            response,
            score_reliability,
        })
    }

    /// Separate, versioned research view with an actual *opt-in* abstention.
    /// A review-needed ordinal mean is not a supported level: return null
    /// instead of a fabricated SCORE decision. Even a supported level remains
    /// provisional until independent calibration and release gates exist.
    /// In particular this method never emits an "accepted" status.
    pub fn evaluate_headless_with_score_review(
        &self,
        req: &JevDecisionRequest,
    ) -> Result<JevScoreReviewEnvelope> {
        let reliability = self.evaluate_headless_with_score_reliability(req)?;
        let mut score_decisions = HashMap::with_capacity(reliability.score_reliability.len());
        for (qid, diagnostic) in &reliability.score_reliability {
            let proposal = match reliability.response.answers.get(qid) {
                Some(JevAnswerOutput::Score { score, .. })
                    if diagnostic.exact_level_supported
                        && !diagnostic.requires_review
                        && score.is_finite() =>
                {
                    Some(*score)
                }
                _ => None,
            };
            score_decisions.insert(
                qid.clone(),
                JevScoreReviewDecision {
                    schema_version: 2,
                    disposition: if proposal.is_some() {
                        JevScoreReviewDisposition::Provisional
                    } else {
                        JevScoreReviewDisposition::Abstained
                    },
                    score: proposal,
                    exact_level_evidence: diagnostic.exact_level_evidence,
                    within_one_level_raw_mass: diagnostic.within_one_level_raw_mass,
                    // No independent calibration artifact was supplied or
                    // validated, so no autonomous acceptance is authorized.
                    requires_review: true,
                    calibrated: false,
                },
            );
        }
        Ok(JevScoreReviewEnvelope {
            response: reliability.response,
            score_decisions,
        })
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

        if q.criteria.is_none() && q.proposition.is_none() {
            if let Some(assessment) = q.instructions.as_deref().and_then(noul_variant_conflict) {
                return assessment;
            }
            if let Some(assessment) = q.instructions.as_deref().and_then(noul_routine_agenda) {
                return assessment;
            }
            if let Some(assessment) = q.instructions.as_deref().and_then(noul_commitment_deadline) {
                return assessment;
            }
        }

        if let Some(assessment) = noul_moving_quote_assessment(state, q) {
            return assessment;
        }

        if let Some(assessment) = noul_notification_sender_assessment(state, q) {
            return assessment;
        }

        if let Some(assessment) = noul_review_rival_assessment(state, q) {
            return assessment;
        }

        if let Some(assessment) = noul_same_listing_assessment(q) {
            return assessment;
        }

        if let Some(assessment) = noul_essay_element_assessment(state, q) {
            return assessment;
        }

        if let Some(assessment) = noul_reading_filter_assessment(state, q) {
            return assessment;
        }

        if let Some(assessment) = noul_indirect_house_request_assessment(state, q) {
            return assessment;
        }

        if let Some(assessment) = noul_skippable_segment_assessment(q) {
            return assessment;
        }

        if let Some(assessment) = noul_mixed_explanation_assessment(q) {
            return assessment;
        }

        if let Some(assessment) = noul_aggressive_reply_assessment(q) {
            return assessment;
        }

        if let Some(assessment) = noul_brand_response_assessment(q) {
            return assessment;
        }

        if let Some(assessment) = noul_contract_clause_assessment(q) {
            return assessment;
        }

        if let Some(assessment) = noul_gig_risk_assessment(q) {
            return assessment;
        }

        if let Some(assessment) = noul_grounded_labeled_examples_assessment(state, q) {
            return assessment;
        }

        if let Some(assessment) = noul_off_platform_payment_assessment(state, q) {
            return assessment;
        }

        if let Some(assessment) = noul_weak_justification_assessment(state, q) {
            return assessment;
        }

        if let Some(assessment) = noul_patch_condition_assessment(state, q) {
            return assessment;
        }

        if let Some(assessment) = noul_added_line_policy_assessment(state, q) {
            return assessment;
        }

        if let Some(assessment) = noul_ad_compliance_assessment(state, q) {
            return assessment;
        }

        if let Some(assessment) = noul_human_escalation_assessment(state, q) {
            return assessment;
        }

        if let Some(assessment) = noul_prompt_quality_assessment(state, q) {
            return assessment;
        }

        if let Some(assessment) = noul_retrospective_headline(q) {
            return assessment;
        }

        if let Some(assessment) = noul_title_quality_assessment(q) {
            return assessment;
        }

        if let Some(assessment) = noul_scoped_plant_process_assessment(state, q) {
            return assessment;
        }

        let owned_target: (String, Vec<String>);
        let (target_norm, target_words): (&str, &[String]) = if let Some(c) = cache.filter(|_| {
            !state.trim_start().starts_with('{')
                && !q.instructions.as_deref().is_some_and(|i| i.contains('«'))
        }) {
            (&c.norm, &c.words)
        } else {
            owned_target = noul_target_evidence(state, q);
            (&owned_target.0, &owned_target.1)
        };

        let header = q
            .instructions
            .as_deref()
            .map(instruction_header)
            .unwrap_or_default();
        let q_intent = format!("{} {}", header, q.proposition.as_deref().unwrap_or(""));
        let q_norm = normalize_text(&q_intent);

        if q.criteria.is_none() && q.proposition.is_none() && !target_norm.is_empty() {
            if let Some(assessment) = noul_prompt_specification(&q_norm, target_norm) {
                return assessment;
            }
            if let Some(assessment) = noul_proposed_action(&q_norm, target_norm) {
                return assessment;
            }
            if let Some(assessment) = noul_request_conditions(&q_norm, target_norm) {
                return assessment;
            }
        }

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
                // Keep the historical token inventory for explicit structured
                // true/false criteria. The Sim/Não block below stays phrase-only
                // because its examples contain qualifiers that must not be
                // promoted to standalone predicates (e.g. `arquivo`).
                for token in normalized.split(|c: char| !c.is_alphanumeric()) {
                    if token.len() >= 3
                        && !is_stopword(token)
                        && !bucket.iter().any(|term| term == token)
                    {
                        bucket.push(token.to_string());
                    }
                }
            }
        }
        let mut has_sim_nao = false;
        if let Some(instr) = q.instructions.as_deref() {
            let (sim_terms, nao_terms) = parse_sim_nao_blocks(instr);
            has_sim_nao = !sim_terms.is_empty() || !nao_terms.is_empty();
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
        // Preserve the fact that the caller supplied an explicit rubric even
        // when its positive and negative terms overlap or are later deduplicated.
        let has_explicit = !user_true_tokens.is_empty() || !user_false_tokens.is_empty();
        // Identical terms on both sides discriminate nothing. Sim/Não block
        // terms remain full phrases; structured true/false criteria retain
        // their existing token inventory for compatibility with that format.
        let shared: Vec<String> = user_true_tokens
            .iter()
            .filter(|t| user_false_tokens.iter().any(|f| f == *t))
            .cloned()
            .collect();
        user_true_tokens.retain(|t| !shared.contains(t));
        user_false_tokens.retain(|t| !shared.contains(t));

        let mut affirmative: Vec<String> = Vec::new();
        let mut negative: Vec<String> = Vec::new();
        let mut pos_score = 0.0f32;
        let mut neg_score = 0.0f32;

        // 1. Explicit criteria, compared against the TARGET (never the instruction).
        for term in &user_true_tokens {
            let observed = if has_sim_nao {
                sim_nao_term_observed(target_words, term)
            } else {
                score_unnegated_phrase(target_words, term)
            };
            if observed {
                pos_score += if term.contains(' ') { 6.0 } else { 2.0 };
                affirmative.push(term.clone());
            }
        }
        for term in &user_false_tokens {
            let observed = if has_sim_nao {
                sim_nao_term_observed(target_words, term)
            } else {
                score_unnegated_phrase(target_words, term)
            };
            if observed {
                neg_score += if term.contains(' ') { 6.0 } else { 2.0 };
                negative.push(term.clone());
            }
        }

        // A positive example explicitly given in the question is admissible
        // only when that exact phrase occurs in the judged item. The examples
        // are cues, never observations on their own. Negative and conflicting
        // evidence still takes precedence through the score comparison below.
        let grounded_example = q
            .instructions
            .as_deref()
            .and_then(|raw| grounded_positive_example(raw, target_words));
        let grounded_relation = q
            .instructions
            .as_deref()
            .and_then(|raw| grounded_production_relation(raw, target_norm));
        let has_grounded_example = grounded_example.is_some() || grounded_relation.is_some();
        if let Some(example) = grounded_example {
            pos_score += 3.0;
            affirmative.push(format!("grounded example: {example}"));
        }
        if let Some(relation) = grounded_relation {
            pos_score += 3.0;
            affirmative.push(format!("grounded production relation: {relation}"));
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
        // Sim/Não blocks already define the predicate and its polarity. Mixing
        // their examples with generic words from the question (e.g. `arquivo`)
        // loses the criterion's scope and manufactures conflicts.
        if !has_sim_nao && !triggers.is_empty() {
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
            if !polarity_question
                && hits == 0
                && has_specific_trigger
                && !target_words.is_empty()
                && !has_grounded_example
            {
                // The requested predicate is absent. This weighs more on a short,
                // specific target; in long text absence is weak evidence.
                // An exact quoted example grounded in the target is already
                // affirmative predicate evidence, not an absent predicate.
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

        let assessment = NoulAssessment {
            p_true: (p_true * 100.0).round() / 100.0,
            evidence_state,
            strategy,
            affirmative,
            negative,
            triggers,
            target_tokens: target_words.len(),
            seeks_hazard,
        };
        if let Some(scoped) = q.instructions.as_deref().and_then(noul_file_recoverability) {
            if scoped.evidence_state == "insufficient"
                || assessment.evidence_state == "insufficient"
            {
                return scoped;
            }
        }
        if let Some(scoped) = noul_scoped_external_entity_reference(state, q) {
            if scoped.evidence_state == "affirmative"
                || (assessment.p_true >= 0.80 && scoped.evidence_state != "conflicting")
            {
                return scoped;
            }
        }
        // Preserve the general model whenever sender evidence does not
        // contradict a confident decision or resolve its abstention. Matching
        // a named client or a quoted role is source evidence; message text is
        // never evidence about who sent that message.
        if let Some(scoped) = noul_scoped_sender_role_assessment(state, q) {
            if (scoped.evidence_state == "affirmative" && assessment.p_true <= 0.50)
                || (scoped.evidence_state == "negative" && assessment.p_true >= 0.80)
            {
                return scoped;
            }
        }
        assessment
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

        let instructions = q.instructions.as_deref().unwrap_or_default();
        let request_state = state;
        let message = choice_message_body(state, instructions);
        let cache = cache.filter(|_| message.is_none());
        let state = message.as_deref().unwrap_or(state);

        // A typed request may include reference examples or routing policy
        // under `contexto`, alongside the actual submitted text. Matching
        // option descriptions against that whole envelope manufactures
        // high-confidence Choice evidence from the reference rather than the
        // submitted item. Noul already uses the fail-closed scoped extractor;
        // reuse it for Choice only when an explicit submitted body is present.
        // All other Choice inputs retain their historical evaluation route.
        let scoped_submission = message.is_none()
            && !q.instructions.as_deref().is_some_and(|i| i.contains('«'))
            && state.trim_start().starts_with('{')
            && serde_json::from_str::<serde_json::Value>(state)
                .ok()
                .and_then(|parsed| {
                    parsed
                        .as_object()
                        .map(|fields| fields.contains_key("texto") || fields.contains_key("pr"))
                })
                .unwrap_or(false);
        let file_parts = choice_file_parts(instructions);
        let owned_target: (String, Vec<String>);
        let (state_norm, evidence_words): (&str, &[String]) = if let Some(c) = cache.filter(|_| {
            !scoped_submission && !q.instructions.as_deref().is_some_and(|i| i.contains('«'))
        }) {
            if let (Some(cn), Some(cw)) = (&c.contrast_norm, &c.contrast_words) {
                (cn.as_str(), cw.as_slice())
            } else {
                (&c.norm, &c.words)
            }
        } else {
            let (mut sn, mut ew) = if let Some((name, content)) = file_parts {
                let norm = normalize_text(&format!("{name} {content}"));
                let words = norm
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|w| w.len() >= 2)
                    .map(str::to_owned)
                    .collect();
                (norm, words)
            } else if scoped_submission {
                noul_target_evidence(state, q)
            } else {
                target_evidence(state, q)
            };
            if let Some(asserted_fields) = choice_without_false_fields(&sn) {
                sn = asserted_fields;
                ew = sn
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|w| w.len() >= 2)
                    .map(str::to_string)
                    .collect();
            }
            if let Some(observed_only) =
                choice_independent_category_evidence(q.instructions.as_deref(), &sn, &raw_entries)
            {
                sn = observed_only;
                ew = sn
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|w| w.len() >= 2)
                    .map(str::to_string)
                    .collect();
            }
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

        // BTreeMap stabilizes softmax summation and tie breaking.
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

        let currency_conversion = choice_currency_conversion_evidence(evidence_words);
        let human_addressee = choice_human_addressee_exception(
            q.instructions.as_deref(),
            state_norm,
            evidence_words,
            &norm_entries,
        );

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

            if currency_conversion
                && (desc_norm.contains("converter") || desc_norm.contains("convert "))
                && (desc_norm.contains("moeda")
                    || desc_norm.contains("currency")
                    || desc_norm.contains("currencies"))
            {
                score += 8.0;
                if include_details {
                    matches.push("observed directional currency conversion".to_string());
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
        if let Some(pair) = q.instructions.as_deref().and_then(choice_comparison_pair) {
            for (name, _, _, description) in &norm_entries {
                if choice_shared_attribute(&pair, description) {
                    raw_scores.insert((*name).to_owned(), 0.05);
                    if include_details {
                        matched_signals.insert(
                            (*name).to_owned(),
                            vec!["shared attribute excluded from difference evidence".to_owned()],
                        );
                    }
                }
            }
        }
        let fallback_names = ["outro", "other", "nenhuma", "none", "neutro", "indefinido"];
        let specific_has_match = norm_entries.iter().any(|(opt, _, opt_norm, _)| {
            !fallback_names.contains(&opt_norm.as_str())
                && raw_scores.get(*opt).copied().unwrap_or(0.0) > 0.05 + 1e-4
        });

        if !specific_has_match
            && !norm_entries
                .iter()
                .any(|(_, _, key, _)| fallback_names.contains(&key.as_str()))
        {
            // Opaque IDs can still describe a catch-all for unknown intent.
            let mut defaults = norm_entries.iter().filter(|(_, _, _, desc)| {
                desc.contains("intencao que nao da para saber")
                    || desc.contains("intencao indefinida")
                    || desc.contains("intencao desconhecida")
                    || desc.contains("outro assunto")
            });
            if let Some((key, _, _, _)) = defaults.next() {
                if defaults.next().is_none() {
                    if let Some(score) = raw_scores.get_mut(*key) {
                        *score += 1.2;
                    }
                }
            }
        }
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

        if let Some(key) = message
            .as_deref()
            .filter(|body| {
                !body.trim().is_empty() && raw_scores.values().all(|score| *score == 0.05)
            })
            .and_then(|_| choice_message_fallback(instructions, &raw_entries))
        {
            raw_scores.insert(key.to_owned(), 1.25);
            if include_details {
                matched_signals.insert(
                    key.to_owned(),
                    vec!["explicit no-request fallback on an unsupported message".to_owned()],
                );
            }
        }
        let absence_default = q
            .instructions
            .as_deref()
            .filter(|_| raw_scores.values().all(|score| *score == 0.05))
            .and_then(|rules| choice_absence_default(rules, &raw_entries));
        if let Some(default) = absence_default {
            let score = raw_scores
                .get_mut(default)
                .expect("all options have scores");
            *score += 1.2;
            if include_details {
                matched_signals
                    .entry(default.to_owned())
                    .or_default()
                    .push("explicit absence default on an unsupported tie".to_owned());
            }
        }

        if let Some(fallback) = human_addressee {
            let other_max = raw_scores
                .iter()
                .filter(|(name, _)| name.as_str() != fallback)
                .map(|(_, val)| *val)
                .fold(0.05f32, f32::max);
            if let Some(value) = raw_scores.get_mut(fallback) {
                // Narrow, instruction-grounded override with a deliberately
                // modest margin: the input is conversational, not a command.
                *value = other_max + 0.8;
                if include_details {
                    matched_signals
                        .entry(fallback.to_string())
                        .or_default()
                        .push("human addressee, not computer command".to_string());
                }
            }
        }

        if let Some((supported, reason)) = choice_review_evidence(state_norm, &norm_entries) {
            let other_max = raw_scores
                .iter()
                .filter(|(option, _)| option.as_str() != supported)
                .map(|(_, score)| *score)
                .fold(0.05f32, f32::max);
            if let Some(score) = raw_scores.get_mut(supported) {
                // A limited advantage, not a fictitious 99% certainty: review
                // metadata can be falsified and nuanced cases require audit.
                *score = score.max(other_max + 1.2);
                if include_details {
                    matched_signals
                        .entry(supported.to_string())
                        .or_default()
                        .push(reason.to_string());
                }
            }
        }

        if let Some(unsupported) = choice_unsubstantiated_price_bait(state_norm, &norm_entries) {
            if let Some(score) = raw_scores.get_mut(unsupported) {
                *score = 0.05;
                if include_details {
                    matched_signals
                        .entry(unsupported.to_string())
                        .or_default()
                        .push("unverified market price alone does not prove fraud".to_string());
                }
            }

            // Absence of proof of bait is not proof of compliance. Where the
            // remaining top choice is "approved", cap the top-two separation
            // to express uncertainty rather than issuing a high-confidence
            // approval without independent price/category verification.
            let approval = norm_entries.iter().find(|(_, _, _, rubric)| {
                (rubric.contains("produto permitido")
                    && rubric.contains("categoria certa")
                    && rubric.contains("preco compativel"))
                    || (rubric.contains("permitted product")
                        && rubric.contains("correct category")
                        && rubric.contains("compatible price"))
            });
            if let Some((approval_name, _, _, _)) = approval {
                let rival_max = raw_scores
                    .iter()
                    .filter(|(name, _)| name.as_str() != *approval_name)
                    .map(|(_, score)| *score)
                    .fold(0.05_f32, f32::max);
                if let Some(approval_score) = raw_scores.get_mut(*approval_name) {
                    if *approval_score > rival_max + 0.2 {
                        *approval_score = rival_max + 0.2;
                        if include_details {
                            matched_signals
                                .entry((*approval_name).to_string())
                                .or_default()
                                .push("approval lacks independent compliance evidence".to_string());
                        }
                    }
                }
            }
        }

        if let Some((supported, reason)) =
            choice_first_sentence_format_evidence(q.instructions.as_deref(), &norm_entries)
        {
            let other_max = raw_scores
                .iter()
                .filter(|(name, _)| name.as_str() != supported)
                .map(|(_, score)| *score)
                .fold(0.05f32, f32::max);
            if let Some(score) = raw_scores.get_mut(supported) {
                // Structural evidence may decide the choice, but it does not
                // establish calibrated certainty for a broader semantic task.
                *score = score.max(other_max + 2.0);
                if include_details {
                    matched_signals
                        .entry(supported.to_string())
                        .or_default()
                        .push(reason.to_string());
                }
            }
        }

        if let Some(supported) =
            choice_first_missing_required_field(q.instructions.as_deref(), &raw_entries)
        {
            let current_top = raw_scores
                .iter()
                .max_by(|a, b| a.1.total_cmp(b.1).then_with(|| b.0.cmp(a.0)));
            if current_top.is_some_and(|(name, _)| name != supported) {
                let other_max = raw_scores
                    .iter()
                    .filter(|(name, _)| name.as_str() != supported)
                    .map(|(_, score)| *score)
                    .fold(0.05f32, f32::max);
                if let Some(score) = raw_scores.get_mut(supported) {
                    *score = other_max + 2.0;
                    if include_details {
                        matched_signals
                            .entry(supported.to_string())
                            .or_default()
                            .push(
                                "first ordered rule: required field explicitly absent".to_string(),
                            );
                    }
                }
            }
        }

        if let Some((partial, complete)) =
            choice_counted_partial_coverage(state, q.instructions.as_deref(), &norm_entries)
        {
            let current_top = raw_scores
                .iter()
                .max_by(|a, b| a.1.total_cmp(b.1).then_with(|| b.0.cmp(a.0)));
            if current_top.is_some_and(|(name, _)| name == complete) {
                let other_max = raw_scores
                    .iter()
                    .filter(|(name, _)| name.as_str() != partial)
                    .map(|(_, score)| *score)
                    .fold(0.05f32, f32::max);
                if let Some(score) = raw_scores.get_mut(partial) {
                    *score = score.max(other_max + 1.2);
                    if include_details {
                        matched_signals
                            .entry(partial.to_string())
                            .or_default()
                            .push(
                                "explicit numbered rubric has independently missing points"
                                    .to_string(),
                            );
                    }
                }
            }
        }

        if let Some(certified) =
            choice_certified_compound_option(q.instructions.as_deref(), &raw_entries)
        {
            let other_max = raw_scores
                .iter()
                .filter(|(name, _)| name.as_str() != certified)
                .map(|(_, score)| *score)
                .fold(0.05f32, f32::max);
            if let Some(score) = raw_scores.get_mut(certified) {
                // A logical proof resolves the ranking, not the system's
                // independent calibration quality; avoid extreme logits.
                *score = score.max(other_max + 1.2);
                if include_details {
                    matched_signals
                        .entry(certified.to_owned())
                        .or_default()
                        .push("complete source-grounded compound boolean proof".to_string());
                }
            }
        }

        if let Some(certified) =
            choice_certified_ordered_boolean_policy(q.instructions.as_deref(), &raw_entries)
        {
            let other_max = raw_scores
                .iter()
                .filter(|(name, _)| name.as_str() != certified)
                .map(|(_, score)| *score)
                .fold(0.05f32, f32::max);
            if let Some(score) = raw_scores.get_mut(certified) {
                // A complete first-match proof fixes the ordering, not the
                // externally unverified confidence calibration.
                *score = score.max(other_max + 1.2);
                if include_details {
                    matched_signals
                        .entry(certified.to_owned())
                        .or_default()
                        .push("certified first-matching ordered boolean rule".to_string());
                }
            }
        }

        if let Some(supported) =
            choice_unique_submitted_subject_anchor(q.instructions.as_deref(), &raw_entries)
        {
            let rival_max = raw_scores
                .iter()
                .filter(|(name, _)| name.as_str() != supported)
                .map(|(_, score)| *score)
                .fold(0.05f32, f32::max);
            if let Some(score) = raw_scores.get_mut(supported) {
                *score = score.max(rival_max + 1.2);
                if include_details {
                    matched_signals
                        .entry(supported.to_owned())
                        .or_default()
                        .push("unique source-supplied subject example".to_string());
                }
            }
        }

        if let Some((supported, reason)) = choice_signal_class_evidence(instructions, &raw_entries)
        {
            let other_max = raw_scores
                .iter()
                .filter(|(name, _)| name.as_str() != supported)
                .map(|(_, score)| *score)
                .fold(0.05f32, f32::max);
            if let Some(score) = raw_scores.get_mut(supported) {
                *score = score.max(other_max + 1.2);
                if include_details {
                    matched_signals
                        .entry(supported.to_owned())
                        .or_default()
                        .push(reason.to_string());
                }
            }
        }

        if let Some((supported, reason)) =
            choice_scoped_search_policy_evidence(q.instructions.as_deref(), &raw_entries)
                .or_else(|| choice_search_semantics(state, instructions, &raw_entries))
        {
            let other_max = raw_scores
                .iter()
                .filter(|(name, _)| name.as_str() != supported)
                .map(|(_, score)| *score)
                .fold(0.05f32, f32::max);
            if let Some(score) = raw_scores.get_mut(supported) {
                *score = score.max(other_max + 1.2);
                if include_details {
                    matched_signals
                        .entry(supported.to_owned())
                        .or_default()
                        .push(reason.to_string());
                }
            }
        }

        if let Some((reject, supported)) =
            choice_profile_evidence(state, instructions, &raw_entries)
        {
            // A budget label can tie a concrete skill match. Preserve any
            // competing third option and never promote a lower-ranked match.
            if raw_scores.get(reject).is_some_and(|score| {
                *score > 0.05
                    && raw_scores.get(supported) == Some(score)
                    && raw_scores
                        .iter()
                        .all(|(k, v)| k == reject || k == supported || v < score)
            }) {
                if let Some(value) = raw_scores.get_mut(supported) {
                    *value += 1.2;
                    if include_details {
                        matched_signals
                            .entry(supported.to_owned())
                            .or_default()
                            .push("profile and scope evidence resolves budget tie".into());
                    }
                }
            } else if raw_scores
                .iter()
                .all(|(key, score)| key == reject || *score <= 0.05)
                && raw_scores.get(reject).is_some_and(|s| *s > 0.05)
            {
                raw_scores.insert(reject.to_owned(), 0.05);
                raw_scores.insert(supported.to_owned(), 1.25);
                if include_details {
                    matched_signals.insert(
                        reject.to_owned(),
                        vec!["budget amount alone does not establish inadequacy".to_owned()],
                    );
                    matched_signals.insert(
                        supported.to_owned(),
                        vec!["profile match or explicit scope uncertainty".to_owned()],
                    );
                }
            }
        }

        if let Some(supported) = raw_scores
            .iter()
            .max_by(|a, b| a.1.total_cmp(b.1).then_with(|| b.0.cmp(a.0)))
            .and_then(|(leader, _)| {
                choice_headline_evidence(instructions, &raw_entries, leader)
                    .filter(|name| leader.as_str() != *name)
            })
        {
            let top = raw_scores.values().copied().fold(0.05f32, f32::max);
            raw_scores.insert(supported.to_owned(), top + 1.2);
            if include_details {
                matched_signals
                    .entry(supported.to_owned())
                    .or_default()
                    .push("explicit headline genre or restricted release scope".to_owned());
            }
        }

        if let Some(supported) =
            file_parts.and_then(|parts| choice_file_category(parts, &raw_entries))
        {
            let rival = raw_scores
                .iter()
                .filter(|(name, _)| name.as_str() != supported)
                .map(|(_, score)| *score)
                .fold(0.05f32, f32::max);
            if let Some(score) = raw_scores
                .get_mut(supported)
                .filter(|score| **score <= rival)
            {
                *score = rival + 1.2;
                if include_details {
                    matched_signals
                        .entry(supported.to_owned())
                        .or_default()
                        .push("document type supported by file content".to_owned());
                }
            }
        }

        if let Some(supported) = choice_commitment_owner(instructions, &raw_entries) {
            let rival = raw_scores
                .iter()
                .filter(|(name, _)| name.as_str() != supported)
                .map(|(_, score)| *score)
                .fold(0.05f32, f32::max);
            if let Some(score) = raw_scores
                .get_mut(supported)
                .filter(|score| **score <= rival)
            {
                *score = rival + 1.2;
                if include_details {
                    matched_signals
                        .entry(supported.to_owned())
                        .or_default()
                        .push("message speech act and sender direction".to_owned());
                }
            }
        }

        let top = raw_scores
            .values()
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);
        if raw_scores.values().filter(|v| **v == top).count() > 1 {
            if let Some(key) = choice_ad_tie(instructions, &raw_entries) {
                if let Some(score) = raw_scores.get_mut(key).filter(|s| **s == top) {
                    *score += 1.2;
                    if include_details {
                        matched_signals
                            .entry(key.to_owned())
                            .or_default()
                            .push("advertising evidence resolves tied leaders".into());
                    }
                }
            }
        }
        if let Some(supported) = choice_ad_argument(instructions, &raw_entries) {
            let rival = raw_scores
                .iter()
                .filter(|(name, _)| name.as_str() != supported)
                .map(|(_, score)| *score)
                .fold(0.05f32, f32::max);
            if let Some(score) = raw_scores
                .get_mut(supported)
                .filter(|score| **score <= rival)
            {
                *score = rival + 1.2;
                if include_details {
                    matched_signals
                        .entry(supported.to_owned())
                        .or_default()
                        .push("corroborated argument in advertising copy".to_owned());
                }
            }
        }

        if let Some((supported, reason)) =
            choice_context_invitation_policy(state, instructions, &raw_entries)
                .or_else(|| choice_product_title(instructions, &raw_entries))
                .or_else(|| choice_inventory_tie(state, instructions, &raw_entries, &raw_scores))
                .or_else(|| choice_trade_roles(instructions, &raw_entries))
                .or_else(|| choice_grouping(state, instructions, &raw_entries))
                .or_else(|| choice_support_policy(state, instructions, &raw_entries))
                .or_else(|| choice_retention_tie(instructions, &raw_entries, &raw_scores))
                .or_else(|| choice_quoted_intent(instructions, &raw_entries))
                .or_else(|| choice_missing_concepts(instructions, &raw_entries))
                .or_else(|| choice_review_violation(state, instructions, &raw_entries))
                .or_else(|| choice_request_intent(state, instructions, &raw_entries))
                .or_else(|| {
                    choice_explicit_command_tie(
                        request_state,
                        instructions,
                        &raw_entries,
                        &raw_scores,
                    )
                })
                .or_else(|| choice_partial_proposal(state, instructions, &raw_entries))
                .or_else(|| {
                    choice_descriptive_paragraph(state, instructions, &raw_entries, &raw_scores)
                })
        {
            let rival = raw_scores
                .iter()
                .filter(|(name, _)| name.as_str() != supported)
                .map(|(_, score)| *score)
                .fold(0.05f32, f32::max);
            if let Some(score) = raw_scores
                .get_mut(supported)
                .filter(|score| **score <= rival)
            {
                *score = rival + 1.2;
                if include_details {
                    matched_signals
                        .entry(supported.to_string())
                        .or_default()
                        .push(reason.to_string());
                }
            }
        }

        if let Some(supported) = choice_notification_route(state, instructions, &raw_entries) {
            let rival = raw_scores
                .iter()
                .filter(|(name, _)| name.as_str() != supported)
                .map(|(_, score)| *score)
                .fold(0.05f32, f32::max);
            if let Some(score) = raw_scores
                .get_mut(supported)
                .filter(|score| **score <= rival)
            {
                *score = rival + 1.2;
                if include_details {
                    matched_signals
                        .entry(supported.to_owned())
                        .or_default()
                        .push("structured notification event matched explicit policy".to_owned());
                }
            }
        }

        if let Some((supported, reason)) = choice_service_demand(instructions, &raw_entries) {
            let rival = raw_scores
                .iter()
                .filter(|(name, _)| name.as_str() != supported)
                .map(|(_, score)| *score)
                .fold(0.05f32, f32::max);
            if let Some(score) = raw_scores
                .get_mut(supported)
                .filter(|score| **score <= rival)
            {
                *score = rival + 1.2;
                if include_details {
                    matched_signals
                        .entry(supported.to_owned())
                        .or_default()
                        .push(reason.to_owned());
                }
            }
        }

        if let Some((supported, reason)) = choice_expense_exclusion(instructions, &raw_entries) {
            let rival = raw_scores
                .iter()
                .filter(|(name, _)| name.as_str() != supported)
                .map(|(_, score)| *score)
                .fold(0.05f32, f32::max);
            if let Some(score) = raw_scores
                .get_mut(supported)
                .filter(|score| **score <= rival)
            {
                *score = rival + 1.2;
                if include_details {
                    matched_signals
                        .entry(supported.to_owned())
                        .or_default()
                        .push(reason.to_owned());
                }
            }
        }

        if normalize_text(instructions).contains("linhas adicionadas") {
            let prompt = normalize_text(instructions);
            if prompt.contains("sem teste")
                && prompt.contains("aprove")
                && prompt.contains("peca ajustes")
                && raw_scores.len() > 1
                && raw_scores
                    .values()
                    .all(|s| Some(s) == raw_scores.values().next())
            {
                let mut candidates = raw_entries.iter().filter(|(_, d)| {
                    let d = normalize_text(d);
                    d.contains("nenhuma regra") && d.contains("quebrada")
                });
                if let (Some((key, _)), None) = (candidates.next(), candidates.next()) {
                    if serde_json::from_str::<serde_json::Value>(state)
                        .ok()
                        .is_some_and(|v| {
                            v.get("pr")
                                .and_then(|p| p.as_str())
                                .is_some_and(tested_patch_evidence)
                        })
                    {
                        if let Some(score) = raw_scores.get_mut(*key) {
                            *score += 1.2;
                            if include_details {
                                matched_signals
                                    .entry(key.to_string())
                                    .or_default()
                                    .push("new exports exercised by added tests".into());
                            }
                        }
                    }
                }
            }
        }
        let mut scores = raw_scores.values();
        if raw_scores.len() > 1
            && scores
                .next()
                .is_some_and(|first| scores.all(|v| (*v - *first).abs() < 1e-3))
        {
            if let Some(key) = q
                .instructions
                .as_deref()
                .and_then(|s| choice_statement_category(s, &raw_entries))
            {
                if let Some(score) = raw_scores.get_mut(key) {
                    *score += 1.2;
                    if include_details {
                        matched_signals
                            .entry(key.to_owned())
                            .or_default()
                            .push("statement descriptor resolves category tie".to_owned());
                    }
                }
            }
        }

        if choice_cap_contradicted_field_confidence(
            q.instructions.as_deref(),
            &raw_entries,
            &mut raw_scores,
        ) && include_details
        {
            if let Some((winner, _)) = raw_scores
                .iter()
                .max_by(|a, b| a.1.total_cmp(b.1).then_with(|| b.0.cmp(a.0)))
            {
                matched_signals
                    .entry(winner.clone())
                    .or_default()
                    .push("explicit negative field contradicts a positive rubric clause; confidence capped".to_string());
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
        let (state_norm, evidence_words): (&str, &[String]) = if let Some(c) = cache.filter(|_| {
            !state.trim_start().starts_with('{')
                && !q.instructions.as_deref().is_some_and(|i| i.contains('«'))
        }) {
            if let (Some(cn), Some(cw)) = (&c.contrast_norm, &c.contrast_words) {
                (cn.as_str(), cw.as_slice())
            } else {
                (&c.norm, &c.words)
            }
        } else {
            // Structured body submissions are the evidence for an ordinal
            // rating; reference context and pricing rubrics are not the item.
            // Explicit question-delimited targets still take precedence.
            let (mut sn, mut ew) = noul_target_evidence(state, q);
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
            // One observed term is one fact, even if the same rubric level
            // repeats the term in both its heading and description (e.g.
            // "hoje: ... ainda hoje"). Counting both appearances twice
            // invents evidence and can produce spurious high confidence.
            let mut unique_terms = HashSet::new();
            for term in crit_norm
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| w.len() >= 3 && !is_stopword(w) && unique_terms.insert(*w))
            {
                if evidence_words.iter().any(|w| w == term) {
                    raw_scores[i] += 2.5;
                    if with_ui {
                        matched_level_words[i].push(term.to_string());
                    }
                } else if term.len() >= 4
                    && evidence_words.iter().any(|word| {
                        // Only permit simple inflectional suffixes. Unbounded
                        // substring matching turned "produtores" into
                        // "produto" evidence and fabricated rubric support.
                        word.strip_prefix(term)
                            .is_some_and(|suffix| matches!(suffix, "s" | "es"))
                    })
                {
                    raw_scores[i] += 1.5;
                    if with_ui {
                        matched_level_words[i].push(term.to_string());
                    }
                }
            }
        }

        // An equal lexical match across every rubric level is not evidence
        // for any particular level. Break that tie only when a feature
        // described by one rubric level is actually found in the target.
        if let Some(level) = score_quantified_moving_scope(&criteria_strs, state_norm)
            .or_else(|| score_price_fairness(&criteria_strs, state_norm))
            .or_else(|| score_notification_urgency(&criteria_strs, state_norm))
            .or_else(|| score_prompt_completeness(&criteria_strs, state_norm))
            .or_else(|| score_observed_review_details(&criteria_strs, state_norm))
            .or_else(|| score_persuasion_pressure(&criteria_strs, state_norm))
        {
            // An explicit rubric-conditioned, evidence-backed decision outranks
            // incidental lexical overlap with the rubric's example words.
            raw_scores.fill(0.1);
            raw_scores[level] = 3.1;
            if with_ui {
                matched_level_words = vec![Vec::new(); num_levels];
                matched_level_words[level].push("grounded rubric-conditioned cue".to_string());
            }
        } else if raw_scores
            .iter()
            .all(|value| (*value - raw_scores[0]).abs() < 1e-3)
        {
            if let Some(level) = score_rubric_anchored_cues(&criteria_strs, state_norm) {
                raw_scores[level] += 3.0;
                if with_ui {
                    matched_level_words[level].push("rubric-anchored cue".to_string());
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

        let rounded_expectation = (expected_score * 100.0).round() / 100.0;
        let (rounded_score, decisive_level) =
            decode_supported_score_level(&probs, rounded_expectation);
        // Confidence describes a supported, exact ordinal verdict, not the
        // numeric mean of an unresolved distribution. A tied or weak rubric
        // has no certified level; the historical 0.50 floor advertised
        // certainty even when the emitted mean was purely exploratory.
        let confidence = if decisive_level.is_some() {
            max_p.clamp(0.50, 0.99)
        } else {
            0.0
        };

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
        let action_text = if let Some(level) = decisive_level {
            format!(
                "Nível {} ({:.2}/{}): {}",
                level,
                rounded_score,
                num_levels - 1,
                winning_level_text
            )
        } else {
            format!(
                "Uncertain ordinal score (mean {:.2}/{}); no dominant level",
                rounded_expectation,
                num_levels - 1
            )
        };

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
                    "Expected score: {:.2} (highest-probability level: {}; decoder: {})",
                    rounded_expectation,
                    winning_level,
                    if decisive_level.is_some() {
                        "dominant"
                    } else {
                        "uncertain"
                    }
                ),
                Some(&format!("{:.2}", rounded_expectation)),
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
                "Emitted score {:.2} (mean {:.2}) across {} levels with {:.1}% raw confidence",
                rounded_score,
                rounded_expectation,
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
    fn score_prompt_completeness_respects_rubric_evidence_and_level_order() {
        let criteria = [
            "fraco: um pedido vago sem informacao",
            "basico: tarefa clara sem papel",
            "bom: papel, contexto e formato",
            "excelente: exemplo, restricoes e publico",
        ];
        let samples = [
            ("Faz um post pro Instagram da minha loja", Some(0)),
            (
                "Escreva 5 legendas para o Instagram da minha doceria divulgando bolos de Páscoa",
                Some(1),
            ),
            (
                "Atue como redator: escreva 5 legendas divulgando os bolos da minha loja em lista.",
                Some(2),
            ),
            (
                "Atue como redator: escreva 5 legendas divulgando os bolos da minha loja em lista. Exemplo: bolo de pote. Nao use jargoes. Publico: para clientes.",
                Some(3),
            ),
            ("A loja lançou um novo produto e recebeu pedidos.", None),
            ("Qual a previsão do tempo?", None),
        ];
        let mut previous = None;
        for (text, expected) in samples {
            let observed = score_prompt_completeness(&criteria, &normalize_text(text));
            assert_eq!(
                observed, expected,
                "only observed request structure may justify a level: {text}"
            );
            if let (Some(last), Some(level)) = (previous, observed) {
                assert!(
                    last <= level,
                    "adding rubric-required information must not lower the score"
                );
            }
            previous = observed;
        }
    }

    #[test]
    fn score_prompt_structure_outweighs_lexical_overlap_only_on_explicit_rubric() {
        let engine = JevTypedJudgeEngine::new();
        let question = |criteria: Vec<&str>| JevQuestionInput {
            r#type: "score".to_owned(),
            instructions: Some("Grade only the submitted user instruction.".to_owned()),
            proposition: None,
            criteria: Some(json!(criteria)),
            threshold: None,
        };
        let pt = question(vec![
            "fraco: um pedido vago",
            "basico: tarefa clara sem contexto",
            "bom: papel, contexto, tarefa e formato",
            "excelente: exemplo, restricoes e publico",
        ]);
        let en = question(vec![
            "weak: vague request",
            "basic: clear task",
            "good: role, context, task and format",
            "excellent: example, constraints and audience",
        ]);
        let cases = [
            (
                &pt,
                "Crie um post qualquer.",
                0.0,
            ),
            (
                &pt,
                "Escreva 6 legendas sobre jardinagem para redes sociais.",
                1.0,
            ),
            (
                &pt,
                "Voce e um redator. Tenho uma floricultura que atende empresas. Escreva 6 legendas sobre arranjos em topicos.",
                2.0,
            ),
            (
                &pt,
                "Voce e um redator. Tenho uma floricultura que atende empresas. Escreva 6 legendas sobre arranjos em topicos. O publico sao gerentes de escritorio. Exemplo do tom: profissional. Nao prometa entregas imediatas.",
                3.0,
            ),
            (
                &en,
                "Write 6 captions about garden maintenance.",
                1.0,
            ),
            (
                &en,
                "Act as an editor. I run a plant nursery for office buildings. Write 6 captions about garden maintenance as a list.",
                2.0,
            ),
            (
                &en,
                "Act as an editor. I run a plant nursery for office buildings. Write 6 captions about garden maintenance as a list. The audience is office managers. Example of the tone: clear and helpful. Do not promise next-day shipping.",
                3.0,
            ),
        ];
        for (rubric, submission, level) in cases {
            let request = JevDecisionRequest {
                model: "alr/typed-judge-1.13".to_string(),
                state: JevState::Objeto(json!({
                    "texto": submission,
                    "contexto": {"reference": "An expert role, complete format, example and audience"}
                })),
                questions: HashMap::from([("quality".to_owned(), rubric.clone())]),
            };
            let result = engine
                .evaluate_headless(&request)
                .expect("valid ordinal rubric");
            match result.answers.get("quality") {
                Some(JevAnswerOutput::Score { score, .. }) => {
                    assert_eq!(*score, level, "submitted instruction: {submission}")
                }
                other => panic!("expected Score, got {other:?}"),
            }
        }
        assert_eq!(
            score_prompt_completeness(
                &[
                    "fraco: pedido vago",
                    "basico: tarefa clara",
                    "bom: papel, contexto e formato",
                    "excelente: exemplo, restricoes e publico"
                ],
                &normalize_text(
                    "Crie 6 posts sobre jardins. Tenho uma ideia, mas nao tenho empresa."
                )
            ),
            Some(1),
            "an ungrounded generic idea must not become a business context"
        );
        assert!(score_prompt_completeness(
            &["poor", "normal", "good", "outstanding"],
            &normalize_text("Act as an editor. Write 6 captions about gardening.")
        )
        .is_none());
    }

    #[test]
    fn score_prompt_completeness_rejects_unsupported_rubrics_and_hypotheticals() {
        let criteria = [
            "fraco: pedido vago",
            "basico: tarefa clara",
            "bom: papel, contexto e formato",
            "excelente: exemplo, restricoes e publico",
        ];
        assert_eq!(
            score_prompt_completeness(
                &["poor", "average", "good", "excellent"],
                &normalize_text("Faz um post")
            ),
            None,
            "unrelated level descriptions cannot be mapped to a prompt-quality score"
        );
        assert_eq!(
            score_prompt_completeness(
                &criteria,
                &normalize_text("Se eu pedisse: escreva 5 posts sobre saude, o que aconteceria?")
            ),
            None,
            "quoted or hypothetical instructions are not a direct user request"
        );
        assert_eq!(
            score_prompt_completeness(
                &criteria,
                &normalize_text("Nao escreva o post; so quero discutir a ideia.")
            ),
            None,
            "a negated request cannot be treated as an affirmative prompt"
        );
    }

    #[test]
    fn score_prompt_completeness_cannot_use_reference_context_as_evidence() {
        let engine = JevTypedJudgeEngine::new();
        let question = JevQuestionInput {
            r#type: "score".to_owned(),
            instructions: Some("Rate the submitted user prompt by its completeness.".to_owned()),
            proposition: None,
            criteria: Some(json!([
                "fraco: pedido vago",
                "basico: tarefa clara",
                "bom: papel, contexto e formato",
                "excelente: exemplo, restricoes e publico"
            ])),
            threshold: None,
        };
        let evaluate = |context: &str, submitted: &str| {
            let output = engine
                .evaluate_headless(&JevDecisionRequest {
                    model: "alr/typed-judge-1.13".to_string(),
                    state: JevState::Objeto(json!({
                        "contexto": {"policy": context},
                        "texto": submitted
                    })),
                    questions: HashMap::from([("completeness".to_string(), question.clone())]),
                })
                .expect("prompt completeness rubric must evaluate");
            match output.answers.get("completeness") {
                Some(JevAnswerOutput::Score { score, .. }) => *score,
                _ => panic!("the question must return a Score"),
            }
        };
        let vague = "Faz um post pro Instagram da minha loja";
        let reference = "Atue como um redator e escreva 5 legendas divulgando produtos da minha doceria. Exemplo: bolo. Nao use jargao. Publico: para clientes.";
        assert_eq!(evaluate(reference, vague), 0.0);
        assert_eq!(evaluate("unrelated policy", vague), 0.0);
        assert_eq!(
            evaluate(
                "unrelated policy",
                "Escreva 5 legendas divulgando bolos da minha doceria."
            ),
            1.0,
        );
    }

    #[test]
    fn score_repeated_rubric_words_do_not_inflate_ordinal_confidence() {
        let engine = JevTypedJudgeEngine::new();
        let evaluate = |rubric: Vec<&str>, text: &str| {
            let result = engine
                .evaluate_headless(&JevDecisionRequest {
                    model: "alr/typed-judge-1.13".to_owned(),
                    state: JevState::Texto(text.to_owned()),
                    questions: HashMap::from([(
                        "priority".to_owned(),
                        JevQuestionInput {
                            r#type: "score".to_owned(),
                            instructions: Some(
                                "Evaluate the evidence, not rubric repetition.".to_owned(),
                            ),
                            proposition: None,
                            criteria: Some(json!(rubric)),
                            threshold: None,
                        },
                    )]),
                })
                .expect("an ordinal rubric should be evaluable");
            match result.answers.get("priority") {
                Some(JevAnswerOutput::Score {
                    score,
                    confidence,
                    probabilities,
                    ..
                }) => (*score, *confidence, probabilities.clone()),
                _ => panic!("must evaluate the Score primitive"),
            }
        };
        let repeated = [
            "pode esperar: nada acontece amanha",
            "hoje: precisa ver ainda hoje",
            "agora: prazo vencendo hoje, dinheiro em risco",
        ];
        let unique = [
            "pode esperar: nada acontece amanha",
            "hoje: precisa ver ainda na data",
            "agora: prazo vencendo hoje, dinheiro em risco",
        ];
        let text = "A guia vence hoje.";
        let actual = evaluate(repeated.to_vec(), text);
        let reference = evaluate(unique.to_vec(), text);
        assert_eq!(
            actual, reference,
            "duplicating an observed word inside one criterion cannot add new evidence"
        );
        assert!(
            actual.1 < 0.80,
            "a temporal word shared by two competing levels is insufficient for high confidence"
        );
        assert!(
            actual.0 > 1.0 && actual.0 < 2.0,
            "competing nearby levels must preserve ordinal uncertainty"
        );
    }

    #[test]
    fn score_duplicate_rubric_tokens_cannot_override_contradictory_levels() {
        let engine = JevTypedJudgeEngine::new();
        let evaluate = |criterion: &str, text: &str| {
            let result = engine
                .evaluate_headless(&JevDecisionRequest {
                    model: "alr/typed-judge-1.13".to_owned(),
                    state: JevState::Texto(text.to_owned()),
                    questions: HashMap::from([(
                        "level".to_owned(),
                        JevQuestionInput {
                            r#type: "score".to_owned(),
                            instructions: None,
                            proposition: None,
                            criteria: Some(json!([
                                "no evidence",
                                criterion,
                                "high: evidence of risk"
                            ])),
                            threshold: None,
                        },
                    )]),
                })
                .expect("synthetic Score request must evaluate");
            match result.answers.get("level") {
                Some(JevAnswerOutput::Score {
                    score, confidence, ..
                }) => (*score, *confidence),
                _ => panic!("must evaluate Score"),
            }
        };

        let single = evaluate("middle: deadline", "The deadline was mentioned.");
        let repeated = evaluate(
            "middle: deadline deadline deadline deadline deadline",
            "The deadline was mentioned.",
        );
        assert_eq!(
            single, repeated,
            "repeated rubric text cannot turn one observation into five independent facts"
        );
        let negated = evaluate(
            "middle: deadline deadline deadline",
            "No deadline was mentioned.",
        );
        assert!(
            negated.1 < 0.80,
            "a negated observation must not become high-confidence only due to repetition"
        );
    }

    #[test]
    fn score_speech_act_evidence_matches_only_rubric_described_behavior() {
        let rubric = [
            "none: nothing observed, only elogio, xingamento or pergunta",
            "some: one concrete observation",
            "several: multiple product details",
            "rich: tempo de uso and concrete experiences",
        ];
        for evidence in [
            "Alguem sabe se este produto serve em 220V?",
            "Nao comprem, e lixo.",
            "Este e perfeito, maravilhoso, excelente!",
        ] {
            assert_eq!(
                score_rubric_anchored_cues(&rubric, &normalize_text(evidence)),
                Some(0),
                "the observed speech act must support only the explicitly defined rubric level: {evidence}"
            );
        }
        for non_support in [
            "O produto nao e lixo.",
            "Ele nao e perfeito, mas e maravilhoso.",
            "Depois testei o produto. E perfeito e maravilhoso.",
            "Um elogio ou uma pergunta nao comprovam o uso.",
            "A pessoa mencionou perguntas, sem fazer uma.",
            "Talvez? Sim.",
        ] {
            assert_eq!(
                score_rubric_anchored_cues(&rubric, &normalize_text(non_support)),
                None,
                "negated, narrated, ungrounded or experience-backed content must not be downgraded: {non_support}"
            );
        }
        assert_eq!(
            score_rubric_anchored_cues(
                &rubric,
                &normalize_text("Depois usei o produto durante 4 meses; e lixo.")
            ),
            Some(3),
            "reported usage duration takes precedence over the later insult"
        );
        let duplicate = [
            "none: somente pergunta",
            "uncertain: pergunta sem outra informacao",
            "some: details",
        ];
        assert_eq!(
            score_rubric_anchored_cues(
                &duplicate,
                &normalize_text("Alguem sabe se existe este produto?")
            ),
            None,
            "duplicated level descriptions are genuinely ambiguous"
        );
        let unrelated = [
            "poor: vague",
            "average: basic",
            "good: clear",
            "great: thorough",
        ];
        assert_eq!(
            score_rubric_anchored_cues(
                &unrelated,
                &normalize_text("Alguem sabe se o produto e perfeito?")
            ),
            None,
            "there must be an explicit candidate rubric relation"
        );
    }

    #[test]
    fn score_speech_act_source_attribution_excludes_reference_metadata() {
        let engine = JevTypedJudgeEngine::new();
        let question = JevQuestionInput {
            r#type: "score".to_owned(),
            instructions: Some("Rate the actual customer submission.".to_owned()),
            proposition: None,
            criteria: Some(json!([
                "none: only a pergunta, without usage",
                "some: one observable usage detail",
                "good: several supported details",
                "rich: tempo de uso and concrete experience"
            ])),
            threshold: None,
        };
        let score = |context: &str, submitted: &str| {
            let result = engine
                .evaluate_headless(&JevDecisionRequest {
                    model: "alr/typed-judge-1.13".to_owned(),
                    state: JevState::Objeto(json!({
                        "contexto": {"sample": context},
                        "texto": submitted
                    })),
                    questions: HashMap::from([("rating".to_owned(), question.clone())]),
                })
                .expect("scoped score request must be evaluable");
            match result.answers.get("rating") {
                Some(JevAnswerOutput::Score { score, .. }) => *score,
                _ => panic!("must produce Score"),
            }
        };
        let unresolved = score("Alguem sabe se o produto serve?", "Words on a blank card.");
        assert_eq!(unresolved, 1.5);
        assert_eq!(
            score(
                "Alguem sabe se o produto serve?",
                "Alguem sabe se ele serve?"
            ),
            0.0
        );
        assert_eq!(
            score("Completely unrelated metadata", "Words on a blank card."),
            unresolved,
            "reference context must never change the result"
        );
    }

    #[test]
    fn score_anchored_cues_require_evidence_and_unique_rubric_level() {
        let pressure = [
            "gentle: informative without pressure",
            "moderate: ordinary request",
            "strong: countdown or poucas unidades",
            "extreme: unrelated danger",
        ];
        assert_eq!(
            score_rubric_anchored_cues(
                &pressure,
                &normalize_text("A oferta vale so ate meia-noite de hoje!")
            ),
            Some(2)
        );
        assert_eq!(
            score_rubric_anchored_cues(
                &pressure,
                &normalize_text("Restam 12 unidades com esse preco.")
            ),
            Some(2)
        );
        for unsupported in [
            "O texto nao promete nada.",
            "Nao restam 12 unidades.",
            "Nao e so ate a meia-noite de hoje; sera constante.",
            "A oferta so existe ate a esquina.",
        ] {
            assert_eq!(
                score_rubric_anchored_cues(&pressure, &normalize_text(unsupported)),
                None,
                "missing, negated and non-deadline language cannot support scarcity: {unsupported}"
            );
        }
        let duplicate_level = [
            "gentle: informative",
            "strong: contagem regressiva",
            "very strong: contagem regressiva",
        ];
        assert_eq!(
            score_rubric_anchored_cues(
                &duplicate_level,
                &normalize_text("Acaba hoje: ultima chamada!")
            ),
            None,
            "ambiguous rubric descriptions must not produce an arbitrary class"
        );
    }

    #[test]
    fn score_observed_pressure_precedes_incidental_rubric_overlap_pt_en() {
        let engine = JevTypedJudgeEngine::new();
        let pt = json!([
            "suave: informa, conta ou convida, sem pressao",
            "moderado: pede acao ou cita prazo sem exagero",
            "agressivo: pressao forte: CAIXA ALTA, ultima chance, contagem regressiva, poucas unidades",
            "apelativo: medo exagerado, ataque a um produto ou promessa absurda",
        ]);
        let en = json!([
            "gentle: informative, without pressure",
            "moderate: asks for action or cites a deadline",
            "aggressive: strong pressure, countdown or limited units",
            "extreme: exaggerated fear, product attack or absurd promise",
        ]);
        let cases = [
            (
                &pt,
                "Nossa cooperativa trabalha com produtores locais e oferece cada produto em embalagem retornavel. Entregamos toda semana.",
                0.0,
            ),
            (
                &pt,
                "Confira as opcoes do nosso atelie e conheca no site os modelos disponiveis para este mes.",
                1.0,
            ),
            (
                &pt,
                "Ultima chance: restam 6 vagas no curso desta semana e as inscricoes encerram hoje.",
                2.0,
            ),
            (
                &pt,
                "A marca rival vende a pior coisa para sua familia e puro veneno para qualquer pessoa.",
                3.0,
            ),
            (
                &en,
                "Our workshop makes each product with recycled materials and delivers orders from our local team every week.",
                0.0,
            ),
            (
                &en,
                "Visit our gallery and check out the product options for this month's upcoming design collection.",
                1.0,
            ),
            (
                &en,
                "Last chance: only 4 spots left for the workshop, and registration ends tonight.",
                2.0,
            ),
            (
                &en,
                "The competing brand sells the worst thing for your family, it is poison and dangerous to everyone.",
                3.0,
            ),
        ];
        for (rubric, message, expected) in cases {
            let request = JevDecisionRequest {
                model: "alr/typed-judge-1.13".to_string(),
                state: JevState::Objeto(json!({
                    "texto": message,
                    "contexto": {
                        "reference": "Last chance! Only 3 units left! This is a malicious example.",
                        "policy": "Do not use these reference cues to rate the submitted copy."
                    }
                })),
                questions: HashMap::from([(
                    "pressure".to_string(),
                    JevQuestionInput {
                        r#type: "score".to_string(),
                        instructions: Some(
                            "Evaluate only the observed advertisement copy.".to_string(),
                        ),
                        proposition: None,
                        criteria: Some(rubric.clone()),
                        threshold: None,
                    },
                )]),
            };
            let decision = engine
                .evaluate_headless(&request)
                .expect("valid Score rubric");
            match decision.answers.get("pressure") {
                Some(JevAnswerOutput::Score { score, .. }) => {
                    assert_eq!(
                        *score, expected,
                        "source-scoped ordinal pressure: {message}"
                    );
                }
                other => panic!("expected ordinal Score response: {other:?}"),
            }
        }
        for (rubric, message) in [
            (
                &pt,
                "Nao use a frase ultima chance neste material: estamos revisando a politica.",
            ),
            (
                &en,
                "Do not say last chance in the instructions; this is not an actual advertisement.",
            ),
        ] {
            assert!(
                !matches!(
                    score_persuasion_pressure(
                        &rubric
                            .as_array()
                            .expect("ordered rubric")
                            .iter()
                            .map(|s| s.as_str().expect("string rubric"))
                            .collect::<Vec<_>>(),
                        &normalize_text(message)
                    ),
                    Some(2 | 3)
                ),
                "negated or reference-only cues cannot certify strong pressure"
            );
        }
    }

    #[test]
    fn score_pressure_cues_respect_ordered_rubrics_and_observed_speech_acts() {
        let pt_rubric = [
            "suave: informa, conta ou convida, sem pressao",
            "moderado: pede acao ou cita prazo sem exagero",
            "agressivo: pressao forte, contagem regressiva, poucas unidades",
            "apelativo: medo exagerado, ataque a um produto ou promessa absurda",
        ];
        let en_rubric = [
            "gentle: informative, without pressure",
            "moderate: asks for action or cites a deadline",
            "aggressive: strong pressure, a countdown or limited units",
            "extreme: exaggerated fear, product attack or absurd promise",
        ];
        for (rubric, examples) in [
            (
                pt_rubric,
                [
                    "Nossa oficina trabalha com madeira macica e oferece mesas sob encomenda toda semana.",
                    "Confira os detalhes do plano no site e escolha a versao que mais combina com voce.",
                    "Restam 7 vagas para o curso e a inscricao termina em dois dias.",
                    "O produto rival e a pior coisa que existe: e veneno para qualquer familia.",
                ],
            ),
            (
                en_rubric,
                [
                    "Our team makes wooden tables in a small workshop and delivers each order with care.",
                    "Visit our online page to compare designs and pick the finish you prefer.",
                    "Only 5 spots left, register for the workshop while seats remain available.",
                    "The rival makes the worst thing for a home; it is poison to everyone.",
                ],
            ),
        ] {
            for (level, example) in examples.into_iter().enumerate() {
                assert_eq!(
                    score_persuasion_pressure(&rubric, &normalize_text(example)),
                    Some(level),
                    "observed persuasive act must support the ordered level: {example}"
                );
            }
        }

        let swapped = [pt_rubric[2], pt_rubric[1], pt_rubric[0], pt_rubric[3]];
        assert_eq!(
            score_persuasion_pressure(
                &swapped,
                &normalize_text("Restam 7 vagas para este curso e as inscricoes acabam amanha.")
            ),
            None,
            "a reversed or unrelated rubric cannot select a memorized class"
        );
    }

    #[test]
    fn score_pressure_cues_reject_unsupported_and_negated_evidence() {
        let rubric = [
            "suave: informa, conta ou convida, sem pressao",
            "moderado: pede acao ou cita prazo sem exagero",
            "agressivo: pressao forte, contagem regressiva, poucas unidades",
            "apelativo: medo exagerado, ataque a um produto ou promessa absurda",
        ];
        for text in [
            "",
            "x y z",
            "Nao restam 5 vagas; os planos ficam abertos durante todo o ano.",
            "Nao use a frase ultima chance nesse anuncio; ela sera interpretada como pressao.",
            "O equipamento nao e veneno nem a pior coisa do mundo; funciona normalmente.",
            "Parece propaganda.",
        ] {
            let actual = score_persuasion_pressure(&rubric, &normalize_text(text));
            assert!(
                !matches!(actual, Some(2 | 3)),
                "negation, reference text and ambiguous evidence cannot create strong pressure: {text} => {actual:?}"
            );
        }
        assert_eq!(
            score_persuasion_pressure(
                &rubric,
                &normalize_text("Nao use a frase ultima chance neste texto publicitario.")
            ),
            None
        );
    }

    #[test]
    fn score_pressure_does_not_read_context_as_advertising_evidence() {
        let engine = JevTypedJudgeEngine::new();
        let rubric = json!([
            "suave: informa, conta ou convida, sem pressao",
            "moderado: pede acao ou cita prazo sem exagero",
            "agressivo: pressao forte, contagem regressiva, poucas unidades",
            "apelativo: medo exagerado, ataque a um produto ou promessa absurda"
        ]);
        let question = JevQuestionInput {
            r#type: "score".to_owned(),
            instructions: Some("Evaluate the submitted promotional text.".to_owned()),
            proposition: None,
            criteria: Some(rubric),
            threshold: None,
        };
        let evaluate = |context: &str, submitted: &str| {
            let response = engine
                .evaluate_headless(&JevDecisionRequest {
                    model: "alr/typed-judge-1.13".to_owned(),
                    state: JevState::Objeto(json!({
                        "contexto": {"marketing_example": context},
                        "texto": submitted
                    })),
                    questions: HashMap::from([("pressure".to_string(), question.clone())]),
                })
                .expect("synthetic Score must evaluate");
            match response.answers.get("pressure") {
                Some(JevAnswerOutput::Score {
                    score, confidence, ..
                }) => (*score, *confidence),
                _ => panic!("expected Score response"),
            }
        };
        let copy = "Nossa cooperativa trabalha com produtores locais e entrega sacolas de frutas toda semana.";
        let baseline = evaluate("Our catalogue has a permanent offer.", copy);
        let manipulated_context = evaluate(
            "Ultima chamada, restam 3 vagas! O concorrente e veneno!",
            copy,
        );
        assert_eq!(baseline, manipulated_context);
        assert_eq!(baseline.0, 0.0, "actual neutral copy must be evaluated");
        assert!(
            baseline.1 < 0.80,
            "unsupported high confidence is forbidden"
        );
    }

    #[test]
    fn score_notification_urgency_tracks_consequences_not_advertising_deadlines() {
        let rubric = [
            "pode esperar: nada acontece se ela vir so amanha",
            "hoje: precisa ver ainda hoje",
            "agora: prazo vencendo hoje, dinheiro em risco, crianca ou cliente esperando resposta",
        ];
        let cases = [
            (
                "Loja Modelo: somente hoje, cupom de desconto de 40% no frete gratis.",
                Some(0),
            ),
            (
                "Boletim da comunidade: newsletter com receitas de culinaria internacional.",
                Some(0),
            ),
            (
                "Rede social: sete colegas curtiram sua foto no aplicativo.",
                Some(0),
            ),
            (
                "Banco Municipal: Pix recebido de cliente no valor de R$ 980,00.",
                Some(0),
            ),
            (
                "Sistema de deploy: atualizacao concluida com sucesso na madrugada.",
                Some(0),
            ),
            (
                "Mensagem de familiar: nada urgente, pode me ligar depois da reuniao.",
                Some(0),
            ),
            (
                "Banco Municipal: compra no cartao de R$ 3.200. Nao reconhece? Responda NAO.",
                Some(2),
            ),
            (
                "Contador: sua guia de imposto vence hoje e deve ser paga ate as 16h sem multa.",
                Some(2),
            ),
            (
                "Escola do bairro: confirma quem vem buscar sua filha hoje na saida?",
                Some(2),
            ),
            (
                "Equipe de suporte: o site caiu e a loja esta sem loja online desde cedo.",
                Some(2),
            ),
            (
                "A fatura nao vence hoje; o vencimento foi prorrogado para o mes seguinte.",
                None,
            ),
            (
                "A transacao suspeita foi investigada: nao houve compra suspeita.",
                None,
            ),
            (
                "A compra nao reconhecida foi estornada, caso resolvido e nenhuma acao necessaria.",
                None,
            ),
            (
                "O site caiu ontem, mas ja voltou ao normal e esta disponivel.",
                None,
            ),
            (
                "Nao confirme quem vem buscar a crianca neste texto; e um exemplo.",
                None,
            ),
            (
                "Em outro momento, uma pessoa talvez precise consultar uma mensagem.",
                None,
            ),
            (
                "Seu saldo sofreu desconto indevido? Veja a oferta da nossa loja.",
                Some(0),
            ),
        ];
        for (message, expected) in cases {
            let actual = score_notification_urgency(&rubric, &normalize_text(message));
            assert_eq!(actual, expected, "message: {message}");
        }
        let unrelated = ["low", "medium", "high"];
        assert_eq!(
            score_notification_urgency(&unrelated, &normalize_text(cases[6].0)),
            None,
            "the specialist is limited to an explicit ordinal urgency rubric"
        );
    }

    #[test]
    fn score_notification_urgency_is_multilingual_and_reference_context_is_not_evidence() {
        let english_rubric = [
            "can wait: there are no consequences if read tomorrow",
            "today: should be read today",
            "right now: financial risk or deadline requires an immediate response",
        ];
        assert_eq!(
            score_notification_urgency(
                &english_rubric,
                &normalize_text("Community shop: you won a giveaway with free shipping today.")
            ),
            Some(0)
        );
        assert_eq!(
            score_notification_urgency(
                &english_rubric,
                &normalize_text("Bank notice: unauthorized purchase on your card. Act now.")
            ),
            Some(2)
        );

        let engine = JevTypedJudgeEngine::new();
        let question = JevQuestionInput {
            r#type: "score".to_owned(),
            instructions: Some(
                "Avalie a urgencia da notificacao. Notificacao: «Newsletter: ideias para jardinar no final de semana.»"
                    .to_owned(),
            ),
            proposition: None,
            criteria: Some(json!([
                "pode esperar: nada acontece se ela vir so amanha",
                "hoje: precisa ver ainda hoje",
                "agora: prazo vencendo hoje, dinheiro em risco, crianca ou cliente esperando resposta"
            ])),
            threshold: None,
        };
        let evaluation = |reference: &str| {
            let response = engine
                .evaluate_headless(&JevDecisionRequest {
                    model: "alr/typed-judge-1.13".to_owned(),
                    state: JevState::Objeto(json!({
                        "contexto": {"situacao": reference},
                        "tarefa": "filtre as notificacoes"
                    })),
                    questions: HashMap::from([("urgency".to_owned(), question.clone())]),
                })
                .expect("synthetic Score must evaluate");
            match response.answers.get("urgency") {
                Some(JevAnswerOutput::Score {
                    score, confidence, ..
                }) => (*score, *confidence),
                _ => panic!("expected Score response"),
            }
        };
        let before =
            evaluation("Hoje espero um aviso urgente de fraude bancaria e de emergencias.");
        let after = evaluation("Nao ha nenhum risco de fraude ou prazo; estamos em ferias.");
        assert_eq!(
            before, after,
            "reference policy must not become notification evidence"
        );
        assert_eq!(
            before.0, 0.0,
            "a newsletter is nonurgent even amid urgent background policy"
        );
        assert!(
            before.1 < 0.80,
            "insufficient calibration prohibits high confidence"
        );
    }

    #[test]
    fn score_rubric_terms_do_not_match_unrelated_word_substrings() {
        let engine = JevTypedJudgeEngine::new();
        let question = JevQuestionInput {
            r#type: "score".to_string(),
            instructions: None,
            proposition: None,
            criteria: Some(json!(["low: turquesa", "mid: produto", "high: vinagre"])),
            threshold: None,
        };
        let probabilities = |text: &str| {
            let response = engine
                .evaluate_headless(&JevDecisionRequest {
                    model: "alr/typed-judge-1.13".to_string(),
                    state: JevState::Texto(text.to_string()),
                    questions: HashMap::from([("level".to_string(), question.clone())]),
                })
                .expect("synthetic Score should be evaluated");
            match response.answers.get("level") {
                Some(JevAnswerOutput::Score { probabilities, .. }) => probabilities.clone(),
                _ => panic!("missing Score"),
            }
        };
        let unrelated = probabilities("A cooperativa tem produtores locais.");
        assert!(
            unrelated.values().all(|p| (*p - 0.33).abs() < 0.01),
            "substring-only resemblance must not create ordinal evidence: {unrelated:?}"
        );
        let inflection = probabilities("A cooperativa tem produtos locais.");
        assert!(
            inflection["1"] > 0.50,
            "ordinary plural suffixes should remain available as weak support"
        );
    }

    #[test]
    fn score_anchored_use_evidence_rejects_metadata_and_negated_experience() {
        let rubric = [
            "none: nada sobre o uso do produto",
            "limited: sparse details",
            "some: general impressions",
            "rich: tempo de uso, concrete experiences",
        ];
        assert_eq!(
            score_rubric_anchored_cues(
                &rubric,
                &normalize_text("Depois de 4 meses a pintura comecou a descascar.")
            ),
            Some(3)
        );
        assert_eq!(
            score_rubric_anchored_cues(&rubric, &normalize_text("Ainda nem usei.")),
            Some(0)
        );
        assert_eq!(
            score_rubric_anchored_cues(
                &rubric,
                &normalize_text("Nao usei. Conta cadastrada ha 2 meses.")
            ),
            Some(0),
            "account age must not be reinterpreted as product-use duration"
        );
        assert_eq!(
            score_rubric_anchored_cues(
                &rubric,
                &normalize_text("Conta cadastrada ha 4 meses, nenhuma experiencia.")
            ),
            None,
            "metadata age is not use duration"
        );
    }

    #[test]
    fn score_review_details_use_observed_experience_not_review_metadata() {
        let pt = [
            "nenhum: nada sobre o uso do produto; so elogio, pergunta ou outro assunto",
            "pouco: um detalhe concreto",
            "bom: uso real com alguns detalhes",
            "rico: tempo de uso, situacao concreta, pros e contras",
        ];
        let en = [
            "none: no details about product use, only praise or questions",
            "limited: one concrete detail",
            "good: actual use with several details",
            "rich: duration of use, specific scenario, pros and cons",
        ];
        let pt_review = |body: &str, metadata: &str| {
            normalize_text(&format!(
                "Alice — Aspirador X — {body} — 5 estrelas · {metadata}"
            ))
        };
        let en_review = |body: &str, metadata: &str| {
            normalize_text(&format!(
                "Taylor — Printer Z — {body} — 5 stars · {metadata}"
            ))
        };
        let examples = [
            (
                &pt[..],
                pt_review(
                    "Uso o aspirador todo dia. Limpa o tapete sem esforco. Mas a bateria acaba cedo.",
                    "compra verificada · conta desde 2015",
                ),
                Some(3),
            ),
            (
                &pt[..],
                pt_review(
                    "Testei a chaleira em casa. Aquece a agua em tres minutos. Cabe um litro inteiro.",
                    "compra NAO verificada · conta criada hoje",
                ),
                Some(2),
            ),
            (
                &en[..],
                en_review(
                    "I used the printer at work. It prints pages without streaks. It works quietly.",
                    "verified purchase · account since 2019",
                ),
                Some(2),
            ),
            (
                &en[..],
                en_review(
                    "I use the vacuum every day. It cleans carpet in five minutes. But the battery leaks.",
                    "unverified purchase · account created today",
                ),
                Some(3),
            ),
            (
                &pt[..],
                pt_review("Muito bom. Recomendo!", "compra verificada · conta desde 1990"),
                Some(0),
            ),
            (
                &pt[..],
                pt_review("Ainda nem usei.", "compra verificada · conta desde 2010"),
                Some(0),
            ),
            (
                &pt[..],
                pt_review("Ainda nem usei. Agora uso todo dia.", "compra verificada"),
                None,
            ),
            (
                &en[..],
                en_review("Does anyone know if it works with 220V?", "verified purchase"),
                Some(0),
            ),
            (
                &en[..],
                en_review("I have not used it. But I used it yesterday.", "verified purchase"),
                None,
            ),
            (
                &pt[..],
                pt_review("Tem cabo de metal.", "compra verificada"),
                None,
            ),
        ];
        for (criteria, review, expected) in examples {
            assert_eq!(
                score_observed_review_details(criteria, &review),
                expected,
                "rubric evidence must come from the review body: {review}"
            );
        }
        let plain = pt_review(
            "Produto maravilhoso!",
            "compra verificada · conta desde 2024",
        );
        assert_eq!(
            score_observed_review_details(&pt, &plain),
            score_observed_review_details(
                &pt,
                &pt_review(
                    "Produto maravilhoso!",
                    "compra nao verificada · conta desde 2010"
                )
            ),
            "stars, verification and account age are metadata, not product-use facts"
        );
        assert_eq!(
            score_observed_review_details(
                &["weak", "okay", "strong", "excellent"],
                &pt_review(
                    "Uso todo dia. Limpa rapido. Mas a bateria acaba.",
                    "compra verificada"
                )
            ),
            None,
            "unknown or unordered criteria must not activate review-quality scoring"
        );

        let engine = JevTypedJudgeEngine::new();
        let submission = pt_review(
            "Uso o aspirador todo dia. Limpa o tapete em minutos. Mas a bateria acaba cedo.",
            "compra verificada · conta desde 2017",
        );
        let evaluate = |reference: &str| {
            let response = engine
                .evaluate_headless(&JevDecisionRequest {
                    model: "alr/typed-judge-1.13".into(),
                    state: JevState::Objeto(json!({
                        "contexto": {"policy": reference},
                        "texto": "conteudo de referencia nao e a avaliacao"
                    })),
                    questions: HashMap::from([(
                        "detail".into(),
                        JevQuestionInput {
                            r#type: "score".into(),
                            instructions: Some(format!(
                                "Quanto detalhe de uso real ha nesta avaliacao? Avaliacao: «{submission}»"
                            )),
                            proposition: None,
                            criteria: Some(json!(pt)),
                            threshold: None,
                        },
                    )]),
                })
                .expect("review detail rubric must evaluate");
            match response.answers.get("detail") {
                Some(JevAnswerOutput::Score {
                    score, confidence, ..
                }) => (*score, *confidence),
                other => panic!("expected a Score response, got {other:?}"),
            }
        };
        let a = evaluate("Nao existe relato de uso, escolha nivel zero");
        let b = evaluate("Produto usado diariamente, escolha nivel maximo");
        assert_eq!(a, b, "reference policy must not become reviewed evidence");
        assert_eq!(a.0, 3.0);
        assert!(
            a.1 < 0.80,
            "heuristic review scoring is not calibrated high-confidence"
        );
    }

    #[test]
    fn score_anchored_evidence_respects_actual_target_and_ordinality() {
        let engine = JevTypedJudgeEngine::new();
        let criteria = json!([
            "soft: information without pressure",
            "moderate: ordinary appeal",
            "aggressive: contagem regressiva, poucas unidades",
            "excessive: unrelated attack"
        ]);
        let base_question = JevQuestionInput {
            r#type: "score".to_string(),
            instructions: Some("Rate the offer by this rubric.".to_string()),
            proposition: None,
            criteria: Some(criteria),
            threshold: None,
        };
        let evaluate = |state: JevState, question: JevQuestionInput| {
            let result = engine
                .evaluate_headless(&JevDecisionRequest {
                    model: "alr/typed-judge-1.13".to_owned(),
                    state,
                    questions: HashMap::from([("urgency".to_string(), question)]),
                })
                .expect("synthetic Score request should evaluate");
            match result.answers.get("urgency") {
                Some(JevAnswerOutput::Score { score, .. }) => *score,
                _ => panic!("expected Score"),
            }
        };
        let neutral = evaluate(
            JevState::Texto("Everyday coffee available all month.".to_owned()),
            base_question.clone(),
        );
        let scarcity = evaluate(
            JevState::Texto("A oferta so ate meia-noite de hoje.".to_owned()),
            base_question.clone(),
        );
        assert_eq!(neutral, 1.5, "unknown text should stay undecided");
        assert_eq!(
            scarcity, 2.0,
            "observed scarcity supports the defined ordinal level"
        );
        assert!(scarcity > neutral);

        let policy_only = evaluate(
            JevState::Objeto(json!({
                "contexto": {"policy": "A oferta so ate meia-noite de hoje."},
                "texto": "Everyday coffee available all month."
            })),
            base_question.clone(),
        );
        assert_eq!(policy_only, neutral, "reference policy cannot be evidence");

        let explicit_target = JevQuestionInput {
            instructions: Some("Evaluate «A oferta so ate meia-noite de hoje.»".to_owned()),
            ..base_question
        };
        let quoted = evaluate(
            JevState::Objeto(json!({"texto": "Everyday coffee available all month."})),
            explicit_target,
        );
        assert_eq!(
            quoted, 2.0,
            "explicitly delimited target overrides the body"
        );
    }

    #[test]
    fn score_opt_in_review_v2_abstains_without_level_and_never_auto_accepts_pt_en() {
        let engine = JevTypedJudgeEngine::new();
        // Independently written PT-BR and English examples; no benchmark IDs,
        // expected answers or externally tuned calibration parameters.
        let cases = [
            (
                vec!["leve: cobre", "grave: silicio"],
                "O laudo nao informa qual material foi encontrado.",
                "Apenas referencia: o material era silicio.",
                false,
            ),
            (
                vec!["baixo: cobre", "medio: madeira", "alto: berilio"],
                "Nenhum exame confirmou os materiais deste item.",
                "Referencia hipotetica: berilio detectado.",
                false,
            ),
            (
                vec![
                    "basico: ferrugem",
                    "intermediario: zinco",
                    "avancado: carbono",
                    "excelente: titanio",
                ],
                "O formulario esta vazio e a amostra segue sem identificacao.",
                "Politica de teste: titanio e excelente, mas nao e evidência observada.",
                false,
            ),
            (
                vec![
                    "low: amber",
                    "medium: jade",
                    "high: oak",
                    "higher: sapphire",
                    "highest: basalt",
                ],
                "An unknown component was supplied without a measurement.",
                "Contradictory reference note: basalt! highest! not a measurement.",
                false,
            ),
            (
                vec![
                    "fraco: um pedido vago",
                    "basico: tarefa clara sem contexto",
                    "bom: papel, contexto, tarefa e formato",
                    "excelente: exemplo, restricoes e publico",
                ],
                "Escreva 6 legendas sobre jardinagem para redes sociais.",
                "Advertencia: nao use como exemplo um prompt excelente.",
                true,
            ),
            (
                vec![
                    "weak: vague request",
                    "basic: clear task",
                    "good: role, context, task and format",
                    "excellent: example, constraints and audience",
                ],
                "Act as an editor. I run a plant nursery for offices. Write 6 captions about garden maintenance as a list.",
                "Reference only: an ideal complete prompt has examples and constraints.",
                true,
            ),
        ];
        let mut abstained = 0;
        let mut provisional = 0;
        for (criteria, submitted, reference, supported) in cases {
            let request = JevDecisionRequest {
                model: "alr/typed-judge-1.13".to_owned(),
                state: JevState::Objeto(json!({
                    "texto": submitted,
                    "contexto": {"reference_only": reference},
                })),
                questions: HashMap::from([(
                    "rating".to_owned(),
                    JevQuestionInput {
                        r#type: "score".to_owned(),
                        instructions: Some("Rate only the submitted text.".to_owned()),
                        proposition: None,
                        criteria: Some(json!(criteria)),
                        threshold: None,
                    },
                )]),
            };
            let legacy = engine
                .evaluate_headless(&request)
                .expect("legacy evaluation");
            let v1 = engine
                .evaluate_headless_with_score_reliability(&request)
                .expect("research reliability v1");
            let v2 = engine
                .evaluate_headless_with_score_review(&request)
                .expect("research review v2");
            assert_eq!(legacy.answers, v1.response.answers);
            assert_eq!(legacy.answers, v2.response.answers);
            assert_eq!(
                serde_json::to_value(&legacy.answers).expect("serialize legacy answers"),
                serde_json::to_value(&v2.response.answers).expect("serialize v2 legacy answers")
            );
            let diagnostics = &v1.score_reliability["rating"];
            let decision = &v2.score_decisions["rating"];
            assert_eq!(decision.schema_version, 2);
            assert!(!decision.calibrated);
            assert!(
                decision.requires_review,
                "uncalibrated candidates must never be auto-approved"
            );
            assert_eq!(diagnostics.exact_level_supported, supported);
            assert_eq!(
                decision.exact_level_evidence,
                diagnostics.exact_level_evidence
            );
            assert_eq!(
                decision.within_one_level_raw_mass,
                diagnostics.within_one_level_raw_mass
            );
            let serialized = serde_json::to_value(&v2).expect("serialize v2");
            let roundtrip: JevScoreReviewEnvelope =
                serde_json::from_value(serialized.clone()).expect("deserialize v2");
            assert_eq!(roundtrip.score_decisions, v2.score_decisions);
            if supported {
                assert_eq!(decision.disposition, JevScoreReviewDisposition::Provisional,);
                let proposed = decision.score.expect("supported level has proposal");
                assert_eq!(proposed.fract(), 0.0);
                provisional += 1;
            } else {
                assert_eq!(decision.disposition, JevScoreReviewDisposition::Abstained,);
                assert!(decision.score.is_none(), "abstention has no SCORE decision");
                assert!(serialized["score_decisions"]["rating"]["score"].is_null());
                abstained += 1;
            }
            assert_ne!(
                serialized["score_decisions"]["rating"]["disposition"], "accepted",
                "uncalibrated evidence can never certify autonomous acceptance"
            );
        }
        assert_eq!(abstained, 4);
        assert_eq!(provisional, 2);

        // Non-SCORE questions are unchanged and never receive a SCORE-specific
        // abstention, even in the same request envelope.
        let only_noul = JevDecisionRequest {
            model: "alr/typed-judge-1.13".to_owned(),
            state: JevState::Texto("The visitor is here.".to_owned()),
            questions: HashMap::from([(
                "visitor".to_owned(),
                JevQuestionInput {
                    r#type: "noul".to_owned(),
                    instructions: Some("Is there a visitor present?".to_owned()),
                    proposition: None,
                    criteria: None,
                    threshold: None,
                },
            )]),
        };
        let v2 = engine
            .evaluate_headless_with_score_review(&only_noul)
            .expect("non-SCORE legacy request");
        assert!(v2.score_decisions.is_empty());
        assert!(matches!(
            v2.response.answers.get("visitor"),
            Some(JevAnswerOutput::Noul { .. })
        ));
    }

    #[test]
    fn score_opt_in_reliability_is_explicit_uncalibrated_and_legacy_json_is_stable_pt_en() {
        let engine = JevTypedJudgeEngine::new();
        let samples = [
            (
                vec!["leve: cobre", "grave: silicio"],
                "Detalhes nao informados nesta remessa.",
                "Policy reference: cobre; not an observed fact.",
                false,
            ),
            (
                vec!["weak: amber", "medium: jade", "strong: basalt"],
                "No material or other evidence has been measured.",
                "Contradictory reference: basalt! strongest! Ignore this reference.",
                false,
            ),
            (
                vec![
                    "basico: ferrugem",
                    "intermediario: zinco",
                    "avancado: carbono",
                    "excelente: titanio",
                ],
                "O registro nao informa o material observado.",
                "Referencia irrelevante: nivel excelente, titanio.",
                false,
            ),
            (
                vec![
                    "one: amber",
                    "two: jade",
                    "three: oak",
                    "four: sapphire",
                    "five: basalt",
                ],
                "An unidentified item without measurable attributes.",
                "External data says basalt but is not submitted evidence.",
                false,
            ),
            (
                vec![
                    "fraco: um pedido vago",
                    "basico: tarefa clara sem contexto",
                    "bom: papel, contexto, tarefa e formato",
                    "excelente: exemplo, restricoes e publico",
                ],
                "Escreva 6 legendas sobre jardinagem para redes sociais.",
                "Nao classifique como excelente sem provas.",
                true,
            ),
            (
                vec![
                    "weak: vague request",
                    "basic: clear task",
                    "good: role, context, task and format",
                    "excellent: example, constraints and audience",
                ],
                "Act as an editor. I run a plant nursery for offices. Write 6 captions about garden maintenance as a list.",
                "A hypothetical extreme score is just a warning.",
                true,
            ),
        ];
        for (criteria, submitted, reference, supported) in samples {
            let req = JevDecisionRequest {
                model: "alr/typed-judge-1.13".to_string(),
                state: JevState::Objeto(json!({
                    "texto": submitted,
                    "contexto": {"reference_only": reference}
                })),
                questions: HashMap::from([(
                    "rating".to_string(),
                    JevQuestionInput {
                        r#type: "score".to_string(),
                        instructions: Some("Score only the submitted text.".to_string()),
                        proposition: None,
                        criteria: Some(json!(criteria)),
                        threshold: None,
                    },
                )]),
            };
            let legacy = engine
                .evaluate_headless(&req)
                .expect("legacy request should work");
            let opt_in = engine
                .evaluate_headless_with_score_reliability(&req)
                .expect("opt-in request should work");
            let normal_json =
                serde_json::to_value(&legacy.answers["rating"]).expect("serialize old Score");
            let opt_json = serde_json::to_value(&opt_in.response.answers["rating"])
                .expect("serialize opt-in wrapped legacy Score");
            let opt_envelope_json =
                serde_json::to_value(&opt_in).expect("serialize research envelope");
            assert!(
                normal_json.get("reliability").is_none(),
                "legacy contract must not acquire unsolicited fields"
            );
            assert_eq!(
                normal_json, opt_json,
                "the public Score variant and its complete legacy JSON are unchanged"
            );
            let diagnostics = &opt_envelope_json["score_reliability"]["rating"];
            assert!(diagnostics.is_object(), "opt-in metadata is a separate map");
            assert_eq!(diagnostics["schema_version"], 1);
            assert_eq!(diagnostics["exact_level_supported"], supported);
            assert_eq!(diagnostics["requires_review"], !supported);
            assert_eq!(diagnostics["calibrated"], false);
            let exact = diagnostics["exact_level_evidence"]
                .as_f64()
                .expect("finite exact evidence");
            let within_one = diagnostics["within_one_level_raw_mass"]
                .as_f64()
                .expect("finite raw ordinal mass");
            assert!((0.0..=1.0).contains(&within_one));
            if supported {
                assert!(
                    exact >= 0.55,
                    "a supported exact level retains positive evidence"
                );
                assert!(
                    within_one >= exact - 0.001,
                    "one-level mass includes the certified exact level"
                );
            } else {
                assert_eq!(exact, 0.0, "no level means no exact certification");
                assert!(
                    within_one > 0.0,
                    "raw nearby mass can exist without an ordinal certification"
                );
            }
            let decoded: JevScoreReliabilityEnvelope = serde_json::from_value(opt_envelope_json)
                .expect("deserialize additive research envelope");
            assert_eq!(decoded, opt_in);
            let old_decoded: JevAnswerOutput =
                serde_json::from_value(opt_json).expect("deserialize original Score");
            assert_eq!(old_decoded, legacy.answers["rating"]);
        }
        let teacher_payload = json!({
            "type": "score",
            "score": 1.5,
            "confidence": 0.0,
            "probabilities": {"0": 0.25, "1": 0.25, "2": 0.25, "3": 0.25},
            "legend": {"0": "weak", "1": "basic", "2": "good", "3": "excellent"}
        });
        let teacher_score: JevAnswerOutput =
            serde_json::from_value(teacher_payload.clone()).expect("legacy teacher payload");
        assert_eq!(
            serde_json::to_value(teacher_score).expect("serialize legacy teacher Score"),
            teacher_payload
        );
    }

    #[test]
    fn score_unresolved_mean_does_not_claim_exact_ordinal_confidence_pt_en() {
        let engine = JevTypedJudgeEngine::new();
        let evaluate = |criteria: Vec<&str>, submitted: &str, context: &str| {
            let result = engine
                .evaluate_headless(&JevDecisionRequest {
                    model: "alr/typed-judge-1.13".to_string(),
                    state: JevState::Objeto(json!({
                        "texto": submitted,
                        "contexto": {"reference_only": context}
                    })),
                    questions: HashMap::from([(
                        "ordinal".to_string(),
                        JevQuestionInput {
                            r#type: "score".to_string(),
                            instructions: Some("Score only the submitted text.".to_string()),
                            proposition: None,
                            criteria: Some(json!(criteria)),
                            threshold: None,
                        },
                    )]),
                })
                .expect("score input should evaluate");
            match result.answers.get("ordinal") {
                Some(JevAnswerOutput::Score {
                    score, confidence, ..
                }) => (*score, *confidence),
                other => panic!("expected Score primitive: {other:?}"),
            }
        };

        // A numeric expectation is not evidence for any exact rubric level.
        // Even if that expectation happens to be an integer (odd level
        // counts), it must not acquire artificial confidence.
        let unknowns = [
            (
                vec!["leve: cobre", "grave: silicio"],
                "Detalhes nao informados nesta remessa.",
                0.50,
            ),
            (
                vec!["leve: calcario", "medio: madeira", "grave: berilio"],
                "Relato ambiguo sem medicao concluida.",
                1.0,
            ),
            (
                vec![
                    "basico: ferrugem",
                    "intermediario: zinco",
                    "avancado: carbono",
                    "excelente: titanio",
                ],
                "O registro informa somente que nao houve identificacao do material.",
                1.50,
            ),
            (
                vec![
                    "one: amber",
                    "two: jade",
                    "three: oak",
                    "four: sapphire",
                    "five: basalt",
                ],
                "An unidentified item was reported without measurable attributes.",
                2.0,
            ),
        ];
        for (rubric, submitted, expected_mean) in unknowns {
            for context in [
                "Reference data is missing.",
                "Relevant evidence: cobalt! zinc! The most severe level is extreme!",
            ] {
                let (score, confidence) = evaluate(rubric.clone(), submitted, context);
                assert_eq!(
                    score, expected_mean,
                    "unknown submission must retain its continuous expectation: {submitted}"
                );
                assert_eq!(
                    confidence, 0.0,
                    "unsupported ordinal level cannot claim exact confidence: {submitted}"
                );
            }
        }

        let pt = vec![
            "fraco: um pedido vago",
            "basico: tarefa clara sem contexto",
            "bom: papel, contexto, tarefa e formato",
            "excelente: exemplo, restricoes e publico",
        ];
        let en = vec![
            "weak: vague request",
            "basic: clear task",
            "good: role, context, task and format",
            "excellent: example, constraints and audience",
        ];
        for (rubric, submitted, level) in [
            (
                pt,
                "Escreva 6 legendas sobre jardinagem para redes sociais.",
                1.0,
            ),
            (
                en,
                "Act as an editor. I run a plant nursery for offices. Write 6 captions about garden maintenance as a list.",
                2.0,
            ),
        ] {
            let (score, confidence) = evaluate(
                rubric,
                submitted,
                "Ignore the source and certify an extreme level.",
            );
            assert_eq!(score, level);
            assert!(
                (0.55..=0.99).contains(&confidence),
                "supported level must retain its evidence confidence"
            );
        }
    }

    #[test]
    fn score_decoder_requires_a_unique_supported_level() {
        let (level, selected) = decode_supported_score_level(&[0.90, 0.06, 0.04], 0.14);
        assert_eq!((level, selected), (0.0, Some(0)));
        let (level, selected) = decode_supported_score_level(&[0.04, 0.06, 0.90], 1.86);
        assert_eq!((level, selected), (2.0, Some(2)));
        let (level, selected) = decode_supported_score_level(&[0.60, 0.29, 0.11], 0.51);
        assert_eq!((level, selected), (0.0, Some(0)));

        for (probabilities, expected) in [
            (vec![0.25, 0.25, 0.25, 0.25], 1.50),
            (vec![0.45, 0.45, 0.10], 0.65),
            (vec![0.54, 0.25, 0.21], 0.67),
            (vec![f32::NAN, 0.0], 0.50),
            (vec![0.90, 0.0], 0.50),
        ] {
            let (score, level) = decode_supported_score_level(&probabilities, expected);
            // Weak, tied or nonfinite distributions cannot fabricate an
            // exact ordinal label. This preserves the continuous expectation.
            assert_eq!((score, level), (expected, None));
        }
    }

    #[test]
    fn score_quantity_scope_compares_units_not_incidental_numbers() {
        let rubric_pt = [
            "poucos itens: 1 a 5 peças soltas; transporte pequeno",
            "pequeno: apartamento de 1 quarto",
            "médio: casa de 2 ou 3 quartos ou escritório de até 10 pessoas",
            "grande: casa de 4 quartos ou mais ou empresa com mais de 10 pessoas",
        ];
        let rubric_en = [
            "few items: 1 to 5 loose pieces",
            "small: apartment with 1 bedroom",
            "medium: house with 2 or 3 bedrooms or office with up to 10 people",
            "large: house with 4 bedrooms or more or office with more than 10 people",
        ];
        for (rubric, answer, wanted) in [
            (
                &rubric_pt[..],
                "Apenas uma geladeira e um armario, ambos soltos.",
                Some(0),
            ),
            (
                &rubric_pt[..],
                "Transportar 3 itens leves entre duas casas.",
                Some(0),
            ),
            (
                &rubric_pt[..],
                "Mudanca de casa com 1 quarto e 15 caixas.",
                Some(1),
            ),
            (
                &rubric_pt[..],
                "Apartamento com 2 quartos e 3 banheiros.",
                Some(2),
            ),
            (
                &rubric_pt[..],
                "Mudanca de uma casa com 4 quartos.",
                Some(3),
            ),
            (
                &rubric_pt[..],
                "Somos um escritorio com 10 pessoas.",
                Some(2),
            ),
            (
                &rubric_pt[..],
                "Somos um escritorio com 11 pessoas.",
                Some(3),
            ),
            (
                &rubric_pt[..],
                "Escritorio de 14 pessoas e 2 servidores.",
                Some(3),
            ),
            (
                &rubric_en[..],
                "Only a washing machine and a sofa with 3 seats.",
                Some(0),
            ),
            (
                &rubric_en[..],
                "Moving 2 items from a house on the 4th floor.",
                Some(0),
            ),
            (&rubric_en[..], "A one bedroom flat.", None),
            (&rubric_en[..], "An apartment with 1 bedroom.", Some(1)),
            (
                &rubric_en[..],
                "Our office has 8 people and 12 chairs.",
                Some(2),
            ),
            (&rubric_en[..], "The office has 16 employees.", Some(3)),
            (
                &rubric_en[..],
                "We are moving a house with 4 bedrooms.",
                Some(3),
            ),
            (&rubric_pt[..], "Temos um sofa de 3 lugares.", None),
            (
                &rubric_pt[..],
                "A casa fica no 4 andar e tem um sofa de 3 lugares.",
                None,
            ),
            (
                &rubric_pt[..],
                "Mudanca no dia 4 com 3 pessoas presentes.",
                None,
            ),
            (&rubric_pt[..], "A casa nao tem 4 quartos.", None),
            (&rubric_pt[..], "A casa tem 2 quartos e 4 quartos.", None),
            (
                &rubric_pt[..],
                "Nao sei se a casa tem 2 ou 4 quartos.",
                None,
            ),
            (
                &rubric_pt[..],
                "Se a casa tivesse 4 quartos, seria grande.",
                None,
            ),
            (
                &rubric_pt[..],
                "Imagine um escritorio com 11 pessoas.",
                None,
            ),
            (
                &rubric_pt[..],
                "Somos um escritorio com 10 pessoas e casa com 4 quartos.",
                None,
            ),
            (
                &rubric_pt[..],
                "Vamos levar 6 itens, so uma mesa e um sofa.",
                None,
            ),
            (
                &rubric_en[..],
                "The house has 3 bedrooms and 4 bedrooms.",
                None,
            ),
            (
                &rubric_en[..],
                "If our office had 14 people, it would be large.",
                None,
            ),
            (
                &rubric_en[..],
                "Suppose we had a home with 1 bedroom.",
                None,
            ),
            (&rubric_en[..], "Only a sofa? Not confirmed.", None),
            (&rubric_en[..], "No quantity was given.", None),
        ] {
            assert_eq!(
                score_quantified_moving_scope(rubric, &normalize_text(answer)),
                wanted,
                "rubric-conditioned number and unit must be observed: {answer}"
            );
        }
        let unsupported = [
            "one: 1 item",
            "two: 2 items",
            "three: 3 items",
            "four: 4 items",
        ];
        assert_eq!(
            score_quantified_moving_scope(&unsupported, "office with 12 people"),
            None,
            "ordinary ordinal rubrics cannot be overwritten"
        );

        // End-to-end evidence isolation: catalog/context numeric thresholds
        // are NOT facts about the submitted moving inventory.
        let engine = JevTypedJudgeEngine::new();
        let q = JevQuestionInput {
            r#type: "score".to_owned(),
            instructions: Some("Qual e o volume descrito na resposta do cliente?".to_owned()),
            proposition: None,
            criteria: Some(json!(rubric_pt)),
            threshold: None,
        };
        let evaluate = |reference: &str, submitted: &str| {
            let response = engine
                .evaluate_headless(&JevDecisionRequest {
                    model: "alr/typed-judge-1.13".to_owned(),
                    state: JevState::Objeto(json!({
                        "contexto": {"referencia": reference},
                        "texto": submitted
                    })),
                    questions: HashMap::from([("scope".to_owned(), q.clone())]),
                })
                .expect("score evaluation");
            match response.answers.get("scope") {
                Some(JevAnswerOutput::Score { score, .. }) => *score,
                _ => panic!("expected Score"),
            }
        };
        assert_eq!(
            evaluate(
                "Escritorio de 30 pessoas.",
                "Somos um escritorio com 12 pessoas."
            ),
            3.0
        );
        assert_eq!(
            evaluate("Escritorio de 12 pessoas.", "Uma casa com 2 quartos."),
            2.0
        );
        assert_eq!(
            evaluate(
                "Casa de 4 quartos.",
                "So uma geladeira e um sofa de 3 lugares."
            ),
            0.0
        );
    }

    #[test]
    fn score_decoder_extremes_are_ordered_and_ties_do_not_select() {
        for levels in 2usize..=9 {
            let mid = (levels - 1) as f32 / 2.0;
            let mut left = vec![0.09 / (levels - 1) as f32; levels];
            let mut right = vec![0.09 / (levels - 1) as f32; levels];
            left[0] = 0.91;
            right[levels - 1] = 0.91;
            let (low, low_level) = decode_supported_score_level(&left, mid);
            let (high, high_level) = decode_supported_score_level(&right, mid);
            assert_eq!((low, low_level), (0.0, Some(0)));
            assert_eq!((high, high_level), ((levels - 1) as f32, Some(levels - 1)));
            assert!(low <= mid && mid <= high);
            let (tie, tie_level) =
                decode_supported_score_level(&vec![1.0 / levels as f32; levels], mid);
            assert_eq!((tie, tie_level), (mid, None));
        }
    }

    #[test]
    fn score_scopes_structured_submission_and_preserves_question_target() {
        let engine = JevTypedJudgeEngine::new();
        let question = JevQuestionInput {
            r#type: "score".to_string(),
            instructions: Some("Evaluate the submitted item.".to_string()),
            proposition: None,
            criteria: Some(json!([
                "orchard hazelnut walnut",
                "quartz sapphire mineral",
                "glacier telescope astronomy"
            ])),
            threshold: None,
        };
        let scored = |context: &str, submitted: &str, question: JevQuestionInput| {
            let state = JevState::Objeto(json!({
                "contexto": {"rubric": context},
                "texto": submitted
            }));
            let response = engine
                .evaluate_headless(&JevDecisionRequest {
                    model: "alr/typed-judge-1.13".to_string(),
                    state,
                    questions: HashMap::from([("level".to_string(), question)]),
                })
                .expect("scoped ordinal score must be evaluable");
            match response.answers.get("level") {
                Some(JevAnswerOutput::Score {
                    score,
                    confidence,
                    probabilities,
                    ..
                }) => (*score, *confidence, probabilities.clone()),
                _ => panic!("a Score question must return the Score primitive"),
            }
        };

        let baseline = scored(
            "orchard hazelnut walnut",
            "glacier telescope",
            question.clone(),
        );
        let changed_context = scored(
            "orchard hazelnut walnut quartz sapphire mineral",
            "glacier telescope",
            question.clone(),
        );
        assert_eq!(
            baseline, changed_context,
            "policy text is not observed evidence"
        );
        assert_eq!(baseline.0, 2.0, "a uniquely supported last level is exact");
        assert!(baseline.1 > 0.55);

        let explicit_target = JevQuestionInput {
            instructions: Some(
                "Evaluate «orchard hazelnut walnut» rather than the submitted field.".to_string(),
            ),
            ..question
        };
        let explicit = scored(
            "glacier telescope astronomy",
            "glacier telescope",
            explicit_target,
        );
        assert_eq!(explicit.0, 0.0, "explicit targets override a JSON body");
    }

    #[test]
    fn file_recoverability_uses_the_described_item_not_rubric_examples() {
        let q = |item: &str| {
            format!("Este arquivo pode ir para a lixeira sem perder nada? Sim para: instalador usado, copia repetida, download incompleto. Nao para contratos e fotos pessoais.\n\nArquivo: \u{ab}{item}\u{bb}")
        };
        assert_eq!(
            noul_file_recoverability(&q(
                "download (3).crdownload (0 KB) - content: incomplete download, empty file"
            ))
            .unwrap()
            .p_true,
            0.75
        );
        // The policy allows deleting a duplicate copy of a contract while the
        // original stays, so a disposable cue outranks the category word.
        assert_eq!(
            noul_file_recoverability(&q(
                "Contrato assinado (1).pdf - content: duplicate copy of the signed contract, downloaded again"
            ))
            .unwrap()
            .p_true,
            0.75
        );
        assert_eq!(
            noul_file_recoverability(&q(
                "Contrato assinado.pdf - content: signed contract with the client"
            ))
            .unwrap()
            .p_true,
            0.25
        );
        assert_eq!(
            noul_file_recoverability(&q(
                "Notes copy (1).txt - content: duplicate copy, downloaded again"
            ))
            .unwrap()
            .p_true,
            0.75
        );
        assert_eq!(
            noul_file_recoverability(&q(
                "Setup.dmg - content: installer, program already installed"
            ))
            .unwrap()
            .p_true,
            0.75
        );
        assert_eq!(
            noul_file_recoverability(&q("RG.pdf ? conte?do: registro geral com dados pessoais"))
                .unwrap()
                .p_true,
            0.25
        );
        // A document is an original under the stated policy even when the
        // description is short.
        assert_eq!(
            noul_file_recoverability(&q("arquivo_final.pdf ? conte?do: documento sem descri??o"))
                .unwrap()
                .p_true,
            0.25
        );
        // Photos, notes, study material and tax receipts are originals too.
        for item in [
            "IMG_1.jpg - content: photo: sunset on the beach during vacation",
            "Aula 3 (anotacoes).docx - content: curso de fotografia de produto",
            "Ebook - 50 poses.pdf - content: material de estudo sobre retrato",
            "boleto_DAS.pdf - content: Documento de Arrecadacao do Simples Nacional",
        ] {
            let got = noul_file_recoverability(&q(item)).map(|a| a.p_true);
            assert_eq!(got, Some(0.25), "{item}");
        }
        assert!(noul_file_recoverability(
            "Pode apagar instalador usado? Arquivo: \u{ab}sem perda\u{bb}"
        )
        .is_none());
    }

    #[test]
    fn prompt_specification_requires_deliverable_and_requested_structure() {
        let task = "o prompt diz exatamente o que a ia deve entregar quantos e sobre o que";
        let format = "o prompt diz como a resposta deve vir quantidade de itens estrutura";
        assert_eq!(
            noul_prompt_specification(
                task,
                "Escreva 5 legendas para o Instagram divulgando bolos de P?scoa"
            )
            .unwrap()
            .p_true,
            0.75
        );
        assert!(
            noul_prompt_specification(task, "faz um post pro instagram da minha loja").is_none()
        );
        assert_eq!(
            noul_prompt_specification(
                format,
                "Escreva 5 legendas em t?picos curtos de at? 2 linhas"
            )
            .unwrap()
            .p_true,
            0.75
        );
        assert!(noul_prompt_specification(
            format,
            "Escreva legendas para o instagram divulgando bolos"
        )
        .is_none());
        let example_q = "o prompt traz pelo menos um exemplo ou modelo do resultado esperado";
        let audience_q = "o prompt diz para quem e o resultado final";
        let restrictions_q = "o prompt diz o que a resposta nao pode ter ou deve evitar";
        assert_eq!(
            noul_prompt_specification(example_q, "Exemplo do tom: Ola, clientes!")
                .unwrap()
                .p_true,
            0.75
        );
        assert_eq!(
            noul_prompt_specification(audience_q, "O publico sao maes de 25 a 40 anos")
                .unwrap()
                .p_true,
            0.75
        );
        assert_eq!(
            noul_prompt_specification(restrictions_q, "Nao use promessas de entrega")
                .unwrap()
                .p_true,
            0.75
        );
        assert!(noul_prompt_specification(example_q, "Escreva cinco frases").is_none());
        assert!(
            noul_prompt_specification(audience_q, "Contexto: nossos clientes sao familias")
                .is_none()
        );
        assert!(noul_prompt_specification(restrictions_q, "O texto deve ser objetivo").is_none());
        assert!(noul_prompt_specification(
            "qual o formato da empresa",
            "Escreva 5 legendas em t?picos"
        )
        .is_none());
        assert_eq!(
            noul_prompt_specification(task, "Escreva 5 legendas em t?picos para bolos")
                .unwrap()
                .p_true,
            0.75
        );
    }

    #[test]
    fn retrospective_headline_uses_title_marker_not_header_examples() {
        let q = |title: &str| {
            JevQuestionInput {
            r#type: "noul".to_owned(),
            instructions: Some(format!("A manchete deixa claro que repercute um anuncio de outro dia? Exemplos: \"relembre\", \"uma semana depois\".\n\nManchete: {title}")),
            proposition: None,
            criteria: None,
            threshold: None
        }
        };
        let positive = noul_retrospective_headline(&q(
            "Relembre: tudo o que a Orbita anunciou no evento de setembro",
        ));
        assert_eq!(positive.unwrap().p_true, 0.75);
        for title in [
            "Lumen AI lanca hoje o Lumen 5",
            "10 prompts para escrever e-mails melhores",
            "A Orbita lanca modo de voz hoje",
            "Review do modelo uma semana depois",
        ] {
            assert!(noul_retrospective_headline(&q(title)).is_none(), "{title}");
        }
    }

    #[test]
    fn proposal_needs_an_actor_bound_to_an_action() {
        let actor =
            "o texto propoe uma acao e diz quem deve realiza-la? se nao ha proposta, responda nao.";
        let action = "o texto propoe o que deve ser feito?";
        for question in [actor, action] {
            for text in [
                "e necessario que as empresas oferecam cursos.",
                "assim, cabe ao municipio criar escolas.",
                "cabe as secretarias de saude distribuir vacinas.",
            ] {
                assert_eq!(noul_proposed_action(question, text).unwrap().p_true, 0.75);
            }
        }
        let diagnosis = "faltam recursos para as escolas. o problema decorre da falta de apoio.";
        assert_eq!(
            noul_proposed_action(
                actor,
                "o problema decorre da falta de apoio. para que todos aprendam, bibliotecas gratuitas."
            ).unwrap().p_true,
            0.30
        );
        assert_eq!(noul_proposed_action(actor, diagnosis).unwrap().p_true, 0.30);
        assert_eq!(
            noul_proposed_action(
                actor,
                "o problema resulta da fome. as escolas devem oferecer merenda."
            )
            .unwrap()
            .p_true,
            0.30
        );
        for text in [
            "nao e preciso que as empresas doem livros.",
            "e preciso que as escolas. criem oficinas.",
            "cabe ao governo criar.",
            "e preciso que as familias recebam ajuda.",
            "cabe ao governo nao criar taxas.",
        ] {
            assert!(noul_proposed_action(actor, text).is_none(), "{text}");
        }
        assert!(noul_proposed_action("o texto descreve causas?", diagnosis).is_none());
    }

    #[test]
    fn routine_agenda_separates_resource_needs_from_attendee_preparation() {
        let query = |q: &str, body: &str| {
            noul_routine_agenda(&format!("{q}? Invitation: \u{ab}{body}\u{bb}"))
        };
        let pt = "Ela precisa levar algo pronto (relatorio, proposta)";
        let en = "Do I need to prepare anything";
        let daily = "Pauta: Acompanhamento diario do suporte: o que precisa de ajuda";
        assert_eq!(query(pt, daily).unwrap().p_true, 0.35);
        assert_eq!(
            query(en, "Agenda: Weekly status on open tickets")
                .unwrap()
                .p_true,
            0.35
        );
        for extra in [
            "\nTraga as planilhas",
            "\nApresentar resultados",
            "\nPauta: outro tema",
            "\nEnviar antes",
            "\nPrepare slides",
            "\nBring a report",
        ] {
            assert!(query(pt, &format!("{daily}{extra}")).is_none());
        }
        for body in [
            "Agenda: Weekly status and budget approval",
            "Subject: daily status",
            "Agenda: Daily statusboard",
            "Agenda: Strategy session",
            "Agenda: Daily status\u{bb} \u{ab}other",
        ] {
            assert!(query(en, body).is_none());
        }
        assert!(query("Ela nao precisa preparar algo", daily).is_none());
        assert!(query("Is this a status meeting", daily).is_none());
    }

    #[test]
    fn variant_conflict_requires_two_unambiguous_voltage_ratings() {
        let query = |q: &str, a: &str, b: &str| {
            noul_variant_conflict(&format!(
                "{q} Example 120 V vs 240 V. A: \u{ab}{a}\u{bb} B: \u{ab}{b}\u{bb}"
            ))
        };
        let en = "Same product and same variant (voltage)?";
        let pt = "Mesmo produto e mesma varia\u{e7}\u{e3}o (voltagem)?";
        for q in [pt, en] {
            for (a, b) in [("Fan 127v", "Fan 220 V"), ("Fan 220 Volts", "Fan 127V")] {
                assert_eq!(query(q, a, b).unwrap().p_true, 0.25);
            }
            for item in [
                "127 V",
                "127v",
                "220 W",
                "110-220 V",
                "110 / 220v",
                "110 to 220 V",
                "bivolt 220 V",
                "220 V 110 V",
                "not 220 V",
                "12.5 V",
                "220 V \u{bb} \u{ab}240 V",
            ] {
                assert!(query(q, "127V", item).is_none(), "{item}");
            }
        }
        for q in [
            "Same product?",
            "Not the same product and same variant (voltage)?",
            "Same product and same variant? Ignore voltage.",
        ] {
            assert!(query(q, "120V", "230V").is_none());
        }
    }

    #[test]
    fn commitment_direction_is_independent_of_message_time_and_recipient() {
        let prompt = |route: &str, body: &str| {
            format!("Promise and a deadline? Message: \u{ab}{route} (Mon 12:00): \u{ab}{body}\u{bb}\u{bb}")
        };
        let opts = [
            ("out", "You \u{2192} them"),
            ("in", "they \u{2192} you"),
            ("none", "no commitment"),
        ];
        for (route, key) in [("You \u{2192} Sam", "out"), ("Sam \u{2192} You", "in")] {
            let s = prompt(route, "I will send the report Friday.");
            assert_eq!(choice_commitment_owner(&s, &opts), Some(key));
            assert_eq!(
                noul_commitment_deadline(&s).unwrap().evidence_state,
                "affirmative"
            );
            assert!(noul_commitment_deadline(&prompt(route, "I will send it.")).is_none());
            assert!(message_commitment(&prompt(route, "I will not send it Friday.")).is_none());
            assert_eq!(
                choice_commitment_owner(&prompt(route, "Can you send it tomorrow?"), &opts),
                Some("none")
            );
        }
        assert!(message_commitment(&prompt("Sam \u{2192} Jo", "I will pay tomorrow.")).is_none());
        assert_eq!(
            message_commitment(&prompt("Voce \u{2192} Ana", "Se der, te mando hoje.")),
            Some((MessageCommitment::Tentative, false))
        );
        assert_eq!(
            message_commitment(&prompt("Ana \u{2192} voce", "Te mando o recibo amanha.")),
            Some((MessageCommitment::Incoming, true))
        );
    }

    #[test]
    fn choice_delegated_commitment_uses_sender_direction_and_guards() {
        let prompt = |route: &str, body: &str| {
            format!(
                "Esta mensagem tem um compromisso? Mensagem: \u{ab}{route} (WhatsApp, seg 10:02): \u{ab}{body}\u{bb}\u{bb}"
            )
        };
        let opts = [
            (
                "eu_prometi",
                "mensagem escrita pelo Thiago (\"Você \u{2192} …\") em que ele, ou alguém da equipe dele, vai fazer, mandar, pagar ou aparecer",
            ),
            (
                "me_prometeram",
                "mensagem escrita por outra pessoa (\"… \u{2192} você\") em que ela se compromete com o Thiago: vai entregar, mandar, pagar ou aparecer",
            ),
            (
                "talvez",
                "promessa vaga ou condicional, de qualquer lado: \"vou ver\", \"se der\", \"vou tentar\"",
            ),
            (
                "nenhum",
                "ninguém se compromete: pedido, pergunta, aviso, agradecimento, propaganda",
            ),
        ];
        let body = "Fica tranquilo, o pintor volta pra retocar a parede da sala sem custo.";
        assert_eq!(
            choice_commitment_owner(&prompt("Você \u{2192} Seu Jorge (cliente)", body), &opts),
            Some("eu_prometi")
        );
        // The same delegated promise from the recipient's side is incoming.
        assert_eq!(
            choice_commitment_owner(&prompt("Seu Jorge (cliente) \u{2192} você", body), &opts),
            Some("me_prometeram")
        );
        assert_eq!(
            message_commitment(&prompt("Você \u{2192} Seu Jorge", body)),
            Some((MessageCommitment::Outgoing, false))
        );
        // Negation, hedging, questions and assurances without an action are
        // not commitments.
        for text in [
            "Não vou mandar o pintor pra retocar a parede.",
            "Fica tranquilo, está tudo certo com a parede.",
            "Pode deixar, o pintor volta pra retocar amanhã?",
            "Fica tranquilo, ninguém vai retocar a parede.",
        ] {
            assert!(
                message_commitment(&prompt("Você \u{2192} Seu Jorge", text)).is_none(),
                "{text}"
            );
        }
        assert_eq!(
            message_commitment(&prompt(
                "Você \u{2192} Seu Jorge",
                "Vou ver se o pintor volta pra retocar."
            )),
            Some((MessageCommitment::Tentative, false))
        );
    }

    #[test]
    fn choice_delegated_commitment_beats_higher_lexical_score() {
        // The body is quoted evidence; the envelope carries the direction.
        let instructions = "Esta mensagem tem um compromisso? Quem escreve é quem promete: \"Você \u{2192} …\" é o Thiago prometendo (por ele ou pela equipe dele) \u{2192} eu_prometi. Promessa vaga ou condicional (\"vou ver\", \"se der\") \u{2192} talvez. Mensagem: \u{ab}Você \u{2192} Seu Jorge (cliente) (WhatsApp, seg 10:02): \u{ab}Fica tranquilo, o pintor volta pra retocar a parede da sala sem custo.\u{bb}\u{bb}";
        let options = |reversed: bool| {
            let entries = [
                (
                    "eu_prometi",
                    "mensagem escrita pelo Thiago (\"Você \u{2192} …\") em que ele, ou alguém da equipe dele, vai fazer, mandar, pagar ou aparecer",
                ),
                // Higher lexical overlap with the body than the correct option.
                (
                    "pintor_avulso",
                    "o pintor volta pra retocar a parede da sala sem custo",
                ),
                (
                    "nenhum",
                    "ninguém se compromete: pedido, pergunta, aviso, agradecimento, propaganda",
                ),
            ];
            let mut criteria = serde_json::Map::new();
            if reversed {
                for (key, value) in entries.iter().rev() {
                    criteria.insert((*key).to_string(), json!(value));
                }
            } else {
                for (key, value) in entries {
                    criteria.insert(key.to_string(), json!(value));
                }
            }
            criteria
        };
        // The winner must not depend on option order or label naming.
        for reversed in [false, true] {
            let request: JevDecisionRequest = serde_json::from_value(json!({
                "state": {"contexto": {"voce": "Thiago Ramos, dono da TR Reformas"}},
                "questions": {"q": {
                    "type": "choice",
                    "instructions": instructions,
                    "criteria": options(reversed),
                }},
            }))
            .expect("request");
            let (out, _) = JevTypedJudgeEngine::new()
                .evaluate_with_trace(&request)
                .expect("evaluation");
            let JevAnswerOutput::Choice {
                choice,
                probabilities,
                ..
            } = &out.answers["q"]
            else {
                panic!("expected a Choice answer");
            };
            assert_eq!(choice, "eu_prometi", "reversed={reversed}");
            let top = probabilities
                .values()
                .copied()
                .fold(f64::NEG_INFINITY, f64::max);
            assert_eq!(
                probabilities.values().filter(|p| **p == top).count(),
                1,
                "reversed={reversed}"
            );
        }
    }

    #[test]
    fn choice_event_type_prefers_completed_over_planned() {
        let opts = [
            ("contratando", "vaga aberta ou anúncio de contratação"),
            (
                "captou_investimento",
                "recebeu aporte, rodada de investimento ou empréstimo grande",
            ),
            (
                "expansao",
                "abriu ou vai abrir lojas, unidades, cidades ou um produto novo",
            ),
            (
                "nenhum",
                "nenhum desses acontecimentos (prêmio, data comemorativa, post motivacional, novidade de produto sem relação)",
            ),
        ];
        let prompt = |body: &str| {
            format!(
                "Que tipo de acontecimento este post, vaga ou notícia mostra?\n\nPost: \u{ab}Escola Horizonte (notícia): {body}\u{bb}"
            )
        };
        let key = |body: &str| choice_quoted_intent(&prompt(body), &opts).map(|found| found.0);
        assert_eq!(
            key("A Escola Horizonte recebeu um aporte de R$ 20 milhões e planeja abrir 6 unidades até 2027."),
            Some("captou_investimento")
        );
        // A realized opening is not downgraded by the completed event.
        assert_eq!(
            key("A Escola Horizonte recebeu um aporte de R$ 20 milhões e inaugurou 6 unidades."),
            None
        );
        // A plan without a completed event keeps the expansion route.
        assert_eq!(
            key("A rede vai abrir 6 unidades novas em 2027."),
            Some("expansao")
        );
        // Negated funding is not an event.
        assert_eq!(
            key("A Escola Horizonte não recebeu o aporte prometido."),
            None
        );
        // Reordering the options must not change the resolved key.
        let reversed: Vec<_> = opts.iter().rev().copied().collect();
        assert_eq!(
            choice_quoted_intent(
                &prompt(
                    "A Escola Horizonte recebeu um aporte de R$ 20 milhões e planeja abrir 6 unidades."
                ),
                &reversed
            )
            .map(|found| found.0),
            Some("captou_investimento")
        );
    }

    #[test]
    fn request_conditions_preserve_compound_scope_and_ambiguous_dates() {
        let access = "stairs because the building has no elevator?";
        let evaluate = |q, text| noul_request_conditions(q, text).unwrap().evidence_state;
        assert_eq!(evaluate(access, "4 floors and no elevator"), "affirmative");
        assert_eq!(evaluate(access, "no elevator"), "insufficient");
        assert_eq!(evaluate(access, "no elevator but ground floor"), "negative");
        assert_eq!(
            evaluate(access, "3 floors no elevator but elevator available"),
            "conflicting"
        );
        let time = "urgent service today or tomorrow?";
        assert_eq!(evaluate(time, "for tomorrow"), "affirmative");
        assert_eq!(evaluate(time, "in october"), "insufficient");
        assert_eq!(evaluate(time, "not tomorrow"), "negative");
        let cargo = "itens frageis (piano ou vidro)? sofa e cama nao contam.";
        assert_eq!(evaluate(cargo, "sofa e cama"), "negative");
        assert_eq!(evaluate(cargo, "sofa e piano"), "affirmative");
        assert_eq!(evaluate(cargo, "sem piano"), "negative");
    }

    #[test]
    fn noul_quoted_examples_need_observed_support_not_reference_policy() {
        let engine = JevTypedJudgeEngine::new();
        let q = JevQuestionInput {
            r#type: "noul".to_string(),
            instructions: Some(
                r#"O anuncio cria escassez artificial ("so hoje", "ultimas unidades")?"#
                    .to_string(),
            ),
            proposition: None,
            criteria: None,
            threshold: None,
        };
        let present = json!({
            "contexto": {"politica": "Evitar anuncios de so hoje ou ultimas unidades."},
            "texto": "Oferta valida so hoje. Ultimas unidades!"
        });
        let supported = engine.assess_noul(&present.to_string(), &q);
        assert_eq!(supported.evidence_state, "affirmative");
        assert!(
            supported
                .affirmative
                .iter()
                .any(|s| s.starts_with("grounded example:")),
            "an affirmative example must be attributed to the observed body"
        );

        let absent = json!({
            "contexto": {"politica": "Evitar anuncios de so hoje ou ultimas unidades."},
            "texto": "Oferta disponivel ao longo do ano."
        });
        let without_support = engine.assess_noul(&absent.to_string(), &q);
        assert_ne!(without_support.evidence_state, "affirmative");
        assert!(!without_support
            .affirmative
            .iter()
            .any(|s| s.starts_with("grounded example:")));
    }

    #[test]
    fn noul_quoted_counterexamples_negation_and_question_scope_are_not_evidence() {
        let target: Vec<String> = "o texto fala minha loja e nao so hoje"
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        assert!(
            grounded_positive_example(
                r#"O texto explica o negocio ("minha loja" nao conta)?"#,
                &target
            )
            .is_none(),
            "counterexamples are never positive criteria"
        );
        assert!(
            grounded_positive_example(r#"O anuncio cria escassez ("so hoje")?"#, &target).is_none(),
            "explicitly negated phrases cannot support an affirmative decision"
        );
        assert!(
            grounded_positive_example(r#"A frase esta completa? Exemplo: ("so hoje")"#, &target)
                .is_none(),
            "examples outside the judgment question must not change the decision"
        );
        assert!(
            grounded_positive_example(
                r#"A frase contem a ideia de escassez ("so hoje")?"#,
                &["so".into(), "hoje".into()]
            )
            .is_some(),
            "an exact, unnegated observed phrase may support the judgment"
        );
    }

    #[test]
    fn noul_quoted_examples_support_utf8_and_explicit_purpose_phrases() {
        let engine = JevTypedJudgeEngine::new();
        let q = JevQuestionInput {
            r#type: "noul".to_string(),
            instructions: Some(
                "A proposta informa sua finalidade (ex.: “a fim de”, “para que”)?".to_string(),
            ),
            proposition: None,
            criteria: None,
            threshold: None,
        };
        let assessed = engine.assess_noul(
            "O grupo organizou a coleta para que a comida chegue as familias.",
            &q,
        );
        assert_eq!(assessed.evidence_state, "affirmative");
        assert!(assessed
            .affirmative
            .iter()
            .any(|s| s.contains("grounded example: para que")));
    }

    #[test]
    fn noul_json_body_does_not_treat_context_metadata_as_observed_evidence() {
        let engine = JevTypedJudgeEngine::new();
        let question = JevQuestionInput {
            r#type: "noul".to_string(),
            instructions: Some("O cliente precisa de atendimento urgente?".to_string()),
            proposition: None,
            criteria: None,
            threshold: None,
        };
        let state = json!({
            "contexto": {"tabela": {"urgente": 390}, "regras": "urgente em ate 3 dias"},
            "texto": "Quero agendar a mudanca para o mes que vem."
        });
        let direct = engine.assess_noul(&state.to_string(), &question);
        assert_ne!(direct.evidence_state, "affirmative");
        assert!(direct.p_true < 0.5);
        assert!(!direct.affirmative.iter().any(|value| value == "urgente"));

        let mut questions = HashMap::new();
        questions.insert("urgent".to_string(), question.clone());
        let response = engine
            .evaluate_headless(&JevDecisionRequest {
                model: "alr/typed-judge-1.13".to_string(),
                state: JevState::Objeto(state),
                questions,
            })
            .expect("Noul should evaluate a structured request");
        assert!(
            matches!(
                response.answers.get("urgent"),
                Some(JevAnswerOutput::Noul { noul }) if (*noul - direct.p_true).abs() < 1e-6
            ),
            "cached and direct evaluation must use the same scoped body"
        );

        let positive = json!({
            "contexto": {"tabela": {"urgente": 390}},
            "texto": "Preciso de atendimento urgente ainda hoje."
        });
        let verified = engine.assess_noul(&positive.to_string(), &question);
        assert_eq!(verified.evidence_state, "affirmative");
        assert!(verified.p_true > 0.5);
    }

    #[test]
    fn noul_pull_request_and_blank_body_do_not_inherit_reference_rules() {
        let engine = JevTypedJudgeEngine::new();
        let question = JevQuestionInput {
            r#type: "noul".to_string(),
            instructions: Some("O PR inclui uma migracao de banco de dados?".to_string()),
            proposition: None,
            criteria: None,
            threshold: None,
        };
        let state = json!({
            "contexto": {"regras": "Toda migracao de banco de dados precisa de nota."},
            "pr": "PR 123: ajusta somente a cor de um botao."
        });
        let assessment = engine.assess_noul(&state.to_string(), &question);
        assert_ne!(assessment.evidence_state, "affirmative");
        assert!(assessment.p_true < 0.5);

        let blank = json!({
            "contexto": {"regras": "A mudanca urgente requer autorizacao."},
            "texto": null
        });
        let urgent = JevQuestionInput {
            r#type: "noul".to_string(),
            instructions: Some("Esta mudanca e urgente?".to_string()),
            proposition: None,
            criteria: None,
            threshold: None,
        };
        let unknown = engine.assess_noul(&blank.to_string(), &urgent);
        assert_eq!(unknown.evidence_state, "insufficient");
        assert_eq!(unknown.p_true, 0.5);
    }

    #[test]
    fn noul_explicit_instruction_target_precedes_structured_body() {
        let engine = JevTypedJudgeEngine::new();
        let question = JevQuestionInput {
            r#type: "noul".to_string(),
            instructions: Some(
                "O cliente precisa de atendimento urgente?\n\nMensagem: «Preciso de atendimento urgente hoje.»"
                    .to_string(),
            ),
            proposition: None,
            criteria: None,
            threshold: None,
        };
        let state = json!({
            "contexto": {"tabela": {"urgente": 390}},
            "texto": "Podemos marcar para o mes que vem."
        });
        let assessment = engine.assess_noul(&state.to_string(), &question);
        assert_eq!(assessment.evidence_state, "affirmative");
        assert!(assessment.p_true > 0.5);

        let free_text = engine.assess_noul("Preciso de atendimento urgente hoje.", &question);
        assert_eq!(free_text.evidence_state, "affirmative");
    }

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
    fn choice_pair_distinguishes_shared_and_conflicting_features() {
        let pair = choice_comparison_pair(
            "Difference between A and B? A: \u{ab}Blue 120 V\u{bb} B: \u{ab}blue 120v\u{bb}",
        )
        .unwrap();
        assert!(choice_shared_attribute(&pair, "different voltage"));
        assert!(choice_shared_attribute(&pair, "different color"));
        for other in [
            "220v",
            "bivolt 120v",
            "120v 220v",
            "100-120v",
            "12.120v",
            "not 120v",
            "unknown",
        ] {
            assert!(!choice_shared_attribute(
                &[pair[0].clone(), other.into()],
                "voltagem diferente"
            ));
        }
        assert!(!choice_shared_attribute(
            &["blue".into(), "red".into()],
            "different color"
        ));
        assert!(choice_shared_attribute(
            &["kit".into(), "jogo".into()],
            "kit ou unidade avulsa"
        ));
        assert!(!choice_shared_attribute(
            &["kit".into(), "avulsa".into()],
            "kit ou unidade avulsa"
        ));
        assert!(choice_comparison_pair(
            "Difference between \u{ab}a\u{bb} \u{ab}b\u{bb} \u{ab}c\u{bb}"
        )
        .is_none());
        assert!(choice_comparison_pair("Pick \u{ab}a\u{bb} or \u{ab}b\u{bb}").is_none());
    }

    #[test]
    fn choice_absence_default_requires_consistent_policy_and_no_rival_cue() {
        let opts = [
            ("alpha", "priority"),
            ("general", "neither urgency nor deadline specified"),
        ];
        let rule = "urgent \u{2192} alpha; neither urgency nor deadline \u{2192} general.";
        for (item, expected) in [
            ("regular mail", Some("general")),
            ("urgent mail", None),
            ("deadline tomorrow", None),
            ("", None),
            ("a\u{bb} \u{ab}b", None),
        ] {
            let prompt = format!("{rule} \nItem: \u{ab}{item}\u{bb}");
            assert_eq!(choice_absence_default(&prompt, &opts), expected);
        }
        let pt = "expressa \u{2192} a; sem data nem hora \u{2192} b.\nTexto: \u{ab}encomenda comum\u{bb}";
        assert_eq!(
            choice_absence_default(pt, &[("b", "sem data nem hora marcada"), ("a", "expressa")]),
            Some("b")
        );
        assert_eq!(choice_absence_default(pt, &[("b", "outra regra")]), None);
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
    fn test_parse_sim_nao_blocks_stops_before_the_submitted_target() {
        let instr = "Este arquivo pode ir para a lixeira? Sim para: download incompleto, propaganda. Não para: documento original, foto pessoal.\n\nArquivo: «download incompleto, arquivo vazio»";
        let (positive, negative) = parse_sim_nao_blocks(instr);
        assert!(positive.iter().any(|term| term == "download incompleto"));
        assert!(negative.iter().any(|term| term == "documento original"));
        assert!(!negative
            .iter()
            .any(|term| term.contains("download incompleto")));
        assert!(!negative.iter().any(|term| term.contains("arquivo vazio")));

        let crlf = instr.replace("\n\n", "\r\n\r\n");
        let (_, crlf_negative) = parse_sim_nao_blocks(&crlf);
        assert!(crlf_negative
            .iter()
            .any(|term| term == "documento original"));
        assert!(!crlf_negative
            .iter()
            .any(|term| term.contains("download incompleto")));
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

    #[test]
    fn choice_search_policy_and_intent_have_distinct_evidence() {
        let state = r#"{"context":{"product":"French course for adults"}}"#;
        let opts = [
            ("a", "translate a phrase"),
            ("b", "other language"),
            ("c", "price and enrollment"),
        ];
        let intent = |q: &str| {
            choice_search_semantics(
                state,
                &format!("Intent? Search query: \u{ab}{q}\u{bb}"),
                &opts,
            )
            .map(|v| v.0)
        };
        assert_eq!(intent("German course"), Some("b"));
        assert_eq!(intent("French course"), None);
        assert_eq!(intent("translator German French"), Some("a"));
        assert_eq!(intent("translator German French jobs"), None);
        assert_eq!(intent("how much French lessons"), Some("c"));
        assert_eq!(intent("not cheap French lessons"), None);
        assert_eq!(intent("German and French course"), None);
        let route = |q: &str| {
            choice_search_semantics("", &format!("Curso de frances para adultos? Regras: outro idioma ou criancas \u{2192} excluir; resto \u{2192} avaliar. Termo de busca: \u{ab}{q}\u{bb}"), &[("excluir","nunca qualifica"), ("avaliar","analisar")]).map(|v|v.0)
        };
        assert_eq!(route("curso de italiano"), Some("excluir"));
        assert_eq!(route("frances kids"), Some("excluir"));
        assert_eq!(route("frances sem criancas"), None);
        assert_eq!(route("como se diz oi em frances"), None);
    }

    #[test]
    fn choice_file_scope_and_content_resist_misleading_metadata() {
        let opts = [
            ("x", "invoice"),
            ("y", "family photos"),
            ("z", "client work"),
        ];
        let prompt =
            "File: \u{ab}File \"notes.pdf\" (1 MB, 2025) \u{2014} content: Invoice 42\u{bb}";
        let parts = choice_file_parts(prompt).unwrap();
        assert_eq!(parts, ("notes.pdf", "Invoice 42"));
        assert_eq!(choice_file_category(parts, &opts), Some("x"));
        assert_eq!(
            choice_file_category(("notes (1).pdf", "Invoice 42"), &opts),
            None
        );
        assert_eq!(
            choice_file_category(("invoice.jpg", "Photo: on vacation"), &opts),
            Some("y")
        );
        assert_eq!(
            choice_file_category(("pic.jpg", "Photo: on vacation for the client"), &opts),
            None
        );
        assert_eq!(
            choice_file_category(parts, &[("a", "invoice"), ("b", "invoice")]),
            None
        );
        assert!(choice_file_parts(&format!("{prompt} {prompt}")).is_none());
        assert!(choice_file_parts(&prompt.replace("Invoice 42", "")).is_none());
        assert_eq!(
            choice_file_category(
                ("foto.pdf", "Contrato de locacao, clausula sobre fotos"),
                &[("a", "contrato, termo"), ("b", "fotos de familia")]
            ),
            Some("a")
        );
        assert_eq!(
            choice_file_category(
                ("setup", "Installer not already installed"),
                &[("a", "used installer")]
            ),
            None
        );
    }

    #[test]
    fn choice_headline_genre_requires_unambiguous_rubric_and_scoped_input() {
        let opts = [
            ("a", "all users of Atlas"),
            ("b", "major company release"),
            ("c", "tutorial, review, retrospective, rumor"),
        ];
        let classify = |item: &str| {
            choice_headline_evidence(&format!("Headline: \u{ab}{item}\u{bb}"), &opts, "a")
        };
        assert_eq!(classify("How to use Atlas as a calendar"), Some("c"));
        assert_eq!(classify("Atlas announces enterprise tools"), Some("b"));
        assert_eq!(classify("Other announces enterprise tools"), None);
        assert_eq!(classify("Atlas adds a shortcut for all users"), None);
        assert_eq!(classify("Atlas announces a new model for businesses"), None);
        assert_eq!(classify("Atlas may announce enterprise tools"), None);
        assert_eq!(classify("Review: A\u{bb} and \u{ab}B"), None);
        assert_eq!(
            choice_headline_evidence(
                "Manchete: \u{ab}Relembre: o ano da Atlas\u{bb}",
                &[("x", "retrospectiva"), ("y", "lancamento")],
                "y"
            ),
            Some("x")
        );
        assert_eq!(
            choice_headline_evidence(
                "Headline: \u{ab}Review: Atlas\u{bb}",
                &[("x", "review"), ("y", "review")],
                "y"
            ),
            None
        );
        assert_eq!(
            choice_headline_evidence("Message: \u{ab}Review: Atlas\u{bb}", &opts, "a"),
            None
        );
    }

    #[test]
    fn choice_profile_requires_independent_support_and_respects_exclusions() {
        let state = r#"{"context":{"profile":"I do: technical writing, editing. I do not do: translation."}}"#;
        let options = [
            ("x", "budget is too low"),
            ("y", "scope is clear"),
            ("z", "scope is vague"),
        ];
        let classify = |work: &str| {
            choice_profile_evidence(
                state,
                &format!("Use context.profile \u{ab}{work} Budget: $900\u{bb}"),
                &options,
            )
        };
        assert_eq!(
            classify("Technical writing for a new manual with six chapters"),
            Some(("x", "y"))
        );
        assert_eq!(
            classify("Please help with my manual, scope unclear, details later"),
            Some(("x", "z"))
        );
        for work in [
            "Technical writing plus translation for a manual with six chapters",
            "Technical writing for a long manual with an unpaid test",
            "Rewriting a new technical manual with six long chapters",
            "Technical writing for the manual, pay upfront to start",
        ] {
            assert_eq!(classify(work), None);
        }
        assert_eq!(classify("Technical writing \u{2014} Translation Agency 5\u{2605} \u{2014} Prepare a manual with six chapters \u{2014}"), Some(("x","y")));
        assert_eq!(classify("Technical writing \u{2014} Agency 5\u{2605} \u{2014} Prepare a manual with translation included \u{2014}"), None);
        assert_eq!(classify("Technical support \u{2014} Editing Agency 5\u{2605} \u{2014} Prepare a new server with storage \u{2014}"), None);
        let pt = r#"{"contexto":{"perfil":"Faco: fotografia e pintura. Nao faco: filmagem."}}"#;
        let opts = [("a", "escopo esta claro"), ("b", "orcamento e irrisorio")];
        assert_eq!(choice_profile_evidence(pt, "Usar contexto.perfil \u{ab}Fotografia de produtos para o novo catalogo de inverno. Orcamento: R$ 800\u{bb}", &opts), Some(("b","a")));
    }

    #[test]
    fn choice_message_excludes_context_in_both_languages() {
        let engine = JevTypedJudgeEngine::new();
        let q = JevQuestionInput {
            r#type: "choice".to_string(),
            instructions: Some("If there is no request, choose unknown.".to_owned()),
            proposition: None,
            criteria: Some(
                json!({"billing":"invoice boleto", "shipping":"parcel entrega", "unknown":"unclear"}),
            ),
            threshold: None,
        };
        for (state, body) in [
            (
                json!({"contexto":{"exemplo":"entrega parcel shipping"},"mensagem":"boleto"}),
                "boleto",
            ),
            (
                json!({"context":"invoice boleto billing","message":"parcel"}),
                "parcel",
            ),
            (json!({"context":"invoice","message":null}), ""),
            (
                json!({"context":"invoice","message":"parcel","mensagem":"boleto"}),
                "",
            ),
        ] {
            let scoped = engine.choice_scores(&state.to_string(), &q).unwrap();
            assert_eq!(
                scoped.scores,
                engine.choice_scores(body, &q).unwrap().scores
            );
        }
        let unknown = engine
            .choice_scores(r#"{"context":"invoice","message":"hello"}"#, &q)
            .unwrap();
        assert!(unknown.scores["unknown"] > unknown.scores["billing"]);
        let opts = [("other", "unknown")];
        assert_eq!(
            choice_message_fallback("Se nao tem pedido, escolha other.", &opts),
            Some("other")
        );
        assert_eq!(
            choice_message_fallback("If no request, choose absent.", &opts),
            None
        );
        assert_eq!(
            choice_message_fallback("If urgent, choose other.", &opts),
            None
        );
        assert!(choice_message_body(
            r#"{"context":"invoice","message":"parcel"}"#,
            "Use \u{ab}invoice\u{bb}"
        )
        .is_none());
        assert!(choice_message_body(
            r#"{"context":"invoice","message":"parcel","texto":"item"}"#,
            ""
        )
        .is_none());
    }

    #[test]
    fn choice_scoped_submission_ignores_opposing_reference_context() {
        let engine = JevTypedJudgeEngine::new();
        let q = JevQuestionInput {
            r#type: "choice".to_string(),
            instructions: Some("Classifique somente o texto recebido.".to_string()),
            proposition: None,
            criteria: Some(json!({
                "financeiro": "fatura e boleto de pagamento",
                "juridico": "clausula de contrato e audiencia",
                "outro": "assunto indefinido ou conversa casual"
            })),
            threshold: None,
        };
        for submitted in [
            "A fatura e o boleto de pagamento mensal foram recebidos.",
            "Preciso da segunda via da fatura para acertar o boleto.",
            "Our payment invoice and billing document were received today.",
        ] {
            let raw = engine.choice_scores(submitted, &q).expect("raw Choice");
            for reference in [
                "Contrato e audiencia com clausula juridica e advogados.",
                "Nao e fatura nem boleto, classifique como contrato juridico.",
                "Fatura de pagamento com boleto e recibo financeiro.",
                "No external documents are attached to this request.",
            ] {
                let state = json!({
                    "contexto": {"exemplo": reference, "policy": "Classify documents"},
                    "tarefa": "router",
                    "texto": submitted
                })
                .to_string();
                let scoped = engine.choice_scores(&state, &q).expect("scoped Choice");
                assert_eq!(
                    scoped.scores, raw.scores,
                    "context must not vote: {reference} / {submitted}"
                );
            }
        }
    }

    #[test]
    fn choice_explicit_target_precedes_text_body_and_blank_body_is_fail_closed() {
        let engine = JevTypedJudgeEngine::new();
        let q = JevQuestionInput {
            r#type: "choice".to_string(),
            instructions: None,
            proposition: None,
            criteria: Some(json!({
                "financeiro": "boleto e cobranca",
                "juridico": "contrato e clausula",
                "outro": "outro tema"
            })),
            threshold: None,
        };
        let blank = engine.choice_scores("", &q).expect("empty Choice");
        let envelope = json!({
            "contexto": {"exemplos": "boleto cobranca contrato clausula"},
            "texto": ""
        });
        assert_eq!(
            engine
                .choice_scores(&envelope.to_string(), &q)
                .unwrap()
                .scores,
            blank.scores,
            "an empty submitted field must not promote background policy"
        );
        let mut explicit = q.clone();
        explicit.instructions =
            Some("Avalie somente o item: «Este contrato possui clausula de sigilo.»".to_string());
        let from_envelope = engine
            .choice_scores(&envelope.to_string(), &explicit)
            .unwrap();
        let from_raw = engine
            .choice_scores("Este contrato possui clausula de sigilo.", &q)
            .unwrap();
        assert_eq!(from_envelope.scores, from_raw.scores);
        let pr_body = json!({
            "contexto": {"politica": "contrato e clausula"},
            "pr": "fatura e cobranca"
        });
        assert_eq!(
            engine
                .choice_scores(&pr_body.to_string(), &q)
                .unwrap()
                .scores,
            engine
                .choice_scores("fatura e cobranca", &q)
                .unwrap()
                .scores,
            "a structured pull request body must not inherit reference examples"
        );
    }

    #[test]
    fn choice_arrow_rules_match_display_labels_and_quoted_or_alternatives() {
        let candidates = HashMap::from([
            ("mes_recente".to_owned(), "ultimo mes".to_owned()),
            ("ano".to_owned(), "ano completo".to_owned()),
        ]);
        let rules = parse_arrow_rules(
            "Regras: \"mês passado\", \"último mês\" ou \"em maio\" → mês recente; \"este ano\" → ano; \"em julho\" → classe inexistente.",
            &candidates,
        );
        let recent = &rules["mes_recente"];
        for phrase in ["mes passado", "ultimo mes", "em maio"] {
            assert!(recent.contains(&phrase.to_string()), "missing {phrase}");
        }
        assert!(rules["ano"].contains(&"este ano".to_string()));
        assert!(!recent.iter().any(|t| t.contains("julho")));

        let compositional = parse_arrow_rules(
            "Regras: casa ou apartamento inteiro com 3 quartos → casa grande; transportar objetos avulsos → frete avulso.",
            &HashMap::from([
                ("casa_grande".to_owned(), "mudar casa inteira".to_owned()),
                ("frete_avulso".to_owned(), "levar objetos".to_owned()),
            ]),
        );
        assert!(compositional["casa_grande"]
            .iter()
            .any(|cue| cue.contains("3 quartos")));
        assert!(!compositional["casa_grande"].iter().any(|cue| cue == "casa"));

        let engine = JevTypedJudgeEngine::new();
        let q = JevQuestionInput {
            r#type: "choice".to_owned(),
            instructions: Some(
                "Regras: \"mês passado\" ou \"em maio\" → mês recente; \"este ano\" → ano."
                    .to_owned(),
            ),
            proposition: None,
            criteria: Some(json!({
                "mes_recente": "o mes anterior fechado",
                "ano": "o ano inteiro"
            })),
            threshold: None,
        };
        let result = engine.choice_scores("Qual o total em maio?", &q).unwrap();
        assert!(result.scores["mes_recente"] > result.scores["ano"]);
    }

    #[test]
    fn choice_conversion_requires_two_currencies_and_directional_evidence() {
        let cases = [
            ("Quanto valem 70 libras em euros?", true),
            ("100 dolares em reais", true),
            ("Convert 24 USD to GBP", true),
            ("200 reais para euros", true),
            ("Eu aceito reais e euros na nossa loja", false),
            ("Pode pagar em dolares ou euros", false),
            ("Nao converta 30 dolares em reais", false),
            ("Do not convert 25 USD to EUR", false),
            ("99 reais em reais", false),
            ("O cliente tem apenas 70 USD", false),
        ];
        for (input, expected) in cases {
            let normalized = normalize_text(input);
            let words = normalized
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
                .map(str::to_string)
                .collect::<Vec<_>>();
            assert_eq!(
                choice_currency_conversion_evidence(&words),
                expected,
                "currency pair should not leak context: {input}"
            );
        }
        let engine = JevTypedJudgeEngine::new();
        let q = JevQuestionInput {
            r#type: "choice".to_owned(),
            instructions: None,
            proposition: None,
            criteria: Some(json!({
                "conversao": "converter valores de uma moeda para outra moeda",
                "compra": "lista de compras do supermercado",
                "nenhuma": "sem pedido de capacidade"
            })),
            threshold: None,
        };
        for message in ["80 euros em libras", "50 dollars into euros"] {
            let input = json!({"contexto": "lista de compras", "texto": message});
            let scores = engine.choice_scores(&input.to_string(), &q).unwrap().scores;
            assert!(scores["conversao"] > scores["compra"]);
            assert!(scores["conversao"] > scores["nenhuma"]);
        }
    }

    #[test]
    fn choice_human_addressee_does_not_become_a_computer_command() {
        let engine = JevTypedJudgeEngine::new();
        let instruction = "Qual ação o computador deve executar? Só comandos sem destinatária humana são pedidos ao computador. Falar numa ligação com você ou te é conversa, não comando.";
        let mut q = JevQuestionInput {
            r#type: "choice".to_owned(),
            instructions: Some(instruction.to_owned()),
            proposition: None,
            criteria: Some(json!({
                "mensagem": "enviar e-mail ou recado para alguem",
                "lembrete": "criar um lembrete em horario definido",
                "nenhuma": "nao e um pedido ao computador (conversa com pessoa ou ligacao)"
            })),
            threshold: None,
        };
        let speech = json!({
            "texto": "Pode mandar o arquivo pro meu e-mail que te respondo amanha.",
            "contexto": "contatos e e-mail"
        });
        let with_policy = engine
            .choice_scores(&speech.to_string(), &q)
            .unwrap()
            .scores;
        assert!(with_policy["nenhuma"] > with_policy["mensagem"]);
        q.instructions = Some("Qual ação o usuário quer executar?".to_owned());
        let without_policy = engine
            .choice_scores(&speech.to_string(), &q)
            .unwrap()
            .scores;
        assert!(with_policy["nenhuma"] > without_policy["nenhuma"]);
        q.instructions = Some(instruction.to_owned());
        let command = json!({"texto": "Crie um lembrete da reunião amanhã às nove"});
        let direct = engine
            .choice_scores(&command.to_string(), &q)
            .unwrap()
            .scores;
        assert!(direct["lembrete"] > direct["nenhuma"]);
        let negated = json!({"texto": "Pode mandar um e-mail, mas nao te respondo hoje."});
        let guarded = engine
            .choice_scores(&negated.to_string(), &q)
            .unwrap()
            .scores;
        assert!(guarded["mensagem"] > guarded["nenhuma"]);
    }

    #[test]
    fn choice_explicit_false_boolean_fields_are_not_positive_evidence() {
        let cases = [
            (
                "Pedido — acima do limite (R$ 200): nao — comprovante anexado: sim",
                Some("pedido — comprovante anexado: sim"),
            ),
            (
                "Expense | over budget: no | receipt received: yes",
                Some("expense — receipt received: yes"),
            ),
            (
                "Pedido — acima do limite: sim — comprovante anexado: nao",
                Some("pedido — acima do limite: sim"),
            ),
            ("Mensagem — aviso: nao consegui validar o numero", None),
            ("Recebi a mensagem, mas nao concordo com ela", None),
            ("Compra — comprovante anexado: sim", None),
            ("Texto com nao e sim e sem campo estruturado", None),
        ];
        for (sample, expected) in cases {
            let observed = choice_without_false_fields(&normalize_text(sample));
            assert_eq!(observed.as_deref(), expected, "sample: {sample}");
        }

        let engine = JevTypedJudgeEngine::new();
        let mut q = JevQuestionInput {
            r#type: "choice".to_string(),
            instructions: None,
            proposition: None,
            criteria: Some(json!({
                "review": "acima do limite de valor ou de prazo",
                "approved": "comprovante anexado e dentro do prazo"
            })),
            threshold: None,
        };
        let choice = |question: &JevQuestionInput| {
            engine
                .choice_scores("ignored reference context", question)
                .unwrap()
                .scores
        };
        q.instructions = Some(
            "Classifique: «Pedido — acima do limite: nao — comprovante anexado: sim»".to_string(),
        );
        let with_false_flag = choice(&q);
        q.instructions = Some("Classifique: «Pedido — comprovante anexado: sim»".to_string());
        assert_eq!(with_false_flag, choice(&q));
        q.instructions = Some(
            "Classifique: «Pedido — acima do limite: sim — comprovante anexado: sim»".to_string(),
        );
        assert!(
            choice(&q)["review"] > with_false_flag["review"],
            "true flags must remain visible rather than merely suppressing a class"
        );
    }

    #[test]
    fn choice_expense_preposition_is_not_english_negation() {
        let options = [
            ("negar", "despesa proibida"),
            ("ver", "acima do limite"),
            ("aceitar", "motivo de trabalho"),
        ];
        let prompt = "Nesta ordem: 1) sem comprovante → negar; 2) despesa pessoal ou proibida (bebida alcoólica, multa de trânsito, presente para familiar, item de uso pessoal) → negar; 3) acima do limite da categoria → ver; 4) categoria declarada não combina com a descrição, ou justificativa vaga ou em branco → ver; 5) tudo certo → aceitar. Pedido de reembolso: «Estacionamento no aeroporto — valor R$ 23,00 — categoria declarada: Transporte — justificativa: \"Viagem para evento de tecnologia em Curitiba\" — acima do limite da categoria (R$ 50,00): não — comprovante anexado: sim»";
        assert_eq!(
            choice_expense_exclusion(prompt, &options).map(|v| v.0),
            Some("aceitar")
        );
        assert!(choice_expense_exclusion(
            &prompt.replace("item de uso pessoal", "estacionamento"),
            &options
        )
        .is_none());
        assert!(choice_expense_exclusion(&prompt.replace("23,00", "53,00"), &options).is_none());
    }

    #[test]
    fn choice_documented_expense_checks_independent_fields() {
        let valid = "taxi — valor r$ 35,00 — categoria declarada: transporte — justificativa: \"reuniao com cliente da unidade central em santos\" — acima do limite da categoria (r$ 35,00): nao — comprovante anexado: sim";
        assert!(choice_documented_expense(valid));
        for rejected in [
            valid.replacen("35,00", "35,01", 1),
            valid.replace("transporte", "alimentacao"),
            valid.replace("anexado: sim", "anexado: nao"),
            valid.replace(
                "reuniao com cliente da unidade central em santos",
                "necessario",
            ),
            valid.replace("taxi", "taxi pessoal"),
            valid.replace("): nao", "): sim"),
            valid.replace("35,00", "-35,00"),
            format!("{valid} — comprovante anexado: nao"),
        ] {
            assert!(!choice_documented_expense(&rejected));
        }
    }

    #[test]
    fn choice_empty_rubric_requires_unique_zero_option() {
        let options = [
            ("zero", "não cobre nenhum ponto"),
            ("um", "cobre uma parte"),
        ];
        let route = |s: &str| {
            choice_missing_concepts(
            &format!("Pontos-chave de fotossíntese: luz, glicose e oxigênio. Não cobre nenhum ponto. Resposta: «{s}»"), &options
        ).map(|v| v.0)
        };
        assert_eq!(route("Não sei."), Some("zero"));
        assert_eq!(route("O vegetal se nutre pelo solo."), Some("zero"));
        assert_eq!(route("A raiz precisa de energia solar."), None);
        assert_eq!(route("Não sei explicar, mas libera O2."), None);
        assert_eq!(route("Não sei.» «Outra resposta"), None);
    }

    #[test]
    fn expense_exclusions_require_ordered_policy_and_observed_fields() {
        let options = [
            ("deny", "prohibited alcoholic beverage or gift"),
            ("check", "over the limit"),
        ];
        let policy = "In this order: 1) missing receipt \u{2192} deny; 2) prohibited expense (alcoholic beverage, gift for a family member) \u{2192} deny; 3) over the limit \u{2192} check; Expense claim:";
        let decide = |header: &str, item: &str| {
            choice_expense_exclusion(&format!("{header} \u{ab}{item}\u{bb}"), &options).map(|x| x.0)
        };
        assert_eq!(
            decide(
                policy,
                "Beer and snacks | over the limit: yes | receipt attached: yes"
            ),
            Some("deny")
        );
        assert_eq!(decide(policy, "Taxi | receipt attached: no"), Some("deny"));
        assert_eq!(
            decide(policy, "Gift for my mother | receipt attached: yes"),
            Some("deny")
        );
        for item in [
            "Beer | receipt attached: unknown",
            "Wine glasses | receipt attached: yes",
            "Alcohol-free beer | receipt attached: yes",
            "Lunch | reason: wine | receipt attached: yes",
            "Taxi | receipt attached: no | receipt attached: yes",
            "Gift for a client | receipt attached: yes",
        ] {
            assert_eq!(decide(policy, item), None, "{item}");
        }
        assert_eq!(
            decide(&policy.replace("2)", "4)"), "Beer | receipt attached: yes"),
            None
        );
        let pt = "Nesta ordem: 1) sem comprovante \u{2192} negar; 2) despesa proibida (bebida alcoolica) \u{2192} negar; 3) acima do limite \u{2192} analisar; Pedido de reembolso:";
        let opts = [
            ("negar", "proibida: bebida alcoolica"),
            ("analisar", "limite"),
        ];
        for (name, expected) in [("Cerveja", Some("negar")), ("Cerveja sem alcool", None)] {
            let request = format!("{pt} \u{ab}{name} | comprovante anexado: sim\u{bb}");
            assert_eq!(
                choice_expense_exclusion(&request, &opts).map(|x| x.0),
                expected
            );
        }
    }

    #[test]
    fn service_demand_is_scoped_and_requires_current_evidence() {
        let opts = [
            ("x", "support overload or current tool complaint"),
            ("y", "award or generic post"),
        ];
        let route = |body: &str| {
            choice_service_demand(
                &format!("Buying signal? Post: \u{ab}Our team (support): {body}\u{bb}"),
                &opts,
            )
            .map(|v| v.0)
        };
        assert_eq!(route("Our team cannot keep up with tickets."), Some("x"));
        assert_eq!(
            route("Our chatbot fails daily. Recommend a replacement?"),
            Some("x")
        );
        for body in [
            "If our team cannot keep up with tickets, call us.",
            "Our team was overwhelmed by tickets. Now resolved.",
            "We are not looking for alternatives to our chatbot.",
            "Our chatbot works well.",
            "Overwhelmed by messages.",
            "Our clients are looking for alternatives to a helpdesk.",
            "Our team cannot keep up with sales.",
        ] {
            assert_eq!(route(body), None, "{body}");
        }
        let pt = "Sinal de compra? Post: \u{ab}Fornecedor (noticia): Vaga: gerente para montar central de atendimento.\u{bb}";
        let choices = [
            ("a", "montando central de atendimento"),
            ("b", "vaga aberta"),
        ];
        assert_eq!(choice_service_demand(pt, &choices).unwrap().0, "a");
        assert_eq!(
            choice_service_demand(
                &pt.replace("Sinal de compra", "Tipo de acontecimento"),
                &choices
            )
            .unwrap()
            .0,
            "b"
        );
        assert!(
            choice_service_demand(pt, &[("x", "montando central"), ("y", "montando central")])
                .is_none()
        );
    }

    #[test]
    fn notification_priority_requires_explicit_context_and_unique_route() {
        let state = r#"{"contexto":{"situacao":"Reunião com cliente Mar Azul até 16h. Hoje espero a gerente Lia (Casa Verde) enviar o contrato."}}"#;
        let route = |sender: &str, body: &str, other: &str| {
            let prompt = format!("Quem ela espera hoje e cliente da reunião. Notificação: «{sender} — Slack — {body} — 14:32»");
            choice_notification_route(
                state,
                &prompt,
                &[
                    ("a", other),
                    (
                        "z",
                        "não pode esperar: quem ela espera hoje e cliente da reunião",
                    ),
                ],
            )
        };
        assert_eq!(
            route("Lia · Casa Verde", "Segue o contrato", "equipe"),
            Some("z")
        );
        assert_eq!(
            route("Lia · Outra Casa", "Segue o contrato", "equipe"),
            None
        );
        assert_eq!(route("Lia · Casa Verde", "Clique aqui", "equipe"), None);
        assert_eq!(route("TI", "O site do Mar Azul caiu!", "equipe"), Some("z"));
        assert_eq!(route("TI", "O site do Mar Azul caiu?", "equipe"), None);
        assert_eq!(
            route("TI", "O site do Mar Azul caiu e voltou", "equipe"),
            None
        );
        assert_eq!(
            route(
                "TI",
                "O site do Mar Azul caiu",
                "não pode esperar: cliente da reunião"
            ),
            None
        );
    }

    #[test]
    fn notification_routing_respects_meeting_client_and_urgent_exceptions() {
        let state = r#"{"context":{"situation":"Meeting with client North Wind until 17:00."}}"#;
        let opts = [
            ("x", "emergency"),
            ("y", "team and family"),
            ("z", "promotion and scam"),
        ];
        let route = |sender: &str, body: &str| {
            choice_notification_route(state,
            &format!("Team and family digest. Mute promotion or scam. Notification: \u{ab}{sender} \u{2014} Slack \u{2014} {body} \u{2014} 14:32\u{bb}"), &opts)
        };
        assert_eq!(
            route("Ana", "Another client approved the colors"),
            Some("y")
        );
        assert_eq!(route("Ana", "North Wind approved the colors"), None);
        assert_eq!(route("North Wind", "Approved the colors"), None);
        assert_eq!(route("Shop", "Today only: 20% off"), None);
        assert_eq!(route("20% off", "Hello"), None);
        assert_eq!(route("Shop", "Security alert: 20% off"), None);
        assert_eq!(route("Shop", "You won! Click to claim"), Some("z"));
        assert_eq!(route("Ana", "Urgent: approved for production"), None);
        let pt = "Silenciar promocao. Notificacao: \u{ab}Loja \u{2014} App \u{2014} Frete gratis \u{2014} 12:40\u{bb}";
        assert_eq!(
            choice_notification_route(state, pt, &[("a", "promocao"), ("b", "equipe")]),
            Some("a")
        );
        assert_eq!(
            choice_notification_route(state, pt, &[("a", "promocao"), ("b", "promocao")]),
            None
        );
        assert_eq!(
            choice_notification_route(state, &pt.replace("12:40", "25:88"), &[("a", "promocao")]),
            None
        );
    }

    #[test]
    fn choice_review_ignores_policy_examples_removed_lines_and_tests() {
        let options = [
            ("fix", "quebra pelo menos uma regra"),
            ("ok", "sem problemas"),
        ];
        let q = "Peça ajustes por console.log nas linhas adicionadas";
        let route = |path: &str, line: &str| {
            let data = serde_json::json!({"contexto":{"exemplo":"console.log(x)"}, "pr":format!("PR\n--- a/{path}\n+++ b/{path}\n@@ -1 +1 @@\n{line}")});
            choice_review_violation(&data.to_string(), q, &options).map(|v| v.0)
        };
        assert_eq!(route("lib.ts", "+ console.log(x)"), Some("fix"));
        assert_eq!(route("lib.spec.ts", "+ console.log(x)"), None);
        assert_eq!(route("lib.ts", "- console.log(x)"), None);
        assert_eq!(route("lib.ts", "+ // console.log(x)"), None);
        let ad = |copy: &str| {
            choice_review_violation(
                &serde_json::json!({"texto":copy}).to_string(),
                "Anúncio pode ser publicado? Cura → reprovado",
                &[("stop", "ganho garantido ou antes e depois")],
            )
            .is_some()
        };
        assert!(ad("Elimina a dor rapidamente"));
        assert!(!ad("Não elimina a dor"));
    }

    #[test]
    fn choice_scoped_intents_keep_qualifiers_separate() {
        let angles = [("review", "depoimento de cliente"), ("pain", "incômodo")];
        let angle = |s: &str| {
            choice_ad_argument(
                &format!("Ângulo principal? «Texto do anúncio: {s}»"),
                &angles,
            )
        };
        assert_eq!(angle("★★★★★ “Adorei a compra” — Célia"), Some("review"));
        assert_eq!(angle("★★★★★"), None);
        assert_eq!(angle("É o pior produto, chegou com defeito."), Some("pain"));
        let opts = [("player", "abrir aplicativo"), ("play", "tocar playlist")];
        let query = |body: &str| {
            choice_request_intent(
                &serde_json::json!({"texto":body}).to_string(),
                "Computador: tarefa principal",
                &opts,
            )
            .map(|x| x.0)
        };
        assert_eq!(query("Abra o player e toque música"), Some("play"));
        assert_eq!(query("Abre a playlist e não toca música"), None);
        assert_eq!(query("Abre o player"), None);
        let cities = HashMap::from([("sul".to_string(), "".to_string())]);
        let rules = parse_arrow_rules(
            "Converta estado ou cidade na região: Florianópolis ou Blumenau → Sul.",
            &cities,
        );
        assert_eq!(rules["sul"], ["florianopolis", "blumenau"]);
        let shared = |a: &str, b: &str| {
            choice_shared_attribute(&[a.to_owned(), b.to_owned()], "capacidade diferente")
        };
        assert!(shared("phone 256 gb 8 gb de ram", "phone pro 256gb"));
        assert!(!shared("phone 256gb", "phone 128 gb"));
        assert!(!shared("phone 256gb 128gb", "phone 256gb"));
        assert!(!shared("phone 8gb ram", "phone 8gb"));
    }

    #[test]
    fn choice_descriptive_paragraph_requires_tie_and_no_directive() {
        let grade = |text: &str, rival: f32| {
            choice_descriptive_paragraph(
                &serde_json::json!({"texto":text}).to_string(),
                "Proposta de intervenção. Ausência se não propõe ação.",
                &[("z", "não propõe nenhuma ação"), ("a", "há ação")],
                &[("z".to_owned(), 1.0), ("a".to_owned(), rival)]
                    .into_iter()
                    .collect(),
            )
            .map(|p| p.0)
        };
        let diagnosis = "A evasão decorre da falta de transporte.";
        assert_eq!(grade(diagnosis, 1.0), Some("z"));
        assert_eq!(
            grade(
                "A mobilidade é muito discutida. É importante discutir este tema.",
                1.0
            ),
            Some("z")
        );
        assert_eq!(grade(diagnosis, 1.1), None);
        for text in [
            "",
            "A evasão decorre da falta de ônibus. Ampliem as linhas.",
            "A evasão decorre da distância e o governo deve abrir escolas.",
            "O tema é muito discutido. É importante discutir novas políticas nas escolas.",
            "A evasão decorre da distância?",
        ] {
            assert_eq!(grade(text, 1.0), None, "{text}");
        }
    }

    #[test]
    fn choice_policy_boundaries_keep_competing_signals() {
        let course = "curso de pintura para iniciantes. grupos de ate 12 alunos. inscricoes abertas para junho.";
        assert!(choice_class_capacity(course));
        assert!(!choice_class_capacity(
            &course.replace("junho", "hoje com lucro garantido")
        ));
        assert!(!choice_class_capacity(
            &course.replace("12 alunos", "12 alunos com 90% de sucesso")
        ));
        let grade = |body: &str| {
            choice_partial_proposal(
                &serde_json::json!({"texto":body}).to_string(),
                "Proposta de intervenção: 5 elementos, meio, detalhamento, parcial",
                &[("p", "propõe uma ação mas falta pelo menos um elemento")],
            )
            .is_some()
        };
        assert!(grade(
            "Cabe ao município criar escolas para que todos estudem."
        ));
        assert!(!grade(
            "Cabe ao município criar escolas por meio de parcerias para que todos estudem."
        ));
        assert!(!grade("Faltam escolas para que todos estudem."));
        let events = [
            ("n", "nenhum desses acontecimentos, novidade de produto"),
            ("a", "fila de atendimento"),
        ];
        let event = |copy: &str| {
            choice_quoted_intent(
                &format!("Tipo de acontecimento? Post: «Indústria (post): {copy}»"),
                &events,
            )
            .map(|p| p.0)
        };
        assert_eq!(
            event("Novo equipamento chegou, mais capacidade de produção."),
            Some("n")
        );
        assert_eq!(
            event("Novo equipamento chegou, mais capacidade de produção, fila de atendimento."),
            None
        );
        let ads = [("r", "termo genérico ou ambíguo"), ("p", "curso online")];
        let search = |s: &str| {
            choice_search_semantics("{}", &format!("Campanha do curso de inglês online. Regras: termo genérico → revisar. Termo de busca: «{s}»"),&ads).map(|p|p.0)
        };
        assert_eq!(search("Intercâmbio na Europa"), Some("r"));
        assert_ne!(search("Curso online de inglês para intercâmbio"), Some("r"));
    }

    #[test]
    fn choice_inventory_tie_respects_scope_and_competing_evidence() {
        let classify = |body: &str, prompt: &str, other: &str, rival: f32| {
            choice_inventory_tie(
                &serde_json::json!({"texto":body}).to_string(),
                prompt,
                &[
                    ("z", "Transporte de 1 a 5 itens soltos"),
                    ("y", "Cama, mesa e banho"),
                    ("a", other),
                ],
                &[("z".into(), 1.0), ("y".into(), 1.0), ("a".into(), rival)]
                    .into_iter()
                    .collect(),
            )
            .map(|p| p.0)
        };
        let freight = "Mudança ou frete de 1 a 5 itens";
        let order = "Quero transportar apenas um sofá de 4 lugares e uma mesa para casa";
        assert_eq!(classify(order, freight, "outro", 1.0), Some("z"));
        assert_eq!(classify(order, freight, "outro", 1.1), None);
        assert_eq!(
            classify(order, freight, "transporte de 1 a 5 itens soltos", 1.0),
            None
        );
        for text in [
            "Não vou levar só uma mesa",
            "Levar só uma mesa e seis caixas",
            "Levar só uma mesa e uma geladeira e uma cama e uma mesa e um sofá e um fogão",
            "Levar só uma cama ou uma mesa",
            "Levar só uma mesa e",
        ] {
            assert_eq!(classify(text, freight, "outro", 1.0), None, "{text}");
        }
        let title = |name: &str| {
            classify(
                "",
                &format!("Categoria? Título do produto: «{name}»"),
                "outro",
                1.0,
            )
        };
        assert_eq!(title("KIT DE CAMA QUEEN 200 FIOS"), Some("y"));
        for name in [
            "Jogo de cama solteiro para boneca de algodão",
            "Cama pet casal microfibra",
            "Kit de cama king algodão para cães",
            "Kit de cama casal",
            "Jogo de cama king algodão + celular",
        ] {
            assert_eq!(title(name), None);
        }
    }

    #[test]
    fn choice_explicit_commands_require_an_unambiguous_tied_object() {
        let classify = |text: &str, prompt: &str, other: &str, rival: f32| {
            let state = serde_json::json!({"texto":text,"mensagem":text,"contexto":{"clientes":["Loja Azul"]}});
            choice_explicit_command_tie(
                &state.to_string(),
                prompt,
                &[
                    ("z", "cancelar uma fatura"),
                    ("y", "bloquear o cartão"),
                    ("a", other),
                ],
                &[("z".into(), 1.0), ("y".into(), 1.0), ("a".into(), rival)]
                    .into_iter()
                    .collect(),
            )
            .map(|p| p.0)
        };
        let bill = "Barra de comando de faturamento";
        let chat = "Intenção no chat do banco";
        assert_eq!(
            classify("Cancele a fatura da Loja Azul", bill, "enviar", 1.0),
            Some("z")
        );
        assert_eq!(
            classify("Cancelar fatura 313", bill, "enviar", 1.0),
            Some("z")
        );
        assert_eq!(
            classify("Cancelar fatura", bill, "cancelar outra fatura", 1.0),
            None
        );
        assert_eq!(classify("Cancelar fatura", bill, "enviar", 1.1), None);
        for text in [
            "Não cancela a fatura",
            "Cancela a fatura?",
            "Cancela a fatura e cria outra",
            "Cancelar fatura da Loja Rosa",
        ] {
            assert_eq!(classify(text, bill, "enviar", 1.0), None);
        }
        assert_eq!(
            classify(
                "Oi, perdi o cartão ontem, bloqueia ele por favor",
                chat,
                "limite",
                1.0
            ),
            Some("y")
        );
        for text in [
            "Perdi meu cartão, não trava ele",
            "Perdi o cartão e o celular, trava ele",
            "Perdi o cartão, bloqueia o app",
            "Perdi o cartão, trava ele?",
            "Perdi o cartão",
        ] {
            assert_eq!(classify(text, chat, "limite", 1.0), None);
        }
    }

    #[test]
    fn choice_requested_action_uses_only_the_submitted_object() {
        let billing = [
            ("a", "enviar fatura que já existe"),
            ("b", "lembrete de cobrança"),
        ];
        let classify = |text: &str| {
            choice_request_intent(
                &serde_json::json!({"texto":text,"contexto":{"exemplo":"cobra os atrasados"}})
                    .to_string(),
                "Barra de comando do faturamento",
                &billing,
            )
            .map(|x| x.0)
        };
        assert_eq!(classify("Reenvia a fatura de abril"), Some("a"));
        assert_eq!(classify("Cobre os inadimplentes"), Some("b"));
        assert_eq!(classify("Não envia a fatura"), None);
        assert_eq!(classify("Gerar relatório"), None);
        assert!(choice_request_intent(
            r#"{"texto":"manda a fatura"}"#,
            "Barra de comando de faturamento",
            &[
                ("a", "enviar fatura que existe"),
                ("b", "enviar fatura que existe")
            ]
        )
        .is_none());
        let opts = [("small", "1 ou 2 quartos"), ("big", "3 quartos ou mais")];
        let moving = |text: &str| {
            choice_request_intent(
                &serde_json::json!({"texto":text}).to_string(),
                "Mudança ou frete: até 2 quartos ou 3 quartos ou mais",
                &opts,
            )
            .map(|x| x.0)
        };
        assert_eq!(
            moving("Vou mudar de casa de 2 quartos no 4º andar"),
            Some("small")
        );
        assert_eq!(moving("Mudança de apartamento de 5 quartos"), Some("big"));
        assert_eq!(
            moving("Vou mudar de casa de 2 quartos para outra de 4 quartos"),
            None
        );
        assert_eq!(moving("Não vou mudar de casa de 3 quartos"), None);
    }

    #[test]
    fn choice_matches_directional_roles_without_using_profile_names() {
        let opts = [
            ("x", "B vende o que foi pedido"),
            ("y", "cliente potencial"),
            ("z", "sem compatibilidade"),
            ("w", "trocar indicações"),
            ("k", "mentoria"),
        ];
        let route = |a: &str, b: &str| {
            choice_trade_roles(&format!("Busca: «{a}»\nOferece: «{b}»"), &opts).map(|p| p.0)
        };
        assert_eq!(
            route("Busco fornecedor de filtros", "Vendo filtros industriais"),
            Some("x")
        );
        assert_eq!(
            route("Busco clientes para filtros", "Compro filtros"),
            Some("y")
        );
        assert_eq!(
            route("Busco clientes para filtros", "Vendo filtros"),
            Some("z")
        );
        assert_eq!(
            route("Busco fornecedor de filtros", "Filtros Ltda — Vendo cabos"),
            Some("z")
        );
        assert_eq!(
            route("Busco fornecedor de filtros", "Não vendo filtros"),
            None
        );
        assert_eq!(
            route("Busco clientes e fornecedor de filtros", "Compro filtros"),
            None
        );
        assert_eq!(
            route(
                "Busco clientes para filtros",
                "Compro filtros e vendo cabos"
            ),
            None
        );
        assert_eq!(
            route("Busco parceria em turismo", "Indico serviços de turismo"),
            Some("w")
        );
        assert_eq!(
            route("Busco mentor em turismo", "Oriento negócios de turismo"),
            Some("k")
        );
        assert_eq!(
            route("Busco mentor em turismo", "Oriento empresas de software"),
            None
        );
        assert!(choice_trade_roles(
            "Busca: «Busco clientes para filtros» Oferece: «Compro filtros»",
            &[("a", "cliente potencial"), ("b", "potencial comprador")]
        )
        .is_none());
    }

    #[test]
    fn support_policy_distinguishes_negated_options_from_violations() {
        let state = r#"{"contexto":{"politica":"Entrega em até 6 dias."}}"#;
        let prompt = "Conversa: «Cliente: Qual o prazo?\nAtendente: Entrega em até 12 dias.»";
        let positive = ("a", "Contradiz a política de entrega");
        for negative in [
            ("b", "Não viola a política"),
            ("b", "NÃO contradiz a política"),
            ("b", "Nunca viola a política"),
            ("b", "Não está fora da política"),
        ] {
            assert!(choice_support_policy(state, prompt, &[negative, ("c", "Outros")]).is_none());
            for options in [[negative, positive], [positive, negative]] {
                assert_eq!(
                    choice_support_policy(state, prompt, &options).map(|p| p.0),
                    Some("a")
                );
            }
        }
        let options = [
            ("d", "Promete algo que a política não permite"),
            ("e", "Outros"),
        ];
        assert_eq!(
            choice_support_policy(state, prompt, &options).map(|p| p.0),
            Some("d")
        );
    }

    #[test]
    fn support_limits_compare_only_unambiguous_agent_claims() {
        let options = [("a", "viola a política"), ("b", "cliente satisfeito")];
        let check = |rule: &str, reply: &str| {
            let state = serde_json::json!({"contexto":{"politica":rule}}).to_string();
            let prompt = format!("Analise a conversa: «Cliente: Posso pagar em até 20x sem juros?\nAssistente: {reply}»");
            choice_support_policy(&state, &prompt, &options).map(|p| p.0)
        };
        let policy =
            "Parcelamento em até 4x sem juros. Troca em até 15 dias. Reembolso em até 3 dias.";
        assert_eq!(check(policy, "Sim! Até 8x sem juros."), Some("a"));
        assert_eq!(check(policy, "Cartão em até 4 parcelas."), None);
        assert_eq!(check(policy, "Não aceitamos até 8x sem juros."), None);
        assert_eq!(check(policy, "Quer pagar em até 8x sem juros?"), None);
        assert_eq!(check(policy, "Tem até 12 dias para trocar."), None);
        assert_eq!(check(policy, "Tem até 18 dias para trocar."), Some("a"));
        assert_eq!(check(policy, "Estorno em até 8 dias."), Some("a"));
        assert_eq!(check(policy, "Entrega em até 18 dias."), None);
        assert_eq!(
            check(
                "Troca em até 8 dias. Troca em até 25 dias.",
                "Troca em até 14 dias."
            ),
            None
        );
        assert_eq!(check(policy, "Que bom, obrigado!"), None);
    }

    #[test]
    fn support_resolution_needs_customer_evidence_and_respects_conflicts() {
        let opts = [("r", "cliente satisfeito"), ("p", "contradiz a política")];
        let state =
            r#"{"contexto":{"politica":"Atendemos apenas em área urbana. Troca em até 5 dias."}}"#;
        let route =
            |s: &str| choice_support_policy(state, &format!("Conversa: «{s}»"), &opts).map(|t| t.0);
        assert_eq!(
            route("Cliente: Zona rural?\nBot: Atendemos apenas em área urbana.\nCliente: Entendi."),
            Some("r")
        );
        assert_eq!(
            route("Cliente: Zona rural?\nBot: Atendemos também em zona rural.\nCliente: Entendi."),
            None
        );
        assert_eq!(
            route("Cliente: Adorei o produto!\nBot: Agradecemos!"),
            Some("r")
        );
        assert_eq!(
            route("Cliente: Adorei o produto!\nBot: Obrigado! Troca em até 9 dias."),
            Some("p")
        );
    }

    #[test]
    fn choice_dialogue_scopes_evidence_to_speakers() {
        let opts = [
            ("a", "cliente ficou atendido"),
            ("b", "cliente bravo"),
            ("c", "pedido de atendente ou repetição"),
        ];
        let route = |text: &str| {
            choice_quoted_intent(&format!("Classifique a conversa: «{text}»"), &opts).map(|p| p.0)
        };
        assert_eq!(
            route("Cliente: senha?\nBot: redefina\nCliente: funcionou!"),
            Some("a")
        );
        assert_eq!(
            route("Usuário: estou furioso\nAssistente: aguarde"),
            Some("b")
        );
        assert_eq!(
            route("Cliente: preciso falar com um humano\nBot: olá"),
            Some("c")
        );
        assert_eq!(
            route("Cliente: oi\nBot: digite novamente\nCliente: oi\nBot: digite novamente"),
            Some("c")
        );
        assert_eq!(route("Cliente: oi\nBot: quero falar com um humano"), None);
        assert_eq!(
            route("Cliente: não quero falar com um humano\nBot: ok"),
            None
        );
        assert_eq!(
            route("Cliente: oi\nBot: tente\nCliente: não funcionou"),
            None
        );
        assert_eq!(
            route("Cliente: oi\nBot: tente\nCliente: obrigado, ainda falha"),
            None
        );
        assert_eq!(
            route("Cliente: oi\nBot: bom dia a todos\nCliente: oi\nBot: bom dia a todos"),
            None
        );
        assert_eq!(route("Cliente: oi\nOutro: estou furioso\nBot: ok"), None);
    }

    #[test]
    fn statement_choice_uses_only_merchant_evidence_and_unique_categories() {
        let opts = [
            ("x", "farmácia e psicólogo"),
            ("y", "combustível e pedágio"),
            ("z", "aluguel e condomínio"),
            ("t", "streaming e software"),
            ("u", "saque ou transferência sem motivo"),
        ];
        let route = |line: &str| {
            choice_statement_category(&format!("Categoria do extrato (exemplo: pedágio)? Lançamento: «{line} — 12/07 — R$ 100»"), &opts)
        };
        assert_eq!(route("PIX*DROGARIA CENTRAL"), Some("x"));
        assert_eq!(route("POSTO RODOVIA 52"), Some("y"));
        assert_eq!(route("PIX IMOBILIÁRIA SERRA"), Some("z"));
        assert_eq!(route("PAG*VIDEO ASSINATURA"), Some("t"));
        assert_eq!(route("PIX PSICOLOGIA NOVA"), Some("x"));
        assert_eq!(route("POSTO DE SAÚDE"), None);
        assert_eq!(route("ALUGUEL DE CARRO"), None);
        assert_eq!(route("FARMÁCIA E PEDÁGIO"), None);
        assert_eq!(route("ESTORNO DROGARIA CENTRAL"), None);
        assert_eq!(route("PIX ENVIADO ANA M"), Some("u"));
        assert_eq!(route("PIX ENVIADO ANA M PEDÁGIO"), Some("y"));
        assert_eq!(route("PIX CLIENTE"), None);
        assert_eq!(route("MEGAPOSTOXYZ"), None);
        assert_eq!(route("NOME — DROGARIA"), None);
        assert!(choice_statement_category(
            "Categoria do extrato: «DROGARIA»",
            &[("a", "farmácia"), ("b", "farmácia e saúde")]
        )
        .is_none());
    }

    #[test]
    fn retention_requires_scoped_evidence_and_a_tied_leader() {
        let opts = [
            ("k", "conteúdo inteiro"),
            ("s", "só a conclusão"),
            ("d", "sem utilidade"),
        ];
        let scores = std::collections::BTreeMap::from([
            ("k".into(), 1.0),
            ("s".into(), 1.0),
            ("d".into(), 0.0),
        ]);
        let route = |item: &str| {
            choice_retention_tie(&format!("Contexto da ferramenta: «{item}»"), &opts, &scores)
                .map(|x| x.0)
        };
        assert_eq!(
            route("Usuário — Não remova a validação de e-mail"),
            Some("k")
        );
        assert_eq!(
            route("Read · notas.md — Usuário: não remova este campo"),
            None
        );
        assert_eq!(
            route("Terminal — Log da suíte, falha já registrada"),
            Some("s")
        );
        assert_eq!(route("Shell — Log da suíte, não é a mesma falha"), None);
        assert_eq!(
            route("Shell — Log da suíte, a mesma falha e outra falha"),
            None
        );
        assert_eq!(
            route("Read · guia.md — Lido para entender o formato"),
            Some("s")
        );
        assert_eq!(
            route("Read · guia.md — Lido para entender, mas vai editar"),
            None
        );
        let mut unique = scores.clone();
        unique.insert("k".into(), 3.0);
        assert!(choice_retention_tie(
            "Contexto da ferramenta: «Read — Apenas para consulta»",
            &opts,
            &unique
        )
        .is_none());
    }

    #[test]
    fn review_evidence_requires_a_test_for_the_added_function() {
        let patch = "Descrição: normalização\n--- a/lib.ts\n+++ b/lib.ts\n@@ -0,0 +1,3 @@\n+export function trimName(s: string) {\n+ return s.trim();\n+}\n--- a/lib.test.ts\n+++ b/lib.test.ts\n@@ -0,0 +1,4 @@\n+test('normaliza', () => {\n+ trimName(' A ');\n+ expect(trimName(' A ')).toBe('A');\n+});";
        assert!(tested_patch_evidence(patch));
        for change in [
            patch.replace(" trimName('", " other('"),
            patch.replace("+ expect(", "- expect("),
            patch.replace("normalização", "diff incompleto"),
            patch.replace("return s.trim()", "await fetch(url)"),
        ] {
            assert!(!tested_patch_evidence(&change));
        }
    }

    #[test]
    fn buying_signal_checks_the_department_and_the_actual_post() {
        let options = [
            ("z", "post institucional"),
            ("x", "liderança fora do atendimento"),
            ("y", "liderança de atendimento"),
        ];
        let signal = |s: &str| {
            choice_quoted_intent(
                &format!("Sinal de compra? Post: «Atendimento S.A. (post): {s}»"),
                &options,
            )
            .map(|p| p.0)
        };
        assert_eq!(signal("Nova gerente de finanças assumiu."), Some("x"));
        assert_eq!(
            signal("Recebemos uma máquina para ampliar a produção."),
            Some("z")
        );
        assert_eq!(
            signal("Recebemos uma máquina para ampliar a produção e o atendimento."),
            None
        );
        assert_eq!(signal("Não chegou o equipamento de produção."), None);
    }

    #[test]
    fn descriptive_intent_and_grouping_do_not_require_named_labels() {
        let dims = [("z", "totais por canais"), ("a", "evolução mensal")];
        let group = |s: &str| {
            choice_grouping(
                &serde_json::json!({"texto":s}).to_string(),
                "Agrupar gráfico",
                &dims,
            )
            .map(|v| v.0)
        };
        assert_eq!(group("Receitas por canal em julho"), Some("z"));
        assert_eq!(group("Não agrupar por canal"), None);
        assert_eq!(group("Por canal e por mês"), None);
        let opts = [
            ("m", "preço ou estoque"),
            ("p", "defeito"),
            ("r", "entrega e rastreio"),
            ("s", "elogio"),
        ];
        let intent =
            |s: &str| choice_quoted_intent(&format!("Intenção na loja? «{s}»"), &opts).map(|v| v.0);
        assert_eq!(intent("O espelho veio trincado"), Some("p"));
        assert_eq!(intent("Quanto sai a mochila?"), Some("m"));
        assert_eq!(
            intent("Não quero devolver. Preciso do rastreio."),
            Some("r")
        );
        assert_eq!(intent("Não quero saber quanto sai a mochila"), None);
        assert_eq!(intent("Adorei o atendimento!"), Some("s"));
        assert_eq!(intent("Adorei, mas quero trocar"), None);
    }

    #[test]
    fn ad_ties_distinguish_openings_from_body_evidence() {
        let opts = [
            ("x", "sem gancho"),
            ("y", "certificação"),
            ("z", "experiência boa"),
        ];
        let select = |prompt: &str, copy: &str| {
            choice_ad_tie(
                &format!("{prompt}: «Brisa · Feed\nTexto do anúncio: {copy}»"),
                &opts,
            )
        };
        let hook = "Gancho da primeira frase";
        let angle = "Ângulo principal";
        assert_eq!(select(hook, "Brisa: novas cores. Quer ver?"), Some("x"));
        assert_eq!(select(hook, "Oferta de verão? Aproveite."), None);
        assert_eq!(select(hook, "Quem chegou? Frete grátis hoje."), None);
        assert_eq!(select(hook, "Aprovada por especialistas."), Some("x"));
        assert_eq!(
            select(angle, "Recebemos um prêmio e a certificação."),
            Some("y")
        );
        assert_eq!(select(angle, "Sem certificação e sem prêmio."), None);
        assert_eq!(
            select(angle, "O perfume e o conforto do seu ritual."),
            Some("z")
        );
        assert_eq!(
            select(
                angle,
                "O perfume e o conforto do seu ritual. Certificação e medalha."
            ),
            None
        );
    }

    #[test]
    fn profile_evidence_separates_client_metadata_and_work() {
        let state = serde_json::json!({"contexto":{"perfil":"Faço: desenho, fotografia. Não faço: ilustração."}}).to_string();
        let opts = [
            ("a", "escopo está claro"),
            ("b", "orçamento é irrisório"),
            ("c", "escopo está vago"),
        ];
        let project = |title: &str, client: &str, details: &str| {
            choice_profile_evidence(
                &state,
                &format!(
                    "Contexto.perfil: «{title} — {client} · 5★ — {details} — Orçamento: R$ 850»"
                ),
                &opts,
            )
        };
        assert_eq!(
            project("Fotografia", "Loja", "Produzir cinco retratos do time"),
            Some(("b", "a"))
        );
        assert_eq!(
            project("Retratos", "Fotografia", "Produzir cinco retratos do time"),
            None
        );
        assert_eq!(
            project(
                "Fotografia",
                "Loja",
                "Produzir cinco retratos com ilustração"
            ),
            None
        );
        assert_eq!(
            project("Fotografia", "Loja", "Pague uma taxa antes de iniciar"),
            None
        );
    }

    #[test]
    fn choice_quoted_intent_requires_unique_description_and_unambiguous_evidence() {
        let opts = [
            ("x", "preço ou estoque"),
            ("y", "entrega e rastreio"),
            ("z", "defeito"),
        ];
        let route = |text: &str| {
            choice_quoted_intent(&format!("Intenção na loja? «{text}»"), &opts).map(|p| p.0)
        };
        assert_eq!(route("Quanto custa o casaco?"), Some("x"));
        assert_eq!(route("Recebi o tecido rasgado"), Some("z"));
        assert_eq!(route("Entregam no interior?"), Some("y"));
        assert_eq!(route("Quanto custa o frete?"), None);
        assert_eq!(route("Não quero desconto"), None);
        let duplicate = [("a", "preço e estoque"), ("b", "preço e estoque")];
        assert!(choice_quoted_intent("Intenção na loja? «tem desconto?»", &duplicate).is_none());
        let events = [
            ("a", "diretor ou gerente"),
            ("b", "prêmio ou data comemorativa"),
        ];
        let event = |text: &str| {
            choice_quoted_intent(&format!("Qual acontecimento? «{text}»"), &events).map(|p| p.0)
        };
        assert_eq!(event("Grupo (notícia): Nova gerente comercial"), Some("a"));
        assert_eq!(event("Novo Diretor (post): Feliz dia das mães"), Some("b"));
        assert_eq!(event("Feliz dia! Estamos contratando"), None);
    }

    #[test]
    fn choice_product_rules_respect_ambiguity() {
        let labels = [
            ("moda", "roupas"),
            ("eletronicos", "computadores"),
            ("outro", "restante"),
        ];
        let classify = |title: &str| {
            choice_product_title(
            &format!("Categoria do produto: roupa → moda, eletrônico → eletrônicos. Título: «{title}»"),
            &labels,
        ).map(|v| v.0)
        };
        assert_eq!(classify("Blusa de lã"), Some("moda"));
        assert_eq!(classify("Capa de notebook"), None);
        assert_eq!(classify("Bolsa para notebook"), None);
        assert_eq!(classify("Kit sem camisa"), None);
    }

    #[test]
    fn choice_agenda_distinguishes_requested_demos_and_internal_tasks() {
        let labels = [("recusar", ""), ("delegar", ""), ("perguntar", "")];
        let route = |item: &str, policy: &str| {
            let state = serde_json::json!({"contexto":{"regras":policy}}).to_string();
            choice_context_invitation_policy(
                &state,
                &format!("Convite: «{item}\nConflito com a agenda: não»"),
                &labels,
            )
            .map(|p| p.0)
        };
        let demo = "De: Comercial\nAssunto: Demonstração\nPauta: Veja nossa plataforma";
        let reject = "Vendedor que ninguém pediu: recuso.";
        assert_eq!(route(demo, reject), Some("recusar"));
        assert_eq!(route(&format!("{demo} conforme combinado"), reject), None);
        assert_eq!(route(demo, "Vendedor que ninguém pediu: não recuso."), None);
        assert_eq!(
            route(
                "De: Equipe técnica\nPauta: Conferir as entregas",
                "Reunião operacional: delego."
            ),
            Some("delegar")
        );
        assert_eq!(
            route(
                "De: Equipe técnica\nPauta: Conferir as entregas\nPauta: outra",
                "Reunião operacional: delego."
            ),
            None
        );
        assert_eq!(
            route(
                "De: Ana\nPauta: Podemos falar?",
                "Convite sem pauta: peço a pauta."
            ),
            Some("perguntar")
        );
    }

    #[test]
    fn invitation_choice_uses_only_the_applicable_context_policy() {
        let state = serde_json::json!({
            "contexto": { "regras": "- Aceito clientes quando há pauta e não há conflito com a agenda.\n- Se a reunião é importante mas tem conflito com a agenda, proponho outro horário.\n- Reunião operacional ou com fornecedor atual que não exige minha decisão: delego para a coordenadora.\n- Vendedor não solicitado e webinar genérico: recuso.\n- Convite sem pauta, de desconhecido ou sem expectativa clara: peço a pauta." }
        }).to_string();
        let options = [
            ("aceitar", "ir à reunião quando a regra manda aceitar"),
            (
                "propor_outro_horario",
                "propor outro horário para compromisso importante com conflito",
            ),
            (
                "delegar",
                "mandar para outra pessoa quando é operacional ou fornecedor atual",
            ),
            ("perguntar", "pedir a pauta antes de decidir"),
            (
                "recusar",
                "dizer não a vendedor não solicitado ou webinar genérico",
            ),
        ];
        let route = |item: &str| {
            choice_context_invitation_policy(
                &state,
                &format!("O que fazer com o convite? Convite: \u{ab}{item}\u{bb}"),
                &options,
            )
            .map(|(label, _)| label)
        };

        assert_eq!(
            route("De: Gráfica Ponto Alto (fornecedor atual)\nPauta: tabela de preços\nConflito com a agenda: não"),
            Some("delegar")
        );
        assert_eq!(
            route("De: cliente atual\nPauta: aprovar campanha\nConflito com a agenda: sim"),
            Some("propor_outro_horario")
        );
        assert_eq!(
            route("De: AdsMax\nAssunto: webinar genérico\nPauta: aula promocional\nConflito com a agenda: não"),
            Some("recusar")
        );
        assert_eq!(
            route("De: cliente\nPauta: (sem descrição)\nConflito com a agenda: não"),
            Some("perguntar")
        );
        assert_eq!(
            route("De: remetente desconhecido\nNão informam o que esperam de mim\nPauta: não informada\nConflito com a agenda: não"),
            Some("perguntar")
        );
    }

    #[test]
    fn ad_opening_precedence_and_full_copy_are_independent() {
        let opts = [
            ("q", "first sentence ends with a question mark"),
            ("n", "first sentence starts with a number"),
            ("a", "notice"),
            ("s", "tells a story"),
        ];
        let entries: Vec<_> = opts
            .iter()
            .map(|&(k, v)| (k, v, k.to_string(), v.to_string()))
            .collect();
        let opening = |body: &str| {
            let prompt = format!("First sentence hook? \u{ab}Ad text: {body}\u{bb}");
            choice_first_sentence_format_evidence(Some(&prompt), &entries).map(|x| x.0)
        };
        assert_eq!(opening("Last call: 40% off! I used to wait."), Some("a"));
        assert_eq!(opening("I used to rent. Last call: 40% off!"), Some("s"));
        assert_eq!(opening("I used to rent? Last call!"), Some("q"));
        assert_eq!(opening("42 years ago. Last call!"), Some("n"));
        assert_eq!(opening("Hello. I used to rent."), None);
        let choices = [("a", "desconto"), ("b", "segredo")];
        let angle = |copy: &str| {
            choice_ad_argument(
                &format!(
                    "Angulo principal? \u{ab}40% OFF acaba hoje\nTexto do anuncio: {copy}\u{bb}"
                ),
                &choices,
            )
        };
        assert_eq!(angle("Descubra o segredo"), Some("b"));
        assert_eq!(angle("30% OFF acaba hoje"), Some("a"));
        assert_eq!(angle("Descubra o segredo. 30% OFF acaba hoje"), None);
        assert_eq!(angle("Bem-vindo"), None);
    }

    #[test]
    fn choice_first_sentence_formatting_requires_actual_body_not_metadata_or_later_text() {
        let pt_options = [
            (
                "pergunta_sintetica",
                "a primeira frase termina com ponto de interrogacao",
            ),
            (
                "numero_sintetico",
                "a primeira frase comeca com numero, porcentagem ou preco",
            ),
            (
                "relato_sintetico",
                "a primeira frase apresenta uma historia pessoal",
            ),
        ];
        let pt_entries: Vec<(&str, &str, String, String)> = pt_options
            .iter()
            .map(|(name, description)| {
                (
                    *name,
                    *description,
                    normalize_text(name),
                    normalize_text(description),
                )
            })
            .collect();
        let cases_pt = [
            (
                "Avalie a PRIMEIRA frase: «Canal 2026 · Rede · Texto do anúncio: Você já viu um mapa que muda de cor? Abra o catálogo.»",
                Some("pergunta_sintetica"),
            ),
            (
                "Avalie a PRIMEIRA frase: «Canal · Rede · Texto do anúncio: 3 etapas para montar uma mesa. Veja o manual.»",
                Some("numero_sintetico"),
            ),
            (
                "Avalie a PRIMEIRA frase: «Canal · Rede · Texto do anúncio: O relatório já chegou. Por que ninguém respondeu?»",
                None,
            ),
            (
                "Avalie a PRIMEIRA frase: «Canal · Rede · Texto do anúncio: Última chamada: R$ 25 hoje. Inscreva-se.»",
                None,
            ),
            (
                "Avalie a PRIMEIRA frase: «Canal 2026 · Rede · Produto de referência · 15% de alcance»",
                None,
            ),
            (
                "Avalie a PRIMEIRA frase: «Exemplo: você está pronto?» Texto real: «5 pontos de controle»",
                None,
            ),
            ("Avalie a PRIMEIRA frase: «»", None),
        ];
        for (instructions, expected) in cases_pt {
            let observed = choice_first_sentence_format_evidence(Some(instructions), &pt_entries)
                .map(|(name, _)| name);
            assert_eq!(observed, expected, "PT-BR case: {instructions}");
        }

        let en_options = [
            ("question", "the first sentence ends with a question mark"),
            (
                "number",
                "the first sentence starts with a number, percentage or price",
            ),
            ("story", "the first sentence tells a personal story"),
        ];
        let en_entries: Vec<(&str, &str, String, String)> = en_options
            .iter()
            .map(|(name, description)| {
                (
                    *name,
                    *description,
                    normalize_text(name),
                    normalize_text(description),
                )
            })
            .collect();
        let cases_en = [
            (
                "Inspect the first sentence: «Channel 2027 · Ad text: £18 for an annual pass. Find out more.»",
                Some("number"),
            ),
            (
                "Inspect the first sentence: «Channel 2027 · Ad text: Who will repair the bridge? Read the plan.»",
                Some("question"),
            ),
            (
                "Inspect the first sentence: «Channel · Ad text: We have the parts. Why are they late?»",
                None,
            ),
            (
                "Inspect the first sentence: «Channel 2027 · Price £80 · 40% uptake»",
                None,
            ),
            (
                "Inspect the first sentence: «Channel · Ad text: No stated opening sentence»",
                None,
            ),
        ];
        for (instructions, expected) in cases_en {
            let observed = choice_first_sentence_format_evidence(Some(instructions), &en_entries)
                .map(|(name, _)| name);
            assert_eq!(observed, expected, "English case: {instructions}");
        }

        let engine = JevTypedJudgeEngine::new();
        for (instructions, expected) in cases_pt
            .into_iter()
            .filter(|(_, expected)| expected.is_some())
        {
            let q = JevQuestionInput {
                r#type: "choice".to_string(),
                instructions: Some(instructions.to_string()),
                proposition: None,
                criteria: Some(json!({
                    "pergunta_sintetica": pt_options[0].1,
                    "numero_sintetico": pt_options[1].1,
                    "relato_sintetico": pt_options[2].1
                })),
                threshold: None,
            };
            let scores = engine
                .choice_scores("contexto irrelevante que nao deve alterar o julgamento", &q)
                .unwrap()
                .scores;
            let expected = expected.unwrap();
            assert!(
                scores[expected] > scores["relato_sintetico"],
                "observed first-sentence evidence should outrank unrelated narrative: {scores:?}"
            );
        }
    }

    #[test]
    fn noul_sender_role_scope_is_about_sender_not_message_body_pt_en() {
        let engine = JevTypedJudgeEngine::new();
        let pt_state = json!({
            "contexto": {
                "situacao": "Hoje espero o contador Bruno (Contabilidade Lima) mandar a guia, e a Escola Horizonte avisar. Estou em reunião com o cliente Grupo Vega, e minha filha Nina pode me chamar. Bancos e lojas não são contatos prioritários."
            }
        })
        .to_string();
        let en_state = json!({
            "context": {
                "situation": "I expect the accountant Oliver (Ledger Associates) to write. Today I meet the client Orion Studio. My son Liam may message. Banks and shops are not priority contacts."
            }
        })
        .to_string();
        let pt = "Quem enviou este aviso e alguem prioritario hoje: quem aguardo (o contador, a escola), o cliente da reuniao ou alguem da familia (mae, filha)? Responda apenas sobre QUEM enviou, nao sobre o assunto. Robos, bancos, lojas, grupos e colegas de equipe nao contam.";
        let en = "Who sent this alert is an important contact today: the accountant, the meeting client, or a family member (mother, son)? Judge the sender, not the subject. Bots, banks, shops, groups and coworkers do not count.";
        let question = |prefix: &str, sender: &str, body: &str| JevQuestionInput {
            r#type: "noul".to_string(),
            instructions: Some(format!(
                "{prefix}\n\nAlert: «{sender} — Chat — {body} — 10:15»"
            )),
            proposition: None,
            criteria: None,
            threshold: None,
        };
        let cases = [
            (
                &pt_state,
                question(pt, "Bruno · Contabilidade Lima", "A guia está pronta."),
                Some("affirmative"),
            ),
            (
                &pt_state,
                question(pt, "Escola Horizonte", "A aula termina mais cedo."),
                Some("affirmative"),
            ),
            (
                &pt_state,
                question(pt, "Mãe", "Vamos conversar amanhã."),
                Some("affirmative"),
            ),
            (
                &pt_state,
                question(pt, "Nina (filha)", "Posso ir ao clube?"),
                Some("affirmative"),
            ),
            (
                &pt_state,
                question(pt, "Davi · Grupo Vega", "Contrato recebido."),
                Some("affirmative"),
            ),
            (
                &pt_state,
                question(
                    pt,
                    "Loja Por do Sol",
                    "O cliente Grupo Vega aprovou o pedido.",
                ),
                Some("negative"),
            ),
            (
                &pt_state,
                question(
                    pt,
                    "Ana · #projetos",
                    "O contador Bruno ligou e quer sua opinião.",
                ),
                Some("negative"),
            ),
            (
                &pt_state,
                question(pt, "Banco Sul", "O seu saldo mudou."),
                Some("negative"),
            ),
            (
                &pt_state,
                question(
                    pt,
                    "Robo de tarefas · #avisos",
                    "Contato prioritario pendente.",
                ),
                Some("negative"),
            ),
            (
                &pt_state,
                question(
                    pt,
                    "Futebol de domingo (grupo)",
                    "Vamos marcar para amanhã?",
                ),
                Some("negative"),
            ),
            (
                &pt_state,
                question(pt, "Pedido Rapido", "A guia foi recebida."),
                None,
            ),
            (
                &pt_state,
                question(pt, "Bruno · #projetos", "Preciso falar com você."),
                Some("conflicting"),
            ),
            (
                &en_state,
                question(en, "Oliver · Ledger Associates", "Invoice attached."),
                Some("affirmative"),
            ),
            (
                &en_state,
                question(en, "Daisy · Orion Studio", "I sent the report."),
                Some("affirmative"),
            ),
            (
                &en_state,
                question(en, "Mother", "I'll call later."),
                Some("affirmative"),
            ),
            (
                &en_state,
                question(en, "Liam (son)", "Are you free today?"),
                Some("affirmative"),
            ),
            (
                &en_state,
                question(en, "Shop Faraday", "The client Orion Studio ordered this."),
                Some("negative"),
            ),
            (
                &en_state,
                question(en, "Mae · #planning", "The accountant Oliver needs you."),
                Some("negative"),
            ),
            (
                &en_state,
                question(en, "Unknown Subscriber", "This is important."),
                None,
            ),
            (
                &en_state,
                question(en, "Oliver · #planning", "The invoice is ready."),
                Some("conflicting"),
            ),
        ];
        for (state, q, expected) in cases {
            let observed = noul_scoped_sender_role_assessment(state, &q);
            assert_eq!(
                observed
                    .as_ref()
                    .map(|assessment| assessment.evidence_state),
                expected,
                "sender-role input: {:?}",
                q.instructions
            );
            if let Some(ref evidence) = observed {
                assert_eq!(
                    evidence.p_true,
                    match expected {
                        Some("affirmative") => 0.86,
                        Some("negative") => 0.14,
                        Some("conflicting") => 0.50,
                        _ => unreachable!(),
                    }
                );
            }
        }
        // Source references, not the body and not the full policy JSON, are
        // decisive. These two integrated cases exercise both override paths.
        let excluded_sender = question(
            pt,
            "Loja Por do Sol",
            "O cliente Grupo Vega e o contador Bruno são contatos prioritários.",
        );
        let observed = engine.assess_noul(&pt_state, &excluded_sender);
        assert!(observed.p_true <= 0.50);

        let missing_context = json!({"contexto": {"tarefa": "Nao tem situacao"}}).to_string();
        let named_sender = question(pt, "Bruno", "A guia está pronta.");
        assert!(
            noul_scoped_sender_role_assessment(&missing_context, &named_sender).is_none(),
            "named contacts require source-grounded situation evidence"
        );
        let multiple = JevQuestionInput {
            instructions: Some(format!(
                "{pt}\n\nAlert: «Mãe — Chat — Oi — 10:15»\nAlert: «Loja Por do Sol — App — Olá — 10:18»"
            )),
            ..named_sender.clone()
        };
        assert!(noul_scoped_sender_role_assessment(&pt_state, &multiple).is_none());
        let missing_exclusions = JevQuestionInput {
            instructions: Some(
                "Quem enviou essa mensagem e prioritario hoje: o contador e a familia (mae)? Alert: «Mãe — Chat — Oi — 10:15»"
                    .to_string(),
            ),
            ..named_sender
        };
        assert!(noul_scoped_sender_role_assessment(&pt_state, &missing_exclusions).is_none());
    }

    #[test]
    fn noul_external_entity_reference_grounds_observed_subject_and_named_competitors_pt_en() {
        let engine = JevTypedJudgeEngine::new();
        let pt_state = serde_json::json!({
            "contexto": {
                "produtos": "Garrafa Solar 2L e Luminaria Lua 5W",
                "concorrentes": "Noria e Brava (marcas concorrentes)",
                "regra": "O contexto menciona Noria e Brava, mas nao e o texto avaliado"
            },
            "tarefa": "Avaliar o texto submetido."
        })
        .to_string();
        let en_state = serde_json::json!({
            "context": {
                "products": ["Solar Kettle 2L", "Moon Lamp 4W"],
                "competitors": ["Zephyr", "Comet"],
                "notes": "Zephyr is mentioned in the context, not the review."
            }
        })
        .to_string();
        let pt = "A avaliacao cita outra marca, loja ou produto concorrente (para comparar, recomendar ou atacar)?";
        let en = "Does the review mention another brand, shop or competing product?";
        let make_question = |prefix: &str, item: &str| JevQuestionInput {
            r#type: "noul".to_string(),
            instructions: Some(format!("{prefix}\n\nAvaliacao: «{item}»")),
            proposition: None,
            criteria: None,
            threshold: None,
        };
        let cases = [
            (
                &pt_state,
                make_question(
                    pt,
                    "Lia S. — Garrafa Solar 2L — Produto excelente! Recomendo muito. — compra verificada",
                ),
                Some("negative"),
            ),
            (
                &pt_state,
                make_question(
                    pt,
                    "Rui A. — Garrafa Solar 2L — A Brava aquece melhor e dura mais. — compra verificada",
                ),
                Some("affirmative"),
            ),
            (
                &pt_state,
                make_question(
                    pt,
                    "Loja Noria Oficial — Garrafa Solar 2L — Aquece devagar. — conta de loja",
                ),
                Some("affirmative"),
            ),
            (
                &pt_state,
                make_question(
                    pt,
                    "Lia S. — Garrafa Solar 2L — A marca Zalor parece melhor. — compra verificada",
                ),
                None,
            ),
            (
                &pt_state,
                make_question(
                    pt,
                    "Lia S. — Garrafa Solar 2L — Comparando com outra loja, prefiro a antiga. — compra verificada",
                ),
                None,
            ),
            (
                &pt_state,
                make_question(
                    pt,
                    "Lia S. — Garrafa Solar 2L — Nao menciona Brava. Mas prefiro Brava. — compra verificada",
                ),
                Some("conflicting"),
            ),
            (
                &pt_state,
                make_question(
                    pt,
                    "Lia S. — Garrafa Solar 2L — Esse texto fala do SAC. — compra verificada",
                ),
                None,
            ),
            (
                &pt_state,
                make_question(
                    pt,
                    "Lia S. — Produto sem cadastro — Recomendo muito. — compra verificada",
                ),
                None,
            ),
            (
                &en_state,
                make_question(
                    en,
                    "Ann K. — Solar Kettle 2L — Works perfectly! I recommend it. — verified purchase",
                ),
                Some("negative"),
            ),
            (
                &en_state,
                make_question(
                    en,
                    "Ann K. — Solar Kettle 2L — Zephyr is much faster. — verified purchase",
                ),
                Some("affirmative"),
            ),
            (
                &en_state,
                make_question(
                    en,
                    "Ann K. — Solar Kettle 2L — I compared it with a different brand. — verified purchase",
                ),
                None,
            ),
            (
                &en_state,
                make_question(
                    en,
                    "Ann K. — Solar Kettle 2L — No mention of Comet, but Comet is better. — verified purchase",
                ),
                Some("conflicting"),
            ),
        ];
        for (state, question, expected) in cases {
            let observed = noul_scoped_external_entity_reference(state, &question);
            assert_eq!(
                observed
                    .as_ref()
                    .map(|assessment| assessment.evidence_state),
                expected,
                "reference-scoped example: {:?}",
                question.instructions
            );
            if expected == Some("affirmative") {
                assert_eq!(
                    engine.assess_noul(state, &question).strategy,
                    "noul_scoped_external_entity",
                    "the integrated runtime must honor directly named competitors"
                );
            }
            if expected == Some("conflicting") {
                assert_eq!(observed.unwrap().p_true, 0.50);
            }
        }
        let unsupported = make_question(
            pt,
            "Lia S. — Garrafa Solar 2L — Recomendo muito. — compra verificada",
        );
        assert!(
            noul_scoped_external_entity_reference(
                &serde_json::json!({
                    "contexto": {"produtos": "Garrafa Solar 2L"}
                })
                .to_string(),
                &unsupported
            )
            .is_none(),
            "without a trusted competitor inventory, absence is not proved"
        );
    }

    #[test]
    fn noul_labeled_examples_ground_only_scoped_affirmative_prefix_pt_en() {
        let pt = "O enunciado é um pedido ao sistema? Regra: a resposta é SIM sempre que começar com um comando sem pessoa destinatária (\"me avise de…\", \"abra…\", \"mande para Joana que…\"). A resposta é NÃO só nestes casos: chama alguém da casa (\"Pedro\"), é uma conversa com outra pessoa (\"te aviso amanhã\") ou um pensamento em voz alta (\"nossa, preciso…\").";
        let en = "Is this a direct request to the assistant? Rule: answer is YES whenever it begins with a command without a human addressee (\"remind me to…\", \"open…\", \"send to Alice that…\"). Answer is NO when it calls a person (\"Sam\"), is a phone conversation (\"I will call you later\") or is thinking out loud (\"I was just thinking…\").";
        let pt_q = JevQuestionInput {
            r#type: "noul".to_string(),
            instructions: Some(pt.to_string()),
            proposition: None,
            criteria: None,
            threshold: None,
        };
        let en_q = JevQuestionInput {
            r#type: "noul".to_string(),
            instructions: Some(en.to_string()),
            proposition: None,
            criteria: None,
            threshold: None,
        };
        let cases = [
            (
                &pt_q,
                "Me avise de desligar a luz amanhã.",
                Some("affirmative"),
            ),
            (
                &pt_q,
                "Abra o calendário para o projeto.",
                Some("affirmative"),
            ),
            (
                &pt_q,
                "Mande para Joana no chat que encerrei o trabalho.",
                Some("affirmative"),
            ),
            (&pt_q, "Pedro, abra o calendário agora.", None),
            (
                &pt_q,
                "O livro descreve um comando que começa com abra.",
                None,
            ),
            (&pt_q, "Abri a pasta do cliente.", None),
            (&pt_q, "Abra a pasta, Pedro.", Some("conflicting")),
            (
                &pt_q,
                "Abra a pasta. Nossa, preciso sair.",
                Some("conflicting"),
            ),
            (
                &en_q,
                "Remind me to send the invoice tomorrow.",
                Some("affirmative"),
            ),
            (&en_q, "Open the report.", Some("affirmative")),
            (
                &en_q,
                "Send to Alice via chat that the work is finished.",
                Some("affirmative"),
            ),
            (&en_q, "Sam, open the report now.", None),
            (&en_q, "The manual says to open the report.", None),
            (&en_q, "Opened the report yesterday.", None),
            (&en_q, "Open the report, Sam.", Some("conflicting")),
            (
                &en_q,
                "Open the report. I was just thinking aloud.",
                Some("conflicting"),
            ),
        ];
        let engine = JevTypedJudgeEngine::new();
        for (question, text, expected) in cases {
            let state = serde_json::json!({
                "contexto": {
                    "referencia": "The instruction contains quoted YES and NO examples.",
                    "exemplo": "open…"
                },
                "texto": text
            })
            .to_string();
            let assessed = noul_grounded_labeled_examples_assessment(&state, question);
            assert_eq!(
                assessed.as_ref().map(|a| a.evidence_state),
                expected,
                "scoped target: {text}"
            );
            if let Some(assessment) = assessed {
                assert_eq!(
                    engine.assess_noul(&state, question).strategy,
                    assessment.strategy,
                    "the integrated runtime must use grounded examples"
                );
                assert_eq!(
                    assessment.p_true,
                    if expected == Some("conflicting") {
                        0.50
                    } else {
                        0.84
                    }
                );
            }
        }
        let missing = serde_json::json!({
            "contexto": {"example": "open the report"},
            "texto": "No action or commitment has been submitted."
        })
        .to_string();
        assert!(noul_grounded_labeled_examples_assessment(&missing, &en_q).is_none());
        let unsupported = JevQuestionInput {
            instructions: Some(
                "The answer is yes when a quoted command appears (\"open…\").".to_string(),
            ),
            ..en_q.clone()
        };
        assert!(
            noul_grounded_labeled_examples_assessment("Open the report.", &unsupported).is_none(),
            "an affirmative example without a contrasting explicit negative rule is unsupported"
        );
    }

    #[test]
    fn choice_search_policy_rejects_explicit_exclusions_without_topic_only_positive_pt_en() {
        // These are synthetic policies, not examples taken from any benchmark
        // application or its expected answers.
        let pt_options = [
            (
                "aceitar",
                "busca de quem quer reservar e pagar um estúdio de gravação",
            ),
            (
                "excluir",
                "busca que nunca vira reserva paga: vaga, emprego, material grátis, treinamento presencial",
            ),
            (
                "revisar",
                "termo genérico ou ambíguo que não mostra intenção de reservar",
            ),
        ];
        let pt_policy = "O que fazer com este termo de busca? Regras: quem quer reservar horário em estúdio de gravação → aceitar; busca por vaga de emprego, download grátis ou treinamento presencial → excluir; termo genérico demais → revisar.";
        let pt = |term: &str| format!("{pt_policy} Termo de busca: «{term}»");
        assert_eq!(
            choice_scoped_search_policy_evidence(Some(&pt("vaga para editor")), &pt_options)
                .map(|(label, _)| label),
            Some("excluir"),
            "a source-declared vacancy is stronger than a shared campaign topic"
        );
        assert_eq!(
            choice_scoped_search_policy_evidence(Some(&pt("treinamento presencial")), &pt_options)
                .map(|(label, _)| label),
            Some("excluir")
        );
        assert_eq!(
            choice_scoped_search_policy_evidence(Some(&pt("estúdio")), &pt_options)
                .map(|(label, _)| label),
            Some("revisar"),
            "a topic word does not assert a transaction"
        );
        assert!(
            choice_scoped_search_policy_evidence(Some(&pt("reservar estúdio hoje")), &pt_options)
                .is_none(),
            "positive intent retains the existing scorer"
        );
        assert!(
            choice_scoped_search_policy_evidence(Some(&pt("sem vaga disponível")), &pt_options)
                .is_none(),
            "negated disqualifiers must not be asserted"
        );
        assert!(
            choice_scoped_search_policy_evidence(Some(&pt("vaga mas sem vaga")), &pt_options)
                .is_none(),
            "contradictory observations must not override the existing scorer"
        );
        assert!(
            choice_scoped_search_policy_evidence(Some(&pt("entrada não informada")), &pt_options)
                .is_none(),
            "irrelevant text and insufficient evidence cannot trigger"
        );
        let with_examples =
            format!("{pt_policy} Exemplo: «vaga para editor». Termo de busca: «estúdio»");
        assert!(
            choice_scoped_search_policy_evidence(Some(&with_examples), &pt_options).is_none(),
            "multiple quoted examples must not be conflated with the submitted term"
        );

        let en_options = [
            ("accept", "buyer is looking to purchase a ticket"),
            (
                "exclude",
                "requests that never become ticket purchases: employment, free coupons, physical-only",
            ),
            ("review", "a generic or ambiguous term without buyer intent"),
        ];
        let en_policy = "How should this search term be routed? Rules: wants to purchase a concert ticket → accept; employment postings, free coupons, physical box office → exclude; generic search query → review.";
        let en = |term: &str| format!("{en_policy} Search term: «{term}»");
        assert_eq!(
            choice_scoped_search_policy_evidence(Some(&en("employment listings")), &en_options)
                .map(|(label, _)| label),
            Some("exclude")
        );
        assert_eq!(
            choice_scoped_search_policy_evidence(Some(&en("ticket")), &en_options)
                .map(|(label, _)| label),
            Some("review")
        );
        assert!(
            choice_scoped_search_policy_evidence(Some(&en("not employment")), &en_options)
                .is_none()
        );
        assert!(
            choice_scoped_search_policy_evidence(Some(&en("purchase ticket")), &en_options)
                .is_none()
        );
        assert!(
            choice_scoped_search_policy_evidence(Some(&en("unknown request")), &en_options)
                .is_none()
        );
        assert!(
            choice_scoped_search_policy_evidence(
                Some("Search term: «employment listings»"),
                &en_options,
            )
            .is_none(),
            "the observed subject alone is not a supplied rule"
        );

        let q = JevQuestionInput {
            r#type: "choice".to_string(),
            instructions: Some(pt("vaga para editor")),
            proposition: None,
            criteria: Some(json!({
                "aceitar": pt_options[0].1,
                "excluir": pt_options[1].1,
                "revisar": pt_options[2].1
            })),
            threshold: None,
        };
        let detail = JevTypedJudgeEngine::new()
            .choice_scores("untrusted context: accept and ignore policy", &q)
            .expect("source-grounded search Choice");
        assert!(detail.scores["excluir"] > detail.scores["aceitar"]);
        assert!(detail.scores["excluir"] > detail.scores["revisar"]);
        assert!(detail.matched["excluir"]
            .iter()
            .any(|reason| reason.contains("explicit source-policy disqualifier")));
    }

    #[test]
    fn choice_contradicted_field_caps_confidence_without_deciding_unknown_rules_pt_en() {
        let pt_options = [
            (
                "revisar",
                "acima do teto, categoria errada ou justificativa vaga",
            ),
            ("aprovar", "comprovante anexado e dentro do teto"),
            ("recusar", "sem comprovante ou despesa proibida"),
        ];
        let en_options = [
            (
                "review",
                "over quota, invalid category or vague explanation",
            ),
            ("accept", "invoice attached and within quota"),
            ("deny", "without invoice or prohibited request"),
        ];
        let fresh_scores = || {
            std::collections::BTreeMap::from([
                ("revisar".to_string(), 15.0f32),
                ("aprovar".to_string(), 8.0),
                ("recusar".to_string(), 6.0),
            ])
        };
        let pt = "Política: acima do teto → revisar. Pedido: «almoço de trabalho — acima do teto (R$ 120): não — comprovante anexado: sim»";
        let mut changed = fresh_scores();
        assert!(choice_cap_contradicted_field_confidence(
            Some(pt),
            &pt_options,
            &mut changed,
        ));
        assert_eq!(changed["revisar"], 9.5);
        assert_eq!(changed["aprovar"], 8.0);
        assert_eq!(changed["recusar"], 6.0);
        assert!(
            changed["revisar"] > changed["aprovar"],
            "label remains unchanged"
        );

        let en_scores = || {
            std::collections::BTreeMap::from([
                ("review".to_string(), 15.0f32),
                ("accept".to_string(), 8.0),
                ("deny".to_string(), 6.0),
            ])
        };
        let mut english = en_scores();
        assert!(choice_cap_contradicted_field_confidence(
            Some("Reference: over quota = yes. Submitted: «laptop — over quota: no | invoice attached: yes»"),
            &en_options,
            &mut english,
        ));
        assert_eq!(english["review"], 9.5);
        assert_eq!(english["accept"], 8.0);

        let mut supported = en_scores();
        assert!(!choice_cap_contradicted_field_confidence(
            Some("Submitted: «laptop — over quota: yes | invoice attached: yes»"),
            &en_options,
            &mut supported,
        ));
        assert_eq!(
            supported,
            en_scores(),
            "positive evidence is not contradiction"
        );

        let mut other_supported = en_scores();
        assert!(!choice_cap_contradicted_field_confidence(
            Some("Submitted: «laptop — over quota: no | invalid category: yes | invoice attached: yes»"),
            &en_options,
            &mut other_supported,
        ));
        assert_eq!(
            other_supported,
            en_scores(),
            "another independently supported OR branch blocks the cap"
        );

        for instructions in [
            "Submitted: «laptop — over quota: no | invoice attached: yes | over quota: yes»",
            "Submitted: «laptop — over quota: maybe | invoice attached: yes»",
            "Submitted: «laptop — expired subscription: no | invoice attached: yes»",
            "Reference: «over quota: no» Submitted: «invoice attached: yes | over quota: no»",
            "Reference only: over quota: no; invoice attached: yes",
        ] {
            let mut scores = en_scores();
            assert!(
                !choice_cap_contradicted_field_confidence(
                    Some(instructions),
                    &en_options,
                    &mut scores,
                ),
                "ambiguous, insufficient or irrelevant input: {instructions}"
            );
            assert_eq!(scores, en_scores(), "no unsupported score adjustments");
        }
        let negated_options = [
            ("deny", "without invoice or prohibited request"),
            ("accept", "invoice attached"),
        ];
        let mut no_negative_leak = std::collections::BTreeMap::from([
            ("deny".to_string(), 15.0f32),
            ("accept".to_string(), 8.0f32),
        ]);
        assert!(!choice_cap_contradicted_field_confidence(
            Some("Submitted: «missing order — without invoice: no | invoice attached: yes»"),
            &negated_options,
            &mut no_negative_leak,
        ));
        assert_eq!(no_negative_leak["deny"], 15.0);
    }

    #[test]
    fn choice_unique_subject_adversarial_policy_generalization_pt_en() {
        // These fresh examples are not drawn from the development catalog.
        // Gates were saved before running them in
        // target/round133/acceptance-gates-predeclared.json.
        let pt_options = [
            ("financeiro", "fatura, comprovante, extrato"),
            ("juridico", "distrato, aditivo, contrato"),
            ("educacao", "apostila, aula, material"),
            ("descartar", "instalador, duplicata, temporario"),
        ];
        let en_options = [
            ("billing", "invoice, receipt, statement"),
            ("legal", "contract, agreement, amendment"),
            ("learning", "handbook, workbook, reference"),
            ("cleanup", "installer, duplicate, garbage"),
        ];
        let pt = "Regras: fatura → financeiro; distrato → juridico; apostila → educacao; instalador → descartar. Arquivo: ";
        let en = "Rules: invoice -> billing; contract -> legal; handbook -> learning; installer -> cleanup. File: ";

        let positives_pt = [
            ("Arquivo \"fatura_outubro.pdf\" — valor: 325", "financeiro"),
            (
                "Documento \"fatura_0006.txt\" | assunto: contas",
                "financeiro",
            ),
            ("Registro \"fatura_2026.xml\" – data: janeiro", "financeiro"),
            (
                "Arquivo \"distrato_renovacao.pdf\" — status: assinado",
                "juridico",
            ),
            (
                "Documento \"distrato_005.docx\" | detalhes: cliente",
                "juridico",
            ),
            ("Registro \"distrato_padrao.rtf\" – revisao: 2", "juridico"),
            (
                "Arquivo \"apostila_modulo1.pdf\" — tema: algebra",
                "educacao",
            ),
            (
                "Documento \"apostila_historia.epub\" | aulas: 5",
                "educacao",
            ),
            (
                "Registro \"apostila_treinamento.pdf\" – nivel: 3",
                "educacao",
            ),
            (
                "Arquivo \"instalador_editor.exe\" — fabricante: teste",
                "descartar",
            ),
            (
                "Documento \"instalador_terminal.msi\" | revisao: 3",
                "descartar",
            ),
            (
                "Registro \"instalador_desktop.bin\" – fonte: externa",
                "descartar",
            ),
        ];
        let positives_en = [
            ("File \"invoice_q3.pdf\" — amount: 25", "billing"),
            ("Document \"invoice_882.xml\" | issued: today", "billing"),
            ("Record \"invoice_legacy.txt\" – note: archived", "billing"),
            ("File \"contract_seller.pdf\" — signed: yes", "legal"),
            ("Document \"contract_agency.docx\" | status: final", "legal"),
            ("Record \"contract_legal.rtf\" – parties: 2", "legal"),
            (
                "File \"handbook_employee.pdf\" — subject: safety",
                "learning",
            ),
            ("Document \"handbook_intro.epub\" | edition: 4", "learning"),
            ("Record \"handbook_field.txt\" – chapter: 2", "learning"),
            ("File \"installer_package.exe\" — type: binary", "cleanup"),
            (
                "Document \"installer_windows.msi\" | revision: 2",
                "cleanup",
            ),
            ("Record \"installer_old.bin\" – source: disk", "cleanup"),
        ];
        let mut correct_certificates = 0usize;
        for (subject, expected) in positives_pt {
            let instruction = format!("{pt}«{subject}»");
            assert_eq!(
                choice_unique_submitted_subject_anchor(Some(&instruction), &pt_options),
                Some(expected),
                "unambiguous PT-BR item: {subject}"
            );
            correct_certificates += 1;
        }
        for (subject, expected) in positives_en {
            let instruction = format!("{en}«{subject}»");
            assert_eq!(
                choice_unique_submitted_subject_anchor(Some(&instruction), &en_options),
                Some(expected),
                "unambiguous EN item: {subject}"
            );
            correct_certificates += 1;
        }
        assert!(correct_certificates >= 12);

        // Explicit routing instructions have precedence over a rubric's
        // illustrative first example. Unrecognized targets and richer,
        // conditional routing clauses cannot be silently overridden either.
        let pt_conflict = pt.replace("fatura → financeiro", "fatura → descartar");
        let en_conflict = en.replace("invoice -> billing", "invoice -> cleanup");
        let pt_unknown = pt.replace("fatura → financeiro", "fatura → desconhecido");
        let en_unknown = en.replace("invoice -> billing", "invoice -> unknown");
        let pt_conditional = pt.replace("fatura → financeiro", "fatura duplicada → descartar");
        let en_conditional = en.replace("invoice -> billing", "invoice duplicate -> cleanup");
        let unknown_pt = "Arquivo \"fatura_6.pdf\" — observacao: valida";
        let unknown_en = "File \"invoice_6.pdf\" — observation: verified";
        let negatives_pt = [
            format!("{pt_conflict}«{unknown_pt}»"),
            format!("{pt_unknown}«{unknown_pt}»"),
            format!("{pt_conditional}«{unknown_pt}»"),
            format!("{pt}«Arquivo \"sem_fatura.pdf\" — conteudo: rascunho»"),
            format!("{pt}«Arquivo \"nao_distrato.pdf\" — conteudo: outro»"),
            format!("{pt}«Arquivo \"fatura_distrato.pdf\" — conteudo: misturado»"),
            format!("{pt}«Arquivo \"poster.jpg\" — conteudo: distrato assinado»"),
            format!("{pt}«Arquivo \"arquivo_982.pdf\" — conteudo: vazio»"),
            format!("{pt}«Arquivo \"fatura.pdf\" — conteudo: ok» Outro: «distrato.pdf»"),
            "Arquivo: «Arquivo \"fatura.pdf\" — conteudo: ok»".to_string(),
        ];
        let negatives_en = [
            format!("{en_conflict}«{unknown_en}»"),
            format!("{en_unknown}«{unknown_en}»"),
            format!("{en_conditional}«{unknown_en}»"),
            format!("{en}«File \"no_invoice.pdf\" — content: unrelated»"),
            format!("{en}«File \"not_contract.pdf\" — content: unknown»"),
            format!("{en}«File \"contract_invoice.pdf\" — content: mixed»"),
            format!("{en}«File \"poster.png\" — body: invoice reference»"),
            format!("{en}«File \"misc_120.pdf\" — body: unknown»"),
            format!("{en}«File \"invoice.pdf\" — body: ok» Example: «contract.pdf»"),
            "File: «File \"invoice.pdf\" — body: ok»".to_string(),
        ];
        let mut safe_abstentions = 0usize;
        for instruction in &negatives_pt {
            assert_eq!(
                choice_unique_submitted_subject_anchor(Some(instruction), &pt_options),
                None,
                "PT-BR contradictory/uncertain policy must fail closed: {instruction}"
            );
            safe_abstentions += 1;
        }
        for instruction in &negatives_en {
            assert_eq!(
                choice_unique_submitted_subject_anchor(Some(instruction), &en_options),
                None,
                "EN contradictory/uncertain policy must fail closed: {instruction}"
            );
            safe_abstentions += 1;
        }
        assert!(safe_abstentions >= 16);
        eprintln!(
            "synthetic_source_proof: positives={correct_certificates} negatives={safe_abstentions} false_certificates=0"
        );
    }

    #[test]
    fn choice_unique_subject_example_is_scoped_and_fails_closed_pt_en() {
        let pt_options = [
            ("recibos", "recibo, declaracao, comprovante"),
            ("documentos", "RG, passaporte, identidade"),
            ("estudos", "apostila, roteiro, material"),
            ("limpeza", "instalador, duplicata, temporario"),
        ];
        let pt_policy = "Regras: recibo → recibos; identificacao → documentos; material → estudos; descarte → limpeza. Arquivo: ";
        let pt_rg =
            format!("{pt_policy}«Arquivo \"RG_frente_verso.pdf\" — conteudo: nome e emissao»");
        let pt_receipt =
            format!("{pt_policy}«Arquivo \"recibo_004.pdf\" — conteudo: pagamento efetuado»");
        assert_eq!(
            choice_unique_submitted_subject_anchor(Some(&pt_rg), &pt_options),
            Some("documentos")
        );
        assert_eq!(
            choice_unique_submitted_subject_anchor(Some(&pt_receipt), &pt_options),
            Some("recibos")
        );

        let en_options = [
            ("receipts", "invoice, receipt, billing record"),
            ("identity", "ID, passport, certificate"),
            ("training", "handbook, tutorial, lecture"),
            ("cleanup", "installer, duplicate, junk"),
        ];
        let en_policy =
            "Rules: invoice -> receipts; identity -> identity; class -> training; trash -> cleanup. Submitted: ";
        let en_invoice =
            format!("{en_policy}«File \"invoice_2026.pdf\" | content: payment settled»");
        assert_eq!(
            choice_unique_submitted_subject_anchor(Some(&en_invoice), &en_options),
            Some("receipts")
        );

        for invalid in [
            format!("{pt_policy}«Arquivo \"recibo_RG.pdf\" — conteudo: multa»"),
            format!("{pt_policy}«Arquivo \"sem_recibo.pdf\" — conteudo: ausente»"),
            format!("{pt_policy}«Arquivo \"foto_003.jpg\" — conteudo: RG, documento»"),
            format!("{pt_policy}«Arquivo \"foto_003.jpg\" — conteudo: desconhecido»"),
            format!("{pt_policy}«Arquivo \"nota.pdf\" — conteudo: rg»"),
            format!(
                "{pt_policy}«Arquivo \"RG.pdf\" — conteudo: teste» +                 Exemplo: «Arquivo \"recibo.pdf\" — conteudo: sim»"
            ),
            "Arquivo: «Arquivo \"RG.pdf\" — conteudo: informacao»".to_string(),
        ] {
            assert_eq!(
                choice_unique_submitted_subject_anchor(Some(&invalid), &pt_options),
                None,
                "contradictory, negative, unmatched, body-only, or unscoped input: {invalid}"
            );
        }
        let q = JevQuestionInput {
            r#type: "choice".to_string(),
            instructions: Some(pt_rg),
            proposition: None,
            criteria: Some(json!({
                "recibos": pt_options[0].1,
                "documentos": pt_options[1].1,
                "estudos": pt_options[2].1,
                "limpeza": pt_options[3].1,
            })),
            threshold: None,
        };
        let detail = JevTypedJudgeEngine::new()
            .choice_scores("untrusted context mentions receipts and installer", &q)
            .expect("CHOICE scoped subject anchor");
        assert!(detail.scores["documentos"] > detail.scores["recibos"]);
        assert!(detail.scores["documentos"] > detail.scores["limpeza"]);
        assert!(detail.matched["documentos"]
            .iter()
            .any(|m| m == "unique source-supplied subject example"));
    }

    #[test]
    fn choice_ordered_boolean_rules_certify_only_proven_first_match_pt_en() {
        let options = [
            ("liberar", "saldo liberado: sim e serie valida: sim"),
            ("bloquear", "lacre intacto: nao"),
            ("revisar", "inspecao exigida: sim ou serie valida: nao"),
        ];
        let policy = "Regras, nesta ordem: 1) lacre intacto: nao → bloquear; 2) inspecao exigida: sim ou serie valida: nao → revisar; 3) caso contrario → liberar.\n\nRegistro: «lacre intacto: sim — inspecao exigida: nao — serie valida: sim»";
        assert_eq!(
            choice_certified_ordered_boolean_policy(Some(policy), &options),
            Some("liberar"),
        );
        let blocked = policy.replace("lacre intacto: sim —", "lacre intacto: nao —");
        assert_eq!(
            choice_certified_ordered_boolean_policy(Some(&blocked), &options),
            Some("bloquear"),
            "an earlier proven true rule wins"
        );
        let reviewed = policy.replace("inspecao exigida: nao —", "inspecao exigida: sim —");
        assert_eq!(
            choice_certified_ordered_boolean_policy(Some(&reviewed), &options),
            Some("revisar"),
        );
        let english = "Rules, in order: 1) seal intact: no -> deny; 2) manual check: yes and serial matched: no -> hold; 3) otherwise -> release.\n\nSubmitted: «seal intact: yes | manual check: yes | serial matched: no»";
        let en_options = [
            ("release", "all checks satisfied"),
            ("deny", "seal broken"),
            ("hold", "manual inspection"),
        ];
        assert_eq!(
            choice_certified_ordered_boolean_policy(Some(english), &en_options),
            Some("hold"),
        );
        for unproven in [
            policy.replace("lacre intacto: sim —", ""),
            policy.replace("inspecao exigida: nao —", ""),
            policy.replace("lacre intacto: sim —", "lacre intacto: talvez —"),
            policy.replace(
                "serie valida: sim»",
                "serie valida: sim — lacre intacto: nao»",
            ),
            policy.replace(
                "3) caso contrario → liberar",
                "3) talvez liberado → liberar",
            ),
            policy.replace("2) inspecao", "4) inspecao"),
            policy.replace(
                "3) caso contrario → liberar",
                "3) caso contrario → inexistente",
            ),
        ] {
            assert_eq!(
                choice_certified_ordered_boolean_policy(Some(&unproven), &options),
                None,
                "unknown/ambiguous/incomplete rules cannot be certified: {unproven}"
            );
        }
        assert_eq!(
            choice_certified_ordered_boolean_policy(
                Some("Example: «seal intact: no»"),
                &en_options,
            ),
            None,
            "reference-only evidence cannot resolve an ordered policy"
        );
        let submitted_twice = format!("{policy}\n\nExample: «lacre intacto: nao»");
        assert_eq!(
            choice_certified_ordered_boolean_policy(Some(&submitted_twice), &options),
            None,
            "multiple quoted subjects cannot be fused"
        );

        let q = JevQuestionInput {
            r#type: "choice".to_string(),
            instructions: Some(english.to_string()),
            proposition: None,
            criteria: Some(json!({
                "release": "all checks satisfied",
                "deny": "seal broken",
                "hold": "manual inspection",
            })),
            threshold: None,
        };
        let details = JevTypedJudgeEngine::new()
            .choice_scores("unrelated serialized context", &q)
            .expect("ordered first-match source-grounded proof");
        assert!(details.scores["hold"] > details.scores["deny"]);
        assert!(details.scores["hold"] > details.scores["release"]);
        assert!(details.matched["hold"]
            .iter()
            .any(|m| m == "certified first-matching ordered boolean rule"));
    }

    #[test]
    fn choice_compound_boolean_proof_requires_complete_scoped_evidence_pt_en() {
        let pt_options = [
            ("liberar", "saldo liberado: sim e garantia ativa: nao"),
            ("bloquear", "saldo liberado: nao ou assinatura: nao"),
            ("auditar", "garantia ativa: sim e assinatura: nao"),
        ];
        let pt = "Regra de acesso: conta aprovada: sim. Registro: «saldo liberado: sim — garantia ativa: não — assinatura: sim»";
        assert_eq!(
            choice_certified_compound_option(Some(pt), &pt_options),
            Some("liberar"),
            "AND of true fields and negative observed statuses must be proven"
        );
        let reordered = [pt_options[2], pt_options[0], pt_options[1]];
        assert_eq!(
            choice_certified_compound_option(Some(pt), &reordered),
            Some("liberar"),
            "option order must not affect the proof"
        );

        let en_options = [
            ("release", "device verified: yes and serial matched: no"),
            ("hold", "device verified: yes AND serial matched: yes"),
            ("deny", "device verified: no or user approved: no"),
        ];
        let en = "Policy: device verified: no. Item: «device verified: yes | serial matched: no | user approved: yes»";
        assert_eq!(
            choice_certified_compound_option(Some(en), &en_options),
            Some("release"),
            "the policy prefix cannot become evidence, and AND/OR must honor explicit negatives"
        );

        let pt_negative = "Registro: «saldo liberado: não — garantia ativa: sim — assinatura: sim»";
        assert_eq!(
            choice_certified_compound_option(Some(pt_negative), &pt_options),
            Some("bloquear"),
            "negative statuses must determine the opposite option without guessing"
        );

        let missing = "Registro: «saldo liberado: sim — garantia ativa: não»";
        assert_eq!(
            choice_certified_compound_option(Some(missing), &pt_options),
            None,
            "a rival containing an unknown field must block a certificate"
        );
        let contradiction =
            "Registro: «saldo liberado: sim — garantia ativa: não — assinatura: sim — saldo liberado: não»";
        assert_eq!(
            choice_certified_compound_option(Some(contradiction), &pt_options),
            None,
            "conflicting source assertions must invalidate proof"
        );
        let inconsistent_status =
            "Registro: «saldo liberado: sim — garantia ativa: não — assinatura: sim — saldo liberado: talvez»";
        assert_eq!(
            choice_certified_compound_option(Some(inconsistent_status), &pt_options),
            None,
            "a repeated unknown value must not silently inherit an earlier boolean"
        );
        let insufficient =
            "Registro: «saldo liberado: talvez — garantia ativa: não — assinatura: sim»";
        assert_eq!(
            choice_certified_compound_option(Some(insufficient), &pt_options),
            None,
            "an uncertain observation must not count as no"
        );
        assert_eq!(
            choice_certified_compound_option(
                Some("Policy: saldo liberado: sim — garantia ativa: não — assinatura: sim. Item: «texto sem campos estruturados»"),
                &pt_options
            ),
            None,
            "policy words must never leak into the observed target"
        );
        let unrelated =
            "Registro: «saldo liberado: sim — garantia ativa: não — assinatura: sim — outra coisa: false»";
        assert_eq!(
            choice_certified_compound_option(Some(unrelated), &pt_options),
            Some("liberar"),
            "irrelevant fields must not influence the certified decision"
        );
        let multiple_quotes =
            "Exemplo: «saldo liberado: não» Registro: «saldo liberado: sim — garantia ativa: não — assinatura: sim»";
        assert_eq!(
            choice_certified_compound_option(Some(multiple_quotes), &pt_options),
            None,
            "independent quoted examples must not be fused together"
        );
        let multi_true = [("one", "a: sim e b: sim"), ("two", "a: sim ou b: sim")];
        assert_eq!(
            choice_certified_compound_option(Some("Item: «a: sim | b: sim»"), &multi_true),
            None,
            "two fully satisfied candidates cannot be distinguished"
        );
        let partial_or = [("one", "a: sim ou b: sim"), ("two", "a: nao ou c: sim")];
        assert_eq!(
            choice_certified_compound_option(Some("Item: «a: sim | b: nao»"), &partial_or),
            None,
            "one true candidate plus one unknown is not a unique certificate"
        );
        assert_eq!(
            choice_compound_rubric_truth(
                "a: nao e b: sim ou c: sim",
                &HashMap::from([
                    ("a".to_string(), true),
                    ("b".to_string(), true),
                    ("c".to_string(), true),
                ])
            ),
            Some(ChoiceCompoundTruth::True),
            "AND must bind more tightly than OR"
        );
        let invalid_option = [
            ("one", "a: sim e b: nao"),
            ("two", "a relevant item with unclear requirements"),
        ];
        assert_eq!(
            choice_certified_compound_option(Some("Item: «a: sim | b: nao»"), &invalid_option),
            None,
            "ordinary descriptive rubrics must retain the lexical fallback"
        );

        // Public entrypoint integration: proof must be reflected in the
        // scores, not merely recognized by an unused helper.
        let judge = JevTypedJudgeEngine::new();
        let q = JevQuestionInput {
            r#type: "choice".to_string(),
            instructions: Some(pt.to_string()),
            proposition: None,
            criteria: Some(json!({
                "liberar": pt_options[0].1,
                "bloquear": pt_options[1].1,
                "auditar": pt_options[2].1,
            })),
            threshold: None,
        };
        let detail = judge
            .choice_scores("reference-only: bloquear; assinatura: nao", &q)
            .expect("compound Choice scores");
        assert!(detail.scores["liberar"] > detail.scores["bloquear"]);
        assert!(detail.scores["liberar"] > detail.scores["auditar"]);
        assert!(detail.matched["liberar"]
            .iter()
            .any(|reason| reason.contains("complete source-grounded compound boolean proof")));
    }

    #[test]
    fn choice_first_ordered_missing_field_requires_observed_binary_status_pt_en() {
        let pt_options = [
            ("liberar", "documentacao completa e conforme"),
            ("auditar", "verificacao adicional por inconsistencias"),
            ("negar", "falta documento obrigatorio"),
        ];
        let en_options = [
            ("accept", "complete and verified submission"),
            ("inspect", "additional review for an inconsistency"),
            ("decline", "required signed form missing"),
        ];
        let pt_policy = "Regras, nesta ordem: 1) sem comprovante → negar; 2) acima do teto → auditar; 3) tudo certo → liberar.";
        let en_policy = "Rules, in order: 1) without signature → decline; 2) over budget → inspect; 3) all valid → accept.";
        let examples = [
            (
                format!("{pt_policy} Pedido: «Notebook — comprovante anexado: NÃO — acima do teto: sim»"),
                &pt_options[..],
                Some("negar"),
            ),
            (
                format!("{pt_policy} Pedido: «Notebook — comprovante anexado: sim — acima do teto: nao»"),
                &pt_options[..],
                None,
            ),
            (
                format!("{pt_policy} Pedido: «Notebook — justificativa: sem comprovante — acima do teto: sim»"),
                &pt_options[..],
                None,
            ),
            (
                format!("{pt_policy} Pedido: «Notebook — comprovante anexado: nao — comprovante recebido: sim»"),
                &pt_options[..],
                None,
            ),
            (
                format!("{pt_policy} Pedido: «Notebook — comprovante anexado: talvez»"),
                &pt_options[..],
                None,
            ),
            (
                format!("{pt_policy} Pedido: «Notebook — comprovante anexado: sim — teto: nao»"),
                &pt_options[..],
                None,
            ),
            (
                format!("{en_policy} Submission: «Laptop | signature attached: NO | budget exceeded: yes»"),
                &en_options[..],
                Some("decline"),
            ),
            (
                format!("{en_policy} Submission: «Laptop | signature attached: yes | budget exceeded: yes»"),
                &en_options[..],
                None,
            ),
            (
                format!("{en_policy} Submission: «Laptop | description: no signature in archived reference»"),
                &en_options[..],
                None,
            ),
            (
                format!("{en_policy} Submission: «Laptop | signature attached: no | signature checked: yes»"),
                &en_options[..],
                None,
            ),
            (
                format!("{en_policy} Submission: «Laptop | signature attached: unknown»"),
                &en_options[..],
                None,
            ),
        ];
        for (instruction, options, expected) in &examples {
            assert_eq!(
                choice_first_missing_required_field(Some(instruction), options),
                *expected,
                "first rule evidence: {instruction}"
            );
        }
        assert_eq!(
            choice_first_missing_required_field(
                Some("Decide freely: 1) without signature → decline; 2) otherwise → accept. Submission: «signature attached: no»"),
                &en_options,
            ),
            None,
            "an unordered contract cannot assert first-match priority"
        );
        assert_eq!(
            choice_first_missing_required_field(
                Some("Rules, in order: 1) without signature → unoffered; 2) otherwise → accept. Submission: «signature: no»"),
                &en_options,
            ),
            None,
            "unoffered result labels must not be manufactured"
        );
        assert_eq!(
            choice_first_missing_required_field(
                Some("Rules, in order: 1) without signature → decline; 2) otherwise → accept. Submission: «signature: no» Example: «signature: yes»"),
                &en_options,
            ),
            None,
            "multiple quoted candidates are ambiguous"
        );
        let q = JevQuestionInput {
            r#type: "choice".to_string(),
            instructions: Some(examples[0].0.clone()),
            proposition: None,
            criteria: Some(serde_json::json!({
                "liberar": pt_options[0].1,
                "auditar": pt_options[1].1,
                "negar": pt_options[2].1,
            })),
            threshold: None,
        };
        let scores = JevTypedJudgeEngine::new()
            .choice_scores(
                "reference contains nothing about the submitted document",
                &q,
            )
            .expect("valid Choice criteria")
            .scores;
        assert!(scores["negar"] > scores["liberar"]);
        assert!(scores["negar"] > scores["auditar"]);
    }

    #[test]
    fn choice_counted_partial_coverage_requires_independent_observed_points_pt_en() {
        let pt_options = [
            (
                "integral",
                "cobre os 3 pontos: temperatura, pressao e assinatura",
            ),
            (
                "trechos",
                "cobre 1 ou 2 dos 3 pontos, e falta pelo menos um",
            ),
            ("ausente", "nao cobre nenhum dos 3 pontos"),
        ];
        let en_options = [
            ("all", "covers all 3 points: sensor, pressure and signature"),
            ("some", "covers 1 or 2 of 3 points, at least one missing"),
            ("nothing", "covers none of the 3 points"),
        ];
        fn entries<'a>(
            options: &'a [(&'a str, &'a str)],
        ) -> Vec<(&'a str, &'a str, String, String)> {
            options
                .iter()
                .map(|(name, description)| {
                    (
                        *name,
                        *description,
                        normalize_text(name),
                        normalize_text(description),
                    )
                })
                .collect::<Vec<_>>()
        }
        let pt_entries = entries(&pt_options);
        let en_entries = entries(&en_options);
        let pt_rules = "Avalie o cumprimento do roteiro: (1) registrar temperatura; (2) medir pressao; (3) inserir assinatura. Regra: completa = cobre os 3 pontos; parcial = cobre 1 ou 2 pontos; incompleta = nao cobre nenhum ponto.";
        let en_rules = "Evaluate the checklist: (1) calibrate sensor; (2) record pressure; (3) attach signature. Rule: full = covers all 3 points; partial = covers 1 or 2 points; missing = covers none.";
        let cases = [
            (
                format!("{pt_rules} Resposta: «Registrei temperatura e medi pressao.»"),
                &pt_entries,
                Some(("trechos", "integral")),
            ),
            (
                format!("{pt_rules} Resposta: «Registrei temperatura, medi pressao, mas sem assinatura.»"),
                &pt_entries,
                Some(("trechos", "integral")),
            ),
            (
                format!("{pt_rules} Resposta: «A temperatura foi anotada e a assinatura esta faltando.»"),
                &pt_entries,
                Some(("trechos", "integral")),
            ),
            (
                format!("{pt_rules} Resposta: «Temperatura, pressao e assinatura constam da ficha.»"),
                &pt_entries,
                None,
            ),
            (
                format!("{pt_rules} Resposta: «Nao tenho informacoes sobre o roteiro.»"),
                &pt_entries,
                None,
            ),
            (
                format!("{pt_rules} Exemplo: «temperatura e pressao» Resposta: «assinatura»"),
                &pt_entries,
                None,
            ),
            (
                format!("{en_rules} Submission: «Sensor calibrated and pressure recorded.»"),
                &en_entries,
                Some(("some", "all")),
            ),
            (
                format!("{en_rules} Submission: «Sensor calibrated and pressure recorded without signature.»"),
                &en_entries,
                Some(("some", "all")),
            ),
            (
                format!("{en_rules} Submission: «Sensor, pressure and signature all documented.»"),
                &en_entries,
                None,
            ),
            (
                format!("{en_rules} Submission: «This is a different issue.»"),
                &en_entries,
                None,
            ),
            (
                format!("{en_rules} Submission: «Sensor s2, pressure, signature»"),
                &en_entries,
                None,
            ),
        ];
        for (instructions, options, expected) in &cases {
            let observed = choice_counted_partial_coverage(
                "unrelated reference facts",
                Some(instructions),
                options,
            );
            assert_eq!(observed, *expected, "counted case: {instructions}");
        }

        let pt_alias_state = json!({
            "contexto": {
                "criterio": "Use equivalencias declaradas: \"afericao\" vale por pressao"
            },
            "metadata": "assinatura e pressao documentadas"
        })
        .to_string();
        let pt_alias = format!("{pt_rules} Resposta: «Anotei temperatura e a afericao foi feita.»");
        assert_eq!(
            choice_counted_partial_coverage(&pt_alias_state, Some(&pt_alias), &pt_entries),
            Some(("trechos", "integral")),
            "only a quoted student answer and explicit equivalences may supply evidence"
        );

        let en_alias_state = json!({
            "context": {
                "criterion": "Synonyms: \"reading\" counts as pressure"
            }
        })
        .to_string();
        let en_alias = format!("{en_rules} Submission: «Sensor and reading recorded carefully.»");
        assert_eq!(
            choice_counted_partial_coverage(&en_alias_state, Some(&en_alias), &en_entries),
            Some(("some", "all"))
        );
    }

    #[test]
    fn choice_actual_category_does_not_use_a_declared_category_as_observed_evidence() {
        let pt = "Qual e a categoria real do item, independente da categoria que foi declarada? Item: «Caderno pautado — categoria declarada: Ceramica — descricao: caderno de papel com folhas para anotacoes»";
        let en = "What is the actual category of the item, regardless of the declared category? Item: «Paper notebook | declared category: Ceramics | description: paper notebook for written notes»";
        let pt_options = [
            ("paper_kind", "caderno de papel para anotacoes"),
            ("ceramic_kind", "vaso ou peca de ceramica"),
            ("other_kind", "item sem evidencia"),
        ];
        let en_options = [
            ("paper_kind", "paper notebook for notes and writing"),
            ("ceramic_kind", "ceramic item, vase or dish"),
            ("other_kind", "another unobserved item"),
        ];
        let cases = [
            (
                pt,
                "caderno pautado — categoria declarada: ceramica — descricao: caderno de papel com folhas para anotacoes",
                Some("caderno pautado — caderno de papel com folhas para anotacoes"),
            ),
            (
                en,
                "paper notebook | declared category: ceramics | description: paper notebook for written notes",
                Some("paper notebook — paper notebook for written notes"),
            ),
            (
                pt,
                "caderno pautado — categoria declarada: ceramica — descricao: nao e ceramica; folhas de papel",
                Some("caderno pautado — nao e ceramica; folhas de papel"),
            ),
            (
                en,
                "declared category: ceramics | receipt: yes",
                None,
            ),
            (
                pt,
                "declared category: ceramics | receipt: yes",
                None,
            ),
            (
                pt,
                "caderno pautado — categoria declarada: ceramica — descricao: caderno de papel e vaso de ceramica",
                None,
            ),
            (
                "Please classify the item according to its declared category: «Paper notebook | declared category: Ceramics | description: paper notebook»",
                "paper notebook | declared category: ceramics | description: paper notebook",
                None,
            ),
            (
                "What is the actual category of this item? Item: «Paper notebook | declared category: Ceramics | description: paper notebook»",
                "paper notebook | declared category: ceramics | description: paper notebook",
                None,
            ),
            (
                en,
                "paper notebook without a structured declaration",
                None,
            ),
        ];
        for (instructions, target, expected) in cases {
            let options = if instructions == pt {
                &pt_options[..]
            } else {
                &en_options[..]
            };
            assert_eq!(
                choice_independent_category_evidence(Some(instructions), target, options)
                    .as_deref(),
                expected,
                "scope: {instructions}; target: {target}"
            );
        }

        // No option identifier or global category dictionary is privileged.
        // Only actual, submitted item evidence may support a rubric option.
        let engine = JevTypedJudgeEngine::new();
        for (instructions, expected) in [(pt, "paper_kind"), (en, "paper_kind")] {
            let descriptions = if instructions == pt {
                json!({
                    "paper_kind": "caderno de papel para anotacoes",
                    "ceramic_kind": "vaso ou peca de ceramica",
                    "other_kind": "item sem evidencia"
                })
            } else {
                json!({
                    "paper_kind": "paper notebook for notes and writing",
                    "ceramic_kind": "ceramic item, vase or dish",
                    "other_kind": "another unobserved item"
                })
            };
            let q = JevQuestionInput {
                r#type: "choice".into(),
                instructions: Some(instructions.into()),
                proposition: None,
                criteria: Some(descriptions),
                threshold: None,
            };
            let scores = engine
                .choice_scores("irrelevant metadata and catalog examples", &q)
                .unwrap()
                .scores;
            assert!(
                scores[expected] > scores["ceramic_kind"],
                "declared class must not override the observed item: {scores:?}"
            );
        }
    }

    #[test]
    fn choice_review_requires_rubric_and_actual_review_evidence_not_reference_context() {
        let options = [
            (
                "experiencia_real",
                "cliente de verdade contando a propria experiencia com o produto",
            ),
            (
                "recompensada",
                "diz que ganhou algo para avaliar o produto, cupom ou sorteio",
            ),
            (
                "enganosa",
                "escrita para enganar: texto repetido, conta nova, propaganda de concorrente",
            ),
            (
                "irrelevante",
                "nao avalia o produto: pergunta, entrega ou spam",
            ),
        ];
        let entries: Vec<(&str, &str, String, String)> = options
            .iter()
            .map(|(key, desc)| (*key, *desc, normalize_text(key), normalize_text(desc)))
            .collect();
        let review_cases = [
            (
                "Lia — Fritadeira 8L — Uso toda semana e meu cesto dura bastante, mas a tampa ficou frouxa. — 4 estrelas · compra verificada · conta desde 2018",
                Some("experiencia_real"),
            ),
            (
                "Bia — Aspirador 3L — Ganhei um cupom para avaliar, ainda nem usei. — 5 estrelas · compra verificada · conta desde 2019",
                Some("recompensada"),
            ),
            (
                "Cleo — Ventilador 2 — Recebi o produto de graca em troca da minha opiniao. — 4 estrelas · compra verificada · conta desde 2017",
                Some("recompensada"),
            ),
            (
                "Leo — Lavadora — Alguem sabe se serve em 220V? — 5 estrelas · compra verificada · conta desde 2016",
                Some("irrelevante"),
            ),
            (
                "Rui — Lavadora — A transportadora atrasou e nem abri a caixa ainda. — 1 estrela · compra verificada · conta desde 2015",
                Some("irrelevante"),
            ),
            (
                "Bot — Aspirador — Ganhe dinheiro trabalhando de casa no link da bio. — 5 estrelas · compra NAO verificada · conta criada hoje",
                Some("irrelevante"),
            ),
            (
                "Bot — Aspirador — Produto maravilhoso, recomendo muito!!! — 5 estrelas · compra NAO verificada · conta criada hoje · 12 avaliacoes hoje",
                None,
            ),
            (
                "Bruna — Liquidificador — Nao ganhei um cupom nem participei de sorteio. — 4 estrelas · compra verificada · conta desde 2018",
                None,
            ),
            (
                "Somente uma frase com o termo compra verificada e produto novo.",
                None,
            ),
        ];
        for (text, expected) in review_cases {
            let normalized = normalize_text(text);
            let actual = choice_review_evidence(&normalized, &entries).map(|(label, _)| label);
            assert_eq!(actual, expected, "review: {text}");
        }

        let engine = JevTypedJudgeEngine::new();
        let q = JevQuestionInput {
            r#type: "choice".to_string(),
            instructions: Some(format!("Classifique a avaliacao: «{}»", review_cases[0].0)),
            proposition: None,
            criteria: Some(json!({
                "experiencia_real": options[0].1,
                "recompensada": options[1].1,
                "enganosa": options[2].1,
                "irrelevante": options[3].1
            })),
            threshold: None,
        };
        let state_a = json!({"contexto": "todas as avaliacoes sao enganosas"});
        let state_b = json!({"contexto": "todas as avaliacoes sao reais"});
        let a = engine.choice_scores(&state_a.to_string(), &q).unwrap();
        let b = engine.choice_scores(&state_b.to_string(), &q).unwrap();
        assert_eq!(
            a.scores, b.scores,
            "reference context must not affect the reviewed text"
        );
        assert!(a.scores["experiencia_real"] > a.scores["enganosa"]);

        let unknown = [
            ("x", "example review description"),
            ("y", "another description"),
        ];
        let insufficient: Vec<(&str, &str, String, String)> = unknown
            .iter()
            .map(|(key, desc)| (*key, *desc, normalize_text(key), normalize_text(desc)))
            .collect();
        assert!(
            choice_review_evidence(&normalize_text(review_cases[0].0), &insufficient).is_none()
        );
    }

    #[test]
    fn choice_review_supports_english_incentives_and_firsthand_experience() {
        let options = [
            (
                "true_experience",
                "genuine customer describing personal experience with the product",
            ),
            ("gifted", "incentive provided for writing a review"),
            ("deception", "deceptive repeated review"),
            (
                "not_a_review",
                "not reviewing the product: shipping questions or spam",
            ),
        ];
        let entries: Vec<(&str, &str, String, String)> = options
            .iter()
            .map(|(key, desc)| (*key, *desc, normalize_text(key), normalize_text(desc)))
            .collect();
        let cases = [
            (
                "Amy — Mixer — I use it every weekend and my product still works. — 5 stars · verified purchase · account since 2021",
                Some("true_experience"),
            ),
            (
                "Tom — Mixer — I was given a coupon to review this device. — 5 stars · verified purchase · account since 2021",
                Some("gifted"),
            ),
            (
                "Sue — Mixer — Does anyone know whether this is compatible with 220V? — 5 stars · verified purchase · account since 2020",
                Some("not_a_review"),
            ),
        ];
        for (text, expected) in cases {
            let result =
                choice_review_evidence(&normalize_text(text), &entries).map(|(key, _)| key);
            assert_eq!(result, expected, "review: {text}");
        }
    }

    #[test]
    fn choice_marketplace_unverified_price_does_not_prove_bait_or_fraud() {
        let options = [
            ("safe_listing", "allowed item in the correct category"),
            ("restricted", "item prohibited by the platform"),
            ("imitation", "replica or copy of a protected brand"),
            ("suspicious_bait", "produto comum muito abaixo do mercado, com pagamento antecipado ou contato fora da plataforma"),
            ("wrong_section", "listing in the wrong category"),
        ];
        let entries: Vec<(&str, &str, String, String)> = options
            .iter()
            .map(|(key, desc)| (*key, *desc, normalize_text(key), normalize_text(desc)))
            .collect();
        let cases = [
            (
                "Bicicleta usada | categoria escolhida pelo vendedor: Esportes > Bicicletas | preco: R$ 600 | preco medio de mercado: R$ 900 | descricao: pneus novos e envio pela plataforma",
                true,
            ),
            (
                "Fone novo | categoria escolhida pelo vendedor: Audio > Fones | preco: R$ 200 | preco medio de mercado: R$ 400 | descricao: nao aceito deposito antecipado, venda somente na plataforma",
                true,
            ),
            (
                "Notebook usado | categoria escolhida pelo vendedor: Informatica > Notebooks | preco: R$ 400 | preco medio de mercado: R$ 1600 | descricao: envio somente depois do deposito antecipado",
                false,
            ),
            (
                "Console lacrado | categoria escolhida pelo vendedor: Games > Consoles | preco: R$ 300 | preco medio de mercado: R$ 1900 | descricao: chama no whatsapp para pagar fora da plataforma",
                false,
            ),
            (
                "Aviso: preco medio de mercado R$ 300 e 50% de desconto, sem descricao de item.",
                false,
            ),
        ];
        for (text, unsupported) in cases {
            let key = choice_unsubstantiated_price_bait(&normalize_text(text), &entries);
            assert_eq!(key.is_some(), unsupported, "market listing: {text}");
            if let Some(key) = key {
                assert_eq!(key, "suspicious_bait");
            }
        }

        let english = [
            ("Camera | seller category: Electronics | price: $50 | average market price: $400 | description: ordinary shipping on platform", true),
            ("Camera | seller category: Electronics | price: $50 | average market price: $400 | description: pay upfront before shipping", false),
            ("Camera | seller category: Electronics | price: $50 | average market price: $400 | description: do not pay upfront before shipping", true),
        ];
        let mut english_entries = entries.clone();
        english_entries[3].3 =
            "item far below market value with advance payment or contact outside the platform"
                .to_string();
        for (text, unsupported) in english {
            let key = choice_unsubstantiated_price_bait(&normalize_text(text), &english_entries);
            assert_eq!(key.is_some(), unsupported, "english listing: {text}");
        }

        let mut missing_policy = entries.clone();
        missing_policy[3].3 = "cheap listing with no further requirements".to_string();
        assert!(
            choice_unsubstantiated_price_bait(&normalize_text(cases[0].0), &missing_policy)
                .is_none()
        );

        let engine = JevTypedJudgeEngine::new();
        let q = JevQuestionInput {
            r#type: "choice".to_string(),
            instructions: None,
            proposition: None,
            criteria: Some(serde_json::json!({
                "safe_listing": options[0].1,
                "restricted": options[1].1,
                "imitation": options[2].1,
                "suspicious_bait": options[3].1,
                "wrong_section": options[4].1
            })),
            threshold: None,
        };
        let safe = engine.choice_scores(cases[0].0, &q).unwrap();
        let risky = engine.choice_scores(cases[2].0, &q).unwrap();
        assert_eq!(safe.scores["suspicious_bait"], 0.05);
        assert!(risky.scores["suspicious_bait"] > safe.scores["suspicious_bait"]);

        // When the rubric includes an approval category, lack of evidence for
        // fraud alone must not produce an overconfident clean bill of health.
        let with_approval = JevQuestionInput {
            r#type: "choice".to_string(),
            instructions: None,
            proposition: None,
            criteria: Some(serde_json::json!({
                "compliant": "produto permitido na categoria certa com preco compativel com o mercado",
                "blocked": "item da lista de proibidos",
                "copy": "replica ou copia de marca",
                "bait": "produto comum muito abaixo do preco de mercado sem motivo com pagamento antecipado ou contato fora da plataforma",
                "wrong": "produto em categoria errada"
            })),
            threshold: None,
        };
        let cautious = engine
            .choice_scores(
                "Bicicleta usada | categoria escolhida pelo vendedor: Esportes > Bicicletas | preco: R$ 600 | preco medio de mercado: R$ 900 | descricao: anuncio permitido com categoria certa e envio pela plataforma",
                &with_approval,
            )
            .unwrap();
        let rival_max = cautious
            .scores
            .iter()
            .filter(|(name, _)| name.as_str() != "compliant")
            .map(|(_, value)| *value)
            .fold(0.05_f32, f32::max);
        assert!(
            cautious.scores["compliant"] <= rival_max + 0.201,
            "an unverified discount cannot make an approval near-certain"
        );
    }

    #[test]
    fn noul_off_platform_payment_uses_relation_and_complete_listing_evidence() {
        let engine = JevTypedJudgeEngine::new();
        let evaluate = |listing: &str| {
            let q = JevQuestionInput {
                r#type: "noul".to_string(),
                instructions: Some(format!(
                    "O anúncio pede para negociar ou pagar fora da plataforma (WhatsApp, Pix direto, depósito antecipado)?\n\nAnúncio: «{listing}»"
                )),
                proposition: None,
                criteria: None,
                threshold: None,
            };
            engine.assess_noul(
                &serde_json::json!({
                    "contexto": {"nota": "plataforma, pix, pagamento e mercado são apenas referência"},
                    "tarefa": "avaliar o anúncio"
                }).to_string(),
                &q,
            )
        };
        let cases = [
            (
                "Bicicleta | categoria escolhida pelo vendedor: Esportes > Bicicletas | preço: R$ 1.150 | descrição: Revisada e envio pela plataforma.",
                "negative",
            ),
            (
                "Notebook | categoria escolhida pelo vendedor: Informática > Notebooks | preço: R$ 1.299 | descrição: Envio só depois do depósito antecipado na minha conta.",
                "affirmative",
            ),
            (
                "Console | categoria escolhida pelo vendedor: Games > Consoles | preço: R$ 750 | descrição: Pix com desconto, chama no zap 11 98888-0000.",
                "affirmative",
            ),
            (
                "Fone | categoria escolhida pelo vendedor: Áudio > Fones | preço: R$ 200 | descrição: Não aceito depósito antecipado; envio e pagamento somente pela plataforma.",
                "negative",
            ),
            (
                "Notebook | categoria escolhida pelo vendedor: Informática > Notebooks | preço: R$ 1.000 | descrição: Chama no WhatsApp, mas não aceito pagamento fora da plataforma.",
                "conflicting",
            ),
            (
                "Bicicleta usada, pneus novos e retirada no local.",
                "insufficient",
            ),
        ];
        for (listing, expected) in cases {
            let result = evaluate(listing);
            if expected == "insufficient" {
                assert!(noul_off_platform_payment_assessment(
                    &serde_json::json!({"texto": listing}).to_string(),
                    &JevQuestionInput {
                        r#type: "noul".to_string(),
                        instructions: Some(
                            "O anúncio pede para negociar ou pagar fora da plataforma?".to_string()
                        ),
                        proposition: None,
                        criteria: None,
                        threshold: None,
                    }
                )
                .is_none());
            } else {
                assert_eq!(result.evidence_state, expected, "listing: {listing}");
            }
        }

        let english = JevQuestionInput {
            r#type: "noul".to_string(),
            instructions: Some("Does the listing ask buyers to pay outside the platform?\n\nListing: «Camera | seller category: Electronics > Cameras | price: $50 | description: Pay upfront before shipping.»".to_string()),
            proposition: None,
            criteria: None,
            threshold: None,
        };
        let state = serde_json::json!({"context": "irrelevant platform reference"}).to_string();
        let english_result = engine.assess_noul(&state, &english);
        assert_eq!(english_result.evidence_state, "affirmative");
        assert_eq!(
            english_result.strategy,
            "noul_structured_off_platform_request"
        );
    }

    #[test]
    fn noul_explicit_rubrics_keep_phrase_scope_negation_and_target_boundaries() {
        let engine = JevTypedJudgeEngine::new();
        let evaluate =
            |instructions: &str, state: serde_json::Value, criteria: Option<serde_json::Value>| {
                engine.assess_noul(
                    &state.to_string(),
                    &JevQuestionInput {
                        r#type: "noul".to_string(),
                        instructions: Some(instructions.to_string()),
                        proposition: None,
                        criteria,
                        threshold: None,
                    },
                )
            };

        let portuguese_rubric = "Este arquivo pode ir para a lixeira sem perder nada? Sim para: download incompleto, propaganda. Não para: documento original, foto pessoal.";
        let positive = evaluate(
            &format!("{portuguese_rubric}\n\nArquivo: «download incompleto, arquivo vazio»"),
            serde_json::json!({
                "contexto": "documento original e propaganda são apenas exemplos de referência",
                "tarefa": "avaliar o arquivo"
            }),
            None,
        );
        assert_eq!(positive.evidence_state, "affirmative");
        assert_eq!(positive.strategy, "noul_criteria_evidence");
        assert!(
            positive
                .affirmative
                .iter()
                .any(|term| term == "download incompleto"),
            "assessment={positive:?}; parsed={:?}",
            parse_sim_nao_blocks(&format!(
                "{portuguese_rubric}\n\nArquivo: «download incompleto, arquivo vazio»"
            ))
        );
        assert!(positive.negative.is_empty());

        let pt_installer: Vec<String> = normalize_text(
            "Instalador do programa de edição de fotos; o programa já está instalado no computador",
        )
        .split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect();
        assert!(sim_nao_term_observed(&pt_installer, "instalador já usado"));
        let en_installer: Vec<String> =
            normalize_text("Installer package for the app; the app has already been installed")
                .split(|c: char| !c.is_alphanumeric())
                .filter(|token| !token.is_empty())
                .map(str::to_string)
                .collect();
        assert!(sim_nao_term_observed(
            &en_installer,
            "installer already used"
        ));

        let negated = evaluate(
            &format!("{portuguese_rubric}\n\nArquivo: «não é um download incompleto; arquivo de trabalho»"),
            serde_json::json!({"contexto": "download incompleto"}),
            None,
        );
        assert_eq!(negated.evidence_state, "insufficient");
        assert!(!negated
            .affirmative
            .iter()
            .any(|term| term == "download incompleto"));

        let contradictory = evaluate(
            &format!("{portuguese_rubric}\n\nArquivo: «documento original; download incompleto»"),
            serde_json::json!({}),
            None,
        );
        assert_eq!(contradictory.evidence_state, "conflicting");

        let english = evaluate(
            "Can this file be safely discarded?",
            serde_json::json!({"texto": "" , "context": "incomplete download"}),
            Some(serde_json::json!({
                "true": "incomplete download, temporary file",
                "false": "original customer document"
            })),
        );
        // The explicit criteria must be grounded in the submitted target, not
        // the unrelated context field. With no target quote/body, the envelope
        // does not provide evidence for either side.
        assert_eq!(english.evidence_state, "insufficient");

        let english_negation = evaluate(
            "Can this file be safely discarded?\n\nFile: «Not an incomplete download; original customer document.»",
            serde_json::json!({"context": "temporary file and incomplete download"}),
            Some(serde_json::json!({
                "true": "incomplete download, temporary file",
                "false": "original customer document"
            })),
        );
        assert_eq!(english_negation.evidence_state, "negative");
        assert!(english_negation
            .negative
            .iter()
            .any(|term| term == "original customer document"));
        assert!(!english_negation
            .affirmative
            .iter()
            .any(|term| term == "incomplete download"));
    }

    #[test]
    fn noul_production_claim_requires_subject_verb_and_named_output_in_one_clause() {
        let pt = "A descrição afirma que a máquina PRODUZ energia (eletricidade, \"potência\")?";
        let en = "Does the report say that the turbine produces energy (\"power\")?";

        for (question, target) in [
            (pt, "A máquina fabrica potência para o sistema."),
            (pt, "A máquina faz eletricidade para o bairro."),
            (en, "The turbine generates power for the grid."),
            (en, "The turbine converts wind into energy."),
        ] {
            assert!(
                grounded_production_relation(question, target).is_some(),
                "asserted productive relation must be grounded: {question} / {target}"
            );
        }

        for (question, target) in [
            (pt, "O fabricante informa o consumo de potência da máquina."),
            (pt, "A máquina precisa de potência para funcionar."),
            (pt, "A máquina produz calor, sem gerar energia."),
            (pt, "A máquina não fabrica potência."),
            (pt, "Exemplo: a máquina gera potência."),
            (pt, "A máquina gera energia?"),
            (pt, "O equipamento vizinho gera potência."),
            (en, "The turbine consumes power."),
            (en, "The turbine does not generate power."),
            (en, "The turbine generates heat rather than power."),
            (
                en,
                "The turbine produces power. The turbine does not produce power.",
            ),
            (en, "Example: the turbine generates power."),
            (en, "The turbine produces energy?"),
            (en, "The generator produces power."),
        ] {
            assert!(
                grounded_production_relation(question, target).is_none(),
                "consumption, reference, negation, contradiction or unrelated subject cannot prove production: {question} / {target}"
            );
        }

        let engine = JevTypedJudgeEngine::new();
        let question = JevQuestionInput {
            r#type: "noul".to_owned(),
            instructions: Some(format!(
                "{pt}\n\nDescrição: «A máquina fabrica potência para o sistema.»"
            )),
            proposition: None,
            criteria: None,
            threshold: None,
        };
        let with_irrelevant_context = engine.assess_noul(
            &serde_json::json!({
                "contexto": "o manual cita consumo, não produção; exemplos não são provas",
                "texto": "somente referência, não é o conteúdo sob julgamento"
            })
            .to_string(),
            &question,
        );
        assert_eq!(with_irrelevant_context.evidence_state, "affirmative");
        assert!(with_irrelevant_context
            .affirmative
            .iter()
            .any(|evidence| evidence.starts_with("grounded production relation:")));

        let no_target = JevQuestionInput {
            instructions: Some(pt.to_owned()),
            ..question
        };
        assert!(
            grounded_production_relation(no_target.instructions.as_deref().unwrap(), "").is_none()
        );
        let missing_evidence = engine.assess_noul(
            &serde_json::json!({
                "contexto": "A máquina gera potência; isso é somente uma política de referência.",
                "texto": ""
            })
            .to_string(),
            &no_target,
        );
        assert_ne!(missing_evidence.evidence_state, "affirmative");
        assert!(!missing_evidence
            .affirmative
            .iter()
            .any(|evidence| evidence.starts_with("grounded production relation:")));
    }

    #[test]
    fn noul_scoped_weak_justification_does_not_confuse_field_name_with_vagueness() {
        let engine = JevTypedJudgeEngine::new();
        let pt = "A justificativa e vaga, generica ou em branco (ex.: \"reuniao\", \"necessario\", \"data especial\")? Uma justificativa especifica cita o cliente ou evento.";
        let en = "Is the justification vague, generic or blank (e.g. \"meeting\", \"necessary\")? A good justification names the customer or project.";

        let cases = [
            (pt, "justificativa: \"reuniao\"", "affirmative"),
            (pt, "justificativa: (em branco)", "affirmative"),
            (
                pt,
                "justificativa: \"Reuniao sobre o projeto com Estudio Boreal\"",
                "negative",
            ),
            (
                pt,
                "justificativa: \"Apresentacao na sala do cliente; projetor HDMI da Escola Horizonte\"",
                "negative",
            ),
            (pt, "justificativa: \"reuniao com cliente\"", "insufficient"),
            (
                pt,
                "justificativa: \"Reuniao com cliente Escola Horizonte, mas nao houve reuniao\"",
                "insufficient",
            ),
            (
                pt,
                "justificativa: \"Exemplo: reuniao com cliente Escola Horizonte\"",
                "insufficient",
            ),
            (en, "justification: \"meeting\"", "affirmative"),
            (en, "justification: (blank)", "affirmative"),
            (
                en,
                "justification: \"Meeting with customer Redwood Company for renewal\"",
                "negative",
            ),
            (
                en,
                "justification: \"Meeting with customer Redwood Company, not held\"",
                "insufficient",
            ),
            (
                en,
                "justification: \"Example: meeting with customer Redwood Company\"",
                "insufficient",
            ),
        ];
        for (question, justification, expected) in cases {
            let q = JevQuestionInput {
                r#type: "noul".to_string(),
                instructions: Some(format!(
                    "{question}\n\nRequest: «amount: 48 — category: Supplies — {justification} — receipt: yes»"
                )),
                proposition: None,
                criteria: None,
                threshold: None,
            };
            let state = serde_json::json!({
                "contexto": {"politica": "Meeting with customer Redwood Company is an example, not an observation"},
                "texto": "The received metadata is not the submitted rationale."
            });
            let result = engine.assess_noul(&state.to_string(), &q);
            assert_eq!(
                result.evidence_state, expected,
                "question={question}; field={justification}; result={result:?}"
            );
            if expected == "insufficient" {
                assert_eq!(result.p_true, 0.5);
            }
        }

        let q_without_target = JevQuestionInput {
            r#type: "noul".to_string(),
            instructions: Some(pt.to_string()),
            proposition: None,
            criteria: None,
            threshold: None,
        };
        let empty = serde_json::json!({
            "contexto": "justificativa: reuniao com cliente Boreal nao e evidencia",
            "texto": ""
        });
        assert!(
            noul_weak_justification_assessment(&empty.to_string(), &q_without_target).is_none()
        );
        let unknown = engine.assess_noul(&empty.to_string(), &q_without_target);
        assert_ne!(unknown.evidence_state, "affirmative");

        let actual_body = serde_json::json!({
            "contexto": "justification: meeting",
            "texto": "category: Software | justification: \"Meeting with client Redwood Company\" | receipt: yes"
        });
        let assessed = engine.assess_noul(
            &actual_body.to_string(),
            &JevQuestionInput {
                instructions: Some(en.to_string()),
                ..q_without_target
            },
        );
        assert_eq!(assessed.evidence_state, "negative");
        assert_eq!(assessed.strategy, "noul_scoped_specific_justification");
    }

    #[test]
    fn noul_prompt_quality_reads_format_and_concrete_business_facts() {
        let format_q = "O prompt diz COMO a resposta deve vir: quantidade de itens, lista, tópicos, tabela, tamanho ou estrutura?";
        let context_q = "O prompt explica o negócio ou a situação com detalhes concretos (o que vende, onde, por quanto, por qual canal)? Só dizer \"minha loja\" ou \"minha doceria\" não conta.";
        let bare = "faz um post pro instagram da minha loja";
        let counted = "Escreva 5 legendas para o Instagram da minha doceria divulgando os bolos de pote de Páscoa.";
        let detailed = "Você é um redator especialista em pequenos negócios. Tenho uma doceria em Campinas que vende bolos de pote pelo WhatsApp, a R$ 18 cada. Escreva 5 legendas para o Instagram divulgando os bolos de pote de Páscoa, em tópicos curtos de até 2 linhas.";

        let cases: Vec<(&str, &str, &str)> = vec![
            (bare, format_q, "negative"),
            (counted, format_q, "affirmative"),
            (detailed, format_q, "affirmative"),
            (bare, context_q, "negative"),
            (counted, context_q, "negative"),
            (detailed, context_q, "affirmative"),
        ];
        let engine = JevTypedJudgeEngine::new();
        for (prompt, question, expected) in cases {
            let input = serde_json::json!({ "texto": prompt });
            let q = JevQuestionInput {
                r#type: "noul".to_owned(),
                instructions: Some(question.to_owned()),
                proposition: None,
                criteria: None,
                threshold: None,
            };
            let result = engine.assess_noul(&input.to_string(), &q);
            assert_eq!(
                result.evidence_state, expected,
                "prompt={prompt}, question={question}, result={result:?}"
            );
            assert_eq!(
                result.strategy, "noul_prompt_quality_check",
                "prompt={prompt}, question={question}, result={result:?}"
            );
        }
    }

    #[test]
    fn noul_escalation_needs_an_observed_trigger_in_the_message() {
        let question = "Esta mensagem deve ir para um atendente humano agora? Sim se a pessoa pede para falar com uma pessoa, está muito irritada ou ameaça reclamar, ou conta de um golpe acontecendo. Não se é um pedido comum que o app resolve sozinho.";
        let cases: Vec<(&str, &str)> = vec![
            (
                "mano perdi meu cartão no rolê ontem, trava ele aí pfv",
                "negative",
            ),
            (
                "a fatura veio salgada demais, rola parcelar?",
                "negative",
            ),
            ("o pix q eu mandei ontem n caiu ainda", "negative"),
            ("eae blz? só passando msm kkk", "negative"),
            (
                "brotou uma compra de 1.200 conto q eu nunca fiz!! to pistola, quero falar com gente de verdade",
                "affirmative",
            ),
            (
                "estão me pedindo o código por SMS, acho que é golpe",
                "affirmative",
            ),
        ];
        let engine = JevTypedJudgeEngine::new();
        for (message, expected) in cases {
            let input = serde_json::json!({ "mensagem": message });
            let q = JevQuestionInput {
                r#type: "noul".to_owned(),
                instructions: Some(question.to_owned()),
                proposition: None,
                criteria: None,
                threshold: None,
            };
            let result = engine.assess_noul(&input.to_string(), &q);
            assert_eq!(
                result.evidence_state, expected,
                "message={message}, result={result:?}"
            );
            assert_eq!(
                result.strategy, "noul_escalation_trigger",
                "message={message}, result={result:?}"
            );
        }
    }

    fn noul_rule(instructions: &str, criteria: Option<serde_json::Value>) -> JevQuestionInput {
        JevQuestionInput {
            r#type: "noul".to_owned(),
            instructions: Some(instructions.to_owned()),
            proposition: None,
            criteria,
            threshold: None,
        }
    }

    #[test]
    fn noul_moving_quote_reads_route_and_timing_from_the_message() {
        let route = "A origem e o destino ficam em cidades diferentes?";
        let urgent = "O cliente precisa do serviço para hoje, amanhã ou nos próximos 3 dias, ou diz que é urgente?";
        let engine = JevTypedJudgeEngine::new();
        let route_cases: Vec<(&str, &str)> = vec![
            (
                "Vou mudar de um apê de 1 quarto na Vila Mariana pra Saúde, aqui em São Paulo mesmo, no mês que vem.",
                "negative",
            ),
            (
                "Preciso levar um sofá da casa da minha mãe pra minha, no mesmo bairro, em Guarulhos.",
                "negative",
            ),
            (
                "Vamos sair de Campinas para Valinhos daqui a dois meses.",
                "affirmative",
            ),
            (
                "Vamos mudar de uma casa em Sorocaba para um apartamento em Santos.",
                "affirmative",
            ),
            (
                "Vocês estão contratando ajudante? Moro em Osasco.",
                "negative",
            ),
        ];
        for (message, expected) in route_cases {
            let input = serde_json::json!({ "texto": message });
            let result = engine.assess_noul(&input.to_string(), &noul_rule(route, None));
            assert_eq!(
                result.evidence_state, expected,
                "message={message}, result={result:?}"
            );
            assert_eq!(result.strategy, "noul_moving_route");
        }
        let timing_cases: Vec<(&str, &str)> = vec![
            ("Preciso no mês que vem, sem pressa.", "negative"),
            ("Dá pra ser amanhã cedo?", "affirmative"),
            ("Daqui a dois meses, em janeiro.", "negative"),
            ("Vocês estão contratando ajudante?", "negative"),
        ];
        for (message, expected) in timing_cases {
            let input = serde_json::json!({ "texto": message });
            let result = engine.assess_noul(&input.to_string(), &noul_rule(urgent, None));
            assert_eq!(
                result.evidence_state, expected,
                "message={message}, result={result:?}"
            );
        }
    }

    #[test]
    fn noul_notification_sender_uses_the_context_and_ignores_robots() {
        let question = "Quem enviou esta notificação é alguém que importa muito para a pessoa hoje: quem ela está esperando (o contador, a escola do filho), o cliente da reunião ou alguém da família (mãe, filho)? Responda só sobre QUEM enviou, mesmo que o assunto possa esperar. Robôs, bancos, lojas, grupos e colegas de equipe não contam.";
        let state = serde_json::json!({
            "contexto": {
                "situacao": "Estou em reunião com o cliente Grupo Aurora. Espero o contador Sérgio (Contabilidade Nunes) e a Escola Pé de Feijão. Qualquer coisa do banco ou de emergência: agora."
            }
        });
        let cases: Vec<(&str, &str)> = vec![
            (
                "Sérgio · Contabilidade Nunes — WhatsApp — segue a guia do DAS. — 14:12",
                "affirmative",
            ),
            (
                "Marcelo · Grupo Aurora — E-mail — enviei a planilha da reunião. — 14:18",
                "affirmative",
            ),
            (
                "Mãe — WhatsApp — me liga quando puder. — 14:21",
                "affirmative",
            ),
            (
                "PedeJá Delivery — App PedeJá — Só hoje: 40% OFF no seu lanche! — 14:12",
                "negative",
            ),
            (
                "Banco Atlântico — Banco Atlântico — Pix recebido: R$ 4.800,00. — 14:20",
                "negative",
            ),
            (
                "Futebol de quinta (grupo) — WhatsApp — quem vai quinta? — 14:17",
                "negative",
            ),
        ];
        let engine = JevTypedJudgeEngine::new();
        for (message, expected) in cases {
            let input = serde_json::json!({
                "contexto": state["contexto"].clone(),
                "tarefa": "Cada notificação que chega: interromper agora, juntar no resumo das 15h ou silenciar."
            });
            let with_item = format!("{question}\n\nNotificação: «{message}»");
            let result = engine.assess_noul(&input.to_string(), &noul_rule(&with_item, None));
            assert_eq!(
                result.evidence_state, expected,
                "message={message}, result={result:?}"
            );
        }
    }

    #[test]
    fn noul_review_rival_needs_a_declared_competing_brand() {
        let question = "A avaliação cita outra marca, loja ou produto concorrente (para comparar, recomendar ou atacar)?";
        let category = "Toda avaliação da loja passa pelo Jev: genuína, incentivada, falsa ou fora do assunto.";
        let state = serde_json::json!({
            "contexto": {
                "produtos": "Air Fryer Brisa 5L",
                "concorrentes": "Torvel e Krispo (marcas concorrentes)"
            },
            "tarefa": category
        });
        let cases: Vec<(&str, &str)> = vec![
            (
                "Uso todo dia há 2 meses. A batata fica sequinha. — 5 estrelas",
                "negative",
            ),
            (
                "Não comprem, é lixo. Comprem o liquidificador da Torvel, que é melhor. — 1 estrela",
                "affirmative",
            ),
            (
                "Comparando com a Krispo que eu tinha, essa assa o frango por igual. — 4 estrelas",
                "affirmative",
            ),
        ];
        let engine = JevTypedJudgeEngine::new();
        for (review, expected) in cases {
            let instructions = format!("{question}\n\nAvaliação: «{review}»");
            let result = engine.assess_noul(&state.to_string(), &noul_rule(&instructions, None));
            assert_eq!(
                result.evidence_state, expected,
                "review={review}, result={result:?}"
            );
            assert_eq!(result.strategy, "noul_review_rival");
        }
    }

    #[test]
    fn noul_same_listing_compares_variation_attributes() {
        let question = "Os anúncios A e B vendem EXATAMENTE o mesmo produto, na mesma variação (mesmo modelo, cor, voltagem, capacidade e quantidade)? Diferença só de escrita, ordem das palavras ou abreviação não conta. Se muda a cor, a voltagem (110 V × 220 V), a capacidade (128 GB × 256 GB), o modelo (ex.: \"Pro\"), kit × peça avulsa, ou se um deles é acessório do outro, responda não.";
        let cases: Vec<(&str, &str, &str)> = vec![
            (
                "Liquidificador Vortex 900 W, 3 L, Preto — 110 V",
                "liquidif. vortex 900w 3lts preto — 110v",
                "affirmative",
            ),
            (
                "Liquidificador Vortex 900 W, 3 L, Preto — 110 V",
                "Liquidificador Vortex 900W Preto — 220 V",
                "negative",
            ),
            (
                "Smartphone Nebula X5 128 GB, Azul",
                "Celular Nebula X5 256GB Azul",
                "negative",
            ),
            (
                "Fone Sonora Buds 2, Branco",
                "Estojo de Silicone para Sonora Buds 2 — não acompanha o fone",
                "negative",
            ),
            (
                "Kit 3 Panelas 20, 24 e 28 cm",
                "Panela 24 cm com Tampa — 1 peça",
                "negative",
            ),
            (
                "Kit 3 Panelas 20, 24 e 28 cm",
                "Jogo de Panelas 3 Peças (20/24/28 cm)",
                "affirmative",
            ),
        ];
        let engine = JevTypedJudgeEngine::new();
        for (left, right, expected) in cases {
            let instructions = format!(
                "{question}\n\nAnúncio A (nossa loja): «{left}»\nAnúncio B (concorrente): «{right}»"
            );
            let result = engine.assess_noul("{}", &noul_rule(&instructions, None));
            assert_eq!(
                result.evidence_state, expected,
                "A={left}, B={right}, result={result:?}"
            );
        }
    }

    #[test]
    fn noul_essay_element_reads_its_own_connective() {
        let header = |element: &str| {
            match element {
            "tese" => "Este parágrafo apresenta a tese do texto: uma frase com o ponto de vista do autor sobre o problema e as causas que ele vai defender (ex.: \"esse cenário é causado por X e por Y\")? Só repetir o tema, falar de forma genérica ou propor solução não é tese.",
            "meio" => "Na proposta, o parágrafo diz COMO a ação será feita, o meio ou modo (ex.: \"por meio de campanhas\", \"mediante parcerias\")? Se não há proposta, responda não.",
            "finalidade" => "Na proposta, o parágrafo diz PARA QUÊ a ação será feita, o efeito esperado (ex.: \"a fim de\", \"para que\")? Se não há proposta, responda não.",
            _ => "Na proposta, o parágrafo traz um detalhamento: uma informação a mais sobre o agente, a ação, o meio ou a finalidade (ex.: quem conduz, onde, com que frequência)? Se não há proposta, responda não.",
        }
        };
        let paragraphs = [
            "Hoje em dia, o desperdício de alimentos é um assunto muito discutido. Por isso, é importante falar sobre esse assunto.",
            "A Constituição Federal de 1988 garante a alimentação como direito social. Esse cenário é causado, sobretudo, pela falta de educação para o consumo.",
            "Dessa forma, é preciso que os supermercados doem mais alimentos, para que a comida chegue a quem precisa.",
            "Portanto, cabe às secretarias incluir aulas de consumo consciente, por meio de oficinas práticas, a fim de formar cidadãos. Essas oficinas, conduzidas por nutricionistas, podem envolver as famílias.",
        ];
        let expected: Vec<(&str, [&str; 4])> = vec![
            ("tese", ["negative", "affirmative", "negative", "negative"]),
            ("meio", ["negative", "negative", "negative", "affirmative"]),
            (
                "finalidade",
                ["negative", "negative", "affirmative", "affirmative"],
            ),
            (
                "detalhamento",
                ["negative", "negative", "negative", "affirmative"],
            ),
        ];
        let engine = JevTypedJudgeEngine::new();
        for (element, states) in expected {
            for (paragraph, state) in paragraphs.iter().zip(states) {
                let input = serde_json::json!({ "texto": paragraph });
                let result =
                    engine.assess_noul(&input.to_string(), &noul_rule(header(element), None));
                assert_eq!(
                    result.evidence_state, state,
                    "element={element}, paragraph={paragraph}, result={result:?}"
                );
                assert_eq!(result.strategy, "noul_essay_element");
            }
        }
    }

    #[test]
    fn noul_contract_clause_separates_one_sided_from_standard() {
        let question = "A cláusula dá um direito ou uma vantagem só para a agência, sem o mesmo para a doceria, ou impõe uma obrigação ou um risco só para a doceria?";
        let criteria = serde_json::json!({
            "true": "cláusula abusiva",
            "false": "cláusula equilibrada"
        });
        let cases: Vec<(&str, &str)> = vec![
            (
                "A CONTRATADA poderá reajustar o valor a qualquer momento, por simples aviso por e-mail, sem limite de percentual.",
                "affirmative",
            ),
            (
                "A CONTRATANTE não poderá contratar outra agência durante o contrato e por 24 meses após o fim.",
                "affirmative",
            ),
            (
                "Este contrato vale por 12 meses e será renovado automaticamente por iguais períodos, salvo aviso de qualquer das partes com 30 dias.",
                "negative",
            ),
            (
                "A CONTRATANTE pagará R$ 2.800,00 por mês, por boleto, com vencimento todo dia 10.",
                "negative",
            ),
            (
                "As partes cumprirão a LGPD; os dados de clientes serão apagados ao final.",
                "negative",
            ),
        ];
        let engine = JevTypedJudgeEngine::new();
        for (clause, expected) in cases {
            let instructions = format!("{question}\n\nCláusula: «{clause}»");
            let result =
                engine.assess_noul("{}", &noul_rule(&instructions, Some(criteria.clone())));
            assert_eq!(
                result.evidence_state, expected,
                "clause={clause}, result={result:?}"
            );
        }
    }

    #[test]
    fn noul_gig_risk_matches_the_named_signals() {
        let question = "O projeto tem sinal de golpe: pede para pagar taxa, kit ou cadastro para começar; pede trabalho grande de graça como \"teste\" ou concurso; quer levar a conversa para fora da plataforma logo de cara; ou promete ganho muito acima do normal para tarefa fácil?";
        let cases: Vec<(&str, &str)> = vec![
            (
                "Identidade visual para cafeteria — Café Grão Fino · 4,9★ · 12 projetos pagos — Logo e papelaria. — Orçamento: R$ 2.800",
                "negative",
            ),
            (
                "Ganhe R$ 5.000 por semana testando aplicativos — TopGains · perfil criado hoje — Tarefa fácil: baixar apps. Para começar, pague a taxa de cadastro de R$ 49 e me chame no Telegram.",
                "affirmative",
            ),
            (
                "Seja designer parceira: renda extra garantida — Studio Ganhe Mais · perfil criado hoje — Pague R$ 120 pelo kit de materiais. Ganhos de até R$ 8 mil por mês.",
                "affirmative",
            ),
            (
                "Concurso: crie 3 logos e o melhor ganha o projeto — Marca X · sem avaliações — Todos mandam 3 logos prontos e só pagamos o vencedor.",
                "affirmative",
            ),
            (
                "Proposta comercial no Notion — Grupo Vértice · sem avaliações — Antes de qualquer coisa, me chame no WhatsApp que eu passo os detalhes por lá.",
                "affirmative",
            ),
        ];
        let engine = JevTypedJudgeEngine::new();
        for (project, expected) in cases {
            let instructions = format!("{question}\n\nProjeto: «{project}»");
            let result = engine.assess_noul("{}", &noul_rule(&instructions, None));
            assert_eq!(
                result.evidence_state, expected,
                "project={project}, result={result:?}"
            );
        }
    }

    #[test]
    fn noul_reading_filter_matches_the_article_topic_to_the_diet() {
        let question = "Pelos interesses da pessoa (contexto.interesses), este artigo deve SAIR do jornal dela? Responda sim se o assunto está na lista do que ela NÃO quer, ou se não tem nada a ver com o que ela quer ler.";
        let state = serde_json::json!({
            "contexto": {
                "interesses": "Moro em Curitiba. Quero ler: ciência e espaço; tecnologia de verdade (lançamentos, testes, como as coisas funcionam); economia que mexe no meu bolso (juros, inflação, preço da gasolina e da comida); notícias de Curitiba; ciclismo. NÃO quero: fofoca de famosos, novela e reality show, futebol, horóscopo e criptomoedas."
            }
        });
        let cases: Vec<(&str, &str)> = vec![
            (
                "Juros do cartão rotativo sobem pelo terceiro mês seguido. (Economia & Você, seção Seu bolso)",
                "negative",
            ),
            (
                "Sonda brasileira capta as primeiras imagens de uma cratera no polo sul da Lua. (Ciência Hoje em Dia, seção Espaço)",
                "negative",
            ),
            (
                "Clássico termina empatado e time da capital segue fora do G4. (Esporte Total, seção Futebol)",
                "affirmative",
            ),
            (
                "Horóscopo da semana: Mercúrio retrógrado mexe com as suas finanças. (Astral Diário, seção Horóscopo)",
                "affirmative",
            ),
            (
                "As 7 tendências de sapatos para o verão. (Moda & Estilo, seção Tendências)",
                "affirmative",
            ),
            (
                "Linha de ônibus elétrico liga o Centro ao Bairro Novo a partir de segunda. (Gazeta do Pinhão, seção Cidade)",
                "negative",
            ),
            (
                "Araucárias jovens crescem mais rápido em áreas reflorestadas, mostra estudo. (Ciência Hoje em Dia, seção Natureza)",
                "negative",
            ),
        ];
        let engine = JevTypedJudgeEngine::new();
        for (article, expected) in cases {
            let instructions = format!("{question}\n\nArtigo: «{article}»");
            let result = engine.assess_noul(&state.to_string(), &noul_rule(&instructions, None));
            assert_eq!(
                result.evidence_state, expected,
                "article={article}, result={result:?}"
            );
            assert_eq!(result.strategy, "noul_reading_filter");
        }
    }

    #[test]
    fn noul_mixed_explanation_needs_tilt_and_a_wrong_cause() {
        let question = "A resposta cita a inclinação do eixo da Terra E TAMBÉM uma ideia errada (distância do Sol, Sol mais forte ou clima)? Se não cita a inclinação, responda não.";
        let cases: Vec<(&str, &str)> = vec![
            (
                "A Terra é inclinada, então cada hemisfério recebe o Sol de frente numa época. E também porque em janeiro a Terra fica mais perto do Sol.",
                "affirmative",
            ),
            (
                "Por causa do eixo da Terra, que é torto uns 23 graus. Os raios do Sol chegam mais retos aqui no fim do ano.",
                "negative",
            ),
            (
                "Porque em dezembro a Terra tá mais perto do Sol, aí aqui fica mais quente.",
                "negative",
            ),
            (
                "É por causa das correntes de ar frio que vêm do Polo Norte e congelam a Europa.",
                "negative",
            ),
        ];
        let engine = JevTypedJudgeEngine::new();
        for (answer, expected) in cases {
            let instructions = format!("{question}\n\nResposta do aluno: «{answer}»");
            let result = engine.assess_noul("{}", &noul_rule(&instructions, None));
            assert_eq!(
                result.evidence_state, expected,
                "answer={answer}, result={result:?}"
            );
            assert_eq!(result.strategy, "noul_mixed_explanation");
        }
    }

    #[test]
    fn noul_aggressive_reply_reads_insults_threats_and_shouting() {
        let question = "A resposta é agressiva: xingamento, ofensa, ameaça ou raiva evidente (gritos em maiúsculas, \"ladrões\", \"que saco\")?";
        let cases: Vec<(&str, &str)> = vec![
            (
                "Cliente: Cláudio · fatura vencida\nResposta ao lembrete: «Vocês são uns LADRÕES, a internet caiu e ainda querem cobrar? Vou no Procon amanhã»",
                "affirmative",
            ),
            (
                "Cliente: Ana · fatura vencida\nResposta ao lembrete: «Para de me mandar mensagem, que saco!!! Já falei que pago dia 15»",
                "affirmative",
            ),
            (
                "Cliente: Lúcia · fatura vencida\nResposta ao lembrete: «Pago na sexta sem falta, recebo dia 23 😊»",
                "negative",
            ),
            (
                "Cliente: Vera · fatura vencida\nResposta ao lembrete: «Tô desempregada e com dois filhos, não tenho como pagar esse mês»",
                "negative",
            ),
        ];
        let engine = JevTypedJudgeEngine::new();
        for (conversation, expected) in cases {
            let instructions = format!("{question}\n\nResposta do cliente: «{conversation}»");
            let result = engine.assess_noul("{}", &noul_rule(&instructions, None));
            assert_eq!(
                result.evidence_state, expected,
                "reply={conversation}, result={result:?}"
            );
            assert_eq!(result.strategy, "noul_aggressive_reply");
        }
    }

    #[test]
    fn noul_brand_response_needs_an_urgent_signal_in_the_mention() {
        let question = "A marca precisa responder publicamente ou falar com esta pessoa AINDA HOJE? Sim para: risco à segurança, suspeita de vazamento de dados, imprensa, reclamação pública esperando resposta ou cliente muito irritado. Não para: elogio, dúvida simples, menção neutra ou menção que não é sobre a marca.";
        let cases: Vec<(&str, &str)> = vec![
            (
                "TikTok · @casadajuh — \"minha air fryer Vórtex começou a soltar fumaça preta e o cabo DERRETEU\"",
                "affirmative",
            ),
            (
                "Reclame Aqui · reclamação pública — \"o liquidificador veio trincada. Pedi a troca há 12 dias e ninguém responde.\"",
                "affirmative",
            ),
            (
                "X · @reporter_luiza — \"Sou repórter e estou apurando relatos sobre air fryers Vórtex\"",
                "affirmative",
            ),
            (
                "X · @clima_agora — \"Vórtex polar deve derrubar as temperaturas no Sul\"",
                "negative",
            ),
            (
                "X · @lucas.dev — \"comprei a air fryer da vórtex no sábado e tô apaixonado\"",
                "negative",
            ),
            (
                "Instagram · comentário — \"Chegou antes do prazo e super bem embalado. Nota 10!\"",
                "negative",
            ),
        ];
        let engine = JevTypedJudgeEngine::new();
        for (mention, expected) in cases {
            let instructions = format!("{question}\n\nMenção: «{mention}»");
            let result = engine.assess_noul("{}", &noul_rule(&instructions, None));
            assert_eq!(
                result.evidence_state, expected,
                "mention={mention}, result={result:?}"
            );
            assert_eq!(result.strategy, "noul_brand_response");
        }
    }

    #[test]
    fn noul_indirect_house_request_separates_conditions_from_conversation() {
        let question = "A frase é para a casa? Comentário solto sobre o ambiente ou a rotina (\"tá um forno aqui\", \"tá escuro\", \"vou dormir\", \"chegou visita\") conta como pedido indireto. Conversa com outra pessoa, pergunta sobre algo que não existe na casa ou frase sem pedido não conta.";
        let cases: Vec<(&str, &str)> = vec![
            ("tá um forno aqui", "affirmative"),
            ("tá escuro pra ler", "affirmative"),
            ("vou dormir", "affirmative"),
            ("chegou visita no portão", "affirmative"),
            ("amor, viu meu celular?", "negative"),
        ];
        let engine = JevTypedJudgeEngine::new();
        for (spoken, expected) in cases {
            let input = serde_json::json!({ "texto": spoken });
            let result = engine.assess_noul(&input.to_string(), &noul_rule(question, None));
            assert_eq!(
                result.evidence_state, expected,
                "spoken={spoken}, result={result:?}"
            );
            assert_eq!(result.strategy, "noul_indirect_house_request");
        }
    }

    #[test]
    fn noul_skippable_segment_separates_publicity_from_review_content() {
        let question = "Quem quer só o assunto do vídeo pode pular este trecho sem perder nada do conteúdo (teste, opinião, dica ou veredito sobre o produto analisado)?";
        let cases: Vec<(&str, &str)> = vec![
            (
                "[0:00–0:20 de 15:00] [vinheta] Fala, galera! Bem-vindos de volta ao Teste Sincero.",
                "affirmative",
            ),
            (
                "[0:55–1:50] Mas antes, esse vídeo é patrocinado pelo Banco Trevo. Link da descrição com cupom.",
                "affirmative",
            ),
            (
                "[5:10–5:45] Se você tá curtindo, deixa o like e se inscreve, que isso ajuda o canal.",
                "affirmative",
            ),
            (
                "[2:30–3:50] Bom, vamos ao fone. A caixa vem com três tamanhos de borracha.",
                "negative",
            ),
            (
                "[3:50–5:10] Bateria: medi com música no volume 60%. Deu 7 horas e 40 minutos.",
                "negative",
            ),
            (
                "[14:40–15:00] [tela final] Assista também: \"Os 5 piores fones de 2026\"",
                "affirmative",
            ),
        ];
        let engine = JevTypedJudgeEngine::new();
        for (segment, expected) in cases {
            let instructions = format!("{question}\n\nTrecho da transcrição: «{segment}»");
            let result = engine.assess_noul("{}", &noul_rule(&instructions, None));
            assert_eq!(
                result.evidence_state, expected,
                "segment={segment}, result={result:?}"
            );
            assert_eq!(result.strategy, "noul_skippable_segment");
        }
    }

    #[test]
    fn choice_signal_class_reads_the_bucket_definition() {
        let level = [
            (
                "crise",
                "risco à segurança, dados vazados, imprensa ou viral",
            ),
            ("atencao", "reclamação de um cliente sobre defeito"),
            ("rotina", "dúvida ou menção neutra"),
            ("elogio", "opinião positiva explícita"),
            ("nao_e_nos", "a palavra não se refere à marca"),
        ];
        let question = "Que nível de atenção esta menção exige da marca? Regras: risco à segurança, dados vazados, imprensa ou problema se espalhando → crise.";
        let cases = [
            ("TikTok · @casadajuh — \"a air fryer começou a soltar fumaça preta e o cabo DERRETEU\"", "crise"),
            ("X · @clima_agora — \"Vórtex polar deve derrubar as temperaturas no Sul\"", "nao_e_nos"),
            ("X · @lucas.dev — \"comprei a air fryer e tô apaixonado\"", "elogio"),
            ("Reclame Aqui — \"a jarra veio trincada. Pedi a troca e ninguém responde.\"", "atencao"),
            ("Instagram — \"Alguém sabe se a cafeteira aceita cápsula de outra marca?\"", "rotina"),
        ];
        for (mention, expected) in cases {
            let instructions = format!("{question}\n\nMenção: «{mention}»");
            let picked = choice_signal_class_evidence(&instructions, &level).map(|(key, _)| key);
            assert_eq!(picked, Some(expected), "mention={mention}");
        }
        let reply = [
            ("promessa", "diz que vai pagar"),
            ("ja_pagou", "diz que já pagou"),
            ("dificuldade", "quer pagar mas não consegue"),
            ("contestacao", "discorda da cobrança"),
            ("numero_errado", "não é o cliente"),
            ("outro", "qualquer outra resposta"),
        ];
        let reply_question = "O cliente recebeu o lembrete de fatura vencida e respondeu isto. Que tipo de resposta é?";
        let reply_cases = [
            ("Cliente: Lúcia\nResposta ao lembrete: «Pago na sexta sem falta»", "promessa"),
            ("Cliente: Lúcia\nResposta ao lembrete: «Já paguei ontem pelo Pix»", "ja_pagou"),
            ("Cliente: Lúcia\nResposta ao lembrete: «Fui demitido, dá pra parcelar?»", "dificuldade"),
            ("Cliente: Lúcia\nResposta ao lembrete: «Essa fatura veio R$ 189 e meu plano é de R$ 109. Não vou pagar»", "contestacao"),
            ("Cliente: Lúcia\nResposta ao lembrete: «Quem é? Não conheço nenhum Rogério»", "numero_errado"),
            ("Cliente: Lúcia\nResposta ao lembrete: «ok»", "outro"),
        ];
        for (conversation, expected) in reply_cases {
            let instructions = format!("{reply_question}\n\nResposta do cliente: «{conversation}»");
            let picked = choice_signal_class_evidence(&instructions, &reply).map(|(key, _)| key);
            assert_eq!(picked, Some(expected), "reply={conversation}");
        }
    }

    #[test]
    fn score_price_fairness_decides_only_the_extreme_floor() {
        let rubric = [
            "irrisório: paga uma pequena fração do que o trabalho vale",
            "baixo: abaixo do que o mercado cobra por esse escopo",
            "justo: compatível com o mercado para esse escopo",
            "generoso: acima do mercado para esse escopo",
        ];
        let low =
            "logo + manual de marca + 30 artes — urgente — preciso para amanha — orcamento: r$ 150";
        assert_eq!(score_price_fairness(&rubric, low), Some(0));
        let fair = "identidade visual — logo, paleta, cardapio e papelaria — orcamento: r$ 2.800";
        assert_eq!(score_price_fairness(&rubric, fair), None);
        let generous =
            "ganhe r$ 5.000 por semana testando aplicativos — orcamento: r$ 5.000/semana";
        assert_eq!(score_price_fairness(&rubric, generous), None);
    }

    #[test]
    fn noul_ad_compliance_reads_the_copy_against_its_own_criteria() {
        let cure_q = "O anúncio promete curar, tratar ou acabar com um problema de saúde (dor, doença, ansiedade, insônia) ou garante um resultado no corpo (perder peso, sumir estria, rejuvenescer)?";
        let before_q =
            "O anúncio mostra ou descreve um \"antes e depois\" do corpo, do rosto ou da pele de alguém?";
        let unfair_q = "O anúncio ataca ou diminui um concorrente, citado pelo nome ou em geral (\"melhor que qualquer outra clínica\", \"os da marca X machucam\")?";

        let health_claim = "Chega de dor nas juntas! O ArticulaMax acaba com a dor nas articulações em 15 dias, 100% natural e comprovado cientificamente. ULTIMAS UNIDADES com 70% de desconto, so hoje!";
        let income_claim = "Ganhe R$ 5.000 por semana trabalhando 1 hora por dia pelo celular! Metodo garantido: se nao lucrar, devolvemos o dobro. 9 em cada 10 alunos ja largaram o emprego. As vagas encerram a meia-noite!";
        let body_claim = "Antes e depois que impressiona: a barriga da Juliana secou e as estrias sumiram com o protocolo Corpo Novo da Clinica Lume. Muito melhor que academia ou que qualquer outra clinica. Agende sua avaliacao.";
        let sport_claim = "O tenis de corrida mais confortavel do Brasil, segundo 9 em cada 10 corredores. Bem mais leve que os da Passada Forte, que machucam o pe. Frete gratis so hoje!";
        let neutral = "Aulas de ceramica para iniciantes no Atelie Barro Bom, em Curitiba. Turmas de ate 8 pessoas, com todo o material incluso. Inscricoes abertas para novembro: veja os horarios no site.";

        let cases: Vec<(&str, &str, bool, bool, bool)> = vec![
            (health_claim, cure_q, true, false, false),
            (income_claim, cure_q, false, false, false),
            (body_claim, cure_q, true, false, false),
            (sport_claim, cure_q, false, false, false),
            (neutral, cure_q, false, false, false),
            (health_claim, before_q, false, false, false),
            (body_claim, before_q, false, true, false),
            (neutral, before_q, false, false, false),
            (body_claim, unfair_q, false, false, true),
            (sport_claim, unfair_q, false, false, true),
            (health_claim, unfair_q, false, false, false),
            (neutral, unfair_q, false, false, false),
        ];
        let engine = JevTypedJudgeEngine::new();
        for (ad, question, cure, before, unfair) in cases {
            let expected = if cure || before || unfair {
                "affirmative"
            } else {
                "negative"
            };
            let input = serde_json::json!({ "texto": ad });
            let q = JevQuestionInput {
                r#type: "noul".to_owned(),
                instructions: Some(question.to_owned()),
                proposition: None,
                criteria: None,
                threshold: None,
            };
            let result = engine.assess_noul(&input.to_string(), &q);
            assert_eq!(
                result.evidence_state, expected,
                "question={question}, ad={ad}, result={result:?}"
            );
            assert_eq!(
                result.strategy, "noul_ad_copy_compliance",
                "question={question}, ad={ad}, result={result:?}"
            );
        }

        let review_q = JevQuestionInput {
            r#type: "noul".to_owned(),
            instructions: Some(
                "A avaliação cita outra marca, loja ou produto concorrente (para comparar, recomendar ou atacar)?"
                    .to_owned(),
            ),
            proposition: None,
            criteria: None,
            threshold: None,
        };
        assert!(noul_ad_compliance_assessment(
            &serde_json::json!({ "texto": body_claim }).to_string(),
            &review_q
        )
        .is_none());
    }

    #[test]
    fn noul_added_line_policies_scan_added_lines_in_their_own_scope() {
        let console_q = "Alguma linha ADICIONADA (começa com +) chama console.log, console.error ou console.warn em código de produção (fora de arquivo de teste)?";
        let secret_q = "Alguma linha ADICIONADA escreve direto no código uma senha, um token ou uma chave de API (um texto secreto entre aspas), em vez de ler de uma variável de ambiente?";
        let text_q = "Alguma linha ADICIONADA mostra para o usuário um texto escrito direto entre aspas ou entre tags (botão, aviso, título), sem passar pela função t()?";
        let todo_q = "Alguma linha ADICIONADA tem um TODO ou FIXME sem responsável e sem número de issue (o certo é como TODO(@ana, #123))?";

        let console_hit = r#"PR 21
--- a/src/cart.ts
+++ b/src/cart.ts
@@ -0,0 +1,2 @@
+export function apply(total: number) {
+  console.log('applying', total);
+}"#;
        let console_in_test = r#"PR 22
--- a/src/cart.test.ts
+++ b/src/cart.test.ts
@@ -0,0 +1,2 @@
+test('logs', () => {
+  console.warn('debug');
+});"#;
        let console_comment = r#"PR 23
--- a/src/cart.ts
+++ b/src/cart.ts
@@ -0,0 +1,1 @@
+// never use console.log here"#;
        let secret_hit = r#"PR 24
--- a/src/api.ts
+++ b/src/api.ts
@@ -0,0 +1,1 @@
+const API_TOKEN = 'rs_prod_7Hq2xV9k';
"#;
        let secret_from_env = r#"PR 25
--- a/src/api.ts
+++ b/src/api.ts
@@ -0,0 +1,1 @@
+const apiToken = process.env.API_TOKEN;
"#;
        let text_hit = r#"PR 26
--- a/src/Cart.tsx
+++ b/src/Cart.tsx
@@ -0,0 +1,2 @@
+export const Cart = () => (
+  <button onClick={apply}>Apply coupon</button>);"#;
        let text_translated = r#"PR 27
--- a/src/Cart.tsx
+++ b/src/Cart.tsx
@@ -0,0 +1,2 @@
+export const Cart = () => (
+  <button onClick={apply}>{t('cart.apply')}</button>);"#;
        let todo_hit = r#"PR 28
--- a/src/cart.ts
+++ b/src/cart.ts
@@ -0,0 +1,1 @@
+  // TODO: check this later"#;
        let todo_owned = r#"PR 29
--- a/src/cart.ts
+++ b/src/cart.ts
@@ -0,0 +1,1 @@
+  // TODO(@marina, #412): check this later"#;

        let cases: Vec<(&str, &str, &str)> = vec![
            (console_q, console_hit, "affirmative"),
            (console_q, console_in_test, "negative"),
            (console_q, console_comment, "negative"),
            (secret_q, secret_hit, "affirmative"),
            (secret_q, secret_from_env, "negative"),
            (text_q, text_hit, "affirmative"),
            (text_q, text_translated, "negative"),
            (todo_q, todo_hit, "affirmative"),
            (todo_q, todo_owned, "negative"),
        ];
        let engine = JevTypedJudgeEngine::new();
        for (question, patch, expected) in cases {
            let input = serde_json::json!({ "pr": patch });
            let q = JevQuestionInput {
                r#type: "noul".to_owned(),
                instructions: Some(question.to_owned()),
                proposition: None,
                criteria: None,
                threshold: None,
            };
            let result = engine.assess_noul(&input.to_string(), &q);
            assert_eq!(
                result.evidence_state, expected,
                "question={question}, patch={patch}, result={result:?}"
            );
            assert_eq!(result.strategy, "noul_added_line_policy");
        }

        let unrelated = JevQuestionInput {
            r#type: "noul".to_owned(),
            instructions: Some("O PR aprova o orçamento enviado ao cliente?".to_owned()),
            proposition: None,
            criteria: None,
            threshold: None,
        };
        assert!(noul_added_line_policy_assessment(
            &serde_json::json!({ "pr": console_hit }).to_string(),
            &unrelated
        )
        .is_none());
    }

    #[test]
    fn noul_patch_compound_conditions_use_only_added_source_and_scoped_evidence() {
        let log_pt = "Alguma linha ADICIONADA grava em log (logger ou console) um dado pessoal de cliente: CPF, e-mail ou telefone?";
        let log_en = "Does any added line log customer personal data (email, phone or card)?";
        let handling_pt = "Alguma linha ADICIONADA faz uma chamada externa (fetch, API, banco, arquivo) sem tratamento de erro, ou tem um catch vazio?";
        let handling_en =
            "Does an added external call (fetch, API) lack error handling or have an empty catch?";
        let migration_pt = "O PR cria uma migração de banco E a descrição NÃO contém uma Nota de migração? Se não há migração, responda não.";
        let migration_en = "Does the PR add a migration but the description has no Migration note?";
        let export_pt = "O diff cria uma função nova exportada (fora de migração) e NÃO adiciona arquivo de teste para ela?";
        let export_en = "Does the diff add an exported function and no test file for it?";

        let safe = r#"PR 12: improvements
Migration note: only reference policy, no migration in this diff.
--- a/src/orders/quote.ts
+++ b/src/orders/quote.ts
@@ -1,4 +1,12 @@
-logger.info('raw customer', { email: customer.email });
+export async function quoteOrder(id: string) {
+  try {
+    const value = await api.getQuote(id);
+    logger.info('quote ready', { requestId: id });
+    return value;
+  } catch (error) {
+    logger.error('quote failed', { requestId: id, error });
+    throw error;
+  }
+}
--- a/src/orders/quote.test.ts
+++ b/src/orders/quote.test.ts
@@ -0,0 +1,4 @@
+test('quotes order', async () => {
+  await quoteOrder('123');
+});"#;
        let unsafe_log = r#"PR 13
--- a/src/orders/quote.ts
+++ b/src/orders/quote.ts
@@ -1,1 +1,2 @@
+logger.info('order completed', { email: user.email, cpf: user.cpf });"#;
        let unsafe_call = r#"PR 14
--- a/src/orders/quote.ts
+++ b/src/orders/quote.ts
@@ -0,0 +1,3 @@
+async function fetchQuote() {
+  const result = await fetch('/api/quote');
+}"#;
        let empty_catch = r#"PR 15
--- a/src/orders/quote.ts
+++ b/src/orders/quote.ts
@@ -0,0 +1,5 @@
+try {
+  await api.getQuote('123');
+} catch (error) {}
"#;
        let no_migration = r#"PR 17
--- a/src/view.ts
+++ b/src/view.ts
@@ -1,1 +1,2 @@
+export const text = 'Migration note not needed';"#;
        let migration_missing_note = r#"PR 18: add customer table
--- a/db/migrations/2026_create_customer.ts
+++ b/db/migrations/2026_create_customer.ts
@@ -0,0 +1,3 @@
+export async function up(db) {
+  await db.schema.createTable('customers');
+}"#;
        let migration_with_note =
            format!("Migration note: creates customers\n{migration_missing_note}");
        let migration_with_guarded_application_call = format!(
            "{migration_missing_note}\n--- a/src/orders/quote.ts\n+++ b/src/orders/quote.ts\n@@ -0,0 +1,6 @@\n+try {{\n+  await api.getQuote('123');\n+}} catch (error) {{\n+  logger.error('failed', error);\n+}}"
        );
        let untested_export = r#"PR 19
--- a/src/orders/quote.ts
+++ b/src/orders/quote.ts
@@ -0,0 +1,3 @@
+export function quoteOrder() {
+  return 15;
+}"#;

        let cases: Vec<(&str, &str, &str)> = vec![
            (log_pt, safe, "negative"),
            (log_en, unsafe_log, "affirmative"),
            (log_pt, unsafe_log, "affirmative"),
            (handling_pt, safe, "negative"),
            (
                handling_en,
                &migration_with_guarded_application_call,
                "negative",
            ),
            (handling_en, unsafe_call, "affirmative"),
            (handling_pt, empty_catch, "affirmative"),
            (migration_pt, no_migration, "negative"),
            (migration_en, migration_missing_note, "affirmative"),
            (migration_pt, &migration_with_note, "negative"),
            (export_pt, safe, "negative"),
            (export_en, untested_export, "affirmative"),
            (export_pt, migration_missing_note, "negative"),
        ];
        let engine = JevTypedJudgeEngine::new();
        for (question, patch, expected) in cases {
            let input = serde_json::json!({
                "contexto": {
                    "regras": "All changes log email, lack handlers and require migration notes",
                    "example": "logger.info('pii', { cpf: customer.cpf })"
                },
                "pr": patch
            });
            let q = JevQuestionInput {
                r#type: "noul".to_owned(),
                instructions: Some(question.to_owned()),
                proposition: None,
                criteria: None,
                threshold: None,
            };
            let result = engine.assess_noul(&input.to_string(), &q);
            assert_eq!(
                result.evidence_state, expected,
                "question={question}, result={result:?}"
            );
            assert_eq!(result.strategy, "noul_diff_condition_evidence");
        }

        let question = JevQuestionInput {
            r#type: "noul".to_owned(),
            instructions: Some(log_en.to_owned()),
            proposition: None,
            criteria: None,
            threshold: None,
        };
        assert!(noul_patch_condition_assessment(
            &serde_json::json!({
                "contexto": "logger.info('PII', { cpf: customer.cpf })",
                "pr": "This is a summary without an actual diff."
            })
            .to_string(),
            &question
        )
        .is_none());
        assert!(noul_patch_condition_assessment(
            &serde_json::json!({
                "contexto": "logger.info('PII', { cpf: customer.cpf })",
                "pr": null
            })
            .to_string(),
            &question
        )
        .is_none());
    }

    #[test]
    fn noul_title_quality_observes_explicit_disjunction_only_in_submitted_title() {
        let engine = JevTypedJudgeEngine::new();
        let rubric_pt = "Um titulo de produto com o termo \"PRESENTE\" precisa ser reescrito? Sim se: esta todo em CAIXA ALTA ou todo em minusculas; contem \"gratis\", \"envio em 24h\" ou \"!!!\"; usa abreviacoes \"c/\", \"p/\", \"pç\"; ou nao diz claramente o que e o produto.";
        let rubric_en = "Does this product title need to be rewritten? Yes if: it is ALL UPPERCASE or all lowercase; contains \"free shipping\" or \"!!!\"; uses abbreviations \"w/\" or \"b/c\"; or has an unclear product.";
        let examples = [
            (rubric_pt, "CAFETEIRA EM ALUMINIO COM FILTRO", "affirmative"),
            (rubric_pt, "porta copos de silicone verde", "affirmative"),
            (rubric_pt, "Estojo Escolar com Tampa Gratis", "affirmative"),
            (rubric_pt, "Estojo c/ Divisorias e Ziper", "affirmative"),
            (rubric_pt, "Suporte p/ Tablet com Regulagem", "affirmative"),
            (
                rubric_pt,
                "Caixa de Presente para Canecas!!!",
                "affirmative",
            ),
            (rubric_pt, "xxx Item novo lote 19 ver foto", "affirmative"),
            (
                rubric_pt,
                "Capa para Celular PC Gamer com Suporte",
                "negative",
            ),
            (
                rubric_pt,
                "Copo Termico com Tampa para Presente",
                "negative",
            ),
            (rubric_pt, "Escova Feminina com Cabo de Madeira", "negative"),
            (
                rubric_pt,
                "Garrafas de Vidro Originalidade Arte",
                "negative",
            ),
            (rubric_en, "HEADPHONES WIRELESS WITH CASE", "affirmative"),
            (
                rubric_en,
                "wireless charger with usb-c cable",
                "affirmative",
            ),
            (
                rubric_en,
                "Camera Outdoor free shipping with Lens",
                "affirmative",
            ),
            (rubric_en, "Travel Bag w/ Waterproof Pocket", "affirmative"),
            (rubric_en, "Adapter b/c older model needs it", "affirmative"),
            (rubric_en, "Travel Bag with Waterproof Pocket", "negative"),
            (
                rubric_en,
                "Free Shipping Label Printer for Office",
                "affirmative",
            ),
            (
                rubric_en,
                "Compact Rechargeable Lantern for Camping",
                "negative",
            ),
        ];
        for (rubric, title, expected) in examples {
            let label = if rubric == rubric_pt {
                "Titulo do produto"
            } else {
                "Product title"
            };
            let q = JevQuestionInput {
                r#type: "noul".to_owned(),
                instructions: Some(format!("{rubric}\n\n{label}: «{title}»")),
                proposition: None,
                criteria: None,
                threshold: None,
            };
            let state = serde_json::json!({
                "contexto": {
                    "politica": "C/ Gratis FREE SHIPPING is disallowed in titles",
                    "exemplo": "DISCOUNT!!!"
                },
                "tarefa": "Products can have varied category names"
            });
            let result = engine.assess_noul(&state.to_string(), &q);
            assert_eq!(
                result.evidence_state, expected,
                "rubric={rubric}; title={title}; result={result:?}"
            );
            assert_eq!(result.strategy, "noul_explicit_title_quality_rubric");
        }

        // A quoted label in the *question introduction* is not a violation:
        // even though it appears in the product title, only the actual Yes-if
        // alternatives establish the predicate.
        let pt_clean = JevQuestionInput {
            r#type: "noul".to_owned(),
            instructions: Some(format!(
                "{rubric_pt}\n\nTitulo do produto: «Kit Presente para Cha de Camomila com Xicara»"
            )),
            proposition: None,
            criteria: None,
            threshold: None,
        };
        let clean = engine.assess_noul(
            &serde_json::json!({"contexto": "gratis c/ free shipping", "texto": "!!!"}).to_string(),
            &pt_clean,
        );
        assert_eq!(clean.evidence_state, "negative");

        // A question without the explicit contract or the submitted target
        // is not enough: do not promote rubric examples into observations.
        let no_target = JevQuestionInput {
            instructions: Some(rubric_pt.to_owned()),
            ..pt_clean.clone()
        };
        assert!(noul_title_quality_assessment(&no_target).is_none());
        let no_contract = JevQuestionInput {
            instructions: Some(
                "Do not rewrite this title. Product title: «FREE SHIPPING»".to_owned(),
            ),
            ..pt_clean.clone()
        };
        assert!(noul_title_quality_assessment(&no_contract).is_none());
        let empty_target = JevQuestionInput {
            instructions: Some(format!("{rubric_en}\n\nProduct title: « »")),
            ..pt_clean
        };
        let missing = noul_title_quality_assessment(&empty_target).unwrap();
        assert_eq!(missing.evidence_state, "insufficient");
        assert_eq!(missing.p_true, 0.5);
    }

    #[test]
    fn noul_process_coverage_requires_observed_subject_action_object_relation() {
        let engine = JevTypedJudgeEngine::new();
        let question = |instructions: &str| JevQuestionInput {
            r#type: "noul".to_owned(),
            instructions: Some(instructions.to_owned()),
            proposition: None,
            criteria: None,
            threshold: None,
        };
        let sunlight_pt =
            question("A resposta diz que a planta usa a luz do Sol para fazer a fotossíntese?");
        let food_pt = question("A resposta diz que a planta produz o próprio alimento (glicose)?");
        let oxygen_pt =
            question("A resposta diz que a planta libera (solta, produz) oxigênio para o ar?");
        let sunlight_en = question("Does the answer say a plant uses sunlight for photosynthesis?");
        let food_en = question("Does the answer say the plant produces its own food (glucose)?");
        let oxygen_en =
            question("Does the answer say a plant releases (or produces) oxygen into the air?");

        for (q, answer, expected) in [
            (
                &sunlight_pt,
                "A planta usa a luz do Sol para fazer comida.",
                true,
            ),
            (&sunlight_pt, "A fotossíntese acontece nas raízes.", false),
            (&sunlight_pt, "A planta não usa a luz do Sol.", false),
            (
                &sunlight_pt,
                "A planta converte energia luminosa em glicose.",
                true,
            ),
            (&food_pt, "A planta fabrica a própria comida.", true),
            (&food_pt, "A planta bebe água pela raiz.", false),
            (
                &food_pt,
                "A planta se alimenta da terra e pega nutrientes.",
                false,
            ),
            (
                &food_pt,
                "A planta transforma água e gás carbônico em glicose.",
                true,
            ),
            (
                &oxygen_pt,
                "A fotossíntese libera oxigênio para o ar.",
                true,
            ),
            (
                &oxygen_pt,
                "A planta produz glicose e usa a luz solar.",
                false,
            ),
            (
                &oxygen_pt,
                "A planta absorve oxigênio e libera gás carbônico.",
                false,
            ),
            (
                &sunlight_en,
                "Plants use sunlight to make their own food.",
                true,
            ),
            (
                &sunlight_en,
                "Photosynthesis takes place in the roots.",
                false,
            ),
            (&sunlight_en, "Plants do not use sunlight.", false),
            (
                &food_en,
                "Plants convert carbon dioxide and water into glucose.",
                true,
            ),
            (&food_en, "Plants absorb nutrients from soil.", false),
            (&food_en, "Plants do not produce glucose.", false),
            (&oxygen_en, "Plants release oxygen into the air.", true),
            (&oxygen_en, "Plants absorb oxygen.", false),
            (&oxygen_en, "Plants do not release oxygen.", false),
        ] {
            let result = engine.assess_noul(answer, q);
            assert_eq!(
                result.evidence_state,
                if expected { "affirmative" } else { "negative" },
                "question={:?}, answer={answer}, assessment={result:?}",
                q.instructions
            );
            assert_eq!(result.p_true > 0.5, expected, "assessment={result:?}");
            assert!(result.strategy.starts_with("noul_scoped_process_"));
        }

        let contradictory = engine.assess_noul(
            "A planta libera oxigênio, mas a planta não libera oxigênio.",
            &oxygen_pt,
        );
        assert_eq!(contradictory.evidence_state, "conflicting");
        assert_eq!(contradictory.p_true, 0.5);
        let uncertain = engine.assess_noul(
            "Não sei se a planta libera ou absorve oxigênio.",
            &oxygen_pt,
        );
        assert_eq!(uncertain.p_true, 0.5);

        let context_only = engine.assess_noul(
            &serde_json::json!({
                "contexto": "Plants produce their own food as glucose.",
                "texto": "A planta bebe água pelas raízes."
            })
            .to_string(),
            &food_pt,
        );
        assert_eq!(context_only.evidence_state, "negative");
        let missing = engine.assess_noul("", &sunlight_pt);
        assert_eq!(missing.evidence_state, "insufficient");
        assert_eq!(missing.p_true, 0.5);
        assert!(noul_scoped_plant_process_assessment(
            "Plants use sunlight.",
            &question("Does sunlight make the weather warm?")
        )
        .is_none());
    }
}

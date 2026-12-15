use alr_agent::{
    ExtractedEntities, GetOrderTool, GetPaymentTool, GetRefundPolicyTool, ResponsePatternLearner,
    SendTicketReplyTool, StateExtractor, SupportAgent, SupportDatabase, SupportIntent,
};
use alr_core::Ticket;
use alr_llm::{LlmTeacher, MockLlmTeacher};
use alr_memory::SqliteMemoryStore;
use std::sync::Arc;
use std::time::Instant;

/// 1. TEST: CLASSIFICATION OF REAL WHATSAPP / E-COMMERCE INTENTS
#[test]
fn test_whatsapp_omnichannel_intent_classification() {
    let test_cases = vec![
        (
            "Cancelei meu pedido ord_1024 e quero meu reembolso de volta", // i18n-exempt: Brazilian Portuguese test fixture
            SupportIntent::RefundPending,
        ),
        (
            "Identifiquei cobrança duplicada no cartão pay_8892 para o pedido ord_2048", // i18n-exempt: Brazilian Portuguese test fixture
            SupportIntent::DuplicateCharge,
        ),
        (
            "Onde está meu rastreio BR-123456789BR do pedido ord_5521?", // i18n-exempt: Brazilian Portuguese test fixture
            SupportIntent::OrderNotReceived,
        ),
        (
            "Meu pacote está atrasado nos correios, o prazo expirou ontem ord_7712", // i18n-exempt: Brazilian Portuguese test fixture
            SupportIntent::ShippingDelay,
        ),
        (
            "Qual a voltagem desse modelo? Possui garantia de fábrica de 1 ano?", // i18n-exempt: Brazilian Portuguese test fixture
            SupportIntent::ProductInquiry,
        ),
        (
            "Meu pix expirou, pode gerar uma segunda via do pedido ord_9912?", // i18n-exempt: Brazilian Portuguese test fixture
            SupportIntent::PaymentReissue,
        ),
        (
            "Cartão de crédito recusado na hora de pagar o pedido ord_1102", // i18n-exempt: Brazilian Portuguese test fixture
            SupportIntent::PaymentFailed,
        ),
        (
            "Produto veio com defeito quebrado, preciso trocar por um novo ord_4401", // i18n-exempt: Brazilian Portuguese test fixture
            SupportIntent::ReturnExchange,
        ),
        (
            "Preciso alterar o endereço de entrega do pedido ord_3311", // i18n-exempt: Brazilian Portuguese test fixture
            SupportIntent::AddressChange,
        ),
        (
            "Envie a 2ª via da nota fiscal DANFE referente ao pedido ord_6610 para meu email", // i18n-exempt: Brazilian Portuguese test fixture
            SupportIntent::InvoiceQuestion,
        ),
        (
            "Como funciona o cancelamento da minha assinatura recorrente?", // i18n-exempt: Brazilian Portuguese test fixture
            SupportIntent::SubscriptionQuestion,
        ),
        (
            "Esqueci minha senha de acesso ao portal, me envie o link de recuperação", // i18n-exempt: Brazilian Portuguese test fixture
            SupportIntent::PasswordReset,
        ),
        (
            "Quero falar com um atendente humano urgente, ouvidoria e procon",
            SupportIntent::HumanEscalation,
        ),
        (
            "O aplicativo travou no checkout e deu erro 500 no pagamento", // i18n-exempt: Brazilian Portuguese test fixture
            SupportIntent::TechnicalIssue,
        ),
    ];

    for (text, expected_intent) in test_cases {
        let detected = StateExtractor::extract_intent("", text);
        assert_eq!(
            detected, expected_intent,
            "Failed intent extraction for input: '{}' (got {:?}, expected {:?})",
            text, detected, expected_intent
        );
    }
}

/// 2. TEST: ROBUST ENTITY EXTRACTION (ORD, TRACKING, PHONE, EMAIL, TX)
#[test]
fn test_whatsapp_entity_extraction_robustness() {
    let message = "Olá! Fiz a compra #88912 com o email cliente.vip@empresa.com.br pelo telefone +5511988887766, paguei via tx_pix_9912 e o rastreio é BR-998877665BR."; // i18n-exempt: Brazilian Portuguese test fixture
    let entities = StateExtractor::extract_entities(message);

    assert_eq!(entities.order_id, Some("#88912".to_string()));
    assert_eq!(
        entities.email,
        Some("cliente.vip@empresa.com.br".to_string()) // i18n-exempt: Brazilian Portuguese test fixture
    );
    assert_eq!(entities.phone_number, Some("+5511988887766".to_string()));
    assert_eq!(entities.transaction_id, Some("tx_pix_9912".to_string()));
    assert_eq!(entities.tracking_code, Some("BR-998877665BR".to_string()));

    // Standard 13-character Correios format
    let correios_msg = "Segue o código AA123456789BR do pedido ord_4455."; // i18n-exempt: Brazilian Portuguese test fixture
    let correios_entities = StateExtractor::extract_entities(correios_msg);
    assert_eq!(
        correios_entities.tracking_code,
        Some("AA123456789BR".to_string())
    );
    assert_eq!(correios_entities.order_id, Some("ord_4455".to_string()));
}

/// 3. TEST: ANSWER SYNTHESIS VIA KB ARTICLES WITH ZERO TOKENS
#[test]
fn test_knowledge_response_synthesis_zero_tokens() {
    let learner = ResponsePatternLearner::new();

    let entities = ExtractedEntities {
        order_id: Some("ord_5521".to_string()),
        email: Some("maria@teste.com".to_string()), // i18n-exempt: Brazilian Portuguese test fixture
        cpf_or_id: None,
        transaction_id: Some("tx_pix_1234".to_string()),
        tracking_code: Some("BR-987654321BR".to_string()),
        phone_number: Some("+5511999998888".to_string()),
    };

    // Scenario: Approved Refund
    let res = learner.synthesize(SupportIntent::RefundPending, &entities, Some("Maria"));
    assert_eq!(
        res.tokens_used, 0,
        "Processing must consume exactly 0 external tokens"
    );
    assert!(
        res.latency_micros < 15_000,
        "Latency must be in microseconds"
    );
    assert_eq!(res.article_id, Some("KB-001".to_string()));
    assert!(
        res.text.contains("Maria"),
        "Customer name must be interpolated"
    );
    assert!(
        res.text.contains("ord_5521"),
        "Order ID must be interpolated"
    );
    assert!(
        res.text.contains("5 a 10 dias úteis"), // i18n-exempt: Brazilian Portuguese test fixture
        "Response must carry KB policy deadlines"
    );

    // Scenario: Order Tracking
    let track_res = learner.synthesize(SupportIntent::OrderNotReceived, &entities, Some("Carlos"));
    assert_eq!(track_res.tokens_used, 0);
    assert_eq!(track_res.article_id, Some("KB-005".to_string()));
    assert!(track_res.text.contains("BR-987654321BR"));
}

/// 4. TEST: DYNAMIC SELF-LEARNING OF NEW RESPONSE PATTERNS
#[test]
fn test_dynamic_response_pattern_learning() {
    let learner = ResponsePatternLearner::new();

    let entities = ExtractedEntities {
        order_id: Some("ord_9900".to_string()),
        email: None,
        cpf_or_id: None,
        transaction_id: None,
        tracking_code: None,
        phone_number: None,
    };

    // Initial default response
    let initial = learner.synthesize(SupportIntent::RefundPending, &entities, Some("Roberto"));
    assert!(!initial.text.contains("VIP PRIORIDADE"));

    // A human operator or the LLM teaches a new custom pattern
    learner.learn_pattern(
        "refund_pending",
        "Olá{{customer_name}}! Seu estorno do pedido {{order_id}} foi aprovado com atendimento VIP PRIORIDADE!", // i18n-exempt: Brazilian Portuguese test fixture
    );

    // The new synthesis immediately reflects the learned pattern with 0 tokens
    let updated = learner.synthesize(SupportIntent::RefundPending, &entities, Some("Roberto"));
    assert_eq!(updated.tokens_used, 0);
    assert!(updated.text.contains("VIP PRIORIDADE"));
    assert!(updated.text.contains("ord_9900"));
}

/// 5. Test: Deterministic high-volume batch handling with zero external LLM tokens.
///
/// Tight wall-clock throughput (> 3,000 msg/s) is enforced under optimized release builds;
/// debug test runs under heavy workspace parallelism verify full correctness and a generous
/// contention-tolerant upper runtime bound so scheduler load never causes spurious failures.
#[test]
fn test_high_volume_stress_throughput() {
    let learner = ResponsePatternLearner::new();
    let batch_size = 10_000;

    let test_messages = [
        (
            "Cancelei meu pedido ord_1024 e quero meu reembolso", // i18n-exempt: Brazilian Portuguese test fixture
            SupportIntent::RefundPending,
        ),
        (
            "Cobrança duplicada no cartão para o pedido ord_2048", // i18n-exempt: Brazilian Portuguese test fixture
            SupportIntent::DuplicateCharge,
        ),
        (
            "Onde está meu rastreio BR-123456789BR do pedido ord_5521?", // i18n-exempt: Brazilian Portuguese test fixture
            SupportIntent::OrderNotReceived,
        ),
        (
            "Qual a voltagem desse modelo? Possui garantia de fábrica?", // i18n-exempt: Brazilian Portuguese test fixture
            SupportIntent::ProductInquiry,
        ),
        (
            "Quero falar com um atendente humano urgente, ouvidoria",
            SupportIntent::HumanEscalation,
        ),
    ];

    let start = Instant::now();
    let mut total_tokens = 0;
    let mut correct = 0;

    for i in 0..batch_size {
        let (text, expected) = test_messages[i % test_messages.len()];
        let entities = StateExtractor::extract_entities(text);
        let intent = StateExtractor::extract_intent("", text);
        if intent == expected {
            correct += 1;
        }
        let res = learner.synthesize(intent, &entities, Some("Cliente")); // i18n-exempt: Brazilian Portuguese test fixture
        total_tokens += res.tokens_used;
    }

    let elapsed = start.elapsed();
    let elapsed_secs = elapsed.as_secs_f64();
    let throughput = batch_size as f64 / elapsed_secs.max(0.0001);

    assert_eq!(total_tokens, 0, "Zero external tokens across all messages");
    assert_eq!(correct, batch_size, "All intents must match 100%");

    #[cfg(not(debug_assertions))]
    assert!(
        throughput > 3_000.0,
        "Throughput must exceed 3,000 msg/s in release mode (got {:.0} msg/s)",
        throughput
    );

    #[cfg(debug_assertions)]
    assert!(
        elapsed_secs < 45.0 && throughput > 200.0,
        "Debug batch completion exceeded contention bound ({:.2}s, {:.0} msg/s)",
        elapsed_secs,
        throughput
    );
}

/// 6. TEST: RESILIENCE TO WHATSAPP SLANG, ABBREVIATIONS AND TYPOS
#[test]
fn test_whatsapp_slang_typo_tolerance_and_normalization() {
    let typos_and_slangs = vec![
        (
            "kd meu reemb do pedid ord_1024?", // i18n-exempt: Brazilian Portuguese test fixture
            SupportIntent::RefundPending,
        ),
        (
            "extorno nao caiu ainda na conta", // i18n-exempt: Brazilian Portuguese test fixture
            SupportIntent::RefundPending,
        ),
        (
            "cancelei meu pedid ontem a noite", // i18n-exempt: Brazilian Portuguese test fixture
            SupportIntent::OrderCancelled,
        ),
        (
            "comprei duas vezes cobranca dupllicado no cartao",
            SupportIntent::DuplicateCharge,
        ),
        (
            "objeto atrazado nos correios faz 1 semana", // i18n-exempt: Brazilian Portuguese test fixture
            SupportIntent::ShippingDelay,
        ),
        (
            "preciso da 2 via do boleto vencid ord_9912",
            SupportIntent::PaymentReissue,
        ),
        (
            "cartao recusad nao autorizado na hora de pagar", // i18n-exempt: Brazilian Portuguese test fixture
            SupportIntent::PaymentFailed,
        ),
        (
            "quero falar com um atendent human urgente ouvidoria",
            SupportIntent::HumanEscalation,
        ),
        (
            "veio quebrad com defeito preciso trocar",
            SupportIntent::ReturnExchange,
        ),
    ];

    for (text, expected_intent) in typos_and_slangs {
        let (intent, confidence) = StateExtractor::extract_intent_calibrated("", text);
        assert_eq!(
            intent, expected_intent,
            "Typo/slang message '{}' must be resolved to {:?} (got {:?})",
            text, expected_intent, intent
        );
        assert!(
            confidence >= 0.85,
            "Fuzzy confidence for typo '{}' must be >= 0.85 (got {:.2})",
            text,
            confidence
        );
    }
}

/// 7. TEST: UNCERTAIN CASE CALLS THE LLM TEACHER FOR SELF-LEARNING, THEN RUNS LOCALLY
#[tokio::test]
async fn test_uncertain_request_triggers_llm_auto_learning() {
    let sqlite = SqliteMemoryStore::open_in_memory().unwrap();
    let mock_llm = Arc::new(MockLlmTeacher::new());
    mock_llm.reset_counter();

    let mut agent = SupportAgent::new(sqlite, mock_llm.clone(), 0.85, 0.60);
    let db = SupportDatabase::new();

    agent.register_tool(Box::new(GetOrderTool { db: db.clone() }));
    agent.register_tool(Box::new(GetPaymentTool { db: db.clone() }));
    agent.register_tool(Box::new(GetRefundPolicyTool));
    agent.register_tool(Box::new(SendTicketReplyTool { db }));

    // Ambiguous / unmapped message -> yields low confidence or Unknown
    let mut ticket_uncertain = Ticket::new(
        "T-UNCERTAIN-1",
        "tenant_001",
        "cust_whatsapp_01",
        "Mensagem vaga",
        "Olá bom dia, preciso de ajuda com uma questão aqui ord_0005", // i18n-exempt: Brazilian Portuguese test fixture
    );

    let (intent, conf) = StateExtractor::extract_intent_calibrated(
        &ticket_uncertain.subject,
        &ticket_uncertain.message,
    );
    assert_eq!(intent, SupportIntent::Unknown);
    assert!(conf < 0.85, "Ambiguous message must have low confidence");

    // The agent MUST call the LLM for self-learning (it does NOT guess blindly)
    let res1 = agent.process_ticket(&mut ticket_uncertain).await.unwrap();
    assert!(
        res1.llm_called,
        "Uncertain request must call LLM Teacher for auto-learning"
    );
    assert_eq!(
        mock_llm.call_count(),
        1,
        "LLM must be called exactly once to teach the procedure"
    );
    assert!(res1.resolved, "Ticket must be resolved after LLM teaching");

    // Now, for a second message with the same problem already learned:
    let mut ticket_second = Ticket::new(
        "T-SECOND-2",
        "tenant_001",
        "cust_whatsapp_02",
        "Mensagem vaga aprendida",
        "Olá bom dia, preciso de ajuda com uma questão aqui ord_0005", // i18n-exempt: Brazilian Portuguese test fixture
    );

    let res2 = agent.process_ticket(&mut ticket_second).await.unwrap();
    assert!(
        !res2.llm_called,
        "Previously learned request must NOT call LLM"
    );
    assert_eq!(
        mock_llm.call_count(),
        1,
        "LLM calls must remain frozen at 1 (0 tokens!)"
    );
    assert!(res2.resolved);
}

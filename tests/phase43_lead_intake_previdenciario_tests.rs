use alr_agent::lead_intake::{
    LeadIntakeEngine, LeadProfile, LeadQualificationStatus, MockPrevidenciarioLlmTeacher,
    PrevidenciarioBenefitType,
};

#[tokio::test]
async fn test_spam_and_out_of_scope_filtering() {
    let mut engine = LeadIntakeEngine::default();
    let mut lead = LeadProfile::new("lead_spam_01".to_string(), "Desconhecido");

    // Test 1: Divorce / family law question
    let (reply, handover) = engine
        .process_lead_message(
            &mut lead,
            "Olá, quero dar entrada no divórcio e pedir pensão para os meus filhos.", // i18n-exempt: localized lead-message fixture.
        )
        .await;

    assert_eq!(lead.status, LeadQualificationStatus::DiscardedOutOfScope);
    assert!(lead.qualification_score <= 10.0);
    assert!(handover.is_none());
    assert!(
        reply.text.contains("social security claims") || reply.text.contains("Family law matter")
    );

    // Test 2: Spam / scam
    let mut lead2 = LeadProfile::new("lead_spam_02".to_string(), "Spammer");
    let (reply2, handover2) = engine
        .process_lead_message(
            &mut lead2,
            "Ganhe dinheiro fácil trabalhando 2 horas por dia com marketing multinível!", // i18n-exempt: localized spam-message fixture.
        )
        .await;

    assert_eq!(lead2.status, LeadQualificationStatus::DiscardedJunk);
    assert!(lead2.qualification_score <= 5.0);
    assert!(handover2.is_none());
    assert!(reply2.text.contains("spam") || reply2.text.contains("social security claims"));
}

#[tokio::test]
async fn test_retirement_contribution_qualification() {
    let mut engine = LeadIntakeEngine::default();
    let mut lead = LeadProfile::new("lead_carlos_01".to_string(), "Carlos Eduardo");

    let (reply, handover) = engine
        .process_lead_message(
            &mut lead,
            "Boa tarde. Dei entrada na minha aposentadoria com 35 anos de contribuição, mas o INSS indeferiu meu pedido na semana passada.", // i18n-exempt: localized lead-message fixture.
        )
        .await;

    // Checks on the extracted dossier
    assert_eq!(
        lead.benefit_type,
        Some(PrevidenciarioBenefitType::AposentadoriaTempo)
    );
    assert_eq!(lead.contribution_years, Some(35.0));
    assert_eq!(lead.has_inss_denial, Some(true));
    assert!(lead.qualification_score >= 85.0);
    assert!(lead.status.is_qualified() || lead.status == LeadQualificationStatus::HandoverToHuman);

    // Handover generated successfully
    assert!(handover.is_some());
    let h = handover.unwrap();
    assert!(h.whatsapp_url.starts_with("https://wa.me/"));
    assert!(h.whatsapp_url.contains("Carlos"));
    assert!(h
        .case_summary
        .contains("Retirement Based on Contribution Time"));
    assert!(
        reply.text.contains("Retirement Based on Contribution Time") || reply.text.contains("INSS")
    );
}

#[tokio::test]
async fn test_bpc_loas_qualification() {
    let mut engine = LeadIntakeEngine::default();
    let mut lead = LeadProfile::new("lead_maria_01".to_string(), "Maria Aparecida");

    let (reply, handover) = engine
        .process_lead_message(
            &mut lead,
            "Olá doutor, tenho 67 anos de idade, sou idosa, nunca consegui contribuir para o INSS e minha família passa necessidade. Posso receber o benefício LOAS?", // i18n-exempt: localized lead-message fixture.
        )
        .await;

    assert_eq!(lead.benefit_type, Some(PrevidenciarioBenefitType::BpcLoas));
    assert_eq!(lead.age, Some(67));
    assert!(lead.qualification_score >= 75.0);
    assert!(lead.status.is_qualified() || lead.status == LeadQualificationStatus::HandoverToHuman);
    assert!(
        reply.text.contains("BPC/LOAS")
            || reply.text.contains("Social Security Benefit")
            || reply.text.contains("INSS")
    );
    assert!(handover.is_some());
}

#[tokio::test]
async fn test_disability_auxilio_doenca_qualification() {
    let mut engine = LeadIntakeEngine::default();
    let mut lead = LeadProfile::new("lead_joao_01".to_string(), "João Silva"); // i18n-exempt: localized test identity fixture.

    let (reply, handover) = engine
        .process_lead_message(
            &mut lead,
            "Sofri um acidente de trabalho, estou com laudo médico de hérnia de disco e afastamento temporário pelo médico, mas a perícia do INSS deu negado.", // i18n-exempt: localized lead-message fixture.
        )
        .await;

    assert_eq!(
        lead.benefit_type,
        Some(PrevidenciarioBenefitType::AuxilioDoenca)
    );
    assert_eq!(lead.has_inss_denial, Some(true));
    assert_eq!(lead.has_medical_report, Some(true));
    assert!(lead.qualification_score >= 80.0);
    assert!(lead.status.is_qualified() || lead.status == LeadQualificationStatus::HandoverToHuman);
    assert!(handover.is_some());
    assert!(reply.text.contains("Sickness/Disability Benefit") || reply.text.contains("INSS"));
}

#[tokio::test]
async fn test_qdrant_semantic_auto_learning_cycle() {
    let mut engine = LeadIntakeEngine::default();
    let teacher = MockPrevidenciarioLlmTeacher::new();

    let question = "Qual a carência mínima exigida para a concessão de aposentadoria por idade?"; // i18n-exempt: localized knowledge-query fixture.

    // 1. First query: learns via the LLM and saves to memory
    let answer1 = engine
        .auto_learn_legal_question(question, &teacher)
        .await
        .expect("Auto-learning falhou");

    assert!(answer1.contains("180"));
    assert_eq!(teacher.call_count(), 1);

    // 2. Second query with the same question: answers directly from local memory
    let answer2 = engine
        .auto_learn_legal_question(question, &teacher)
        .await
        .expect("Consulta em cache/Qdrant falhou");

    assert_eq!(answer1, answer2);
    // The LLM teacher was NOT called again ($0.00 cost, ~18 µs latency)
    assert_eq!(teacher.call_count(), 1);
}

#[tokio::test]
async fn test_llm_expert_validation_fallback() {
    let engine = LeadIntakeEngine::default();
    let teacher = MockPrevidenciarioLlmTeacher::new();

    let mut lead = LeadProfile::new("lead_val_01".to_string(), "Validação Teste"); // i18n-exempt: localized test identity.
    lead.benefit_type = Some(PrevidenciarioBenefitType::AposentadoriaTempo);
    lead.contribution_years = Some(35.0);
    lead.has_inss_denial = Some(true);

    let val = engine
        .validate_lead_with_llm(&lead, &teacher)
        .await
        .expect("LLM validation failed");

    assert!(val.is_approved_for_human);
    assert!(val.confidence >= 0.90);
    assert!(
        val.legal_thesis_summary.contains("INSS")
            || val.legal_thesis_summary.contains("social security")
    );
    assert!(
        val.recommended_action
            .contains("Federal Small Claims Court")
            || val.recommended_action.contains("court petition")
    );
}

#[tokio::test]
async fn test_whatsapp_handover_generation() {
    let engine = LeadIntakeEngine::default();
    let mut lead = LeadProfile::new("lead_carlos_02".to_string(), "Carlos Eduardo");
    lead.benefit_type = Some(PrevidenciarioBenefitType::AposentadoriaTempo);
    lead.contribution_years = Some(35.0);
    lead.has_inss_denial = Some(true);
    lead.qualification_score = 90.0;
    lead.status = LeadQualificationStatus::QualifiedHighPriority;

    let handover = engine.generate_whatsapp_handover(&lead, "+55 11 98765-4321");
    assert!(handover.whatsapp_url.contains("wa.me/5511987654321"));
    assert!(handover.whatsapp_url.contains("Carlos"));
    assert!(handover.prefilled_message.contains("90"));
    assert_eq!(handover.priority, "HIGH");
}

#[tokio::test]
async fn test_contextual_age_and_gender_recognition() {
    let mut engine = LeadIntakeEngine::default();
    let mut lead = LeadProfile::new("lead_invalidez_01".to_string(), "Segurado Teste"); // i18n-exempt: localized test identity fixture.

    // Message 1: The lead asks about disability retirement.
    let (reply1, _) = engine
        .process_lead_message(
            &mut lead,
            "Quero dar entrada em aposentadoria por invalidez.", // i18n-exempt: localized lead-message fixture.
        )
        .await;

    assert_eq!(
        lead.benefit_type,
        Some(PrevidenciarioBenefitType::AposentadoriaInvalidez)
    );
    assert!(reply1.text.contains("current age"));
    assert!(reply1.text.contains("male or female"));

    // Message 2: The lead answers "I am 37, male".
    let (reply2, _) = engine
        .process_lead_message(&mut lead, "tenho 37, homem") // i18n-exempt: localized short-reply fixture.
        .await;

    assert_eq!(lead.age, Some(37));
    assert_eq!(lead.gender, Some("M".to_string()));
    // It must move to the next question (contribution), not repeat age/gender!
    assert!(reply2.text.contains("years of contributions"));
}

#[tokio::test]
async fn test_contextual_contribution_years_short_reply() {
    let mut engine = LeadIntakeEngine::default();
    let mut lead = LeadProfile::new("lead_short_contrib".to_string(), "Marcos");
    lead.benefit_type = Some(PrevidenciarioBenefitType::AposentadoriaTempo);
    lead.age = Some(45);
    lead.gender = Some("M".to_string());

    // Simulates that the assistant's last question was about contribution
    lead.dialogue_history.push(alr_agent::lead_intake::LeadDialogueMessage {
        sender: "assistant".to_string(),
        text: "Muito importante: aproximadamente **quantos anos de contribuição** você já possui somando carteira de trabalho assinada, carnês ou tempo de trabalho na roça/rural?".to_string(), // i18n-exempt: localized prior-assistant-message fixture.
        timestamp: 100,
        message_type: "dialogue".to_string(),
        source: None,
    });

    // User answers only "20"
    let (reply, _) = engine.process_lead_message(&mut lead, "20").await;

    assert_eq!(lead.contribution_years, Some(20.0));
    // The assistant must NOT ask about contribution again!
    assert!(!reply.text.contains("years of contributions"));
    // It must ask about the INSS denial
    assert!(reply.text.contains("denied/rejected"));
}

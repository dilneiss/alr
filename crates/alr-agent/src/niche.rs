use crate::response_learner::KnowledgeArticle;
use serde::{Deserialize, Serialize};

/// 20 Distinct High-Demand Real-World Business Niches for Omnichannel / WhatsApp Support
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BusinessNiche {
    Ecommerce,         // 1. E-commerce & Retail Online
    Fintech,           // 2. Fintech, Bancos Digitais & Meios de Pagamento
    Saas,              // 3. SaaS & B2B Platforms
    Healthcare,        // 4. Healthcare, Clinics, and Telemedicine
    Edtech,            // 5. Education, Online Courses, and EdTech
    RealEstate,        // 6. Real Estate, Condominiums, and Rentals
    TelecomIsp,        // 7. Telecom & Provedores de Internet (ISP)
    TravelHospitality, // 8. Travel, Airlines, and Hospitality
    FoodDelivery,      // 9. Delivery, Restaurantes & Dark Kitchens
    Insurance24h,      // 10. Insurance & 24/7 Assistance
    Logistics,         // 11. Logistics, Carriers, and Freight
    Automotive,        // 12. Automotive, Dealerships, and Repair Shops
    HumanResources,    // 13. Human Resources and Recruiting (Personnel Administration)
    Legal,             // 14. Legal Services and Law Firms
    BeautyWellness,    // 15. Beauty Services, Salons, and Barbershops
    FitnessGym,        // 16. Gyms, Studios, and Fitness
    PetVeterinary,     // 17. Pets, Veterinary Clinics, and Pet Shops
    SolarEnergy,       // 18. Energia Solar, Engenharia & Utilities
    EventTicketing,    // 19. Eventos, Shows & Ingressos
    Construction,      // 20. Construction, Renovation, and Architecture
}

impl BusinessNiche {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ecommerce => "ecommerce",
            Self::Fintech => "fintech",
            Self::Saas => "saas",
            Self::Healthcare => "healthcare",
            Self::Edtech => "edtech",
            Self::RealEstate => "real_estate",
            Self::TelecomIsp => "telecom_isp",
            Self::TravelHospitality => "travel_hospitality",
            Self::FoodDelivery => "food_delivery",
            Self::Insurance24h => "insurance_24h",
            Self::Logistics => "logistics",
            Self::Automotive => "automotive",
            Self::HumanResources => "human_resources",
            Self::Legal => "legal",
            Self::BeautyWellness => "beauty_wellness",
            Self::FitnessGym => "fitness_gym",
            Self::PetVeterinary => "pet_veterinary",
            Self::SolarEnergy => "solar_energy",
            Self::EventTicketing => "event_ticketing",
            Self::Construction => "construction",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Ecommerce => "E-commerce & Retail",
            Self::Fintech => "Fintech & Digital Banks",
            Self::Saas => "SaaS & B2B Platforms",
            Self::Healthcare => "Healthcare & Clinics",
            Self::Edtech => "Education & Courses",
            Self::RealEstate => "Real Estate & Rentals",
            Self::TelecomIsp => "Telecom & Provedores ISP",
            Self::TravelHospitality => "Travel & Hospitality",
            Self::FoodDelivery => "Delivery & Food",
            Self::Insurance24h => "Insurance & 24/7 Assistance",
            Self::Logistics => "Logistics & Freight",
            Self::Automotive => "Automotivo & Oficinas",
            Self::HumanResources => "HR & Personnel Administration",
            Self::Legal => "Legal & Law Firms",
            Self::BeautyWellness => "Beauty & Wellness",
            Self::FitnessGym => "Gyms & Fitness",
            Self::PetVeterinary => "Pets & Veterinary Care",
            Self::SolarEnergy => "Solar Energy & Utilities",
            Self::EventTicketing => "Events & Tickets",
            Self::Construction => "Construction & Renovation",
        }
    }

    pub fn icon(&self) -> &'static str {
        match self {
            Self::Ecommerce => "🛒",
            Self::Fintech => "💳",
            Self::Saas => "💻",
            Self::Healthcare => "🏥",
            Self::Edtech => "🎓",
            Self::RealEstate => "🏢",
            Self::TelecomIsp => "📡",
            Self::TravelHospitality => "✈️",
            Self::FoodDelivery => "🍔",
            Self::Insurance24h => "🛡️",
            Self::Logistics => "🚚",
            Self::Automotive => "🚗",
            Self::HumanResources => "👥",
            Self::Legal => "⚖️",
            Self::BeautyWellness => "✂️",
            Self::FitnessGym => "🏋️",
            Self::PetVeterinary => "🐾",
            Self::SolarEnergy => "☀️",
            Self::EventTicketing => "🎟️",
            Self::Construction => "🏗️",
        }
    }

    pub fn all_niches() -> &'static [BusinessNiche] {
        &[
            Self::Ecommerce,
            Self::Fintech,
            Self::Saas,
            Self::Healthcare,
            Self::Edtech,
            Self::RealEstate,
            Self::TelecomIsp,
            Self::TravelHospitality,
            Self::FoodDelivery,
            Self::Insurance24h,
            Self::Logistics,
            Self::Automotive,
            Self::HumanResources,
            Self::Legal,
            Self::BeautyWellness,
            Self::FitnessGym,
            Self::PetVeterinary,
            Self::SolarEnergy,
            Self::EventTicketing,
            Self::Construction,
        ]
    }

    pub fn from_str_loose(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "ecommerce" | "varejo" | "loja" => Self::Ecommerce,
            "fintech" | "banco" | "pix" | "cartao" => Self::Fintech,
            "saas" | "b2b" | "software" => Self::Saas,
            "healthcare" | "saude" | "clinica" | "medico" => Self::Healthcare,
            "edtech" | "educacao" | "curso" | "escola" => Self::Edtech,
            "real_estate" | "imobiliaria" | "aluguel" => Self::RealEstate,
            "telecom_isp" | "telecom" | "provedor" | "internet" => Self::TelecomIsp,
            "travel_hospitality" | "turismo" | "voo" | "hotel" => Self::TravelHospitality,
            "food_delivery" | "delivery" | "restaurante" => Self::FoodDelivery,
            "insurance_24h" | "seguro" | "guincho" | "sinistro" => Self::Insurance24h,
            "logistics" | "logistica" | "transportadora" | "frete" => Self::Logistics,
            "automotive" | "automotivo" | "oficina" | "carro" => Self::Automotive,
            "human_resources" | "rh" | "dp" | "holerite" => Self::HumanResources,
            "legal" | "juridico" | "advogado" | "processo" => Self::Legal,
            "beauty_wellness" | "estetica" | "beleza" | "barbearia" => Self::BeautyWellness,
            "fitness_gym" | "academia" | "fitness" | "treino" => Self::FitnessGym,
            "pet_veterinary" | "pet" | "veterinaria" | "vet" => Self::PetVeterinary,
            "solar_energy" | "energia_solar" | "solar" | "kwh" => Self::SolarEnergy,
            "event_ticketing" | "eventos" | "ingressos" | "show" => Self::EventTicketing,
            "construction" | "construcao" | "obra" | "reforma" => Self::Construction,
            _ => Self::Ecommerce,
        }
    }
}

/// Structured definition of a business niche with canonical knowledge base and templates
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NicheDefinition {
    pub niche: BusinessNiche,
    pub name: String,
    pub icon: String,
    pub article: KnowledgeArticle,
    pub default_template: String,
    pub sample_messages: Vec<String>,
}

pub struct NicheRegistry;

impl NicheRegistry {
    pub fn get_definition(niche: BusinessNiche) -> NicheDefinition {
        match niche {
            BusinessNiche::Ecommerce => NicheDefinition {
                niche,
                name: "E-commerce & Retail".to_string(),
                icon: "🛒".to_string(),
                article: KnowledgeArticle {
                    id: "KB-ECOMM-01".to_string(),
                    title: "Refund and Order Tracking Policy".to_string(),
                    category: "Online Retail".to_string(),
                    summary: "Return, bank refund, and shipment tracking timeframes".to_string(),
                    content: "Canceled purchases are refunded within 5 to 10 business days to cards or within 24 hours via PIX. Tracking codes are activated within 24 hours after shipment.".to_string(),
                    tags: vec!["pedido".into(), "estorno".into(), "rastreio".into(), "entrega".into()], // i18n-exempt: Portuguese sample queries and tags are localized input data.
                },
                default_template: "Hello{{customer_name}}! We found your order {{order_id}}. Your request has been processed successfully. The tracking code is {{tracking_code}}!".to_string(),
                sample_messages: vec![
                    "Cancelei meu pedido ord_1024 e quero meu reembolso de volta.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                    "Onde está meu rastreio BR-123456789BR do pedido ord_5521?".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                ],
            },

            BusinessNiche::Fintech => NicheDefinition {
                niche,
                name: "Fintech & Digital Banks".to_string(),
                icon: "💳".to_string(),
                article: KnowledgeArticle {
                    id: "KB-FINTECH-01".to_string(),
                    title: "PIX Key Management, Billing Disputes, and Limits".to_string(),
                    category: "Financial Services".to_string(),
                    summary: "Chargeback rules, invoice reissues, and PIX key regeneration".to_string(),
                    content: "Duplicate PIX transactions are refunded within 1 business hour through the Special Return Mechanism (MED). Billing disputes temporarily block the charge while a security review is underway.".to_string(),
                    tags: vec!["pix".into(), "fatura".into(), "cartao".into(), "limite".into(), "contestacao".into()],
                },
                default_template: "Hello{{customer_name}}! We found transaction {{order_id}}. Your billing dispute was accepted, and the duplicate charge was temporarily reversed with no fees.".to_string(),
                sample_messages: vec![
                    "Identifiquei cobrança duplicada no cartão pay_8892 para o pedido ord_2048.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                    "Meu pix expirou, pode gerar uma segunda via do pagamento tx_pix_9912?".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                ],
            },

            BusinessNiche::Saas => NicheDefinition {
                niche,
                name: "SaaS & B2B Platforms".to_string(),
                icon: "💻".to_string(),
                article: KnowledgeArticle {
                    id: "KB-SAAS-01".to_string(),
                    title: "Ciclos de Faturamento, Webhooks e Chaves de API".to_string(),
                    category: "Software B2B".to_string(),
                    summary: "Recurring plan changes, request limits, and tokens".to_string(),
                    content: "Monthly and annual plans can be upgraded immediately with prorated billing. New secret API keys are generated in the developer console and rotated without downtime.".to_string(),
                    tags: vec!["api".into(), "webhook".into(), "plano".into(), "token".into(), "assinatura".into()],
                },
                default_template: "Hello{{customer_name}}! We reviewed your business subscription {{order_id}}. The limit upgrade was applied immediately with no service interruption. Here is your new secure token!".to_string(),
                sample_messages: vec![
                    "Como funciona o cancelamento da minha assinatura recorrente no plano Pro?".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                    "Nossa API está retornando erro 500 no webhook de pagamentos.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                ],
            },

            BusinessNiche::Healthcare => NicheDefinition {
                niche,
                name: "Healthcare & Clinics".to_string(),
                icon: "🏥".to_string(),
                article: KnowledgeArticle {
                    id: "KB-HEALTH-01".to_string(),
                    title: "Appointment, Exam, and Prescription Scheduling".to_string(),
                    category: "Medicine & Diagnostics".to_string(),
                    summary: "Lab exam preparation, digital prescriptions, and follow-up visits".to_string(),
                    content: "Medical appointments can be rescheduled up to 24 hours in advance. Blood tests require fasting for 8 to 12 hours. Controlled prescriptions are digitally signed with an ICP-Brasil certificate.".to_string(),
                    tags: vec!["consulta".into(), "exame".into(), "medico".into(), "receita".into(), "jejum".into()],
                },
                default_template: "Hello{{customer_name}}! Your medical appointment is confirmed under protocol {{order_id}}. Exam preparation instructions and confirmation were sent successfully.".to_string(),
                sample_messages: vec![
                    "Gostaria de agendar uma consulta com cardiologista para esta semana.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                    "Preciso da 2ª via da minha receita médica digital assinada.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                ],
            },

            BusinessNiche::Edtech => NicheDefinition {
                niche,
                name: "Education & Courses".to_string(),
                icon: "🎓".to_string(),
                article: KnowledgeArticle {
                    id: "KB-EDTECH-01".to_string(),
                    title: "Course Completion Certificates, Access, and Enrollment".to_string(),
                    category: "Education & Courses".to_string(),
                    summary: "Issuing authenticated certificates and releasing lessons".to_string(),
                    content: "Digital certificates with an authenticity code are released automatically after 100% of the course hours are completed and the learner passes the final assessment with a minimum score of 7.0.".to_string(),
                    tags: vec!["certificado".into(), "matricula".into(), "portal".into(), "aulas".into()],
                },
                default_template: "Hello{{customer_name}}! We found your academic record {{order_id}}. Your course completion certificate has been authenticated, and the secure download link is available!".to_string(),
                sample_messages: vec![
                    "Concluí as aulas e gostaria de emitir meu certificado autenticado.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                    "Esqueci minha senha de acesso ao portal do aluno, me envie o link.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                ],
            },

            BusinessNiche::RealEstate => NicheDefinition {
                niche,
                name: "Real Estate & Rentals".to_string(),
                icon: "🏢".to_string(),
                article: KnowledgeArticle {
                    id: "KB-IMOB-01".to_string(),
                    title: "Rental Agreements, Rent Payment Reissues, and Inspections".to_string(),
                    category: "Properties & Condominiums".to_string(),
                    summary: "Issuing rent payment slips, repairs, and inspection reports".to_string(),
                    content: "Rent payment due dates are extended without fees when they fall on bank holidays. Structural repair requests are handled by technical support within 48 business hours.".to_string(),
                    tags: vec!["aluguel".into(), "vistoria".into(), "imovel".into(), "contrato".into()],
                },
                default_template: "Hello{{customer_name}}! For the property under agreement {{order_id}}, we issued an updated rent payment slip and confirmed the technical visit!".to_string(),
                sample_messages: vec![
                    "Preciso da 2ª via do boleto de aluguel deste mês do imóvel contrato ord_3311.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                    "Gostaria de agendar uma vistoria de entrada com o corretor responsável.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                ],
            },

            BusinessNiche::TelecomIsp => NicheDefinition {
                niche,
                name: "Telecom & Provedores ISP".to_string(),
                icon: "📡".to_string(),
                article: KnowledgeArticle {
                    id: "KB-ISP-01".to_string(),
                    title: "Fiber Optic, Signal, and Technician Visit Support".to_string(),
                    category: "Telecommunications".to_string(),
                    summary: "ONU/router diagnosis, optical signal checks, and technician appointments".to_string(),
                    content: "Automated line tests restart the switch port on the OLT within 60 seconds. If the optical signal is below -27 dBm, a priority field team is dispatched.".to_string(),
                    tags: vec!["internet".into(), "fibra".into(), "sem sinal".into(), "roteador".into(), "visita tecnica".into()],
                },
                default_template: "Hello{{customer_name}}! We opened technical support ticket {{order_id}}. We tested your fiber signal, and a technician visit has been confirmed to repair your connection.".to_string(),
                sample_messages: vec![
                    "Minha internet fibra está sem conexão desde cedo, a luz PON está piscando.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                    "Preciso da 2ª via da fatura do meu plano de internet residencial.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                ],
            },

            BusinessNiche::TravelHospitality => NicheDefinition {
                niche,
                name: "Travel & Hospitality".to_string(),
                icon: "✈️".to_string(),
                article: KnowledgeArticle {
                    id: "KB-TRAVEL-01".to_string(),
                    title: "Flight Changes, Check-In, and Reservations".to_string(),
                    category: "Aviation & Travel".to_string(),
                    summary: "Fare rules for changes and hotel vouchers".to_string(),
                    content: "Flights canceled by the airline qualify for free rebooking on the next available flight or a full refund within 7 business days. Online check-in opens 48 hours before departure.".to_string(),
                    tags: vec!["voo".into(), "reserva".into(), "checkin".into(), "hotel".into(), "passagem".into()],
                },
                default_template: "Hello{{customer_name}}! We found your reservation code {{order_id}}. The requested flight change is confirmed, and your new boarding passes have been issued!".to_string(),
                sample_messages: vec![
                    "Meu voo foi cancelado e preciso remarcar para o próximo horário disponível.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                    "Gostaria de solicitar o cancelamento da reserva de hotel e estorno.".into(),
                ],
            },

            BusinessNiche::FoodDelivery => NicheDefinition {
                niche,
                name: "Delivery & Food".to_string(),
                icon: "🍔".to_string(),
                article: KnowledgeArticle {
                    id: "KB-FOOD-01".to_string(),
                    title: "Order Delays, Missing Items, and Returns".to_string(),
                    category: "Food & Delivery".to_string(),
                    summary: "Instant compensation for meal issues".to_string(),
                    content: "If an order is more than 30 minutes late or items are missing, the corresponding amount is immediately credited to the customer's digital wallet with no red tape.".to_string(),
                    tags: vec!["comida".into(), "atrasado".into(), "pedido".into(), "item faltando".into()], // i18n-exempt: Portuguese sample queries and tags are localized input data.
                },
                default_template: "Hello{{customer_name}}! We are sorry about the issue with order {{order_id}}. We contacted the restaurant and immediately credited the refund for the missing item to your account!".to_string(),
                sample_messages: vec![
                    "Meu pedido de almoço ord_4401 está atrasado há mais de 40 minutos.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                    "O entregador chegou mas faltou o refrigerante e a sobremesa no pacote.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                ],
            },

            BusinessNiche::Insurance24h => NicheDefinition {
                niche,
                name: "Insurance & 24/7 Assistance".to_string(),
                icon: "🛡️".to_string(),
                article: KnowledgeArticle {
                    id: "KB-INSUR-01".to_string(),
                    title: "Accident Claims, Towing, and Roadside Assistance".to_string(),
                    category: "Insurance & Policies".to_string(),
                    summary: "Roadside dispatch and claim adjustment".to_string(),
                    content: "24/7 towing is confirmed through geolocation, with an estimated arrival of up to 45 minutes. Collision claims require a police report for assessment.".to_string(),
                    tags: vec!["guincho".into(), "sinistro".into(), "seguro".into(), "socorro".into(), "apolice".into()],
                },
                default_template: "Hello{{customer_name}}! We registered emergency assistance ticket {{order_id}}. The nearest partner tow truck has been dispatched to your location, with an estimated arrival of 35 minutes!".to_string(),
                sample_messages: vec![
                    "Meu carro quebrou na rodovia e preciso acionar o guincho 24 horas urgente.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                    "Sofri uma colisão traseira e preciso abrir um sinistro para a franquia.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                ],
            },

            BusinessNiche::Logistics => NicheDefinition {
                niche,
                name: "Logistics & Freight".to_string(),
                icon: "🚚".to_string(),
                article: KnowledgeArticle {
                    id: "KB-LOG-01".to_string(),
                    title: "Transport Documents (CT-e) and Incidents".to_string(),
                    category: "Freight Transportation".to_string(),
                    summary: "Shipment manifests, B2B freight, and digital delivery receipts".to_string(),
                    content: "Digital proof of delivery with a recipient photo and signature is synchronized to the B2B portal in real time. Cargo damage must be noted when the shipment is received.".to_string(),
                    tags: vec!["cte".into(), "frete".into(), "carga".into(), "romaneio".into(), "canhoto".into()],
                },
                default_template: "Hello{{customer_name}}! We checked CT-e {{order_id}}. The shipment is released at the distribution center, and delivery is still expected within the scheduled window!".to_string(),
                sample_messages: vec![
                    "Gostaria de rastrear o status da carga do conhecimento CT-e ord_5521.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                    "Preciso do comprovante assinado de entrega da nota fiscal ord_6610.".into(),
                ],
            },

            BusinessNiche::Automotive => NicheDefinition {
                niche,
                name: "Automotivo & Oficinas".to_string(),
                icon: "🚗".to_string(),
                article: KnowledgeArticle {
                    id: "KB-AUTO-01".to_string(),
                    title: "Scheduled Maintenance, Parts Quotes, and Recalls".to_string(),
                    category: "Automotive Services".to_string(),
                    summary: "Mileage-based maintenance appointments and genuine parts".to_string(),
                    content: "Warranty maintenance follows the manufacturer's official checklist. Replacement parts are covered for 12 months. Vehicle service status can be tracked online.".to_string(),
                    tags: vec!["revisao".into(), "pecas".into(), "oficina".into(), "carro".into(), "recall".into()],
                },
                default_template: "Hello{{customer_name}}! Your vehicle maintenance appointment is confirmed under service order {{order_id}}. Genuine parts have been reserved at our partner repair shop!".to_string(),
                sample_messages: vec![
                    "Quero agendar a revisão de 30.000 km do meu veículo nesta semana.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                    "Gostaria de saber o status do reparo da ordem de serviço ord_4401.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                ],
            },

            BusinessNiche::HumanResources => NicheDefinition {
                niche,
                name: "HR & Personnel Administration".to_string(),
                icon: "👥".to_string(),
                article: KnowledgeArticle {
                    id: "KB-RH-01".to_string(),
                    title: "Pay Stubs, Time Sheets, and Employee Benefits".to_string(),
                    category: "People Management".to_string(),
                    summary: "Employment questions, vacation, and income statements".to_string(),
                    content: "Monthly pay stubs and personal income tax statements are available in self-service by the fifth business day. Vacation requests should be filed 30 days in advance.".to_string(),
                    tags: vec!["holerite".into(), "ponto".into(), "beneficios".into(), "ferias".into(), "irpf".into()],
                },
                default_template: "Hello{{customer_name}}! We found your employee record {{order_id}}. The corrected time sheet and duplicate pay stub are available securely in your employee portal!".to_string(),
                sample_messages: vec![
                    "Preciso da 2ª via do meu holerite do mês passado para comprovação de renda.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                    "Identifiquei uma inconsistência no meu espelho de ponto do dia 15.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                ],
            },

            BusinessNiche::Legal => NicheDefinition {
                niche,
                name: "Legal & Law Firms".to_string(),
                icon: "⚖️".to_string(),
                article: KnowledgeArticle {
                    id: "KB-LEGAL-01".to_string(),
                    title: "Case Updates, Deadlines, and Legal Consultations".to_string(),
                    category: "Law & Contracts".to_string(),
                    summary: "Case tracking, official journal publications, and court filings".to_string(),
                    content: "Case updates are compiled weekly from court gazettes. Consultations with specialist attorneys can be scheduled in person or remotely.".to_string(),
                    tags: vec!["processo".into(), "advogado".into(), "andamento".into(), "audiencia".into(), "justica".into()],
                },
                default_template: "Hello{{customer_name}}! We checked case {{order_id}}. A new approval has been recorded by the court, and our lawyer has filed the required petition!".to_string(),
                sample_messages: vec![
                    "Gostaria de saber o andamento atualizado do meu processo judicial ord_5521.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                    "Preciso agendar um horário com o advogado para sanar dúvidas contratuais.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                ],
            },

            BusinessNiche::BeautyWellness => NicheDefinition {
                niche,
                name: "Beauty & Wellness".to_string(),
                icon: "✂️".to_string(),
                article: KnowledgeArticle {
                    id: "KB-BEAUTY-01".to_string(),
                    title: "Procedure Appointments, Care, and Packages".to_string(),
                    category: "Beauty & Spa".to_string(),
                    summary: "Appointments for hair, waxing, and advanced beauty treatments".to_string(),
                    content: "Beauty treatments require a completed health history form. Appointments can be rescheduled at no extra cost up to 4 hours before the booking.".to_string(),
                    tags: vec!["corte".into(), "cabelo".into(), "procedimento".into(), "horario".into(), "barbearia".into()],
                },
                default_template: "Hello{{customer_name}}! Your appointment is confirmed under protocol {{order_id}}. Your specialist is scheduled and will follow all biosafety protocols!".to_string(),
                sample_messages: vec![
                    "Gostaria de agendar um horário para corte e barba nesta sexta-feira às 15h.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                    "Preciso reagendar minha sessão de procedimento estético para a próxima semana.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                ],
            },

            BusinessNiche::FitnessGym => NicheDefinition {
                niche,
                name: "Gyms & Fitness".to_string(),
                icon: "🏋️".to_string(),
                article: KnowledgeArticle {
                    id: "KB-GYM-01".to_string(),
                    title: "Membership Pauses, Fitness Assessments, and Schedules".to_string(),
                    category: "Health & Training".to_string(),
                    summary: "Biometric access rules, plan cancellations, and custom workouts".to_string(),
                    content: "Annual plans can be paused for up to 30 days per year at no charge. Fitness assessments using bioimpedance can be scheduled through the gym app.".to_string(),
                    tags: vec!["academia".into(), "treino".into(), "plano".into(), "trancamento".into(), "bioimpedancia".into()],
                },
                default_template: "Hello{{customer_name}}! We found your fitness plan {{order_id}}. Your request to pause your membership was approved, and no charges will apply during the pause!".to_string(),
                sample_messages: vec![
                    "Vou viajar a trabalho e preciso trancar minha matrícula da academia por 20 dias.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                    "Gostaria de agendar uma reavaliação física com o instrutor da musculação.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                ],
            },

            BusinessNiche::PetVeterinary => NicheDefinition {
                niche,
                name: "Pets & Veterinary Care".to_string(),
                icon: "🐾".to_string(),
                article: KnowledgeArticle {
                    id: "KB-PET-01".to_string(),
                    title: "Pet Vaccination, Veterinary Visits, and Grooming".to_string(),
                    category: "Animal Care".to_string(),
                    summary: "Vaccination records, grooming appointments, and emergency care".to_string(),
                    content: "Puppies should follow the V10 and rabies vaccination schedule before their first walk. Medicated baths require a veterinary prescription.".to_string(),
                    tags: vec!["pet".into(), "vacina".into(), "veterinario".into(), "banho".into(), "tosa".into(), "cachorro".into()],
                },
                default_template: "Hello{{customer_name}}! Your pet appointment is confirmed with code {{order_id}}. Your pet's vaccination record has been updated, and the appointment is reserved!".to_string(),
                sample_messages: vec![
                    "Quero agendar a vacina anual V10 e antirrábica para o meu cachorro.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                    "Preciso agendar banho e tosa higiênica para amanhã pela manhã.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                ],
            },

            BusinessNiche::SolarEnergy => NicheDefinition {
                niche,
                name: "Solar Energy & Utilities".to_string(),
                icon: "☀️".to_string(),
                article: KnowledgeArticle {
                    id: "KB-SOLAR-01".to_string(),
                    title: "Solar Generation, Approval, and kWh Credits".to_string(),
                    category: "Sustainable Energy".to_string(),
                    summary: "Tracking utility access approval and bill credits".to_string(),
                    content: "The utility's inspection and replacement of the bidirectional meter take up to 7 business days after the approval notice. Excess energy credits are valid for 60 months.".to_string(),
                    tags: vec!["solar".into(), "energia".into(), "kwh".into(), "homologacao".into(), "fatura".into(), "inversor".into()],
                },
                default_template: "Hello{{customer_name}}! We reviewed the solar project for service unit {{order_id}}. The application with the utility has been filed, and estimated generation is active and earning credits!".to_string(),
                sample_messages: vec![
                    "Gostaria de saber o status da homologação do meu sistema de energia solar junto à concessionária.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                    "Como faço para conferir os créditos de kWh gerados pelo meu inversor fotovoltaico?".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                ],
            },

            BusinessNiche::EventTicketing => NicheDefinition {
                niche,
                name: "Events & Tickets".to_string(),
                icon: "🎟️".to_string(),
                article: KnowledgeArticle {
                    id: "KB-EVENT-01".to_string(),
                    title: "Digital Tickets, Discounted Admission, and Event Refunds".to_string(),
                    category: "Entertainment & Festivals".to_string(),
                    summary: "Entry QR codes, ticket transfers, and cancellations".to_string(),
                    content: "Digital tickets with dynamic QR codes are available in the app wallet. If an event is postponed or canceled, a full refund is guaranteed within 30 days with no fees.".to_string(),
                    tags: vec!["ingresso".into(), "show".into(), "evento".into(), "qr code".into(), "meia entrada".into()],
                },
                default_template: "Hello{{customer_name}}! We found your ticket purchase {{order_id}}. The event access QR code has been reissued, and the ticket transfer has been confirmed!".to_string(),
                sample_messages: vec![
                    "Não recebi o e-mail com o QR Code do ingresso para o show deste sábado.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                    "O evento foi adiado para o próximo mês, como faço para solicitar o estorno do valor?".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                ],
            },

            BusinessNiche::Construction => NicheDefinition {
                niche,
                name: "Construction & Renovation".to_string(),
                icon: "🏗️".to_string(),
                article: KnowledgeArticle {
                    id: "KB-CONST-01".to_string(),
                    title: "Project Timeline, Materials Quote, and Warranty".to_string(),
                    category: "Engineering & Construction".to_string(),
                    summary: "Progress tracking, material delivery, and post-construction support".to_string(),
                    content: "Bulk material deliveries follow the dispatch schedule and are unloaded during business hours. Structural technical support covers foundations and masonry for 5 years under NBR.".to_string(),
                    tags: vec!["obra".into(), "reforma".into(), "material".into(), "orcamento".into(), "cronograma".into()],
                },
                default_template: "Hello{{customer_name}}! Regarding construction project {{order_id}}, material delivery has been scheduled and the technical measurement was approved by the responsible engineer!".to_string(),
                sample_messages: vec![
                    "Gostaria de saber a previsão de entrega do pedido de materiais de construção ord_4401.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                    "Preciso solicitar um orçamento para reforma estrutural do projeto ord_3311.".into(), // i18n-exempt: Portuguese sample queries and tags are localized input data.
                ],
            },
        }
    }

    pub fn detect_niche(text: &str) -> BusinessNiche {
        let t = text.to_lowercase();
        if t.contains("guincho")
            || t.contains("sinistro")
            || t.contains("seguradora")
            || t.contains("apólice") // i18n-exempt: Portuguese sample queries and tags are localized input data.
            || t.contains("franquia")
        {
            BusinessNiche::Insurance24h
        } else if t.contains("oficina")
            || (t.contains("revisão") && !t.contains("previsão")) // i18n-exempt: Portuguese sample queries and tags are localized input data.
            || t.contains("veículo") // i18n-exempt: Portuguese sample queries and tags are localized input data.
            || t.contains("concessionária") // i18n-exempt: Portuguese sample queries and tags are localized input data.
            || t.contains("recall")
        {
            BusinessNiche::Automotive
        } else if t.contains("cachorro")
            || t.contains("pet")
            || t.contains("veterinár") // i18n-exempt: Portuguese sample queries and tags are localized input data.
            || t.contains("vacina")
            || t.contains("banho e tosa")
        {
            BusinessNiche::PetVeterinary
        } else if t.contains("academia")
            || t.contains("musculação") // i18n-exempt: Portuguese sample queries and tags are localized input data.
            || t.contains("bioimpedância") // i18n-exempt: Portuguese sample queries and tags are localized input data.
            || (t.contains("treino") && !t.contains("treinamento"))
        {
            BusinessNiche::FitnessGym
        } else if t.contains("médic") // i18n-exempt: Portuguese sample queries and tags are localized input data.
            || t.contains("consulta")
            || t.contains("exame")
            || t.contains("receita médica") // i18n-exempt: Portuguese sample queries and tags are localized input data.
            || t.contains("clínica") // i18n-exempt: Portuguese sample queries and tags are localized input data.
        {
            BusinessNiche::Healthcare
        } else if t.contains("voo")
            || t.contains("hotel")
            || t.contains("passagem aérea") // i18n-exempt: Portuguese sample queries and tags are localized input data.
            || t.contains("hospedagem")
            || t.contains("check-in")
        {
            BusinessNiche::TravelHospitality
        } else if t.contains("almoço") // i18n-exempt: Portuguese sample queries and tags are localized input data.
            || t.contains("lanche")
            || t.contains("restaurante")
            || t.contains("refeição") // i18n-exempt: Portuguese sample queries and tags are localized input data.
            || t.contains("food")
        {
            BusinessNiche::FoodDelivery
        } else if t.contains("internet")
            || t.contains("fibra")
            || t.contains("sem sinal")
            || t.contains("roteador")
            || t.contains("provedor")
        {
            BusinessNiche::TelecomIsp
        } else if t.contains("aluguel")
            || t.contains("imóvel") // i18n-exempt: Portuguese sample queries and tags are localized input data.
            || t.contains("corretor")
            || t.contains("locação") // i18n-exempt: Portuguese sample queries and tags are localized input data.
            || t.contains("vistoria")
        {
            BusinessNiche::RealEstate
        } else if t.contains("solar")
            || t.contains("fotovoltaic")
            || t.contains("inversor")
            || t.contains("kwh")
        {
            BusinessNiche::SolarEnergy
        } else if t.contains("show")
            || t.contains("ingresso")
            || t.contains("festival")
            || t.contains("evento")
        {
            BusinessNiche::EventTicketing
        } else if t.contains("processo judicial")
            || t.contains("advogado")
            || t.contains("petição") // i18n-exempt: Portuguese sample queries and tags are localized input data.
            || t.contains("tribunal")
            || t.contains("jurídic") // i18n-exempt: Portuguese sample queries and tags are localized input data.
        {
            BusinessNiche::Legal
        } else if t.contains("holerite")
            || t.contains("espelho de ponto")
            || t.contains("departamento pessoal")
            || t.contains("férias") // i18n-exempt: Portuguese sample queries and tags are localized input data.
            || t.contains("recursos humanos") // i18n-exempt: Portuguese sample queries and tags are localized input data.
        {
            BusinessNiche::HumanResources
        } else if t.contains("corte e barba")
            || t.contains("estética") // i18n-exempt: Portuguese sample queries and tags are localized input data.
            || t.contains("barbearia")
            || t.contains("salão") // i18n-exempt: Portuguese sample queries and tags are localized input data.
            || t.contains("procedimento estético") // i18n-exempt: Portuguese sample queries and tags are localized input data.
        {
            BusinessNiche::BeautyWellness
        } else if t.contains("material de construção") // i18n-exempt: Portuguese sample queries and tags are localized input data.
            || t.contains("reforma")
            || (t.contains("obra") && !t.contains("cobrança")) // i18n-exempt: Portuguese sample queries and tags are localized input data.
        {
            BusinessNiche::Construction
        } else if t.contains("carga")
            || t.contains("transportadora")
            || t.contains("ct-e")
            || t.contains("romaneio")
            || t.contains("frete")
        {
            BusinessNiche::Logistics
        } else if t.contains("curso")
            || t.contains("certificado")
            || t.contains("aluno")
            || t.contains("faculdade")
            || t.contains("ead")
        {
            BusinessNiche::Edtech
        } else if t.contains("saas")
            || t.contains("software")
            || t.contains("api")
            || t.contains("webhook")
        {
            BusinessNiche::Saas
        } else if t.contains("pix")
            || t.contains("banco digital")
            || t.contains("cartão") // i18n-exempt: Portuguese sample queries and tags are localized input data.
            || t.contains("fatura")
            || (t.contains("cobrança") && !t.contains("obra")) // i18n-exempt: Portuguese sample queries and tags are localized input data.
        {
            BusinessNiche::Fintech
        } else {
            BusinessNiche::Ecommerce
        }
    }
}

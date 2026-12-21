---
name: alr-systemone
license: MIT
description: >
  Build intelligent software with ALR System 1 (Jev-style Typed Decision Engine):
  small AI intelligence units usable as programming primitives.
  Your System One models turn natural language and application state
  into typed judgments and calibrated probabilities (Choice, Noul, Score) that code
  consumes directly, with no autoregressive text generation and no JSON parsing.
  100% local CPU execution with sub-microsecond latency (~20 µs to 400 µs),
  zero cost ($0.00) and zero GPU or paid-key dependencies.
  Applications include routing, ranking, value extraction, citation verification,
  SQL injection defense, live sales copilots, QA automation and
  interactive real-time experiences.
---

# Build with ALR System 1 (TypeSafe Jev Engine)

**ALR System 1** turns AI intelligence units into programming primitives: fast, modular judgments you compose to build sophisticated software capabilities. Its **System One models** return focused decisions and calibrated numeric probabilities that code consumes directly, eliminating the latency, the hallucinations and the JSON-parsing fragility of conventional LLMs.

Code owns the workflow; the model provides **programmable common sense** exactly where traditional code needs semantic understanding.

ALR was built on the premise that:
> **"The LLM can teach the agent, but it does not need to permanently control the agent."**

While the original JEV requires paid cloud API calls or 2B/9B/27B models on heavy GPUs, ALR offers the same canonical protocol (`/v1/systemone`) running **100% locally on CPU**, in **sub-microseconds**, at **zero cost ($0.00)** and with **15 cognitive recipes** and **5 enterprise domain cases** already compiled into native Rust code.

---

## 1. The 3 Fundamental Decision Primitives

Pick the primitive that matches the meaning of the judgment you need:

| Need | Primitive | Distinction and Contract | Typical Example |
| :--- | :--- | :--- | :--- |
| **One option out of a defined set** | **`Choice`** | Selects exactly one candidate; its Softmax distribution compares the competing options and provides a `confidence` metric (concentration of the distribution). | Support ticket routing, tool choice (*function calling*), purchase-intent classification. |
| **Whether a specific condition is true** | **`Noul`** | Returns the direct boolean probability ($P(\text{yes})$ from $0.0$ to $1.0$). It has no separate confidence. It allows multiple simultaneous questions where several conditions can coexist. | Urgency check, fraud detection, emergency trigger in telemetry, prompt-injection detection. |
| **Degree or intensity on an ordered dimension** | **`Score`** | Continuous position computed as the weighted mean of the ordered-level probabilities ($\sum i \cdot P(\text{level}_i)$). Produces an expected value comparable across items. | Customer satisfaction level (0 to 3), churn risk, execution priority. |

---

## 2. Architecture Patterns and Use Cases (Cookbooks)

Do not limit yourself to plain classification. ALR System 1 lets you combine primitives into elegant patterns:

### A. Route and Fill
A single request selects the handler and fills its typed parameters. Speculative questions for the possible branches are asked in parallel in the same call; the code consumes only the answers of the selected branch.
- *Example*: Identifies whether the user wants to pay with PIX or card and already evaluates the desired installment plan.

### B. Select Instead of Generate
Instead of asking the AI to write or format values, locate potential candidates in the code or in the source text (amounts, phone numbers, dates, tracking codes), use a System 1 decision to choose the correct index, and let the code normalize deterministically.
- *Recipes*: `AmountExtractor`, `PhoneValidator`, `DateExtractionRecipe`.

### C. Reranking & Evidence
Retrieve $N$ candidates from relational or vector stores (SQLite, Qdrant) and score each one's relevance to the query with a `Score` or `Choice` question.
- *Recipes*: `RerankRecipe`, `SemanticSearchRecipe`, `RagFilterRecipe`.

### D. Reusable Data and Composite Scoring
Evaluate independent semantic dimensions once (`is_urgent`, `technical_relevance`, `severity`). The code applies weights, filters and dynamic thresholds without re-running inference when the weights change.

### E. Verification Gates and Escalation
Verify generated claims or critical fields against their evidence sources. If confidence is below the safety threshold (e.g. $< 0.75$), the flow automatically escalates to human approval or triggers the LLM Teacher.
- *Recipes*: `CitationChecker`, `SqlGuardrail`, `VerificationGateRecipe`.

### F. Real-Time Interactive Copilot
In live meetings (e.g. Google Meet), audio is transcribed and submitted to `/v1/systemone` on every utterance. The system evaluates in $\approx 400\text{ µs}$ whether an objection was raised, which objection it is and whether the utterance ended, showing the objection-handling card to the salesperson at the exact moment with no perceptible latency.


### G. Official Catalog of the 20 TypeSafe JEV Cookbooks + Smart Home Demo
ALR natively implements all **20 official TypeSafe JEV Cookbooks** plus the **Complete Smart Home Demonstration**, with exhaustive documentation and hands-on code examples in Python, TypeScript, cURL and Rust in the guide [`docs/cookbooks-reference.md`](../../../docs/cookbooks-reference.md):

| # | Official Cookbook | Primitive / Pattern | Use Case and Benefit | Full Reference |
|---|---|---|---|---|
| 01 | **Consistency Noul** | `Noul` + Self-Consistency | Temperature sampling with variance to detect uncertainty in financial transactions and critical risks. | [`docs/cookbooks-reference.md#01-consistency-noul`](../../../docs/cookbooks-reference.md#01-consistency-noul) |
| 02 | **Consistency Choice** | `Choice` + Moderation | Uncertainty gate with Softmax entropy measurement and automatic fallback to human moderation. | [`docs/cookbooks-reference.md#02-consistency-choice`](../../../docs/cookbooks-reference.md#02-consistency-choice) |
| 03 | **Parallel Questions** | Heterogeneous Batching | Evaluation of $N$ simultaneous questions (`choice`, `noul`, `score`) in a single HTTP request with 10x speedup. | [`docs/cookbooks-reference.md#03-parallel-questions`](../../../docs/cookbooks-reference.md#03-parallel-questions) |
| 04 | **Reranking** | `Score` + BM25 | Semantic reordering of candidates retrieved from Qdrant or SQLite with a factual adherence score. | [`docs/cookbooks-reference.md#04-reranking`](../../../docs/cookbooks-reference.md#04-reranking) |
| 05 | **Semantic Find** | `Choice` + `Noul` | Line-by-line scan of contracts and documents (`[L1]...[LN]`) with a factual-existence flag. | [`docs/cookbooks-reference.md#05-semantic-find`](../../../docs/cookbooks-reference.md#05-semantic-find) |
| 06 | **Autoformat** | Structural `Choice` | Reconstruction of document structure (Markdown `#`, `-`, ` ``` `) from raw unformatted text. | [`docs/cookbooks-reference.md#06-autoformat`](../../../docs/cookbooks-reference.md#06-autoformat) |
| 07 | **Function Calling** | `Choice` + `Noul` | Deterministic mapping of commands to tools with verification and reporting of missing arguments. | [`docs/cookbooks-reference.md#07-function-calling`](../../../docs/cookbooks-reference.md#07-function-calling) |
| 08 | **Skill Suggestion** | Turn-by-Turn `Choice` | Recommendation of the best procedural skill from the agent catalog on every dialogue turn. | [`docs/cookbooks-reference.md#08-skill-suggestion`](../../../docs/cookbooks-reference.md#08-skill-suggestion) |
| 09 | **Entity Alignment** | `Score` + `Noul` | Semantic alignment between heterogeneous database schemas for automated migrations. | [`docs/cookbooks-reference.md#09-entity-alignment`](../../../docs/cookbooks-reference.md#09-entity-alignment) |
| 10 | **Classifying RAG Passages** | `Noul` + `Score` | Relevance filtering and classification of RAG passages before feeding the model, removing noise and contradictions. | [`docs/cookbooks-reference.md#10-classifying-rag-passages`](../../../docs/cookbooks-reference.md#10-classifying-rag-passages) |
| 11 | **Citation Check** | Fidelity `Noul` | Formal verification of RAG citations against the original document for rigorous hallucination detection. | [`docs/cookbooks-reference.md#11-citation-check`](../../../docs/cookbooks-reference.md#11-citation-check) |
| 12 | **LLM Guardrails** | Multi-Threat `Noul` | Lexical and probability safety barriers against prompt injection, rule bypass and leakage. | [`docs/cookbooks-reference.md#12-llm-guardrails`](../../../docs/cookbooks-reference.md#12-llm-guardrails) |
| 13 | **SDE Cascade** | Two-Stage Cascade | Structured data extraction in cascade (Scope Classification $\to$ Field Filling). | [`docs/cookbooks-reference.md#13-sde-cascade`](../../../docs/cookbooks-reference.md#13-sde-cascade) |
| 14 | **Date Extraction** | `Choice` + Normalization | Extraction and normalization of absolute and relative dates ("tomorrow", "in 3 days") to ISO 8601. | [`docs/cookbooks-reference.md#14-date-extraction`](../../../docs/cookbooks-reference.md#14-date-extraction) |
| 15 | **Pre-parsed Value Extraction** | Span Selection | Extraction of pre-parsed values (e-mail, E.164 phone numbers, BRL/USD/EUR monetary amounts). | [`docs/cookbooks-reference.md#15-pre-parsed-value-extraction`](../../../docs/cookbooks-reference.md#15-pre-parsed-value-extraction) |
| 16 | **Hierarchical Classification** | Tree Beam Search | Hierarchical taxonomic classification in a tree (Root Category $\to$ Subcategory $\to$ Specialty). | [`docs/cookbooks-reference.md#16-hierarchical-classification`](../../../docs/cookbooks-reference.md#16-hierarchical-classification) |
| 17 | **Autoresearch Feature Discovery** | Composite `Score` | Automatic feature discovery with weighted composite scoring in the client code. | [`docs/cookbooks-reference.md#17-autoresearch-feature-discovery`](../../../docs/cookbooks-reference.md#17-autoresearch-feature-discovery) |
| 18 | **Classification Using Confidence** | Confidence Gate | Decision gate that retreats to a broader, safer abstraction when confidence is below the threshold. | [`docs/cookbooks-reference.md#18-classification-using-confidence`](../../../docs/cookbooks-reference.md#18-classification-using-confidence) |
| 19 | **Speculative Fan-out** | Speculative Questions | Firing speculative questions for multiple future branches simultaneously in the same call. | [`docs/cookbooks-reference.md#19-speculative-fan-out`](../../../docs/cookbooks-reference.md#19-speculative-fan-out) |
| 20 | **Intent Routing** | Multi-Branch Router | Intent routing with mutually exclusive criteria and a guaranteed safe fallback. | [`docs/cookbooks-reference.md#20-intent-routing`](../../../docs/cookbooks-reference.md#20-intent-routing) |
| 21 | **Smart Home Demo** | Integrated Architecture | Real-time home assistant with lighting, climate, TV and speculative fan-out control in $< 50\text{ µs}$. | [`docs/cookbooks-reference.md#21-smart-home-assistant-demo`](../../../docs/cookbooks-reference.md#21-smart-home-assistant-demo) |
---

## 3. The 15 Native Specialized Decision Recipes

ALR ships 15 cognitive recipes compiled in Rust (`crates/alr-agent/src/recipes.rs`):

1. **`AmountExtractor`**: Extraction and normalization of monetary amounts (BRL, USD, EUR), range detection and float conversion without brittle regexes.
2. **`PhoneValidator`**: Phone validation with E.164 normalization, area-code (DDD) detection, the leading 9 digit, and mobile vs. landline identification.
3. **`EntityAligner`**: Semantic alignment between heterogeneous database schemas for automated migration.
4. **`CitationChecker`**: Formal verification of RAG citations against reference documents and semantic-fidelity scoring (*hallucination detector*).
5. **`SqlGuardrail`**: Lexical and AST auditing of SQL queries (SQL-injection blocking, bulk deletion without WHERE, and dangerous commands).
6. **`RerankRecipe`**: Ranking of retrieved passages combining lexical and semantic scores.
7. **`SemanticSearchRecipe`**: Identification of the best answer among candidate passages with a `has_answer` boolean flag.
8. **`RagFilterRecipe`**: Document relevance filtering before injection into the agent context.
9. **`DateExtractionRecipe`**: Extraction of absolute and relative dates ("yesterday", "in 3 days") converted to ISO 8601.
10. **`FunctionCallingDecisionRecipe`**: Deterministic choice of the best tool to invoke and validation of required arguments.
11. **`SkillSuggestionRecipe`**: Recommendation of the best skill in the repository for the user's goal.
12. **`VerificationGateRecipe`**: Auditing of generated proposals and plans before physical execution.
13. **`FeatureExtractionRecipe`**: Extraction of analytical attributes (urgency, sentiment, technical complexity).
14. **`HierarchicalClassificationRecipe`**: Taxonomic classification in a hierarchical tree (Category $\to$ Subcategory $\to$ Specialty).
15. **`StructureRecoveryRecipe`**: Reconstruction of document structure from raw unformatted text.

---

## 4. The 5 Enterprise Domain Cases

In `crates/alr-agent/src/domain_cases.rs`, ALR ships the 5 canonical mission-critical cases:
1. **`CustomerWorkflowCase`**: Support form validation (refund, replacement, address change).
2. **`DroneTelemetryRiskCase`**: Risk assessment on drone flights with continuous telemetry and RTL (*Return to Launch*) or emergency-brake triggering.
3. **`DoomDecisionCase`**: Action selection in high-cadence environments and real-time action games.
4. **`SilentApiFailureDetector`**: Detection of silent failures in external APIs (empty payloads that still return HTTP 200).
5. **`MediaSegmentClassifier`**: Classification of podcast and video segments (`sponsor`, `intro`, `content`).

---

## 5. `/v1/systemone` API Specification

The official endpoint is served at `POST http://localhost:3000/v1/systemone` (or `/api/v1/systemone`):

### Request Format (JSON)
<!-- i18n-exempt:start: pt-BR request fixture -->
```json
{
  "state": "O cliente disse: Achei a proposta ótima, mas cinco mil reais está muito caro pro meu orçamento agora.",
  "questions": {
    "tem_objecao": {
      "type": "noul",
      "instructions": "O cliente está levantando alguma objeção, hesitação ou resistência à compra?"
    },
    "tipo_objecao": {
      "type": "choice",
      "instructions": "Qual é a categoria principal da objeção levantada?",
      "criteria": {
        "preco_caro": "Diz que o valor é alto, orçamento apertado, sem dinheiro ou caro",
        "fora_de_hora": "Diz que agora não é o momento, está em reforma ou sem tempo",
        "consultar_socio": "Diz que precisa falar com o sócio, sócia, conselho ou esposa",
        "duvida_nicho": "Dúvida se funciona para o nicho ou modelo de negócio dele",
        "medo_ia": "Insegurança quanto a alucinações, erros ou confiabilidade da IA",
        "nenhuma": "Não há nenhuma objeção ou a frase é de fechamento positivo"
      }
    },
    "grau_interesse": {
      "type": "score",
      "instructions": "Qual é o nível de interesse demonstrado pelo cliente?",
      "criteria": [
        "Desinteressado ou hostil",
        "Neutro ou indeciso",
        "Interessado mas com ressalvas",
        "Muito interessado e pronto para fechar"
      ]
    }
  },
  "temperature": 1.0
}
```

<!-- i18n-exempt:end -->

### Response Format (JSON)
<!-- i18n-exempt:start: pt-BR response fixture -->
```json
{
  "answers": {
    "tem_objecao": {
      "type": "noul",
      "noul": 0.98,
      "bool": 0.98,
      "probabilities": { "yes": 0.98, "no": 0.02 },
      "confidence": 0.96
    },
    "tipo_objecao": {
      "type": "choice",
      "choice": "preco_caro",
      "probabilities": {
        "preco_caro": 0.94,
        "fora_de_hora": 0.02,
        "consultar_socio": 0.01,
        "duvida_nicho": 0.01,
        "medo_ia": 0.01,
        "nenhuma": 0.01
      },
      "confidence": 0.94
    },
    "grau_interesse": {
      "type": "score",
      "score": 2.15,
      "probabilities": {
        "0": 0.02,
        "1": 0.11,
        "2": 0.67,
        "3": 0.20
      },
      "confidence": 0.67,
      "legend": {
        "0": "Desinteressado ou hostil",
        "1": "Neutro ou indeciso",
        "2": "Interessado mas com ressalvas",
        "3": "Muito interessado e pronto para fechar"
      }
    }
  },
  "latency_micros": 412,
  "model": "alr-systemone-native-v1"
}
```
<!-- i18n-exempt:end -->

---

## 6. How to Start and Use It in Your Project

### 1. Start the ALR Engine
```bash
cargo run -p alr-cli -- playground --port 3000
```

### 2. Send a Request via cURL
<!-- i18n-exempt:start: pt-BR request fixture -->
```bash
curl -X POST http://localhost:3000/v1/systemone \
  -H "Content-Type: application/json" \
  -d '{
    "state": "Cliente: Gostei, mas preciso falar com o meu sócio antes de assinar.",
    "questions": {
      "objecao": {
        "type": "choice",
        "instructions": "Classifique a objeção",
        "criteria": {
          "socio": "Precisa alinhar com sócio ou diretoria",
          "preco": "Preço alto",
          "nenhuma": "Sem objeção"
        }
      }
    }
  }'
```
<!-- i18n-exempt:end -->

### 3. Python Integration (Compatible with `requests` or the JEV SDK)
<!-- i18n-exempt:start: pt-BR request fixture -->
```python
import requests

payload = {
    "state": "Ticket de Suporte: Meu PIX de R$ 1.500 foi debitado mas o saldo não entrou!",
    "questions": {
        "time": {
            "type": "choice",
            "instructions": "Para qual time encaminhar o ticket?",
            "criteria": {
                "financeiro": "Problemas de pagamento, PIX, estorno ou cobrança",
                "suporte_tecnico": "Erros no aplicativo, bugs ou travamentos",
                "comercial": "Dúvidas de contratação e novos planos"
            }
        },
        "urgente": {
            "type": "noul",
            "instructions": "O cliente demonstra urgência crítica ou risco de Procon?"
        }
    }
}

resp = requests.post("http://localhost:3000/v1/systemone", json=payload).json()
print("Queue:", resp["answers"]["time"]["choice"])
print("Urgency probability:", resp["answers"]["urgente"]["noul"])
print(f"Latency: {resp['latency_micros']} µs (Cost: $0.00)")
```
<!-- i18n-exempt:end -->

### 4. Node.js / TypeScript Integration
<!-- i18n-exempt:start: pt-BR request fixture -->
```typescript
const response = await fetch("http://localhost:3000/v1/systemone", {
  method: "POST",
  headers: { "Content-Type": "application/json" },
  body: JSON.stringify({
    state: "Mensagem do lead no WhatsApp: Qual o valor do plano anual?",
    questions: {
      intencao: {
        type: "choice",
        instructions: "Intenção do lead",
        criteria: {
          perguntar_preco: "Quer saber tabela de preços ou condições de pagamento",
          agendar_reuniao: "Quer marcar call ou demonstração",
          suporte: "Já é cliente e precisa de ajuda"
        }
      }
    }
  })
});

const data = await response.json();
console.log(data.answers.intencao.choice); // "perguntar_preco"
console.log(`Decision made in ${data.latency_micros} µs`);
```
<!-- i18n-exempt:end -->

---

## 7. Best Practices and Design Guidelines

1. **Ask independent questions about the same state together**: ALR processes every question in the `questions` dictionary in one sub-millisecond call.
2. **Define explicit, contrasting criteria**: When there is doubt or ambiguity, provide descriptions that separate edge cases and always include a fallback option when nothing applies.
3. **Use `Noul` for yes/no decisions**: Faster and no need to define redundant keys.
4. **Use `Score` for ranking and priority**: Avoids ties and provides a continuous value that reflects the probability mass at each level.
5. **Lean on the learning memory**: When a decision needs a new rule, use the ALR cognitive cycle to teach the LLM once and crystallize the result in the `LearningLedger`.

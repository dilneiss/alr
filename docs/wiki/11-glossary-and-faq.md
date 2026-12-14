# Glossary and FAQ

## Glossary

| Term | Meaning in this project |
| --- | --- |
| **ALR** | Autonomous Learning Runtime |
| **Choice** | Typed decision over a named set of alternatives |
| **Noul** | Binary proposition primitive; some interfaces preserve UNKNOWN or conflict states |
| **Score** | Typed rating over an ordered scale |
| **Teacher** | Optional LLM interface used for teaching or unfamiliar cases |
| **Skill** | Reusable procedure or learned behavior subject to validation/governance |
| **Holdout** | Evaluation partition kept separate from training and calibration |
| **Abstention** | Returning no definitive answer when evidence or confidence is insufficient |
| **MCP** | Model Context Protocol interface; see the repository's MCP guides |
| **WAL** | SQLite write-ahead logging mode |
| **OOD** | Out of distribution: an input unlike the evaluated/training examples |

## Frequently asked questions

### Does ALR guarantee 100% accuracy?

No. Accuracy depends on the task, evidence, dataset, policy, and evaluation. The repository's recorded V9.9.3 snapshot is explicitly not promoted and contains failed and unmeasured gates. Review [Evaluation and limits](09-evaluation-and-limits.md) before making deployment claims.

### Is JEV wire compatibility proof of equal accuracy?

No. A compatible request/response shape helps integration. It says nothing by itself about whether two systems make the same or equally correct decisions.

### Does a confidence score mean the answer is correct?

No. Confidence is a model or policy output. Measure calibration and selective accuracy on representative, held-out examples before using a threshold operationally.

### Does a positive answer authorize a tool action?

No. The application must enforce permissions and risk controls separately. Evidence-grounded decisions keep action authorization false in the documented decision contract.

### Do I need an LLM or GPU?

The minimal CLI path is documented with `--no-default-features` and is designed to run without ONNX. An LLM teacher or optional semantic model is only needed for workflows that explicitly configure those components.

### Are all Playground panels connected to live external services?

No. The Playground documentation identifies simulated DOM and dry-run examples, with separate requirements for geocoding, microphone use, and standalone deployments. Inspect the exact demo before assuming it mutates real systems.

### Where are the exact schemas?

Use the canonical [OpenAPI file](../decisions/openapi.yaml), [decision API reference](../decisions/api-reference.md), and [SystemOne API reference](../api-reference.md). This wiki overview intentionally does not duplicate every field.

### How do I report a wrong decision?

Open an issue with a minimal sanitized request, the expected answer, actual output, relevant runtime version, and evaluation context. Remove personal data, customer records, tokens, and private infrastructure details first.

## Related documents

- [Project overview](01-project-overview.md)
- [Security and safety](08-security-and-safety.md)
- [Evaluation and limits](09-evaluation-and-limits.md)
- [Support and issue tracker](https://github.com/dilneiss/alr/issues)

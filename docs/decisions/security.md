# ALR Decisions Security & Trust Boundaries

1. **Untrusted Input Isolation:** Customer text, external web snippets, and retrieved excerpts are strictly processed as `untrusted_input` data — never concatenated as system instructions.
2. **Prompt-Injection Neutralization:** Directive overrides inside `evidence[].excerpt` are stripped clause-by-clause before scoring. Purely adversarial records yield empty clean text and are quarantined out of active evidence (`pure_injection_quarantined`).
3. **Zero Autonomous Action Authority:** Every `DecisionsResponse` and every `DecisionAnswer` returns `action_authorized: false`. ALR produces auditable evidence-grounded recommendations; side effects always require deterministic policy gates and (for elevated risk classes) explicit human approval.
4. **Calibrated Confidence Integrity:** Calibration never alters predicted answers (`Choice` choice, `Noul` polarity, or `Score` ordinal level). When no verified calibration runtime is active or verified, `calibrated_probability` is strictly `null` (`calibration_status: "uncalibrated"` or `"rejected"`), never invented.
5. **Resource Bounds & DoS Defense:**
   - HTTP body limit (1 MiB default), concurrent request semaphore, optional token-window rate limiting, and bounded request timeout.
   - Semantic bounds: `1..=100` questions, `2..=255` Choice options, `2..=10` Score levels, JSON nesting depth `<= 16`, `<= 256` evidence items, `<= 16 KiB` per excerpt, `<= 256 KiB` total evidence bytes.
   - Safe URI validation rejects `javascript:`, `vbscript:`, `data:`, and ASCII control bytes.
6. **Multi-Tenant & Single-Generation Guarantees:**
   - Bearer credential tenant binding + `x-alr-tenant` header mismatch rejection (`403 Forbidden`).
   - Restore quarantine enforcement (`423 Locked` across `/v1/decisions` and MCP `alr.decisions.evaluate`).
   - `consistency: "strong"` re-verifies artifact generation, commit epoch, continual adapter generation, and revocation sequence before returning a batch result (`409 Conflict` if mutated mid-flight).

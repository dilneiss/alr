# Procedural Skills for the Browser (alr-agent & alr-browser)

## 1. Structure of a BrowserSkill

Rather than merely storing imperative scripts, a `BrowserSkill` defines a declarative plan containing preconditions, resilient action steps and self-verification rules:

<!-- i18n-exempt:start — Portuguese UI labels and message fixture -->
```json
{
  "task_name": "reply_ticket",
  "version": 1,
  "preconditions": [
    "browser_ready",
    "ticket_open"
  ],
  "steps": [
    {
      "description": "Click the reply box",
      "action_kind": "click",
      "target_role": "textbox",
      "target_name": "Resposta",
      "target_css": "#reply-message"
    },
    {
      "description": "Type the formal message",
      "action_kind": "type",
      "input_value": "Seu reembolso foi processado com sucesso."
    },
    {
      "description": "Submit the form",
      "action_kind": "click",
      "target_role": "button",
      "target_name": "Enviar resposta",
      "target_css": "#btn-send-reply"
    }
  ],
  "verification_rule": "reply_sent",
  "confidence": 0.95,
  "status": "Active"
}
```
<!-- i18n-exempt:end -->

---

## 2. Self-Verification

The success of a browser task is never inferred from the mere return of the click. Every skill explicitly validates the resulting DOM:
* `login_success`: Checks whether the URL contains `/dashboard` or whether the localized `Painel` element is visible. <!-- i18n-exempt: Portuguese UI label used as fixture data -->
* `reply_sent`: Checks for the presence of a success toast notification or the inclusion of the new message bubble in the ticket's reply list.
* `ticket_opened`: Checks whether the URL changed to `/tickets/:id` and whether the header shows the matching ID.

If the final state does not satisfy the verification rule, execution fails formally and triggers the re-evaluation routine.

---

## 3. Dynamic Layout Adaptation (V1 $\to$ V2)

When a web application undergoes a visual or technical change (as in the transition from WebApp V1 to V2):
1. **Version 1 Failure**: `BrowserSkill:v1` tries the old selectors and detects that the action did not produce the expected state change.
2. **Drift Detection**: The agent identifies the discrepancy in the DOM.
3. **Automated Repair (`repair_skill_for_v2`)**: The skill updates the accessible identifiers (from `btn-send-reply` to `btn-submit-response`) and bumps the version to `v2`.
4. **Promotion and Re-execution**: The new version is activated and runs with **zero LLM calls**.
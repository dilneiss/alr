# Autonomous Customer Support (Phase 2)

## 1. Overview

The Customer Support module demonstrates ALR's ability to generalize to real corporate environments by resolving tickets through **operational procedures and external tool calls**, progressively reducing dependence on LLMs.

## 2. Domain Models

* `Customer`: customer with identifier, tenant, plan and account status.
* `Order`: order with amount, currency, items and status (`Completed`, `Processing`, `Cancelled`, `Refunded`).
* `Payment`: financial transaction with a gateway identifier and status (`Approved`, `Pending`, `RefundPending`, `ChargedTwice`).
* `Ticket`: support request with message history, internal notes and priority.

## 3. Support Tool Catalog

### Read Tools (Read-Only — Low Risk)
1. `get_customer`: looks up the customer record by ID or email.
2. `get_order`: queries order and item data.
3. `get_payment`: inspects the transaction state in the payment gateway.
4. `search_knowledge`: vector semantic search over policies and FAQs in Qdrant.
5. `search_similar_tickets`: retrieves solutions from similar past cases.
6. `get_refund_policy`: returns terms, deadlines and refund policies.

### Write Tools (Medium Risk)
7. `send_ticket_reply`: sends the final answer to the customer and closes the ticket.
8. `add_ticket_note`: records internal audit notes for the human team.
9. `escalate_ticket`: transfers the ticket to level-2 human operators with a formal justification.

## 4. Intent Classification

* `RefundPending`: cancelled orders awaiting a refund.
* `DuplicateCharge`: duplicate charge on the credit card.
* `PaymentFailed`: transaction declined by the acquirer.
* `OrderCancelled`: voluntary order cancellation.
* `OrderNotReceived`: logistics delivery delay.
* `InvoiceQuestion`: request for a duplicate invoice.
* `SubscriptionQuestion`: questions about plans and recurrence.
* `PasswordReset`: access credential recovery and reset.
* `TechnicalIssue`: technical failures, bugs or anomalous messages.
* `Unknown`: new cases without a previous pattern.

## 5. Resolution Strategy

1. **Active Skill**: runs a locally memorized tool plan.
2. **Verified Procedure**: runs a procedure validated through prior simulation.
3. **Retrieval + Rule**: applies a policy extracted from the Qdrant base.
4. **LLM Oracle Fallback**: synthesizes a new procedure proposal for unseen cases.
5. **Human Escalation**: triggered on tool failure, critical risk or contradictory data.

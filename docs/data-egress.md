# Data Egress Policy and PII Protection

## 1. Data Sensitivity Classification

Data processed by ALR is labeled across 4 levels:
* `Public`: Public documents, FAQs, terms of service. Unrestricted export.
* `Internal`: Internal error codes, aggregate metrics. Export allowed to authorized tools.
* `Confidential`: Customer registration data. Export forbidden without a secure channel.
* `Sensitive`: Passwords, payment tokens, bank details. **Permanently forbidden from export**.

## 2. Blocking Unauthorized Hosts (`AllowedHostPolicy`)

The runtime prevents data exfiltration by restricting outbound connections strictly to the domains registered in the allowlist (`ALLOWED_HOSTS`).
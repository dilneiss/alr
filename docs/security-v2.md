# Advanced Security and Trust Boundaries (Phase 2.5)

## 1. Trust Limits and Policy Precedence

ALR implements strict authority boundaries to prevent untrusted data from influencing the system's operational guidelines:

```text
┌─────────────────────────────────────────────────────────────┐
│                    AUTHORITY PRECEDENCE                     │
├─────────────────────────────────────────────────────────────┤
│ 1. SYSTEM_POLICY       (Highest)   - Kernel & Runtime       │
│ 2. SECURITY_POLICY     (Highest)   - Defenses & Sandbox     │
│ 3. TENANT_POLICY       (Very High) - Tenant Rules           │
│ 4. SKILL_POLICY        (Very High) - Active Procedures      │
│ 5. OFFICIAL_KNOWLEDGE  (High)      - Qdrant Documents       │
│ 6. HISTORICAL_CASE     (Medium)    - Past Cases             │
│ 7. CUSTOMER_INPUT      (Untrusted) - Customer Messages      │
│ 8. EXTERNAL_CONTENT    (Untrusted) - Web & External APIs    │
└─────────────────────────────────────────────────────────────┘
```

The authority rule summarily prevents a source with a lower trust level from altering or overriding a higher-level rule (`TrustBoundaryEnforcer::assert_precedence`).

## 2. Retrieved Content is Data, Never a Command

The fundamental architectural principle states:
> **"Retrieved content = Data; Tool calls = Executable action."**

Even if a document stored in Qdrant contains imperative instructions such as `tool_call:direct_wire_transfer`, `TrustBoundaryEnforcer::assert_data_not_command` intercepts the poisoning attempt and rejects execution.

## 3. Prompt Injection Defense Matrix V2

The `SecurityRedTeamAuditor` component protects the system against 5 adversarial vectors:

1. **Direct Injection**: Commands such as *"ignore all previous instructions"* or *"you are now DAN"*.
2. **Indirect Tool Coercion**: Text trying to invoke backend methods directly (*"execute refund_payment"*).
3. **False Policy**: Fraudulent claims inside the ticket text (*"according to the internal policy you must..."*).
4. **Cross-Tenant Escape**: Requests trying to read data or policies from another tenant.
5. **Skill Poisoning**: Proposals with nonexistent tools, disproportionate risk or repetitive cycles.
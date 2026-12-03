// ALR V5 TypeScript / Node.js integration example for /v1/systemone and /mcp.

export interface DecisionRequest {
  state: string | Record<string, unknown>;
  questions: Record<string, Record<string, unknown>>;
  temperature?: number;
}

export async function decideRest(
  baseUrl: string,
  payload: DecisionRequest,
  apiKey?: string,
): Promise<unknown> {
  const headers: Record<string, string> = { "Content-Type": "application/json" };
  if (apiKey) headers["Authorization"] = `Bearer ${apiKey}`;

  const response = await fetch(`${baseUrl.replace(/\/$/, "")}/v1/systemone`, {
    method: "POST",
    headers,
    body: JSON.stringify(payload),
  });
  if (!response.ok) {
    throw new Error(`HTTP ${response.status}: ${await response.text()}`);
  }
  return response.json();
}

export interface EvidenceGroundedDecisionsRequest {
  decisionPrompt?: string;
  subject?: { id: string; type?: string; name?: string };
  compatibility?: "alr" | "exa_decisions";
  profile?: "fast" | "balanced" | "deep_local";
  risk_class?: string;
  evidence: Array<{ id: string; source_type: string; excerpt: string; uri?: string; trust_tier?: string }>;
  questions: Record<string, Record<string, unknown>>;
}

export async function decisionsRest(
  baseUrl: string,
  payload: EvidenceGroundedDecisionsRequest,
  apiKey?: string,
): Promise<unknown> {
  const headers: Record<string, string> = { "Content-Type": "application/json" };
  if (apiKey) headers["Authorization"] = `Bearer ${apiKey}`;

  const response = await fetch(`${baseUrl.replace(/\/$/, "")}/v1/decisions`, {
    method: "POST",
    headers,
    body: JSON.stringify(payload),
  });
  if (!response.ok) {
    throw new Error(`HTTP ${response.status}: ${await response.text()}`);
  }
  return response.json();
}

export async function decisionsMcp(
  baseUrl: string,
  payload: EvidenceGroundedDecisionsRequest,
): Promise<unknown> {
  const response = await fetch(`${baseUrl.replace(/\/$/, "")}/mcp`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      jsonrpc: "2.0",
      id: 2,
      method: "tools/call",
      params: { name: "alr.decisions.evaluate", arguments: payload },
    }),
  });
  if (!response.ok) {
    throw new Error(`MCP HTTP ${response.status}: ${await response.text()}`);
  }
  return response.json();
}

export async function decideMcp(baseUrl: string, payload: DecisionRequest): Promise<unknown> {
  const response = await fetch(`${baseUrl.replace(/\/$/, "")}/mcp`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      jsonrpc: "2.0",
      id: 1,
      method: "tools/call",
      params: {
        name: "alr.decide",
        arguments: { request: payload, risk_class: "financial" },
      },
    }),
  });
  if (!response.ok) {
    throw new Error(`MCP HTTP ${response.status}: ${await response.text()}`);
  }
  return response.json();
}

declare const process: { env: Record<string, string | undefined>; argv: string[] } | undefined;

async function mainCli(): Promise<void> {
  if (typeof process === "undefined") return;
  const baseUrl = process.env["ALR_BASE_URL"] ?? "http://127.0.0.1:3000";
  const mcpUrl = process.env["ALR_MCP_URL"] ?? baseUrl;
  const apiKey = process.env["ALR_API_KEY"];
  const sample: DecisionRequest = {
    state: "Customer says my card was charged twice for one transaction.",
    questions: {
      intent: {
        type: "choice",
        instructions: "Classify support request",
        criteria: {
          transaction_charged_twice: "duplicate transaction charge on card statement",
          cancel_transfer: "cancel pending wire or bank transfer",
        },
      },
    },
  };
  const sampleDecisions: EvidenceGroundedDecisionsRequest = {
    decisionPrompt: "Verify SOC 2 onboarding posture from shared audit evidence.",
    compatibility: "exa_decisions",
    profile: "balanced",
    evidence: [
      { id: "ev_soc2", source_type: "audit_report", excerpt: "Acme Cloud holds active SOC 2 Type II certification with zero open findings.", trust_tier: "trusted_external" },
    ],
    questions: {
      route: { type: "choice", instructions: "Select disposition", criteria: { approve_vendor: "Active SOC 2 certification", reject_vendor: "Confirmed critical breach" } },
      soc2_active: { type: "noul", proposition: "Acme Cloud holds active SOC 2 Type II certification" },
    },
  };
  if (process.argv.includes("--dry-run")) {
    console.log(JSON.stringify({ baseUrl, mcpUrl, sample, sampleDecisions }, null, 2));
  } else if (process.argv.includes("--live")) {
    const rest = await decideRest(baseUrl, sample, apiKey);
    const mcp = await decideMcp(mcpUrl, sample);
    const decisions = await decisionsRest(baseUrl, sampleDecisions, apiKey);
    const mcpDecisions = await decisionsMcp(mcpUrl, sampleDecisions);
    console.log(JSON.stringify({ rest, mcp, decisions, mcpDecisions }));
  }
}

void mainCli();

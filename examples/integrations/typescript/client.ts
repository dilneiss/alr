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

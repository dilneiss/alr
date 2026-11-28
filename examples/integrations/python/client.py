"""ALR V5 Python integration example for /v1/systemone and /mcp."""

import os
import sys
from typing import Any, Dict

try:
    import requests
except ImportError:  # Fallback to stdlib urllib if requests is unavailable
    requests = None
    import json
    import urllib.request


def decide_rest(base_url: str, payload: Dict[str, Any], api_key: str = "") -> Dict[str, Any]:
    url = f"{base_url.rstrip('/')}/v1/systemone"
    headers = {"Content-Type": "application/json"}
    if api_key:
        headers["Authorization"] = f"Bearer {api_key}"
    if requests is not None:
        resp = requests.post(url, json=payload, headers=headers, timeout=10)
        resp.raise_for_status()
        return resp.json()
    req = urllib.request.Request(
        url, data=json.dumps(payload).encode("utf-8"), headers=headers, method="POST"
    )
    with urllib.request.urlopen(req, timeout=10) as res:
        return json.loads(res.read().decode("utf-8"))


def decide_mcp(base_url: str, payload: Dict[str, Any]) -> Dict[str, Any]:
    import json as _json

    rpc_req = {
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "alr.decide",
            "arguments": {"request": payload, "risk_class": "financial"},
        },
    }
    url = f"{base_url.rstrip('/')}/mcp"
    if requests is not None:
        resp = requests.post(url, json=rpc_req, timeout=10)
        resp.raise_for_status()
        return resp.json()
    import urllib.request

    req = urllib.request.Request(
        url,
        data=_json.dumps(rpc_req).encode("utf-8"),
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=10) as res:
        return _json.loads(res.read().decode("utf-8"))


if __name__ == "__main__":
    sample = {
        "state": "Customer reports card payment was charged twice on the same invoice.",
        "questions": {
            "intent": {
                "type": "choice",
                "instructions": "Classify the banking support ticket intent",
                "criteria": {
                    "transaction_charged_twice": "duplicate charge for same transaction",
                    "cancel_transfer": "cancel pending wire or bank transfer",
                    "card_arrival": "physical card delivery delay",
                },
            },
            "escalate_review": {
                "type": "noul",
                "instructions": "Does the ticket describe a billing anomaly?",
                "proposition": "Customer reports duplicate transaction charge",
            },
        },
    }
    base = os.environ.get("ALR_BASE_URL", "http://127.0.0.1:3000")
    mcp_base = os.environ.get("ALR_MCP_URL", base)
    key = os.environ.get("ALR_API_KEY", "")
    if "--dry-run" in sys.argv:
        import json

        print(json.dumps({"endpoint": f"{base}/v1/systemone", "payload": sample}, indent=2))
    elif "--live-both" in sys.argv:
        import json

        print(json.dumps({"rest": decide_rest(base, sample, key), "mcp": decide_mcp(mcp_base, sample)}))
    else:
        print(decide_rest(base, sample, key))

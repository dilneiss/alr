"""Run against a disposable ALR Playground. Usage: python scripts/check_playground_local.py path/to/alr"""
import json
import os
from pathlib import Path
import secrets
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.request import Request, build_opener, ProxyHandler

ROOT = Path(__file__).resolve().parents[1]
calls = []
checked = set()
errors = []


class Trap(BaseHTTPRequestHandler):
    def do_POST(self):
        calls.append(self.path)
        self.send_error(503)


def run(url, token):
    http = build_opener(ProxyHandler({}))

    def request(path, body=None):
        route = path if path.startswith("/") else "/api/v1/" + path
        data = None if body is None else json.dumps(body).encode()
        req = Request(url + route, data, {
            "Content-Type": "application/json", "Authorization": "Bearer " + token
        })
        try:
            with http.open(req, timeout=60) as res:
                raw = res.read()
                assert raw, "empty response"
                result = json.loads(raw) if "json" in res.headers.get_content_type() else raw
                if isinstance(result, dict):
                    assert not result.get("error"), str(result["error"])[:140]
                    assert result.get("success") is not False, str(result)[:140]
                checked.add(route)
                return result
        except Exception as exc:
            errors.append((path, str(exc)))
            return {}

    for route in ["/", "/login", "/kit", "/health", "/api/docs", "/static/alr-i18n.js",
                  "/static/alr-i18n-en.json", "ecommerce/taxonomy", "ecommerce/learned-skills",
                  "leads/current", "db/stores", "learning/skills", "learning-lab/status", "tasks/background-list"]:
        request(route)
    presets = request("/api/presets")
    assert presets
    for preset in presets:
        answer = request("decisions", preset["request"])
        if not (answer.get("provider", "").startswith("ALR") and
                set(answer.get("answers", {})) == set(preset["request"]["questions"])):
            errors.append((preset["id"], "provider or answer keys"))
    for alias in ["/api/decision", "/v1/chat/completions"]:
        assert request(alias, presets[0]["request"])["provider"].startswith("ALR")
    print("Presets", len(presets), "teacher requests", len(calls))
    assert not calls
    catalog = request("kit/catalog")
    print("Catalog", catalog.get("total"))
    assert catalog.get("total") == 100
    kit = request("kit/test-all", {})
    print("Kit", {k: kit.get(k) for k in ("executados", "falhas", "perguntas")})
    assert kit.get("executados") == 83 and kit.get("falhas") == 0
    app_detail = request("kit/app/caixa-ferramenta")
    assert app_detail.get("id") == "caixa-ferramenta" and app_detail.get("casos")
    app_run = request("kit/run", {"id": "caixa-ferramenta", "case_index": 0})
    print("Kit run", {k: app_run.get(k) for k in ("app_id", "perguntas", "rotuladas", "corretas", "erro")})
    assert app_run.get("app_id") == "caixa-ferramenta"
    assert app_run.get("perguntas", 0) > 0 and app_run.get("rotuladas", 0) > 0
    assert app_run.get("erro") is None
    for task, selector in [("login", "#dashboard-header"), ("ticket_reply", "#ticket-resolved-badge"),
                           ("price_compare", "#competitor-price-matrix")]:
        res = request("browser/simulate", {"task": task})
        if not res.get("simulated") or selector not in json.dumps(res):
            errors.append((task, str(res)[:130]))
    for recipe in ("amount phone entity-align citation-check sql-guard rerank semantic-search rag-filter "
                   "date-extract structure-recovery function-calling skill-suggest hierarchy verification features").split():
        request("recipes/" + recipe, {"answer": "ALR", "context": "ALR", "fields": ["name", "price"]})
    for endpoint in ("domain/customer-workflow domain/browser-supervise domain/drone-telemetry domain/silent-failure "
                     "domain/media-segment context/offload context/compact tasks/background-submit "
                     "a2a/pipeline perception/screen-error vision/attributes qa/run-demo").split():
        request(endpoint, {})
    for path, payload in {
        "a2a/diff": {"original": "before", "proposed": "after"},
        "cctv/process-frame": {"frame_idx": 1},
        "perception/cctv": {"frame_idx": 2},
        "ecommerce/categorize": {"title": "Smartphone"},
        "ecommerce/batch": {"products": [{"title": "Smartphone"}]},
        "ecommerce/categorize-custom": {"title": "Smartphone", "custom_categories": ["Phones", "Shoes"]},
        "routes/optimize": {"depot_x": 10, "depot_y": 10, "num_deliveries": 4, "traffic_regime": "fluid",
                            "stop_duration_mins": 5, "shift_hours_limit": 8, "algorithm": "hybrid_2opt"},
        "workbench/process-csv": {"csv_text": "title,price\nSmartphone,500\n"},
        "sales-copilot/auto-learn": {"customer_speech": "Integra com ERP?"},
        "leads/message": {"message": "Olá, preciso de atendimento"},
        "learning/suggest": {"module": "demo", "state": "test"},
        "/v1/decisions": json.loads((ROOT / "examples/decisions/support_refund_escalation.json").read_text("utf8")),
    }.items():
        request(path, payload)
    assert request("leads/validate-llm", {}).get("source") == "alr_lead_rules"
    question = {"question": "Demo help?"}
    assert request("leads/auto-learn", question)["needs_review"]
    request("leads/auto-learn", dict(question, answer="Demo answer"))
    result = request("leads/auto-learn", question)
    assert result["answer"] == "Demo answer" and not result["learned_into_qdrant"]
    request("leads/reset", {})
    import re
    source = (ROOT / "crates/alr-cli/src/playground_server.rs").read_text("utf8")
    samples = re.findall(r"curl -X POST http://localhost:3000/v1/systemone[^']*?-d '(\{.*?\})'", source, re.S)
    print("SystemOne snippets", len(samples))
    assert samples
    for sample in samples:
        data = json.loads(sample)
        request("/v1/systemone", data)
    request("systemone", json.loads(samples[0]))
    for route in ("db/tables", "db/data", "learning-lab/inspect"):
        request(route)
    request("db/query", {"store": "sqlite_memory", "table": "skills"})
    request("os/mouse", {"live": False, "x": 100, "y": 80})
    request("os/keyboard", {"dry_run": True, "text": "Olá"})
    request("ecommerce/learn", {"title": "Test Phone", "correct_category": "Phones"})
    example = {"state": "demo only", "module": "test"}
    request("learning/correct", dict(example, correct_answer="verified"))
    assert request("learning/replay", example).get("answer") == "verified"
    for action in ("baseline", "add-example", "train", "compile", "activate", "evaluate", "reload", "reset"):
        request("learning-lab/" + action, {"text": "I need a refund", "label": "refund"})
    request("models/ood", {"features": [0.5] * 4})
    request("os/emergency", {"reason": "isolated test"})
    print("Checked routes", len(checked), "teacher requests", len(calls), "failures", errors)
    assert not calls and not errors


def main():
    binary = Path(sys.argv[1]).resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="alr-check-") as directory, HTTPServer(("127.0.0.1", 0), Trap) as trap:
        threading.Thread(target=trap.serve_forever, daemon=True).start()
        work = Path(directory)
        (work / "data").mkdir()
        shutil.copy(ROOT / "data/kit_jev_100.json", work / "data")
        (work / "static").mkdir()
        for name in ("alr-i18n.js", "alr-i18n-en.json", "three.min.js", "leaflet.js", "leaflet.css", "alr-logo.webp"):
            shutil.copy(ROOT / "static" / name, work / "static")
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        token = secrets.token_hex()
        env = {k: v for k, v in os.environ.items() if not k.upper().startswith("ALR_")}
        env.pop("QDRANT_API_KEY", None)
        env.update(QDRANT_URL="http://127.0.0.1:1", ALR_BIND_HOST="127.0.0.1", ALR_API_KEY=token, ALR_PLAYGROUND_PASSWORD=secrets.token_hex(),
                   ALR_TEACHER_URL=f"http://127.0.0.1:{trap.server_port}/trap", ALR_TEACHER_KEY="dummy")
        if "--browser" in sys.argv:
            env.pop("ALR_API_KEY")
        with subprocess.Popen([binary, "playground", "--port", str(port)], cwd=work, env=env,
                              stdout=subprocess.DEVNULL) as server:
            try:
                for _ in range(150):
                    if server.poll() is not None:
                        raise RuntimeError("Playground stopped")
                    try:
                        with socket.create_connection(("127.0.0.1", port), timeout=.2):
                            break
                    except OSError:
                        time.sleep(.1)
                url = f"http://127.0.0.1:{port}"
                if "--browser" in sys.argv:
                    subprocess.run(["node", "scripts/smoke_playground_browser.mjs"], check=True, cwd=ROOT,
                                   env=dict(env, ALR_TEST_PLAYGROUND=url, ALR_TEST_PASSWORD=env["ALR_PLAYGROUND_PASSWORD"],
                                            ALR_TEST_GAME_API=url))
                    assert not calls
                else:
                    run(url, token)
            finally:
                server.kill()
                server.wait()
                trap.shutdown()


if __name__ == "__main__":
    main()

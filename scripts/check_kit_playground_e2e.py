"""End-to-end verification of all 100 Kit-JEV apps inside the ALR Playground.

Starts a disposable Playground server and checks:
- access gates, login session and API token on every /kit route;
- catalog totals and every app detail (83 models and 17 interactive works);
- every example batch, every schema request and every answer-key check;
- edited-state requests on every model;
- error paths and the aggregate test-all report;
- optional real-browser UI checks through smoke_kit_playground_browser.mjs.

Usage:
  python scripts/check_kit_playground_e2e.py target/debug/alr.exe [--browser] [--screenshot FILE]
"""

from __future__ import annotations

import argparse
import copy
import json
import os
import secrets
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
from collections import defaultdict
from http.cookiejar import CookieJar
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import HTTPCookieProcessor, ProxyHandler, Request, build_opener

ROOT = Path(__file__).resolve().parents[1]
CATALOG_FILE = ROOT / "data" / "kit_jev_100.json"
EXPECTED_TOTAL = 100
EXPECTED_MODELS = 83
EXPECTED_EXAMPLES = 49
EXPECTED_ANSWER_KEYS = 42


class Trap(BaseHTTPRequestHandler):
    def do_POST(self):
        calls.append(self.path)
        self.send_error(503)

    def log_message(self, *_args):
        pass


calls: list[str] = []


def expect(condition: bool, message: str) -> None:
    if not condition:
        raise AssertionError(message)


class Client:
    def __init__(self, base_url: str, token: str) -> None:
        self.base_url = base_url
        self.token = token
        self.http = build_opener(ProxyHandler({}), HTTPCookieProcessor(CookieJar()))

    def request(
        self,
        path: str,
        body=None,
        *,
        method: str | None = None,
        auth: str = "session",
        raw_body: bytes | None = None,
    ):
        route = path if path.startswith("/") else "/api/v1/" + path
        if raw_body is not None:
            data = raw_body
        elif body is None:
            data = None
        else:
            data = json.dumps(body).encode("utf-8")
        headers = {"Content-Type": "application/json"}
        if auth == "token":
            headers["Authorization"] = "Bearer " + self.token
        if auth == "bad-token":
            headers["Authorization"] = "Bearer wrong-token"
        req = Request(self.base_url + route, data=data, headers=headers, method=method)
        try:
            with self.http.open(req, timeout=180) as res:
                raw = res.read()
                content_type = res.headers.get_content_type()
                payload = (
                    json.loads(raw) if "json" in content_type and raw else raw.decode("utf-8", "replace")
                )
                return res.status, payload
        except HTTPError as exc:
            raw = exc.read()
            try:
                payload = json.loads(raw) if raw else None
            except json.JSONDecodeError:
                payload = raw.decode("utf-8", "replace")
            return exc.code, payload

    def get(self, path: str, *, auth: str = "session"):
        return self.request(path, method="GET", auth=auth)

    def post(self, path: str, body=None, *, auth: str = "session"):
        return self.request(path, body, method="POST", auth=auth)


def wait_for_server(server: subprocess.Popen, port: int) -> None:
    for _ in range(200):
        if server.poll() is not None:
            raise RuntimeError(f"Playground stopped with exit code {server.returncode}")
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.2):
                return
        except OSError:
            time.sleep(0.1)
    raise RuntimeError("Playground did not open its port")


def check_answer(question: dict, kind: str, context: str) -> None:
    answer = question.get("answer")
    expect(isinstance(answer, dict), f"{context}: missing answer")
    expect(answer.get("type") == kind, f"{context}: expected type {kind}, got {answer.get('type')}")
    if kind == "choice":
        expect(isinstance(answer.get("choice"), str) and answer["choice"], f"{context}: missing choice")
        probabilities = answer.get("probabilities")
        expect(isinstance(probabilities, dict) and len(probabilities) >= 2, f"{context}: bad probabilities")
        expect(answer["choice"] in probabilities, f"{context}: choice outside probabilities")
        expect(0 <= float(answer.get("confidence", -1)) <= 1, f"{context}: bad confidence")
    elif kind == "noul":
        value = answer.get("noul")
        expect(isinstance(value, (int, float)) and 0.0 <= float(value) <= 1.0, f"{context}: bad noul")
    elif kind == "score":
        value = answer.get("score")
        expect(isinstance(value, (int, float)), f"{context}: bad score")
        expect(isinstance(answer.get("probabilities"), dict), f"{context}: missing score probabilities")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", help="Path to the alr executable")
    parser.add_argument("--browser", action="store_true", help="Also run the real-browser UI checks")
    parser.add_argument("--screenshot", help="Optional path for a browser screenshot")
    args = parser.parse_args()

    binary = Path(args.binary).resolve(strict=True)
    catalog_file = json.loads(CATALOG_FILE.read_text(encoding="utf-8"))
    expected_checks = sum(
        len(case.get("esperado", {}))
        for app in catalog_file["apps"]
        if app.get("modelo")
        for case in app.get("casos", [])
    )

    with tempfile.TemporaryDirectory(prefix="alr-kit-e2e-") as directory, HTTPServer(
        ("127.0.0.1", 0), Trap
    ) as trap:
        threading.Thread(target=trap.serve_forever, daemon=True).start()
        work = Path(directory)
        (work / "data").mkdir()
        shutil.copy(ROOT / "data" / "kit_jev_100.json", work / "data")
        (work / "static").mkdir()
        for name in (
            "alr-i18n.js",
            "alr-i18n-en.json",
            "three.min.js",
            "leaflet.js",
            "leaflet.css",
            "alr-logo.webp",
        ):
            shutil.copy(ROOT / "static" / name, work / "static")
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        password = secrets.token_hex(8)
        token = secrets.token_hex(8)
        env = {key: value for key, value in os.environ.items() if not key.upper().startswith("ALR_")}
        env.pop("QDRANT_API_KEY", None)
        env.update(
            QDRANT_URL="http://127.0.0.1:1",
            ALR_BIND_HOST="127.0.0.1",
            ALR_API_KEY=token,
            ALR_PLAYGROUND_PASSWORD=password,
            ALR_TEACHER_URL=f"http://127.0.0.1:{trap.server_port}/trap",
            ALR_TEACHER_KEY="dummy",
        )
        server_log = open(work / "playground.log", "w", encoding="utf-8")
        with subprocess.Popen(
            [str(binary), "playground", "--port", str(port)],
            cwd=work,
            env=env,
            stdout=server_log,
            stderr=subprocess.STDOUT,
        ) as server:
            try:
                wait_for_server(server, port)
                base_url = f"http://127.0.0.1:{port}"
                client = Client(base_url, token)
                anon = Client(base_url, token)

                # Access gates before authentication.
                for path, method in (
                    ("/kit", "GET"),
                    ("/api/v1/kit/catalog", "GET"),
                    ("/api/v1/kit/app/caixa-ferramenta", "GET"),
                ):
                    status, _ = anon.request(path, method=method, auth="none")
                    expect(status == 401, f"unauthenticated {method} {path}: expected 401, got {status}")
                status, _ = anon.post("/api/v1/kit/run", {"id": "caixa-ferramenta"}, auth="none")
                expect(status == 401, f"unauthenticated POST kit/run: expected 401, got {status}")
                status, _ = anon.post("/api/v1/kit/test-all", {}, auth="none")
                expect(status == 401, f"unauthenticated POST kit/test-all: expected 401, got {status}")
                status, _ = anon.get("/api/v1/kit/catalog", auth="bad-token")
                expect(status == 401, f"bad API token: expected 401, got {status}")

                # Wrong password and real login.
                status, wrong = anon.post("/api/auth/login", {"password": password + "-wrong"}, auth="none")
                expect(status == 401 and wrong.get("success") is False, "wrong password must be rejected")
                status, login = client.post("/api/auth/login", {"password": password}, auth="none")
                expect(status == 200 and login.get("success") is True, f"login failed: {status} {login}")
                status, kit_html = client.get("/kit")
                expect(status == 200 and isinstance(kit_html, str), f"/kit after login: {status}")
                expect("Kit JEV 100" in kit_html and 'id="kit-modal"' in kit_html, "/kit page markup missing")
                expect("Search 100 apps by name" in kit_html and "Run on ALR" in kit_html, "/kit UI missing")
                print("Access gates and login session: OK")

                # API token without a session cookie.
                token_client = Client(base_url, token)
                status, token_catalog = token_client.get("kit/catalog", auth="token")
                expect(status == 200 and token_catalog.get("total") == 100, "API token catalog failed")
                status, token_run = token_client.post(
                    "kit/run", {"id": "caixa-ferramenta", "case_index": 0}, auth="token"
                )
                expect(status == 200 and token_run.get("erro") is None, "API token kit/run failed")
                status, token_all = token_client.post("kit/test-all", {}, auth="token")
                expect(status == 200 and token_all.get("executados") == 83, "API token test-all failed")

                # Catalog (session cookie only, no bearer token).
                status, catalog = client.get("kit/catalog")
                expect(status == 200, f"catalog failed: {status}")
                for key, value in (
                    ("total", EXPECTED_TOTAL),
                    ("modelos", EXPECTED_MODELS),
                    ("com_exemplos", EXPECTED_EXAMPLES),
                    ("com_gabarito", EXPECTED_ANSWER_KEYS),
                ):
                    expect(catalog.get(key) == value, f"catalog.{key}: {catalog.get(key)} != {value}")
                summaries = catalog.get("apps", [])
                expect(len(summaries) == 100, f"catalog has {len(summaries)} apps")
                expect(len({app["id"] for app in summaries}) == 100, "catalog ids are not unique")
                expect(
                    sum(1 for app in summaries if app.get("modelo")) == EXPECTED_MODELS,
                    "catalog models count mismatch",
                )
                expect(
                    all(app.get("executavel") for app in summaries if app.get("modelo")),
                    "every model must be executable",
                )
                print(
                    f"Catalog: {catalog['total']} apps | {catalog['modelos']} models | "
                    f"{catalog['com_exemplos']} with examples | {catalog['com_gabarito']} with answer key"
                )

                # Every app detail.
                details: dict[str, dict] = {}
                for summary in summaries:
                    app_id = summary["id"]
                    status, app = client.get("kit/app/" + app_id)
                    expect(status == 200, f"app detail {app_id}: status {status}")
                    details[app_id] = app
                    expect(app.get("id") == app_id, f"app detail {app_id}: wrong id")
                    expect(app.get("modelo") == summary.get("modelo"), f"app {app_id}: model flag mismatch")
                    expect(app.get("titulo") == summary.get("titulo"), f"app {app_id}: title mismatch")
                    expect(app.get("resumo"), f"app {app_id}: empty summary")
                    expect(len(app.get("casos", [])) == summary.get("casos"), f"app {app_id}: case count mismatch")
                    if not app.get("modelo"):
                        expect(app.get("casos") == [], f"interactive app {app_id} must not declare cases")
                        expect(not app.get("smoke"), f"interactive app {app_id} must not declare smoke")
                        status, out = client.post("kit/run", {"id": app_id})
                        expect(status == 400 and "no runnable example" in str(out.get("error", "")),
                               f"interactive app {app_id} run: {status} {out}")
                        continue
                    expect(not app.get("erro"), f"model {app_id} has catalog error: {app.get('erro')}")
                    expect(
                        app.get("decisoes", 0) > 0 or bool(app.get("casos")),
                        f"model {app_id} has no decisions and no case schema",
                    )
                    smoke = app.get("smoke")
                    expect(isinstance(smoke, dict), f"model {app_id}: missing smoke")
                    if not app.get("casos"):
                        expect(smoke.get("questions"), f"model {app_id}: missing smoke questions")
                    if app.get("com_gabarito"):
                        expect(
                            any(case.get("esperado") for case in app.get("casos", [])),
                            f"model {app_id}: answer key flag without labels",
                        )
                    for index, case in enumerate(app.get("casos", [])):
                        request = case.get("request") or {}
                        expect("state" in request, f"{app_id} case {index}: missing state")
                        questions = request.get("questions") or {}
                        expect(questions, f"{app_id} case {index}: no questions")
                        expect(set(case.get("esperado", {})) <= set(questions),
                               f"{app_id} case {index}: expected ids outside questions")
                        for question in questions.values():
                            expect(question.get("type") in {"choice", "noul", "score"},
                                   f"{app_id} case {index}: invalid question type")
                print(f"Detail endpoints: {len(details)}/100 apps verified")

                # Every stored case.
                models = [app for app in details.values() if app.get("modelo")]
                total_batches = 0
                total_questions = 0
                total_labels = 0
                labels_by_kind: dict[str, int] = defaultdict(int)
                for app in models:
                    app_id = app["id"]
                    for index, case in enumerate(app.get("casos", [])):
                        total_batches += 1
                        request_questions = case["request"]["questions"]
                        expected_map = case.get("esperado", {})
                        status, out = client.post("kit/run", {"id": app_id, "case_index": index})
                        context = f"{app_id} case {index}"
                        expect(status == 200, f"{context}: HTTP {status} {out}")
                        expect(out.get("erro") is None, f"{context}: engine error {out.get('erro')}")
                        expect(out.get("app_id") == app_id, f"{context}: wrong app_id")
                        expect(out.get("case_index") == index, f"{context}: wrong case_index")
                        expect(out.get("perguntas") == len(request_questions),
                               f"{context}: question count mismatch")
                        expect(out.get("rotuladas") == len(expected_map),
                               f"{context}: labeled count mismatch")
                        expect(out.get("corretas") == len(expected_map),
                               f"{context}: correct {out.get('corretas')} != {len(expected_map)}")
                        expect(out.get("abstencoes") == 0 and out.get("incorretas") == 0,
                               f"{context}: unexpected abstention/error")
                        expect(isinstance(out.get("latencia_us"), int), f"{context}: missing latency")
                        results = out.get("questions") or []
                        expect([item["id"] for item in results] == sorted(request_questions),
                               f"{context}: result ids mismatch")
                        for item in results:
                            question_kind = request_questions[item["id"]]["type"]
                            expect(item.get("kind") == question_kind, f"{context} {item['id']}: kind mismatch")
                            check_answer(item, question_kind, f"{context} {item['id']}")
                            if item["id"] in expected_map:
                                expect(item.get("status") == "correct",
                                       f"{context} {item['id']}: status {item.get('status')}")
                                expect(item.get("expected") == expected_map[item["id"]],
                                       f"{context} {item['id']}: expected mismatch")
                                labels_by_kind[question_kind] += 1
                            else:
                                expect(item.get("status") == "unlabeled",
                                       f"{context} {item['id']}: status {item.get('status')}")
                        total_questions += len(request_questions)
                        total_labels += len(expected_map)
                expect(total_labels == expected_checks == 1431,
                       f"labels {total_labels} != committed {expected_checks}")
                print(
                    f"Default cases: {total_batches}/{total_batches} batches, {total_questions} questions, "
                    f"{total_labels}/{expected_checks} labeled answers correct"
                )

                # Every schema request (all 83 models).
                smoke_runs = 0
                smoke_questions = 0
                for app in models:
                    app_id = app["id"]
                    smoke = app["smoke"]
                    status, out = client.post(
                        "kit/run",
                        {"id": app_id, "case_index": len(app.get("casos", [])), "request": smoke},
                    )
                    context = f"{app_id} smoke"
                    expect(status == 200 and out.get("erro") is None, f"{context}: HTTP {status} {out}")
                    expect(out.get("perguntas") == len(smoke["questions"]), f"{context}: question count")
                    expect(out.get("rotuladas") == 0, f"{context}: smoke must be unlabeled")
                    expect(
                        all(item.get("status") == "unlabeled" for item in out.get("questions", [])),
                        f"{context}: unexpected labeled smoke status",
                    )
                    for item in out.get("questions", []):
                        check_answer(item, smoke["questions"][item["id"]]["type"], f"{context} {item['id']}")
                    smoke_runs += 1
                    smoke_questions += len(smoke["questions"])
                print(f"Schema requests: {smoke_runs}/{len(models)} models, {smoke_questions} questions")

                # Edited-state request override for every model.
                override_runs = 0
                for app in models:
                    app_id = app["id"]
                    if app.get("casos"):
                        base_case = app["casos"][0]
                        base_request = copy.deepcopy(base_case["request"])
                        expected_labels = len(base_case.get("esperado", {}))
                    else:
                        base_request = copy.deepcopy(app["smoke"])
                        expected_labels = 0
                    base_request["state"] = {
                        "contexto": {"playground": "edited-state"},
                        "tarefa": "edited state for override check",
                    }
                    status, out = client.post(
                        "kit/run", {"id": app_id, "case_index": 0, "request": base_request}
                    )
                    context = f"{app_id} override"
                    expect(status == 200 and out.get("erro") is None, f"{context}: HTTP {status} {out}")
                    expect(out.get("perguntas") == len(base_request["questions"]), f"{context}: question count")
                    expect(out.get("rotuladas") == expected_labels, f"{context}: labeled count")
                    expect(
                        out.get("corretas", 0) + out.get("abstencoes", 0) + out.get("incorretas", 0)
                        == expected_labels,
                        f"{context}: status accounting",
                    )
                    override_runs += 1
                print(f"Edited-state overrides: {override_runs}/{len(models)} models accepted")

                # Verify an edited state changes the engine answer.
                revisor = details["revisor-anuncio"]
                edited_request = copy.deepcopy(revisor["casos"][0]["request"])
                edited_request["state"]["texto"] = (
                    "Aulas de violão para iniciantes no espaço Som Bom, em Porto Alegre. "
                    "Turmas de até 6 alunos, com instrumento incluso. "
                    "Inscrições abertas para janeiro: confira os horários no site."
                )
                status, edited = client.post(
                    "kit/run", {"id": "revisor-anuncio", "case_index": 0, "request": edited_request}
                )
                expect(status == 200 and edited.get("erro") is None, "edited-state revisor run failed")
                verdict = edited["response"]["answers"]["veredito"]["choice"]
                expect(verdict == "aprovado", f"edited harmless ad must be aprovado, got {verdict}")
                for item in edited["questions"]:
                    if item["kind"] == "noul":
                        expect(item["answer"]["noul"] < 0.5,
                               f"edited harmless ad must clear {item['id']}: {item['answer']}")
                print("Edited-state effect: verified on revisor-anuncio")

                # Error paths and out-of-range case fallback.
                status, body = client.get("kit/app/does-not-exist")
                expect(status == 404 and "unknown kit app" in str(body.get("error", "")),
                       f"unknown app detail: {status} {body}")
                status, body = client.post("kit/run", {})
                expect(status == 400 and "missing app id" in str(body.get("error", "")),
                       f"missing run id: {status} {body}")
                status, body = client.post("kit/run", {"id": "does-not-exist"})
                expect(status == 404 and "unknown kit app" in str(body.get("error", "")),
                       f"unknown run app: {status} {body}")
                status, body = client.post(
                    "kit/run",
                    {"id": "caixa-ferramenta", "request": {"state": "x", "questions": "bad"}},
                )
                expect(status == 400 and "invalid decision request" in str(body.get("error", "")),
                       f"invalid request body: {status} {body}")
                status, body = client.request(
                    "/api/v1/kit/run", raw_body=b"{", method="POST", auth="token"
                )
                expect(400 <= status < 500, f"malformed JSON: expected 4xx, got {status} {body}")
                status, body = client.post("kit/run", {"id": "caixa-ferramenta", "case_index": 999})
                expect(status == 200 and body.get("rotuladas") == 0, "out-of-range case fallback failed")
                print("Error paths: 6/6 verified")

                # Aggregate run (session cookie only, no bearer token).
                status, report = client.post("kit/test-all", {})
                expect(status == 200, f"session test-all failed: {status} {report}")
                for key, value in (
                    ("total_apps", 100),
                    ("modelos", 83),
                    ("executados", 83),
                    ("falhas", 0),
                    ("gabarito_total", expected_checks),
                    ("gabarito_acertos", expected_checks),
                    ("gabarito_abstencoes", 0),
                ):
                    expect(report.get(key) == value, f"test-all.{key}: {report.get(key)} != {value}")
                expected_questions = sum(
                    sum(len(case["request"]["questions"]) for case in app.get("casos", []))
                    if app.get("casos")
                    else len(app["smoke"]["questions"])
                    for app in models
                )
                expect(report.get("perguntas") == expected_questions,
                       f"test-all perguntas {report.get('perguntas')} != {expected_questions}")
                expected_batches = total_batches + sum(
                    1 for app in models if not app.get("casos")
                )
                expect(report.get("casos") == expected_batches,
                       f"test-all batches {report.get('casos')} != {expected_batches}")
                expect(len(report.get("apps", [])) == 83, "test-all app list size")
                by_primitive = report.get("by_primitive", {})
                for kind in ("choice", "noul", "score"):
                    metrics = by_primitive.get(kind)
                    expect(metrics and metrics.get("total") == labels_by_kind[kind],
                           f"primitive {kind} total mismatch")
                    expect(metrics.get("correct_legacy") == labels_by_kind[kind],
                           f"primitive {kind} correct mismatch")
                    expect(metrics.get("abstained") == 0 and metrics.get("incorrect") == 0,
                           f"primitive {kind} must not abstain or miss")
                expect(sum(metrics["total"] for metrics in by_primitive.values()) == expected_checks,
                       "primitive totals do not sum to answer key")
                expect(sum(1 for app in report["apps"] if app.get("status") == "ok") == 83,
                       "test-all app statuses")
                print(
                    f"Aggregate test-all: {report['executados']}/{report['modelos']} models, "
                    f"{report['perguntas']} questions, {report['gabarito_acertos']}/"
                    f"{report['gabarito_total']} answer key, {report['falhas']} failures"
                )

                expect(not calls, f"teacher endpoint was called: {calls}")
                print("Teacher endpoint calls: 0")

                if args.browser:
                    browser_script = ROOT / "scripts" / "smoke_kit_playground_browser.mjs"
                    node_cmd = ["node", str(browser_script), base_url, password]
                    if args.screenshot:
                        node_cmd.append(str(Path(args.screenshot).resolve()))
                    subprocess.run(node_cmd, check=True, cwd=ROOT)
                print("KIT JEV PLAYGROUND E2E PASSED")
            finally:
                server.kill()
                server.wait()
                server_log.close()
                trap.shutdown()


if __name__ == "__main__":
    main()

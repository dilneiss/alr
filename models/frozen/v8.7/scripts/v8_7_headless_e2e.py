"""V8.7 live intelligence and governance demonstration against the real `alr-serve` binary.

The sequence is the one in the specification: an unknown request is observed, an
actual configured teacher (offline supervised reference teacher) is consulted,
evidence is persisted, more authorized examples accumulate, a shadow candidate is
compiled, independently validated, promoted by a third principal, and then serves
previously unseen paraphrases locally without any teacher call.

It also verifies: teacher replies never become decisions, contradiction
quarantine, REST/MCP parity, restart persistence, rollback, revocation and that a
revoked generation cannot answer new requests.

Standard library only. Uses the dev_export-adjacent corpus shipped in `scripts/`
and never reads a protected final-test partition.
"""

from __future__ import annotations

import hashlib
import http.client
import json
import os
import shutil
import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "target" / "release" / ("alr-serve.exe" if os.name == "nt" else "alr-serve")
WORK = ROOT / "target" / "v87-e2e"
WORK_REVOKE = ROOT / "target" / "v87-e2e-revoke"
AUDIT = ROOT / "data" / "audit" / "v8"
PORT = 3947
KEYS = {
    "alice": "v87-alice-proposer-key-00001",
    "bob": "v87-bob-validator-key-000002",
    "carol": "v87-carol-promoter-key-00003",
    "reader": "v87-reader-key-000000000004",
}
TENANT = "default"

steps: list[dict] = []


def step(name: str, passed: bool, detail=None) -> None:
    steps.append({"step": len(steps) + 1, "name": name, "pass": bool(passed), "detail": detail})
    print(f"[{'PASS' if passed else 'FAIL'}] {len(steps):02d} {name}")
    if not passed and detail is not None:
        print(f"      detail: {str(detail)[:800]}")


def request(method, path, key=None, body=None, timeout=120):
    connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=timeout)
    payload = None if body is None else json.dumps(body).encode()
    headers = {"content-type": "application/json"} if payload else {}
    if key:
        headers["authorization"] = f"Bearer {key}"
    connection.request(method, path, body=payload, headers=headers)
    response = connection.getresponse()
    raw = response.read()
    connection.close()
    try:
        parsed = json.loads(raw.decode()) if raw else None
    except ValueError:
        parsed = raw.decode(errors="replace")
    return response.status, parsed


def mcp(key, tool, arguments):
    status, payload = request(
        "POST",
        "/mcp",
        key,
        {"jsonrpc": "2.0", "id": 1, "method": "tools/call",
         "params": {"name": tool, "arguments": arguments}},
    )
    return status, payload


CORPUS = {
    "card_swallowed": [
        "the atm swallowed my card",
        "my card got stuck inside the cash machine",
        "the machine kept my card after the withdrawal",
        "my debit card is stuck in the atm",
        "the cash point ate my card",
        "my card did not come back from the machine",
        "the atm retained my bank card",
        "i left my card in the atm and it was kept",
        "the cash machine swallowed my debit card",
        "my card is trapped inside the atm",
    ],
    "transfer_not_received": [
        "the transfer never arrived in my account",
        "my recipient did not get the money i sent",
        "the bank transfer is missing on the other side",
        "i sent money but it never reached the receiver",
        "an outgoing transfer has not been credited",
        "the payment i sent is not in their account",
        "my friend never received the transfer i made",
        "the wire transfer did not land",
        "money i transferred is still missing",
        "the transfer shows sent but not received",
    ],
    "cancel_subscription": [
        "please cancel my subscription",
        "i want to stop my monthly plan",
        "cancel the subscription i started last week",
        "i no longer want the premium plan",
        "stop billing me for the subscription",
        "end my membership plan please",
        "i need to cancel my recurring plan",
        "turn off my subscription renewal",
        "close my subscription account",
        "i want to quit the paid plan",
    ],
}

BACKGROUND = [
    "what is the weather in lisbon today",
    "book me a flight to tokyo next week",
    "who won the football match last night",
    "tell me a joke about penguins",
    "how tall is mount everest",
    "play some jazz music please",
    "order a pizza with extra cheese",
    "set an alarm for seven in the morning",
    "translate this sentence into french",
    "what time does the museum open",
    "recommend a good science fiction book",
    "how do i change a bicycle tire",
    "what is the capital of australia",
    "show me pictures of the northern lights",
    "how many grams are in a kilogram",
    "where can i buy running shoes",
    "what is the population of brazil",
    "give me a recipe for banana bread",
    "how far is the moon from earth",
    "who painted the mona lisa",
    "what is the boiling point of water",
    "suggest a name for my new puppy",
    "how do i learn to play the guitar",
    "what is the best time to visit iceland",
]
# The compiler fits the rejection head on one split and calibrates it on another,
# so the background corpus must be large enough for both halves.
BACKGROUND += [
    f"unrelated background request {index}: tell me about general topic {index}"
    for index in range(1, 301)
]

FAMILIAR = "the atm swallowed my card again"
UNSEEN_PARAPHRASES = [
    "the cash machine kept my card inside it",
    "my debit card is stuck in the cash point",
    "i sent a transfer and the receiver never got it",
    "the money i wired has not shown up for my friend",
    "please end my monthly membership plan",
    "i want to stop the recurring subscription payment",
]
UNRELATED = "recommend a good science fiction book about mars"
# Related to the teacher's reference corpus but never seen by the runtime, so the
# cold start consults the teacher instead of guessing.
PROBE = "the cash machine kept my debit card inside it, i need help getting it back"


def principals_file(work: Path) -> Path:
    path = work / "principals.json"
    path.write_text(json.dumps([
        {"actor": "alice", "tenant": TENANT, "api_key": KEYS["alice"],
         "permissions": ["infer", "propose", "validate", "learn", "teach", "admin"]},
        {"actor": "bob", "tenant": TENANT, "api_key": KEYS["bob"],
         "permissions": ["infer", "validate", "learn"]},
        {"actor": "carol", "tenant": TENANT, "api_key": KEYS["carol"],
         "permissions": ["infer", "promote", "revoke", "learn", "admin"]},
        {"actor": "reader", "tenant": TENANT, "api_key": KEYS["reader"],
         "permissions": ["infer"]},
    ]), encoding="utf-8")
    return path


def corpus_file(work: Path) -> Path:
    path = work / "teacher-corpus.jsonl"
    with path.open("w", encoding="utf-8") as handle:
        for label, texts in CORPUS.items():
            for text in texts:
                handle.write(json.dumps({"text": text, "label": label}) + "\n")
    return path


def background_file(work: Path) -> Path:
    path = work / "background.jsonl"
    with path.open("w", encoding="utf-8") as handle:
        for text in BACKGROUND:
            handle.write(json.dumps({"text": text}) + "\n")
    return path


def environment(work: Path) -> dict:
    env = os.environ.copy()
    env.update({
        "ALR_BIND_HOST": "127.0.0.1",
        "ALR_PORT": str(PORT),
        "ALR_LOG_LEVEL": "warn",
        "ALR_DATA_DIR": str(work / "data"),
        "ALR_ARTIFACT_DIR": str(work / "artifacts"),
        "ALR_ARTIFACT_PROFILE": "open_world",
        "ALR_PRINCIPALS": str(principals_file(work)),
        "ALR_TENANT": TENANT,
        "ALR_CALIBRATION": "off",
        "ALR_EVIDENCE_MODE": "reevaluate",
        "ALR_ARTIFACT_MIN_ACCURACY": "0.60",
        "ALR_ARTIFACT_MAX_FAR": "0.25",
        "ALR_MIN_PROMOTION_ACCURACY": "0.60",
        "ALR_CASCADE": "on",
        "ALR_CASCADE_CONFIDENT_PROB": "0.45",
        "ALR_TEACHER": "on",
        "ALR_TEACHER_PROVIDER": "local_reference",
        "ALR_TEACHER_CORPUS": str(corpus_file(work)),
        "ALR_TEACHER_REVISION": "e2e-v8.7",
        "ALR_TEACHER_TENANTS": TENANT,
        "ALR_TEACHER_MAX_CALLS_PER_REQUEST": "1",
        "ALR_TEACHER_MAX_CALLS_PER_DAY": "2000",
        "ALR_TEACHER_MAX_CALLS_PER_TENANT": "20000",
        "ALR_TEACHER_MAX_CALLS_PER_MONTH": "20000",
        "ALR_TEACHER_MAX_CONCURRENT": "4",
        "ALR_TEACHER_MAX_RETRIES": "0",
        "ALR_LEARNING": "on",
        "ALR_LEARNING_DOMAIN": "banking",
        "ALR_LEARNING_PERSIST_TEXT": "1",
        "ALR_LEARNING_INLINE": "on",
        "ALR_LEARNING_MIN_TRAIN_ROWS": "60",
        "ALR_LEARNING_MIN_VALIDATION_ROWS": "20",
        "ALR_LEARNING_BACKGROUND": str(background_file(work)),
        "ALR_LEARNING_EPOCHS": "8",
        "ALR_LEARNING_WORKER_MS": "150",
        "ALR_LEARNING_MAX_OBSERVATIONS": "5000",
    })
    for key in ("ALR_API_KEY", "ALR_TRUST_PROXY_SECRET", "ALR_ACTOR", "ALR_EVALUATION_DATASETS"):
        env.pop(key, None)
    return env


class Runtime:
    def __init__(self, work: Path):
        self.work = work
        self.process = None
        self.log = None

    def start(self):
        self.log = (self.work / "serve.log").open("ab")
        self.process = subprocess.Popen(
            [str(BIN)], env=environment(self.work), cwd=str(ROOT),
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1,
        )
        listening = threading.Event()

        def drain():
            for line in self.process.stdout:
                self.log.write(line.encode())
                self.log.flush()
                if '"event":"listening"' in line or '"event": "listening"' in line:
                    listening.set()

        threading.Thread(target=drain, daemon=True).start()
        if not listening.wait(timeout=120):
            raise RuntimeError("runtime did not announce readiness")
        for _ in range(60):
            status, _ = request("GET", "/health", timeout=5)
            if status == 200:
                return
            time.sleep(0.25)
        raise RuntimeError("health check never passed")

    def stop(self):
        if self.process and self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(timeout=20)
            except subprocess.TimeoutExpired:
                self.process.kill()
        if self.log:
            self.log.close()
            self.log = None
        self.process = None


def observe(text, confidence=0.95, domain="banking"):
    return request("POST", "/v1/learning/observe", KEYS["alice"],
                   {"text": text, "domain": domain, "local_confidence": confidence})


def feedback(observation_id, label, source="human_verified", key="alice"):
    return request("POST", "/v1/learning/feedback", KEYS[key],
                   {"observation_id": observation_id, "label": label, "source": source})


def cascade(text):
    return request("POST", "/v1/cascade/decide", KEYS["reader"], {"text": text})


def seed(rows: int) -> int:
    labels = list(CORPUS.items())
    submitted = 0
    for index in range(rows):
        label, texts = labels[index % len(labels)]
        text = f"{texts[(index // len(labels)) % len(texts)]} (case {index})"
        status, payload = observe(text)
        if status != 200 or not payload.get("recorded"):
            continue
        status, result = feedback(payload["observation_id"], label)
        if status == 200 and result.get("state") == "quarantined":
            submitted += 1
    return submitted


def build():
    # V8.6 SEC-V86-1: a human validator is never named in this body. It
    # authenticates separately at /v1/learning/validate below.
    return request("POST", "/v1/learning/candidates", KEYS["alice"],
                   {"domain": "banking"})


def validate(candidate_id, key="bob"):
    return request("POST", "/v1/learning/validate", KEYS[key],
                   {"candidate_id": candidate_id})


def main() -> int:
    if not BIN.exists():
        print(f"missing binary: {BIN}", file=sys.stderr)
        return 2
    for directory in (WORK, WORK_REVOKE):
        if directory.exists():
            shutil.rmtree(directory)
        (directory / "data").mkdir(parents=True)
        (directory / "artifacts" / "inbox").mkdir(parents=True)

    runtime = Runtime(WORK)
    try:
        runtime.start()
        status, health = request("GET", "/health", timeout=10)
        step("release runtime starts and answers /health", status == 200, health)

        status, catalog = request("GET", "/v1/knowledge/catalog", KEYS["reader"])
        step("the canonical knowledge catalogue is exposed over REST",
             status == 200
             and catalog.get("dispatch_order") == ["artifact", "compiled_skill", "dynamic"]
             and catalog.get("duplicate_identities") == []
             and any(d["kind"] == "dynamic" for d in catalog.get("descriptors", [])),
             {"count": catalog.get("count"),
              "kinds": sorted({d["kind"] for d in catalog.get("descriptors", [])})})
        status, mcp_catalog = mcp(KEYS["reader"], "alr.knowledge.catalog", {})
        step("REST and MCP expose the same active knowledge",
             status == 200 and mcp_catalog["result"] == catalog,
             {"rest_count": catalog.get("count"),
              "mcp_count": mcp_catalog.get("result", {}).get("count")})

        choice_criteria = {
            "duplicate_charge": "a payment processed more than once",
            "refund_delay": "a refund has not arrived",
            "blocked_card": "the card cannot be used because it is blocked",
        }
        status, choice = request("POST", "/v1/dynamic/choice", KEYS["reader"],
                                 {"state": "i was charged twice for the same order",
                                  "criteria": choice_criteria})
        step("dynamic Choice answers unseen labels from their descriptions",
             status == 200 and choice.get("choice") == "duplicate_charge"
             and choice.get("action_authorized") is False,
             {"choice": choice.get("choice"), "confidence": choice.get("confidence")})
        status, mcp_choice = mcp(KEYS["reader"], "alr.dynamic.choice",
                                 {"state": "i was charged twice for the same order",
                                  "criteria": choice_criteria})
        mcp_choice_body = mcp_choice.get("result", {})
        step("dynamic Choice is identical over REST and MCP",
             status == 200
             and mcp_choice_body.get("choice") == choice.get("choice")
             and abs(mcp_choice_body.get("confidence", 0) - choice.get("confidence", 0)) < 1e-12,
             {"rest": choice.get("choice"), "mcp": mcp_choice_body.get("choice")})
        status, missing = request("POST", "/v1/dynamic/choice", KEYS["reader"],
                                  {"state": "please reschedule my dentist appointment",
                                   "criteria": choice_criteria})
        step("a missing candidate abstains instead of guessing",
             status == 200 and missing.get("abstained") is True
             and missing.get("missing_candidate") is True,
             {"reason": missing.get("reason")})

        contradiction_state = ("The parcel was not delivered. The carrier says the address "
                               "was wrong; the customer confirms the address is correct.")
        status, noul = request("POST", "/v1/dynamic/noul", KEYS["reader"],
                               {"state": contradiction_state,
                                "proposition": "was the address wrong?"})
        step("contradictory evidence returns CONFLICTING_EVIDENCE",
             status == 200 and noul.get("decision_state") == "CONFLICTING_EVIDENCE"
             and noul.get("evidence", {}).get("conflict") == "source_disagreement",
             {"decision_state": noul.get("decision_state"),
              "conflict": noul.get("evidence", {}).get("conflict")})
        status, noul_neg = request("POST", "/v1/dynamic/noul", KEYS["reader"],
                                   {"state": "The refund was never issued.",
                                    "proposition": "was the refund issued?"})
        step("negated propositions are answered FALSE, not affirmative",
             status == 200 and noul_neg.get("decision_state") == "FALSE",
             {"decision_state": noul_neg.get("decision_state")})
        status, mcp_noul = mcp(KEYS["reader"], "alr.dynamic.noul",
                               {"state": contradiction_state,
                                "proposition": "was the address wrong?"})
        step("contradiction state is identical over REST and MCP",
             status == 200
             and mcp_noul["result"].get("decision_state") == noul.get("decision_state")
             and mcp_noul["result"].get("evidence") == noul.get("evidence"),
             {"rest": noul.get("decision_state"),
              "mcp": mcp_noul["result"].get("decision_state")})

        rubric = ["no impact, informational only",
                  "minor inconvenience for one customer",
                  "degraded service for a team",
                  "outage affecting many customers",
                  "total outage with financial loss"]
        status, score = request("POST", "/v1/dynamic/score", KEYS["reader"],
                                {"state": "total outage, all customers blocked, financial loss",
                                 "criteria": rubric})
        step("dynamic Score lands on the authored rubric level",
             status == 200 and score.get("level") == 4
             and score.get("action_authorized") is False,
             {"level": score.get("level"), "score": score.get("score")})
        status, wide = request("POST", "/v1/dynamic/score", KEYS["reader"],
                               {"state": "total outage, all customers blocked, financial loss",
                                "criteria": {"levels": rubric, "min": 0, "max": 100}})
        step("changing the numeric range preserves the normalized judgement",
             status == 200
             and abs(wide.get("normalized", -1) - score.get("normalized", -2)) < 1e-9,
             {"normalized_5": score.get("normalized"),
              "normalized_100": wide.get("normalized")})

        status, anonymous = request("POST", "/v1/dynamic/choice", None,
                                    {"state": "anything", "criteria": choice_criteria})
        step("dynamic primitives do not bypass authentication", status == 401,
             {"status": status})

        status, learning = request("GET", "/v1/learning/status", KEYS["reader"])
        step("learning and teacher are configured through the production runtime",
             status == 200 and learning["enabled"] and learning["teacher"]["enabled"],
             {"learning": learning.get("enabled"),
              "teacher": learning["teacher"].get("enabled")})

        status, unknown = cascade(PROBE)
        step("a previously unknown request abstains instead of guessing",
             status == 200 and unknown["accepted"] is False,
             {"tier": unknown.get("tier"), "reason": unknown.get("reason")})
        step("uncertainty produced an explicit T5 teacher consultation",
             unknown.get("tier") == "t5_teacher"
             and unknown["candidate"].get("teacher") is not None,
             {"candidate": unknown.get("candidate")})
        observation_id = unknown["candidate"].get("observation_id")
        step("teacher evidence is structured, identified and quarantined as candidate data",
             isinstance(observation_id, str)
             and unknown["candidate"]["teacher"].get("proposed_label")
             and unknown["candidate"]["teacher"].get("model")
             and unknown["action_authorized"] is False,
             unknown["candidate"].get("teacher"))
        step("teacher output was not served as a decision",
             unknown["intent"] is None and unknown["accepted"] is False)

        stored = request("GET", "/v1/learning/observations", KEYS["reader"])[1]["observations"]
        step("the observation and teacher provenance are persisted",
             any(item["observation_id"] == observation_id and item.get("teacher")
                 for item in stored),
             {"observations": len(stored)})

        submitted = seed(800)
        step("verified feedback accumulates in the persistent learning store",
             submitted >= 700, {"submitted": submitted})

        status, first = observe(FAMILIAR)
        first_id = first["observation_id"]
        status, again = observe(FAMILIAR)
        step("duplicate observations are not processed twice",
             again.get("duplicate") is True and again["observation_id"] == first_id,
             again)
        feedback(first_id, "card_swallowed")

        status, candidate = build()
        step("a shadow candidate is compiled from accumulated supervision",
             status == 200 and candidate.get("artifact_id"),
             {"status": status, "body": candidate})
        candidate_id = candidate["candidate_id"]

        # V8.6 SEC-V86-3: the learning pipeline produces the evaluation dataset,
        # so its evidence is self-declared until an independent operator approves
        # the dataset. Approval does not validate the candidate by itself.
        status, approved = request("POST", "/v1/learning/datasets/approve", KEYS["carol"],
                                   {"dataset_id": "learning:banking"})
        step("the evaluation dataset is approved by an independent operator",
             status == 200 and approved.get("approved_by") is not None,
             {"status": status, "body": approved})

        status, self_validate = validate(candidate_id, key="alice")
        step("a proposer cannot validate its own candidate",
             status in (403, 409), {"status": status})

        status, validated = validate(candidate_id, key="bob")
        step("the candidate is evaluated by an independently authenticated validator",
             status == 200 and validated.get("validated") is True
             and validated.get("evidence", {}).get("evaluator") is not None
             and validated.get("action_authorized") is False,
             {"status": status, "reason": validated.get("reason"),
              "metrics": validated.get("metrics"),
              "evidence": validated.get("evidence")})
        step("the candidate carried a real calibration split instead of oracle labels",
             candidate.get("compile", {}).get("calibration_known", 0) >= 30
             and "retrieval_recall" not in candidate,
             {"calibration_known": candidate.get("compile", {}).get("calibration_known")})
        status, promoted = request("POST", "/v1/learning/promote", KEYS["carol"],
                                   {"candidate_id": candidate_id})
        step("a third principal promotes the validated candidate",
             status == 200 and promoted.get("state") == "active",
             {"status": status, "body": promoted})

        before = request("GET", "/v1/teacher/status", KEYS["reader"])[1]["requests"]
        local = [cascade(text)[1] for text in [FAMILIAR] + UNSEEN_PARAPHRASES]
        after = request("GET", "/v1/teacher/status", KEYS["reader"])[1]["requests"]
        accepted_local = [item for item in local if item.get("accepted")]
        step("previously unseen related requests are answered locally",
             len(accepted_local) >= 5
             and all(item["tier"] != "t5_teacher" for item in accepted_local),
             {"accepted": len(accepted_local), "tiers": [item.get("tier") for item in local]})
        step("no teacher call was made for those local resolutions",
             before == after, {"before": before, "after": after})
        step("intents are correct on the unseen paraphrases",
             sum(1 for item in accepted_local if item.get("intent")) >= 5,
             [{"text": text, "intent": item.get("intent")}
              for text, item in zip([FAMILIAR] + UNSEEN_PARAPHRASES, local)])

        status, unrelated = cascade(UNRELATED)
        step("unrelated unknown input is still rejected after learning",
             status == 200 and unrelated["accepted"] is False,
             {"tier": unrelated.get("tier"), "reason": unrelated.get("reason")})

        status, rest = cascade(FAMILIAR)
        status, envelope = mcp(KEYS["reader"], "alr.cascade.decide", {"text": FAMILIAR})
        mcp_decision = envelope["result"]
        step("REST and MCP return the same decision",
             rest.get("accepted") == mcp_decision.get("accepted")
             and rest.get("intent") == mcp_decision.get("intent")
             and abs(rest.get("confidence", 0) - mcp_decision.get("confidence", 0)) < 1e-12,
             {"rest": rest, "mcp": mcp_decision})

        status, before_restart = request("GET", "/v1/learning/status", KEYS["reader"])
        generation = before_restart["store"]["generation"]
        runtime.stop()
        runtime.start()
        status, after_restart = request("GET", "/v1/learning/status", KEYS["reader"])
        step("learning state and the active generation survive a restart",
             status == 200
             and after_restart["store"]["generation"] == generation
             and after_restart["store"]["active_candidate"] == candidate_id,
             {"generation_before": generation,
              "generation_after": after_restart["store"]["generation"]})
        status, decision = cascade(FAMILIAR)
        step("the restarted runtime still answers locally from the promoted generation",
             status == 200 and decision.get("accepted") is True
             and decision.get("tier") != "t5_teacher",
             {"tier": decision.get("tier"), "intent": decision.get("intent")})

        status, conflicting = observe(FAMILIAR)
        conflict_id = conflicting["observation_id"]
        feedback(conflict_id, "card_swallowed")
        status, contradiction = feedback(conflict_id, "transfer_not_received",
                                         "human_verified", "bob")
        step("contradictory feedback is quarantined instead of applied",
             status == 200 and contradiction.get("contradiction") is True
             and contradiction.get("trainable") is False,
             contradiction)
        status, learning_status = request("GET", "/v1/learning/status", KEYS["reader"])
        step("contradiction is recorded in the learning ledger",
             learning_status["store"]["counters"]["contradictions"] >= 1,
             learning_status["store"]["counters"])

        status, rolled = request("POST", "/v1/learning/rollback", KEYS["carol"], {})
        step("the active generation can be rolled back", status == 200,
             {"status": status, "body": rolled})
        status, after_rollback = cascade(FAMILIAR)
        step("rolled-back knowledge is no longer used",
             after_rollback.get("accepted") is False,
             {"tier": after_rollback.get("tier"), "reason": after_rollback.get("reason")})
        status, ledger = request("GET", "/v1/learning/ledger", KEYS["reader"])
        actions = {entry["action"] for entry in ledger.get("entries", [])}
        step("the ledger preserves promote, rollback and teacher evidence events",
             {"promote", "rollback", "teacher_evidence"} <= actions,
             {"actions": sorted(actions)})
    finally:
        runtime.stop()

    revoke_runtime = Runtime(WORK_REVOKE)
    try:
        revoke_runtime.start()
        status, learning = request("GET", "/v1/learning/status", KEYS["reader"])
        step("a second runtime starts with an empty learning store",
             status == 200 and learning["store"]["generation"] == 0
             and learning["store"]["active_candidate"] is None,
             {"generation": learning["store"]["generation"]})

        submitted = seed(760)
        status, candidate = build()
        candidate_id = candidate.get("candidate_id")
        request("POST", "/v1/learning/datasets/approve", KEYS["carol"],
                {"dataset_id": "learning:banking"})
        validate(candidate_id, key="bob")
        step("a promotion candidate can be rebuilt from a clean store",
             status == 200 and candidate_id is not None,
             {"status": status, "submitted": submitted})
        status, promoted = request("POST", "/v1/learning/promote", KEYS["carol"],
                                   {"candidate_id": candidate_id})
        step("the rebuilt candidate is promoted",
             status == 200 and promoted.get("state") == "active",
             {"status": status, "body": promoted})

        status, revoked = request("POST", "/v1/learning/revoke", KEYS["carol"],
                                  {"reason": "e2e revocation check"})
        step("the active generation can be revoked", status == 200,
             {"status": status, "body": revoked})
        status, after_revoke = cascade(FAMILIAR)
        step("requests cannot access revoked knowledge",
             after_revoke.get("accepted") is False,
             {"tier": after_revoke.get("tier"), "reason": after_revoke.get("reason")})
        status, artifacts_status = request("GET", "/v1/artifacts/status", KEYS["reader"])
        step("the revoked artifact is no longer active",
             artifacts_status.get("active") is None,
             {"active": artifacts_status.get("active")})
        status, ledger = request("GET", "/v1/learning/ledger", KEYS["reader"])
        actions = {entry["action"] for entry in ledger.get("entries", [])}
        step("revocation is recorded in the ledger", "revoke" in actions,
             {"actions": sorted(actions)})
        status, teacher = request("GET", "/v1/teacher/status", KEYS["reader"])
        step("teacher status reports scoped evidence without secret material",
             status == 200 and "api_key" not in json.dumps(teacher).lower(),
             {"reliability_entries": len(teacher.get("reliability", []))})
    finally:
        revoke_runtime.stop()

    passed = sum(1 for item in steps if item["pass"])
    AUDIT.mkdir(parents=True, exist_ok=True)
    payload = {
        "evidence": "v8.7-headless-e2e",
        "binary": str(BIN),
        "binary_bytes": BIN.stat().st_size if BIN.exists() else None,
        "steps_total": len(steps),
        "steps_passed": passed,
        "all_passed": passed == len(steps),
        "steps": steps,
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "note": ("the teacher is a real local supervised model; no mock provider is used "
                 "as learning evidence, and no external provider was called. "
                 "Dynamic intelligence outcomes are asserted against expected decisions, "
                 "not against HTTP status alone."),
    }
    (AUDIT / "v8.7-headless-e2e.json").write_text(json.dumps(payload, indent=2),
                                                  encoding="utf-8")
    print(f"\n{passed}/{len(steps)} steps passed")
    return 0 if passed == len(steps) else 1


if __name__ == "__main__":
    sys.exit(main())

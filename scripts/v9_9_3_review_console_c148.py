"""C148: offline human review console for the exact C147 review packet.

Only the public review packet is embedded. No private ledger, gold labels,
automatic decisions, network access or scientific qualification.
"""
from __future__ import annotations

import argparse
import base64
import hashlib
import json
from pathlib import Path

from v9_9_3_build_evidence import ROOT, sha, payload_digest
from v9_9_3_capture_decisions_c101 import require
from v9_9_3_support_review_intake_c147 import read

AUDIT_SHA = "720d6502a436360402d039915fccc4a0835b937be7a87ffed41c43ea08ce2655"
PACKET_SHA = "2f80a0b1d2c2db964d7dac43a1d9ce23a0502065643ae7728ba205ebe856643a"
PACKET_KEYS = {"schema","evaluation_only","training_approved","formal_qualification","instructions","tasks"}
TASK_KEYS = {"task_id","payload_sha256","subject","decision_prompt","reference_time","max_evidence_age_secs","question","evidence","state","response"}


def validate_packet(packet):
    require(set(packet) == PACKET_KEYS and packet["schema"] == 1 and packet["evaluation_only"] is True
            and packet["training_approved"] is False and packet["formal_qualification"] is False, "invalid packet scope")
    seen = set()
    for task in packet["tasks"]:
        require(set(task) == TASK_KEYS, "unexpected task fields")
        ident = task["task_id"]
        require(isinstance(ident,str) and len(ident)==64 and all(c in "0123456789abcdef" for c in ident) and ident not in seen, "invalid task ID")
        seen.add(ident)
        require(task["payload_sha256"] == payload_digest({k:v for k,v in task.items() if k not in ("task_id","payload_sha256")}), "task payload drift")
        require(task["response"]["status"] in ("resolved","abstained","unknown","conflict","insufficient_evidence"), "unexpected response status")
    require(bool(seen), "empty task inventory")


def safe_json(value):
    return json.dumps(value,ensure_ascii=True,allow_nan=False,separators=(",",":")).replace("<","\\u003c").replace(">","\\u003e").replace("&","\\u0026")


def render(packet, script):
    validate_packet(packet)
    data = safe_json(dict(packet_sha256=payload_digest(packet), packet=packet))
    integrity = base64.b64encode(hashlib.sha256(script.encode("utf8")).digest()).decode("ascii")
    return """<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'sha256-""" + integrity + """'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; connect-src 'none'">
<title>ALR · Evidence review</title>
<style>
:root{font:16px/1.5 system-ui,sans-serif;color:#172133;background:#f3f5f8}
*{box-sizing:border-box}body{margin:0}main{max-width:1100px;margin:auto;padding:24px}
h1{font-size:1.5rem;margin:0}h2{font-size:1.1rem;margin:0 0 12px}p{margin:8px 0}
header,section,aside{background:white;border:1px solid #dbe1e9;border-radius:12px;padding:18px;margin-bottom:16px}
.toolbar{display:flex;gap:8px;align-items:center;flex-wrap:wrap}button,select,input,textarea{font:inherit;border:1px solid #9caabd;border-radius:7px;padding:8px 12px;background:white;color:inherit}
button{cursor:pointer}button.primary{background:#174a81;color:white;border-color:#174a81}button:disabled{opacity:.5;cursor:not-allowed}button:focus-visible,input:focus-visible,textarea:focus-visible,select:focus-visible{outline:3px solid #659ee1;outline-offset:2px}
label{display:block;font-weight:600;margin:8px 0}textarea,input[type=text],select{width:100%}textarea{min-height:100px}pre{white-space:pre-wrap;overflow-wrap:anywhere;font:13px/1.5 ui-monospace,monospace;background:#f6f8fb;border-radius:6px;padding:12px}
progress{width:100%;height:12px;accent-color:#174a81}.columns{display:grid;grid-template-columns:minmax(0,2fr) minmax(0,1fr);gap:16px;align-items:start}
.muted{color:#526174;font-size:.9rem}#message{min-height:1.5em;color:#974100}#evidence article{border-top:1px solid #dbe1e9;padding-top:10px;margin-top:10px}
.columns>*,section,aside{min-width:0}input[type=file]{max-width:100%;width:100%}pre{min-width:0;max-width:100%;overflow-wrap:anywhere}
@media(max-width:760px){main{padding:12px}.columns{grid-template-columns:minmax(0,1fr)}header,section,aside{padding:14px}.toolbar{gap:6px}}
</style></head><body><main>
<header><h1>ALR · Evidence review</h1><p class="muted">Offline, evaluation-only. No automatic labels or qualification.</p>
<p id="progress-label"></p><progress id="progress"></progress>
<div class="toolbar"><button id="previous">Previous</button><button id="next">Next</button><button id="pending">Next unfinished</button><label for="position">Jump to</label><input type="number" id="position" min="1" style="width:85px"><button id="jump">Go</button></div>
<details><summary>Review instructions</summary><ul id="instructions"></ul></details></header>
<div class="columns"><div><section><h2 id="question-title">Question</h2><div id="context"></div><pre id="question"></pre><h2>Runtime response</h2><pre id="response"></pre></section><section><h2>Original evidence</h2><div id="evidence"></div></section></div>
<aside><h2>Human assessment</h2><label for="support">Support status</label><select id="support"></select><label for="rationale">Rationale (8–2048 characters)</label><textarea id="rationale" maxlength="2048"></textarea><button id="save" class="primary">Save and next</button><p id="message" role="status"></p>
<hr><h2>Review file</h2><p class="muted">Save a checkpoint before closing. No browser storage is used.</p><button id="checkpoint">Export checkpoint</button><label for="import">Resume checkpoint</label><input type="file" id="import" accept=".json,application/json">
<label for="reviewer">Reviewer identifier</label><input id="reviewer" type="text" maxlength="200" autocomplete="off">
<label><input type="checkbox" id="attest"> I personally reviewed every task and attest that the assessments are my own.</label><button id="complete" class="primary" disabled>Export completed review</button><p class="muted">The declaration does not authenticate the reviewer or grant gate credit.</p></aside></div>
<script id="review-data" type="application/json">""" + data + """</script><script>""" + script + """</script></main></body></html>"""


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--packet-dir",type=Path,required=True)
    p.add_argument("--audit",type=Path,required=True)
    p.add_argument("--out",type=Path,required=True)
    a=p.parse_args()
    require(not a.out.exists(),"output exists")
    require(sha(a.audit)==AUDIT_SHA,"unexpected C147 audit")
    audit=read(a.audit)
    packet_path=a.packet_dir/"review-packet.json"
    require(sha(packet_path)==audit["documents"]["review-packet.json"],"packet file drift")
    packet=read(packet_path)
    require(payload_digest(packet)==PACKET_SHA==audit["packet_sha256"],"packet content drift")
    require(len(packet["tasks"])==audit["tasks"]==240 and sum(t["response"]["status"]=="resolved" for t in packet["tasks"])==audit["resolved"]==137,"unexpected task inventory")
    script_path=ROOT/"scripts/v9_9_3_review_console_c148.js"
    script=script_path.read_text(encoding="utf8")
    require("</script" not in script.lower(),"unsafe script delimiter")
    html=render(packet,script)
    require(sha(a.audit)==AUDIT_SHA and sha(packet_path)==audit["documents"]["review-packet.json"],"input drift")
    with a.out.open("x",encoding="utf8",newline="\n") as f:
        f.write(html)
    print(json.dumps(dict(tasks=240,resolved=137,reviewed=0,packet_sha256=PACKET_SHA,html_sha256=sha(a.out),gate_credit=False)))


if __name__=="__main__":
    main()

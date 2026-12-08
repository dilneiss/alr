"""C149: real offline Chromium interaction smoke, using synthetic review inputs.

No persisted human labels or reviewer declarations. Only non-sensitive
interaction outcomes and screenshots of the unreviewed page are retained.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path

from playwright.sync_api import sync_playwright

from v9_9_3_build_evidence import sha, source_snapshot
from v9_9_3_capture_decisions_c101 import require

HTML_SHA = "89a4e19e11382f3a91c568c493096eda538ef622cb53f9ffc5237ca5ba1063d4"
SNAPSHOT = "39110626f7bbd8a7f4996365912ffdbea6fcf9194fc0beec2ffcc654636e39c2"


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--html", type=Path, required=True)
    p.add_argument("--chrome", type=Path, required=True)
    p.add_argument("--out-dir", type=Path, required=True)
    a = p.parse_args()
    require(sha(a.html)==HTML_SHA and source_snapshot()==SNAPSHOT, "input drift")
    a.out_dir.mkdir(parents=True, exist_ok=False)
    checks = {}
    errors = []
    remote = []
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=str(a.chrome), headless=True)
        context = browser.new_context(accept_downloads=True, viewport={"width":1280,"height":900}, offline=True)
        page = context.new_page()
        page.on("pageerror", lambda error: errors.append(str(error)))
        page.on("request", lambda req: remote.append(req.url) if req.url.startswith(("http:","https:")) else None)
        page.on("dialog",lambda dialog:dialog.accept())
        page.goto(a.html.resolve().as_uri())
        page.locator("#progress-label").wait_for()
        require(page.locator("#progress-label").inner_text()=="0 / 240 reviewed","initial progress")
        checks["initial_progress"]=True
        require(page.locator("#complete").is_disabled(),"premature export")
        checks["incomplete_export_disabled"]=True
        require(page.evaluate("document.documentElement.scrollWidth <= innerWidth"),"desktop overflow")
        page.screenshot(path=str(a.out_dir/"desktop.png"))
        checks["desktop_no_overflow"]=True
        page.set_viewport_size({"width":390,"height":844})
        require(page.evaluate("document.documentElement.scrollWidth <= innerWidth"),"mobile overflow")
        page.screenshot(path=str(a.out_dir/"mobile.png"))
        checks["mobile_no_overflow"]=True
        page.set_viewport_size({"width":1280,"height":900})
        packet=page.evaluate("JSON.parse(document.getElementById('review-data').textContent)")
        tasks=packet["packet"]["tasks"]
        target=next(i for i,t in enumerate(tasks) if t["response"]["status"]=="resolved")
        page.locator("#position").fill(str(target+1))
        page.locator("#jump").click()
        require(page.locator("#position").input_value()==str(target+1),"navigation failed")
        checks["navigation"]=True
        page.locator("#save").click()
        require("Choose a valid" in page.locator("#message").inner_text(),"empty review accepted")
        checks["empty_review_rejected"]=True
        page.locator("#support").select_option("undetermined")
        page.locator("#rationale").fill("Synthetic browser interaction test only")
        page.locator("#save").click()
        require(page.locator("#progress-label").inner_text()=="1 / 240 reviewed","progress not updated")
        checks["manual_input_progress"]=True
        with page.expect_download() as download:
            page.locator("#checkpoint").click()
        path=download.value.path()
        exported=json.loads(path.read_text(encoding="utf8"))
        require(exported["human_review_attested"] is False and len(exported["rows"])==1,"invalid checkpoint")
        require(exported["rows"][0]["task_id"]==tasks[target]["task_id"],"checkpoint task binding")
        checks["real_download"]=True
        download.value.delete()
        page.reload()
        require(page.locator("#progress-label").inner_text()=="0 / 240 reviewed","unexpected persisted labels")
        def upload(value):
            page.locator("#import").set_input_files({"name":"fixture.json","mimeType":"application/json","buffer":json.dumps(value).encode("utf8")})
        upload({**exported,"packet_sha256":"wrong"})
        page.wait_for_function("document.getElementById('message').textContent.includes('different packet')")
        checks["foreign_checkpoint_rejected"]=True
        upload({**exported,"rows":exported["rows"]*2})
        page.wait_for_function("document.getElementById('message').textContent.includes('duplicate')")
        checks["duplicate_checkpoint_rejected"]=True
        upload(exported)
        page.wait_for_function("document.getElementById('progress-label').textContent === '1 / 240 reviewed'")
        require(not page.locator("#attest").is_checked() and page.locator("#complete").is_disabled(),"attestation not reset")
        checks["checkpoint_resume"]=True
        checks["attestation_reset"]=True
        version=browser.version
        context.close()
        browser.close()
    require(not errors and not remote,"browser errors or remote requests")
    require(sha(a.html)==HTML_SHA and source_snapshot()==SNAPSHOT,"input drift")
    report=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,
                source_snapshot=SNAPSHOT,html_sha256=HTML_SHA,browser_version=version,
                checks=checks,remote_requests=len(remote),page_errors=len(errors),
                screenshot_sha256={name:sha(a.out_dir/name) for name in ("desktop.png","mobile.png")},
                human_reviews=0,gate_credit=False,limitations=["Synthetic partial interaction only; completed human attestation not tested or generated."])
    with (a.out_dir/"report.json").open("x",encoding="utf8") as f:
        json.dump(report,f,indent=2,allow_nan=False)
        f.write("\n")
    print(json.dumps(report))


if __name__=="__main__":
    main()

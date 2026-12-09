#!/usr/bin/env python3
"""Compare independent typed skeleton search and exact span binding.

Uses frozen round 76/78/82 weights only. Both search variants are evaluated
on the same inputs; gold is read only after raw predictions have been saved.
"""
import argparse, json, subprocess
from pathlib import Path
import v9_9_3_eval_native_logic_verifier_round82 as ev
from v9_9_3_train_proposition_compiler_round59 import abstract

ROOT = ev.ROOT
OUT = ROOT / "target/round83"
PRIOR = ROOT / "target/round82"
EXE = OUT / "native-factored-logic.exe"

def run(dest, inputs, factored=True):
    ev.ev.write_lines(dest / "inputs.jsonl", inputs)
    f = json.loads((PRIOR / "freeze.json").read_bytes())
    l = json.loads((ev.LINKER / "freeze.json").read_bytes())
    args = [str(EXE), str(ev.ev.GRAPH), ev.ev.GRAPH_SHA,
            str(ev.LOGIC / "logic.json"), f["logic_sha256"],
            str(ev.LINKER / "linker.json"), l["export_sha256"],
            str(PRIOR / "verifier.json"), f["export_sha256"]]
    if factored:
        args.append("--factored-search")
    with (dest / "inputs.jsonl").open("rb") as src, (dest / "outputs.jsonl").open("xb") as out, (dest / "stderr.txt").open("xb") as err:
        subprocess.run(args, stdin=src, stdout=out, stderr=err, check=True)
    rs = [json.loads(l) for l in (dest / "outputs.jsonl").read_bytes().splitlines()]
    assert len(rs) == len(inputs)
    assert all(r["semantic_verified"] is False and r["action_authorized"] is False for r in rs)
    ev.ev.write_json(dest / "prediction-freeze.json", dict(outputs_sha256=ev.ev.sha((dest / "outputs.jsonl").read_bytes()), gold_sent_to_executable=False))
    return rs

def main():
    p = argparse.ArgumentParser()
    p.add_argument("--mode", choices=("shape", "folio", "main"), required=True)
    a = p.parse_args()
    f = json.loads((PRIOR / "freeze.json").read_bytes())
    l = json.loads((ev.LINKER / "freeze.json").read_bytes())
    ev.checked(ev.LOGIC / "logic.json", f["logic_sha256"])
    ev.checked(ev.LINKER / "linker.json", l["export_sha256"])
    ev.checked(PRIOR / "verifier.json", f["export_sha256"])
    ev.checked(ev.ev.GRAPH, ev.ev.GRAPH_SHA)
    dest = OUT / ("native-" + a.mode)
    dest.mkdir(exist_ok=False)
    ev.ev.write_json(dest / "freeze.json", dict(development_only=True, promotion_eligible=False, mode=a.mode, binary_sha256=ev.ev.sha(EXE.read_bytes()), graph_sha256=ev.ev.GRAPH_SHA, logic_sha256=f["logic_sha256"], linker_sha256=l["export_sha256"], verifier_sha256=f["export_sha256"], source_sha256=ev.ev.sha(Path(__file__).read_bytes()), factored_search=True, frozen_weights=True))
    if a.mode == "main":
        def runner(d, inputs):
            rs = run(d, inputs)
            (d / "prediction-freeze.json").rename(d / "native-prediction-freeze.json")
            return rs
        ev.ev.run = runner
        ev.ev.evaluate_main(dest)
        return
    if a.mode == "shape":
        inputs = [json.loads(l) for l in (ev.LOGIC / "native-parity/inputs.jsonl").read_bytes().splitlines()]
        rs = run(dest, inputs)
        control = dest / "joint-control"
        control.mkdir()
        cs = run(control, inputs, False)
        m = json.loads(ev.checked(ev.FOLIO / "manifest.json", ev.FOLIO_SHA))
        gold = [json.loads(l) for l in ev.checked(ev.FOLIO / "dev-sentences.jsonl", m["partitions"]["dev-sentences"]["sha256"]).splitlines()]
        obs = []
        for g, i, r, c in zip(gold, inputs, rs, cs, strict=True):
            assert g["text"] == i["text"]
            try:
                shape, _ = abstract(g["ast"])
            except (ValueError, KeyError):
                shape = None
            def score(x):
                ps = [p["program"] for p in x.get("candidates", [])]
                return dict(top=bool(ps and ps[0] == shape), oracle=shape in ps, count=len(ps), unique_shapes=len({tuple(p) for p in ps}))
            obs.append(dict(id=g["id"], supported=shape is not None, factored=score(r), joint=score(c)))
        metrics = dict(rows=len(obs), supported=sum(x["supported"] for x in obs))
        for k in ("factored", "joint"):
            metrics[k] = {v:sum(x[k][v] for x in obs) for v in ("top", "oracle", "count", "unique_shapes")}
        metrics["oracle_recovered"] = sum(x["factored"]["oracle"] and not x["joint"]["oracle"] for x in obs)
        metrics["oracle_regressed"] = sum(x["joint"]["oracle"] and not x["factored"]["oracle"] for x in obs)
        ev.ev.write_json(dest / "results.json", dict(metrics=metrics, observations=obs, promotion_eligible=False))
        print(a.mode, metrics, flush=True)
        return
    inputs = [json.loads(l) for l in (PRIOR / "native-folio/inputs.jsonl").read_bytes().splitlines()]
    rs = run(dest, inputs)
    old = json.loads((PRIOR / "native-folio/results.json").read_bytes())["observations"]
    obs = []
    for r, b in zip(rs, old, strict=True):
        st = ev.state(r)
        obs.append(dict(id=b["id"], gold=b["gold"], state=st, correct=st == b["gold"], prior_correct=b["correct"], error=r.get("error")))
    metrics = ev.summarize(obs)
    metrics.update(recovered=sum(r["correct"] and not r["prior_correct"] for r in obs), regressed=sum(r["prior_correct"] and not r["correct"] for r in obs))
    ev.ev.write_json(dest / "results.json", dict(metrics=metrics, observations=obs, promotion_eligible=False, semantic_verified=False))
    print(a.mode, metrics, flush=True)

if __name__ == "__main__":
    main()

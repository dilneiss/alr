#!/usr/bin/env python3
"""C98 source-bound, five-seed shared acceptance experiment; research only."""
from __future__ import annotations

import argparse
import hashlib
import itertools
import json
import math
import shutil
import statistics
import subprocess
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np
from sklearn.linear_model import LogisticRegression
from sklearn.preprocessing import StandardScaler

from v9_9_3_build_evidence import ROOT, CAND_DIR, SEEDS, sha, source_snapshot
from v9_9_3_build_factual_specialist import decode
from v9_9_3_train_accept_head import FEATURES

DOMAINS = ("bank", "clinc")
FROZEN = "5dd2ca84c7b233aa6578b025c9259869f7e79391ce3236106a07fc9e56e261c8"
DATA = Path("data/datasets/dev_export")
EVAL = Path("data/eval/v9")
SPLITS = EVAL / "natural_splits.json"
SUITES = [Path("data/eval/v8.6/bilingual_suite.jsonl"),
          *[EVAL / n for n in ("v9_bilingual_suite.jsonl","v9_bilingual_suite_meta.json",
             "v9_1_bilingual_suite.jsonl","v9_1_bilingual_meta.json",
             "v9_2_untouched_suite.jsonl","v9_2_untouched_meta.json")]]
DESC = [EVAL / (d+"_descriptions.json") for d in ("banking77","clinc150")]
CAL = [DATA/d/"calibration.jsonl" for d in ("banking77","clinc150")]
VAL = [DATA/d/"validation.jsonl" for d in ("banking77","clinc150","assin2")]
TRAIN = DATA/"banking77/train.jsonl"
INPUTS = [SPLITS, *DESC, *SUITES, *CAL, *VAL, TRAIN]


def require(ok, msg):
    if not ok:
        raise ValueError(msg)


def read(path):
    return json.loads(path.read_text(encoding="utf8"))


def jsonl(path):
    return [json.loads(x) for x in path.read_text(encoding="utf8").splitlines() if x.strip()]


def balanced_train(rows, labels, forbidden, count=12):
    chosen = []
    for label in labels:
        pool = [r for r in rows if r["label"]==label and not r["is_oos"]
                and r["text"].strip().casefold() not in forbidden]
        unique = {r["text"].strip().casefold():r for r in pool}
        ordered = sorted(unique.values(),key=lambda r:hashlib.sha256(r["id"].encode()).hexdigest())
        require(len(ordered)>=count,"insufficient class inventory")
        chosen.extend(ordered[:count])
    # Round-robin order ensures dropped-gold cases represent every class.
    return [chosen[j*count+i] for i in range(count) for j in range(len(labels))]


def prepare_fit(stage):
    reg=read(ROOT/SPLITS)
    for d in ("banking77","clinc150"):
        fields=[set(reg[d][k]) for k in ("train_intents","calibration_intents","unseen_eval_intents")]
        require(not any(a&b for a,b in itertools.combinations(fields,2)),"class overlap")
    forbidden={r["text"].strip().casefold() for p in CAL+VAL[:2] for r in jsonl(ROOT/p)}
    selected=balanced_train(jsonl(ROOT/TRAIN),reg["banking77"]["train_intents"],forbidden)
    for p in [SPLITS,*DESC,*SUITES,*CAL]:
        dest=stage/p; dest.parent.mkdir(parents=True,exist_ok=True)
        shutil.copyfile(ROOT/p,dest)
    # The old dumper constructs unused evaluation views even with explicit
    # fit splits. Empty validation files prevent reading any validation rows.
    for p in VAL:
        dest=stage/p; dest.parent.mkdir(parents=True,exist_ok=True); dest.write_text("",encoding="utf8")
    dest=stage/TRAIN; dest.parent.mkdir(parents=True,exist_ok=True)
    dest.write_text("".join(json.dumps(r,ensure_ascii=False)+"\n" for r in selected),encoding="utf8")
    return selected


def load_gate(candidate):
    spec,_=decode(candidate.read_bytes())
    ext=spec["v95"]["v96"]
    return dict(weights=ext["accept_weights_v96"],bias=ext["accept_bias_v96"],
                a=ext["platt_a_v96"],b=ext["platt_b_v96"],threshold=ext["accept_threshold_v96"],
                pair_floor=ext["min_pair_app_floor"],cos_floor=ext["min_cos_centered_floor"],
                maxsim_floor=spec["v95"]["choice_gate"]["min_cos_floor"]+.10)


def features(rows):
    x=np.asarray([r["features"] for r in rows],dtype=np.float64)
    require(x.shape==(len(rows),len(FEATURES)) and len(rows)>0 and np.isfinite(x).all(),"invalid features")
    return x


def floor(rows, x, gate):
    return ((x[:,4]>=gate["pair_floor"]) &
            ((x[:,0]>=gate["cos_floor"]) | (x[:,2]>=gate["maxsim_floor"])) &
            (x[:,11]<.5) &
            np.asarray([r["reason"]!="ambiguous_top_candidates" for r in rows]))


def sigmoid(x):
    return 1/(1+np.exp(-np.clip(x,-700,700)))


def replay(rows, gate):
    x=features(rows)
    # Match scalar accumulation order used by Rust rather than BLAS reduction.
    z=np.full(len(rows),gate["bias"],dtype=np.float64)
    for j,w in enumerate(gate["weights"]): z+=w*x[:,j]
    p=sigmoid(gate["a"]*z+gate["b"])
    eligible=floor(rows,x,gate)
    accepted=eligible & (p>=gate["threshold"])
    actual=np.asarray([r["accepted"] for r in rows])
    require(np.array_equal(accepted,actual),"baseline gate replay mismatch")
    require(all(abs(float(r["applicability_prob"])-v)<1e-10 for r,v in zip(rows,p)),"baseline probability mismatch")
    return x,eligible


def metrics(rows, accept):
    present=np.asarray([r["group"]=="present" for r in rows])
    correct=np.asarray([r["top1_correct"] for r in rows]) & present
    require(present.any(),"missing positives")
    hits=int((correct&accept).sum()); n=int((present&accept).sum())
    neg={}
    for split in sorted({r["split"] for r in rows}):
        mask=np.asarray([r["split"]==split and r["group"]=="absent" for r in rows])
        if mask.any(): neg[split]={"total":int(mask.sum()),"far":float((mask&accept).sum()/mask.sum())}
    return dict(present=int(present.sum()),top1=float(correct.sum()/present.sum()),
                accepted=n,correct_resolution=hits/int(present.sum()),
                selective_accuracy=hits/n if n else None,negatives=neg)


def feasible(m):
    return (m["accepted"]>=10 and m["selective_accuracy"]>=.90 and bool(m["negatives"])
            and all(v["far"]<=.08 for v in m["negatives"].values()))


def select_policy(fit, cal, gates):
    train=[]; labels=[]; weights=[]
    for seed in SEEDS:
        rows=fit[seed]; x,_=replay(rows,gates[seed])
        y=np.asarray([r["group"]=="present" and r["top1_correct"] for r in rows])
        train.append(x); labels.append(y)
        weights.append(np.asarray([3. if r["group"]=="absent" else 1. for r in rows]))
    X=np.vstack(train); Y=np.concatenate(labels); W=np.concatenate(weights)
    scaler=StandardScaler().fit(X,sample_weight=W)
    # Single logistic head, shared by all seeds. Fit on train only; choose
    # regularization and shared threshold on calibration, never on validation.
    groups={}
    for seed in SEEDS:
        for domain in DOMAINS:
            rows=[r for r in cal[seed] if r["split"]==domain+"_cal"]
            x,eligible=replay(rows,gates[seed])
            groups[seed,domain]=(rows,x,eligible)
    best=None; count=0
    for c in (.01,.1,1.,10.):
        model=LogisticRegression(C=c,max_iter=1000,solver="lbfgs").fit(scaler.transform(X),Y,sample_weight=W)
        require(int(model.n_iter_[0])<1000,"fit did not converge")
        w=model.coef_[0]/scaler.scale_; b=float(model.intercept_[0]-w@scaler.mean_)
        predictions={g:sigmoid(x@w+b) for g,(_,x,_) in groups.items()}
        for threshold in np.linspace(.05,.99,189):
            results={g:metrics(rows,eligible&(predictions[g]>=threshold))
                     for g,(rows,_,eligible) in groups.items()}
            if not all(feasible(m) for m in results.values()):continue
            spread={d:statistics.stdev(results[s,d]["correct_resolution"] for s in SEEDS) for d in DOMAINS}
            if max(spread.values())>.04:continue
            count+=1
            cr=[m["correct_resolution"] for m in results.values()]
            objective=(min(cr),statistics.mean(cr),-max(spread.values()),float(threshold),-c)
            if best is None or objective>best[0]:
                best=(objective,dict(weights=w.tolist(),bias=b,threshold=float(threshold),regularization=c,
                         calibration={f"{s}:{d}":m for (s,d),m in results.items()},spread=spread))
    return {"selected":best[1] if best else None,"feasible_policies":count,
            "groups":len(groups),"train_examples":len(X)}


def capture(binary, candidate, cwd, splits, dest):
    require(not dest.exists(),"capture exists")
    argv=[str(binary),"--model",str(candidate),"--out",str(dest),"--splits",splits]
    p=subprocess.run(argv,cwd=cwd,capture_output=True,encoding="utf8",errors="replace",timeout=900)
    log=dest.with_suffix(".log")
    with log.open("x",encoding="utf8") as f:f.write(json.dumps({"argv":argv,"exit_code":p.returncode})+"\n"+p.stdout+"\n"+p.stderr)
    require(p.returncode==0,f"capture failed: {log}")
    rows=jsonl(dest)
    require(all(type(r["accepted"]) is bool and type(r["top1_correct"]) is bool
                and r["group"] in ("present","absent") and
                r["top1_correct"]==(r["gold"] is not None and r["gold"]==r["top1"]) for r in rows),
            "invalid capture outcome")
    return rows


def check_fit_inventory(rows, selected, reg):
    train=[r for r in rows if r["split"]=="bank_train"]
    require([r["gold"] for r in train if r["group"]=="present"]==[r["label"] for r in selected]
            and sum(r["group"]=="absent" for r in train)==(len(selected)+2)//3,"train inventory mismatch")
    for domain,d in (("bank","banking77"),("clinc","clinc150")):
        items=[r for r in jsonl(ROOT/DATA/d/"calibration.jsonl")
               if r["id"] not in reg[d]["excluded_cal_ids"]]
        gold=[r["label"] for r in items if not r["is_oos"] and r["label"] in reg[d]["calibration_intents"]]
        expected_missing=(len(gold)+2)//3 if domain=="bank" else sum(r["is_oos"] for r in items)
        part=[r for r in rows if r["split"]==domain+"_cal"]
        require([r["gold"] for r in part if r["group"]=="present"]==gold
                and sum(r["group"]=="absent" for r in part)==expected_missing,"calibration inventory mismatch")
    require(set(r["split"] for r in rows)=={"bank_train","bank_cal","clinc_cal"},"unexpected fit split")


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ("binary","build-source","work","out"):p.add_argument("--"+n,type=Path,required=True)
    a=p.parse_args(); binary=a.binary.resolve(); work=a.work.resolve()
    snapshot=source_snapshot()
    require(a.build_source.read_text(encoding="utf8").strip()==snapshot,"build source mismatch")
    require(not work.exists() and not a.out.exists(),"output exists")
    pins={str(p):sha(ROOT/p) for p in INPUTS}; binary_sha=sha(binary)
    models={s:(CAND_DIR/f"v9_9_3_candidate_seed{s}.alrsr1").resolve() for s in SEEDS}
    model_pins={s:sha(m) for s,m in models.items()}
    require(model_pins[104]==FROZEN,"frozen candidate mismatch")
    gates={s:load_gate(m) for s,m in models.items()}
    work.mkdir(parents=True); stage=work/"fit_input"; stage.mkdir()
    selected=prepare_fit(stage); reg=read(ROOT/SPLITS)
    def fit_one(s):
        rows=capture(binary,models[s],stage,"bank_train,bank_cal,clinc_cal",work/f"fit-{s}.jsonl")
        check_fit_inventory(rows,selected,reg)
        print("fit seed",s,len(rows),flush=True)
        return s,rows
    with ThreadPoolExecutor(max_workers=5) as pool: all_fit=dict(pool.map(fit_one,SEEDS))
    fit={s:[r for r in rows if r["split"]=="bank_train"] for s,rows in all_fit.items()}
    cal={s:[r for r in rows if r["split"]!="bank_train"] for s,rows in all_fit.items()}
    policy=select_policy(fit,cal,gates)
    # Commit the policy before capturing any validation features.
    lock=work/"policy-lock.json"
    with lock.open("x",encoding="utf8") as f:json.dump(policy,f,indent=2,allow_nan=False);f.write("\n")
    lock_sha=sha(lock)
    print("policy locked",lock_sha,"feasible",policy["feasible_policies"],flush=True)
    evaluated={}
    if policy["selected"] is not None:
        def eval_one(s):
            rows=capture(binary,models[s],ROOT,"banking77,clinc150,clinc150_natural_oos",work/f"eval-{s}.jsonl")
            result={}
            for domain,parts in (("bank",{"eval_bank"}),("clinc",{"eval_clinc","eval_natural_oos"})):
                part=[r for r in rows if r["split"] in parts]
                x,eligible=replay(part,gates[s]); h=policy["selected"]
                require(sum(r["group"]=="present" for r in part)==300,"eval positive inventory mismatch")
                require(sum(r["group"]=="absent" for r in part)==(100 if domain=="bank" else 150),"eval negative inventory mismatch")
                result[domain]=dict(baseline=metrics(part,np.asarray([r["accepted"] for r in part])),
                                    shared=metrics(part,eligible&(sigmoid(x@np.asarray(h["weights"])+h["bias"])>=h["threshold"])))
            print("eval seed",s,flush=True)
            return str(s),result
        with ThreadPoolExecutor(max_workers=5) as pool:evaluated=dict(pool.map(eval_one,SEEDS))
    require(sha(lock)==lock_sha and sha(binary)==binary_sha and source_snapshot()==snapshot and
            all(sha(ROOT/p)==h for p,h in pins.items()) and all(sha(models[s])==h for s,h in model_pins.items()),
            "experiment inputs drifted")
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,
                source_snapshot_sha256=snapshot,binary_sha256=binary_sha,base_sha256=FROZEN,
                model_pins=model_pins,input_pins=pins,script_sha256=sha(Path(__file__)),
                train_selected_ids=[r["id"] for r in selected],fit_stage_train_sha256=sha(stage/TRAIN),
                capture_pins={f.name:sha(f) for f in sorted(work.glob("*.jsonl"))+sorted(work.glob("*.log"))},
                policy_lock_sha256=lock_sha,policy=policy,evaluation=evaluated,
                limitations=["Banking77 balanced train only; calibration spans Banking77 and CLINC150.",
                             "CLINC calibration negatives are natural OOS; dropped gold evaluated separately if policy qualifies.",
                             "Existing Rust dumper has local build provenance, not embedded source identity.",
                             "Python replay diagnostic, ranking and hard structural floors unchanged; no artifact activated.",
                             "No evaluation captured if all calibration policies fail constraints."])
    with a.out.open("x",encoding="utf8") as f:json.dump(report,f,indent=2,allow_nan=False);f.write("\n")
    print(json.dumps({"policy":policy,"evaluation":evaluated},indent=1),flush=True)


if __name__=="__main__":
    main()

"""Offline ASSIN2 binary diagnostic baselines, with no pretrained weights.

Fit feature extraction and classifiers on train only. Freeze acceptance
thresholds on calibration before evaluating validation. Never read protected
final data or historical model caches. This is not an ALR runtime artifact.
"""
from __future__ import annotations

import argparse
import json
import math
import re
import sys
from collections import Counter
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, normalized, sha
from v9_9_3_group_assin2 import VERSION, PARTITIONS
from v9_9_3_verify_group_assin2 import verify

SEED = 104
THRESHOLDS = tuple(i / 100 for i in range(50, 100))
MIN_ACCEPTED = 30
TARGET_PRECISION = .90
MODELS = ("hypothesis_only", "structural_pair", "lexical_pair")


def check_probabilities(labels, probabilities):
    if not labels or len(labels) != len(probabilities) or any(y not in (0, 1) for y in labels):
        raise ValueError("invalid label inventory")
    if any(not math.isfinite(p) or not 0 <= p <= 1 for p in probabilities):
        raise ValueError("invalid probability")


def choose_threshold(labels, probabilities, positive):
    check_probabilities(labels, probabilities)
    for threshold in THRESHOLDS:
        accepted = [y for y, p in zip(labels, probabilities) if (p if positive else 1-p) >= threshold and ((p >= .5) == positive)]
        correct = sum(y == int(positive) for y in accepted)
        if len(accepted) >= MIN_ACCEPTED and correct / len(accepted) >= TARGET_PRECISION:
            return dict(threshold=threshold, accepted=len(accepted), correct=correct)
    return dict(threshold=None, accepted=0, correct=0)


def outcome(p, positive_threshold, negative_threshold):
    if p >= .5:
        return 1 if positive_threshold is not None and p >= positive_threshold else None
    return 0 if negative_threshold is not None and 1-p >= negative_threshold else None


def metrics(labels, probabilities, positive_threshold, negative_threshold):
    check_probabilities(labels, probabilities)
    n = len(labels)
    predictions = [int(p >= .5) for p in probabilities]
    selected = [outcome(p, positive_threshold, negative_threshold) for p in probabilities]
    accepted = sum(a is not None for a in selected)
    correct = sum(a == y for a, y in zip(selected, labels))
    positives = sum(y == 1 for y in labels)
    negatives = n - positives
    true_affirm = sum(a == 1 and y == 1 for a, y in zip(selected, labels))
    false_affirm = sum(a == 1 and y == 0 for a, y in zip(selected, labels))
    false_negative = sum(a == 0 and y == 1 for a, y in zip(selected, labels))
    true_negative = sum(a == 0 and y == 0 for a, y in zip(selected, labels))
    ece = 0.
    for i in range(10):
        bucket = [(y,p) for y,p in zip(labels,probabilities) if min(9,int(p*10)) == i]
        if bucket:
            ece += len(bucket)/n * abs(sum(y for y,_ in bucket)/len(bucket)-sum(p for _,p in bucket)/len(bucket))
    return dict(rows=n, accuracy=sum(a == y for a,y in zip(predictions,labels))/n,
                brier=sum((p-y)**2 for y,p in zip(labels,probabilities))/n, ece10=ece,
                accepted=accepted, correct_accepted=correct, coverage=accepted/n,
                selective_accuracy=correct/accepted if accepted else None,
                correct_resolution=correct/n, true_affirm=true_affirm, false_affirm=false_affirm,
                true_negative=true_negative, false_negative=false_negative,
                false_affirm_rate=false_affirm/negatives if negatives else None,
                affirm_precision=true_affirm/(true_affirm+false_affirm) if true_affirm+false_affirm else None,
                entailment_recall=true_affirm/positives if positives else None)


def structural(row):
    a,b = (re.findall(r"\w+", normalized(row[k])) for k in ("premise","hypothesis"))
    x,y = set(a),set(b)
    common = len(x&y)
    neg = {"não","nunca","nem","sem","nenhum","nenhuma","jamais"}
    digits = lambda words: {w for w in words if any(c.isdigit() for c in w)}
    ba,bb = set(zip(a,a[1:])),set(zip(b,b[1:]))
    return [common/max(1,len(x|y)),common/max(1,len(x)),common/max(1,len(y)),
            len(a)/max(1,len(b)),len(b)/max(1,len(a)),len(x-y),len(y-x),
            int(bool(x&neg)),int(bool(y&neg)),int(bool(x&neg)!=bool(y&neg)),
            int(digits(x)!=digits(y)),len(ba&bb)/max(1,len(ba|bb)),int(a==b)]


def labels(rows):
    mapping = {"entailment":1,"none":0}
    return [mapping[row["entailment"]] for row in rows]


def run(root: Path, work: Path):
    import numpy as np
    import scipy
    import sklearn
    import joblib
    from scipy.sparse import csr_matrix, hstack
    from sklearn.feature_extraction.text import TfidfVectorizer
    from sklearn.linear_model import LogisticRegression
    from sklearn.preprocessing import StandardScaler
    from threadpoolctl import threadpool_limits

    if work.exists():
        raise FileExistsError("experiment directory already exists")
    before = verify(root)
    dev = root / "data/datasets/dev_export" / VERSION
    manifest = json.loads((dev/"manifest.json").read_bytes())
    pins = {p: manifest["partitions"][p]["sha256"] for p in PARTITIONS}
    def read(p):
        raw = (dev/f"{p}.jsonl").read_bytes()
        if sha(raw) != pins[p]:
            raise ValueError("partition drift")
        return [json.loads(line) for line in raw.splitlines() if line.strip()]
    train, calibration = read("train"), read("calibration")
    ytrain, ycal = labels(train), labels(calibration)
    work.mkdir(parents=True)
    report = dict(schema=1, development_only=True, formal_qualification=False,
                  promotion_eligible=False, runtime_artifact=False, pretrained_weights=False,
                  seed=SEED, source_manifest_sha256=before["manifest_sha256"], partition_sha256=pins,
                  script_sha256=sha(Path(__file__).read_bytes()), python_version=sys.version.split()[0],
                  dependencies={"numpy":np.__version__,"scipy":scipy.__version__,"sklearn":sklearn.__version__,"joblib":joblib.__version__},
                  protocol=dict(models=MODELS, target_precision=TARGET_PRECISION, min_calibration_accepted=MIN_ACCEPTED,
                                thresholds=THRESHOLDS, logistic_c=1., max_iter=1000, no_validation_selection=True), models={})
    with threadpool_limits(limits=1):
        # Train-only vocabulary, IDF and scaling. Separate hypothesis control
        # vocabulary cannot see the premise, including during fitting.
        word = TfidfVectorizer(ngram_range=(1,2), min_df=2, max_features=20000, sublinear_tf=True)
        char = TfidfVectorizer(analyzer="char", ngram_range=(3,5), min_df=3, max_features=30000, sublinear_tf=True)
        hyp = TfidfVectorizer(ngram_range=(1,2), min_df=2, max_features=20000, sublinear_tf=True)
        text = lambda rows,k: [normalized(row[k]) for row in rows]
        pairs = text(train,"premise")+text(train,"hypothesis")
        word.fit(pairs); char.fit(pairs); hyp.fit(text(train,"hypothesis"))
        scaler = StandardScaler().fit([structural(row) for row in train])
        def matrix(rows, model):
            if model == "hypothesis_only":
                return hyp.transform(text(rows,"hypothesis"))
            base = csr_matrix(scaler.transform([structural(row) for row in rows]))
            if model == "structural_pair":
                return base
            blocks = [base]
            for vectorizer in (word,char):
                a,b = (vectorizer.transform(text(rows,k)) for k in ("premise","hypothesis"))
                difference = a-b
                blocks.extend([a,b,abs(difference),a.multiply(b),difference])
            return hstack(blocks,format="csr")
        fitted = {}
        for name in MODELS:
            clf = LogisticRegression(C=1.,max_iter=1000,random_state=SEED,solver="liblinear")
            clf.fit(matrix(train,name),ytrain)
            pcal = clf.predict_proba(matrix(calibration,name))[:,1].tolist()
            pos,neg = (choose_threshold(ycal,pcal,v) for v in (True,False))
            fitted[name] = (clf,pos,neg,pcal)
        # Serialize fitted state and calibration operating points before loading
        # validation for predictions. The local model contains train vocabulary.
        joblib.dump(dict(models={n: v[0] for n,v in fitted.items()},word=word,char=char,hypothesis=hyp,scaler=scaler,
                         thresholds={n:[v[1],v[2]] for n,v in fitted.items()}), work/"models.joblib",compress=3)
        report["model_sha256"] = sha((work/"models.joblib").read_bytes())
        validation = read("validation")
        yval = labels(validation)
        for name,(clf,pos,neg,pcal) in fitted.items():
            pval = clf.predict_proba(matrix(validation,name))[:,1].tolist()
            raw = dict(calibration=dict(labels=ycal,probabilities=pcal),validation=dict(labels=yval,probabilities=pval),
                       positive_threshold=pos,negative_threshold=neg)
            path = work/f"{name}.json"
            path.write_text(json.dumps(raw,allow_nan=False),encoding="utf-8")
            report["models"][name] = dict(features=int(clf.n_features_in_),positive_calibration=pos,negative_calibration=neg,
                calibration=metrics(ycal,pcal,pos["threshold"],neg["threshold"]),
                validation=metrics(yval,pval,pos["threshold"],neg["threshold"]),prediction_sha256=sha(path.read_bytes()))
    if verify(root) != before or sha((work/"models.joblib").read_bytes()) != report["model_sha256"]:
        raise ValueError("experiment input or model drift")
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work",type=Path,required=True)
    parser.add_argument("--out",type=Path,required=True)
    args = parser.parse_args()
    if args.out.exists():
        parser.error("report exists")
    result = run(ROOT,args.work)
    with args.out.open("x",encoding="utf-8") as stream:
        json.dump(result,stream,indent=2,sort_keys=True,allow_nan=False)
        stream.write("\n")
    print(json.dumps({name:m["validation"] for name,m in result["models"].items()}))

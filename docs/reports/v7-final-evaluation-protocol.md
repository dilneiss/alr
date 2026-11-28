# ALR V7 — Read-Only Final Evaluation Protocol & Maintainer Handoff

> Phase: P0.2–P0.3 Frozen Baselines & Independent Final Evaluator
> Status: Hardened & Ready for Maintainer Execution

---

## 1. Non-Negotiable Isolation Invariants

1. **Zero Dev Leakage:** Development code and experiments read exclusively `data/datasets/dev_export/{banking77,clinc150,assin2}` (`train.jsonl`, `calibration.jsonl`, `validation.jsonl`).
2. **Read-Only Scorer:** `evaluate_submission_manifest` (`crates/alr-models/src/frozen_candidate.rs`) and `alr final-eval` NEVER retrain weights, fit calibrators, tune cutoffs, or mutate `final_test.jsonl`.
3. **Pre-Scoring SHA-256 Integrity:** Every manifest digest, `.artifact.json` wrapper, referenced `.alrcs1` binary, and `.cal.json` artifact is verified via SHA-256 BEFORE opening any unlabeled final test file.
4. **Atomic Single-Shot Partition Ledger:** Repeated evaluation on any `dataset_id` is blocked by `evaluation-ledger.json` unless `--allow-rerun` is explicitly passed by the maintainer.

---

## 2. Supported Frozen Artifact Formats (V5, V6, V7)

* `sparse_linear` — Full sparse word+char+masked linear classifier
* `dense_e5_linear` — E5 embedding linear classifier (optional ONNX feature)
* `noul_binary_sparse` — ASSIN 2 binary entailment classifier (`Entailment` vs `None`)
* `compressed_sparse` / `compressed_binary_ref` — Compact `ALRCS1` sparse/f16/int8 binaries verified by inner binary SHA-256
* `open_world_layered_sparse` — Open-world classifier + `SparseClassCentroids` + optional `PerIntentOvrBank` + frozen `LayeredGateConfig` + `known_intents` scoping (evaluates sibling unknowns honestly as OOD without modifying `final_test.jsonl`)
* `indexed_skill_bank` — Column-indexed shared-feature `IndexedSharedSkillBank`
* `ordinal_score` — Monotonic cumulative-link PAVA `OrdinalScorePredictor` (`format_assin2_ordinal_pair`)

---

## 3. Reported Metrics in `FullFinalEvalReport`

* Classification & Coverage: `raw_agreement`, `selective_accuracy`, `coverage`, `frr`, `macro_f1`, `micro_f1`, `per_class_metrics`, `top_confusions`, `failure_taxonomy`
* Calibration & Selective Prediction: `top_label_ece`, `top_label_brier`, `top_label_nll`, `multiclass_brier_sum`, `multiclass_nll`, `risk_coverage_curve`
* Open-World / Binary: `ood_far`, `ood_precision`, `ood_recall`, `ood_f1`, `auroc`, `aupr`, `roc_auc`, `affirmative_precision`, `affirmative_recall`
* Ordinal STS (`Score`): `ordinal_metrics` (`mae`, `rmse`, `bias`, `spearman_rho`, `kendall_tau`, `exact_agreement`, `within_one_agreement`)
* Compute & Integrity: `latency_p50_us`, `latency_p95_us`, `latency_p99_us`, `mean_us`, `throughput_qps`, `artifact_disk_bytes`, `weight_ram_bytes`, `encoder_calls`, `ci95_accuracy`, `ci95_ece`, `ci95_macro_f1`, `submission_manifest_sha256`, `dataset_manifest_sha256`, `report_sha256`, `immutable_read_only = true`

---

## 4. Exact Maintainer Handoff Command (V6 Frozen Baseline Suite)

To run the single-shot read-only final evaluation on all 10 frozen V6 candidates after verification:

```bash
cargo run -p alr-cli --release -- final-eval \
  --manifest models/frozen/v6/submission-manifest.json \
  --out data/audit/v7/v6-final-eval-maintainer.json
```

(Dev synthetic verification run output stored cleanly in `data/audit/v7/v7-final-eval-dryrun.json` without touching any real `final_test` partition.)

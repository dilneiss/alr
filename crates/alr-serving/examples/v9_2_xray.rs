//! Quick X-ray of feature distributions (`psi_app`, `psi_corr`, `router_feats`, logits)
//! across dev benchmarks on cached `v9_2_diagctx_dim96_seed11` and `v9_2_c9_dim96_seed11`.

#[path = "common/v9_data.rs"]
mod v9_data;

use alr_models::semantic_compiler::SemanticCompilerModel;
use alr_models::semantic_v92::evaluate_v92_with_details;
use std::collections::BTreeMap;
use std::path::Path;
use v9_data::{collect_dev_eval_views, read_json, DescPair, NaturalSplits};

fn pcts(vals: &mut [f64]) -> (f64, f64, f64, f64) {
    if vals.is_empty() {
        return (0.0, 0.0, 0.0, 0.0);
    }
    vals.sort_by(|a, b| a.total_cmp(b));
    let mean = vals.iter().sum::<f64>() / (vals.len() as f64);
    let q25 = vals[vals.len() / 4];
    let q50 = vals[vals.len() / 2];
    let q75 = vals[(vals.len() * 3) / 4];
    (mean, q25, q50, q75)
}

fn main() {
    let model_path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "models/frozen/v9.1/candidates/v9_1_s7_dim64.alrsr1".to_string());
    let raw = std::fs::read(&model_path).expect("read cached model");
    let mut m = SemanticCompilerModel::from_bytes(&raw).expect("decode cached model");
    m.spec.repr_version = alr_models::semantic_compiler::REPR_VERSION_V9_2;
    if let Some(fh) = &m.spec.factorized_heads {
        println!(
            "{model_path} thresholds: app={:.3} corr={:.3} joint={:.3} margin={:.3}",
            fh.app_threshold, fh.corr_threshold, fh.joint_threshold, fh.min_sem_margin
        );
        println!(
            "app_bias={:.3}, app_weights={:?}",
            fh.app_bias,
            fh.app_weights
                .iter()
                .map(|x| (x * 100.0).round() / 100.0)
                .collect::<Vec<_>>()
        );
        println!(
            "app_cons_bias={:.3}, app_cons_weights={:?}",
            fh.app_cons_bias,
            fh.app_cons_weights
                .iter()
                .map(|x| (x * 100.0).round() / 100.0)
                .collect::<Vec<_>>()
        );
    }

    let splits: NaturalSplits = read_json("data/eval/v9/natural_splits.json");
    let bank_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/banking77_descriptions.json");
    let clinc_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/clinc150_descriptions.json");
    let (views, _, _) = collect_dev_eval_views(&splits, &bank_descs, &clinc_descs);

    let mean16 = |xs: &[[f64; 16]]| -> Vec<f64> {
        let n = xs.len().max(1) as f64;
        (0..16)
            .map(|j| ((xs.iter().map(|v| v[j]).sum::<f64>() / n) * 100.0).round() / 100.0)
            .collect()
    };

    for sp in [
        "banking77",
        "clinc150",
        "clinc150_natural_oos",
        "assin2",
        "legacy_en",
        "v92_untouched_en",
        "v92_untouched_pt-BR",
    ] {
        let (ids, miss) = &views[sp];
        let mut id_feats = Vec::new();
        let mut oos_feats = Vec::new();
        for (q, cands, _) in ids.iter().take(120) {
            id_feats.push(evaluate_v92_with_details(&m, q, cands).psi_app);
        }
        for (q, cands) in miss.iter().take(120) {
            oos_feats.push(evaluate_v92_with_details(&m, q, cands).psi_app);
        }
        if !id_feats.is_empty() {
            println!(
                "ID  {:22} (n={:3}) psi_app mean={:?}",
                sp,
                id_feats.len(),
                mean16(&id_feats)
            );
        }
        if !oos_feats.is_empty() {
            println!(
                "OOS {:22} (n={:3}) psi_app mean={:?}",
                sp,
                oos_feats.len(),
                mean16(&oos_feats)
            );
        }
    }
    let _ = (&pcts(&mut Vec::new()), Path::new("."));
}

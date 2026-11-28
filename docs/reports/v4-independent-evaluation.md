# V4 Independent Evaluation

Revision `5e8dc46f2a2b` · Snapshot `5e8dc46f2a2b-f8d4021c22c273ea843324a3`

Status: **blocked** for external datasets · **not evaluated** for the sealed partition.

## 1. Why this is still the weakest part of the evidence

Every number in this round comes from `data/kit_jev_100.json`, a catalog authored alongside
the runtime. It is a legitimate regression suite — it is frozen, hashed and partitioned — but
it is not independent: its option descriptions contain the vocabulary the engine matches, and
the same agent that wrote the heuristics knows the catalog.

The V4 experiments make this concrete: the lexical baseline reaches 53.0% while a real
multilingual encoder reaches 28.2%. On a corpus where descriptions *did not* repeat the test
vocabulary, that ordering could plausibly reverse. Nothing in this round establishes which is
true in the wild.

## 2. What was verified about candidate datasets

Metadata read from the Hugging Face API on 2026-11-27 (not a license legal review):

| Dataset | Hub id | Declared license | Gated | Revision |
|---|---|---|---|---|
| Banking77 | `PolyAI/banking77` | `cc-by-4.0` | no | `1846984189f2bc0ac51c6fc3a600fa9e1714e0c6` |
| CLINC150 | `clinc/clinc_oos` | `cc-by-3.0` | no | `155b9c710419136e17307b80d0a13e68cd46b4ec` |
| MASSIVE | `AmazonScience/massive` | `cc-by-4.0` | no | `ff6bd8e4b27c3543e4f8fe2108f32bb95a6f8740` |

Caveats that must be resolved before downloading or redistributing:

* A mirror's license label does not override upstream terms; the original release notes for
  each dataset must be read.
* MASSIVE ships **pt-PT**, not pt-BR. Any Portuguese number from it must be labelled pt-PT.
* Attribution requirements differ between CC-BY-3.0 and CC-BY-4.0.
* Public pretrained models (e5, MiniLM, mDeBERTa, mDeBERTa-XNLI) were trained before these
  test sets were curated; contamination cannot be excluded. Public-benchmark performance must
  never be described as "unseen".

No external dataset was downloaded in this round. The importer was not written, because
writing one without the data would be untested code.

## 3. Partition discipline

* `dev` (54 apps / 967 checks) — used for every tuning decision in this round.
* `calibration` (13 apps / 260) — fitting calibrators only (V3 artifacts).
* `validation` (8 apps / 144) — used to check, never to fit. Choice weight `w` was selected on
  dev; validation only reported (it lost 1.4 pt).
* `sealed_final` (8 apps / 60) — **SPENT (cannot be reused as blind holdout)**. During V4 runner verification `sealed_final` was accidentally exercised on Noul (`19` checks); all V4 and V5 runners now enforce `if partition == "sealed_final" { continue; }`. Gated by `ALR_ALLOW_SEALED=1` plus an explicit status marker.
  access log. It must be spent once, on a frozen candidate, on a machine without the
  development tree.
* `historical_holdout` — already consulted in V3; reported only for continuity.

### 3.1 Disclosure: the sealed partition was executed once by mistake

The first run of `examples/v4_noul.rs` in this round iterated every catalog app and did not
exclude `sealed_final`. Nineteen sealed `noul` checks were therefore evaluated by the NLI
model and written into `escalated_subset` (their decisions were overwhelmingly "no":
`recall_yes` was 0.0 on that subset).

What that does and does not mean:

* No tuning used the sealed data. The NLI threshold (0.8) was selected on the development
  grid, and the hybrid weight on `dev`; the sealed rows were an output, not an input.
* The partition is nevertheless **no longer unspent**. Anything measured on it from now on is
  a second look, and this round will not present it as a clean holdout.
* The guard is now explicit in both runners (`if partition == "sealed_final" { continue; }`)
  and the artifacts were regenerated without those rows.

Consequence for the next round: a *new* sealed partition must be created (or the existing one
declared as "validation, once-used") before any final claim.

Manifest `data/splits/kit-jev-v2.json`, sha256
`80333dc2b99d887f0a51f1a61b7944bd6a64db68e305e27c4fe3130acf115047`.

## 4. What would make the next round's evidence independent

1. Read upstream terms for Banking77 and import it with a frozen revision, an explicit
   train/dev/test split by **intent-labelled sentence**, and a stored dataset hash.
2. Evaluate the lexical engine, the static encoder (nearest prototype over label names) and
   ALR-with-learning on the same split, reporting accuracy at matched coverage.
3. Build a fresh sealed partition (the v2 one is spent, §3.1) and spend it once, on a frozen
   candidate, publishing that single number.
4. Build a small human-reviewed pt-BR NLI set with at least two reviewers; do not generate it
   with the same teacher that answers the task.

## 5. Honest summary

The round produced real model measurements, which was the stated blocker. It did not produce
independent ones. Any claim of "independent accuracy ≥75%" or "coverage ≥80%" remains
unsupported.

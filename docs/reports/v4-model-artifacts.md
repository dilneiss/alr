# V4 Model Artifacts

Revision: `5e8dc46f2a2b` (HEAD `5e8dc46`) · Worktree snapshot: `5e8dc46f2a2b-f8d4021c22c273ea843324a3`
Date: 2026-11-27 · Engine: `alr-semantic-v4`
Status: **implemented** (artifact manager), **validated** (installed artifacts + numerical equivalence),
**not evaluated** (external datasets).

## 1. What this round changed

V3 reported semantic experiments as blocked because no model artifact was available. That
conclusion was premature for this environment: Hugging Face is reachable and the artifacts
are MIT-licensed. Both models were downloaded through the pinned-revision path, verified
byte-for-byte, and executed on CPU by the Rust runtime.

The runtime still installs *without* weights: `alr models` is the only entry point that
touches the network, and it never runs implicitly.

## 2. Installed artifacts

| Slug | Upstream | Revision | License | Dimensions | Role |
|---|---|---|---|---|---|
| `e5-small` | `intfloat/multilingual-e5-small` | `614241f622f53c4eeff9890bdc4f31cfecc418b3` | MIT | 384 | sentence encoder |
| `minilmv2-l6-mnli` | `MoritzLaurer/multilingual-MiniLMv2-L6-mnli-xnli` | `0a71e92a985b6e1ad1828cf67ce9c459639c1dca` | MIT | 3-way NLI | entailment |
| `mdeberta-mnli` (reference only) | `MoritzLaurer/mDeBERTa-v3-base-mnli-xnli` | `8adb042d524ecd5c26d3e3ba0e3fbcf7e2d0864c` | MIT | 3-way NLI | quality reference |

File checksums (SHA-256, from `models/semantic/*/manifest.json`):

```text
e5-small/model.onnx              ca456c06b3a9505ddfd9131408916dd79290368331e7d76bb621f1cba6bc8665  470268510 B
e5-small/tokenizer.json          0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39   17082730 B
e5-small/config.json             bbb7c1333fc4b3e27fbc9cd5d2070aabcc1d4dfb99917c3633e772f97545a6b6        653 B
e5-small/tokenizer_config.json   a1d6bc8734a6f635dc158508bef000f8e2e5a759c7d92f984b2c86e5ff53425b        443 B
e5-small/special_tokens_map.json d05497f1da52c5e09554c0cd874037a083e1dc1b9cfd48034d1c717f1afc07a7        167 B

minilmv2-l6-mnli/model.onnx      79f8cda2b1230585a95ea0514a6f1bd21c5c986ba0529bb3261213a3e195fa6e  428127016 B
minilmv2-l6-mnli/tokenizer.json  b2116c05e7305eea30394284760789681c5b3440dd4cd9a8c77539da68f9e8a6   17082854 B
minilmv2-l6-mnli/config.json     e08b628c4d46c8601dda34ddb40a7857e5961870b80482382d420db6dfb6e00e        921 B
minilmv2-l6-mnli/tokenizer_config.json 10dd51e1952b6725b3c65edd16411a4ffe97a6f61636f11a7505bcb0bdb6b360 1255 B
minilmv2-l6-mnli/special_tokens_map.json 8c785abebea9ae3257b61681b4e6fd8365ceafde980c21970d001e834cf10835 964 B
```

Manifest digests (canonical, computed by `ModelManifest::compute_sha256`):

```text
e5-small            f21840302e8cdb9b3b21cf8e224104ce5c712a437f292e90c2731e28fc2f7cf9
minilmv2-l6-mnli    34a14add944ebada82df05c067787bceb73891d6b441bc924f25cc79be3ceb89
```

Label order is **not assumed**. `minilmv2-l6-mnli/config.json` declares
`0=entailment, 1=neutral, 2=contradiction`; the manifest copies it and
`NliOnnxBackend` refuses to load a model whose labels it cannot map. The common
assumption `0=contradiction` would have inverted every negation decision.

## 3. Contract enforcement

The encoder contract comes from the model card and is stored in the manifest, not in code
defaults: `query: ` / `passage: ` prefixes, attention-mask mean pooling, L2 normalization,
512-token truncation. Every one of those is load-bearing — mean pooling over the wrong mask
changes every vector silently — so each is verified against a reference implementation.

## 4. Numerical equivalence with the Python reference

`cargo run -p alr-semantic --release --example reference_vectors` emits Rust vectors;
`python scripts/verify_semantic_reference.py` recomputes them with `onnxruntime` +
HF `tokenizers` and compares (`data/audit/v4-reference-equivalence.json`,
sha256 `9ec0162b80a909fa88a7c05212d8b8dfa00dc1b72d09ef68c83b3bce1be78fbe`).

| Quantity | Max absolute difference |
|---|---:|
| embedding components (query) | 2.98e-08 |
| embedding components (passages) | 4.47e-08 |
| cosine identity | 5.96e-08 |
| NLI class probability | 6.53e-08 |

All four NLI labels agree between Rust and the reference on the probe set, including the
negated premise and a Portuguese pair. This establishes that the tokenizer, padding,
attention mask, pooling, prefixing and normalization implemented here are equivalent to the
reference stack; it does not claim the model is correct, only that the plumbing is.

## 5. Model manager

```bash
alr models list
alr models inspect e5-small
alr models verify
alr models download e5-small          # explicit; pinned revision; SHA-256 before rename
alr models import ./offline/e5-small  # air-gapped
alr models remove e5-small
```

Guarantees, each covered by a test:

* a manifest must name a 40-character commit sha (a branch name is rejected);
* `verify` checks presence, byte size and SHA-256 per file;
* `require_verified` refuses to build a session from unverified bytes;
* `download` streams to `*.part`, checks size and digest, then renames — an interrupted
  download cannot leave a plausible half-file;
* `remove` refuses paths outside the configured root;
* weights are not committed (`.gitignore` covers `models/semantic/*/model.onnx`).

## 6. Reproduction

```bash
alr models list && alr models verify
cargo run -p alr-semantic --release --example smoke
cargo run -p alr-semantic --release --example reference_vectors
python scripts/verify_semantic_reference.py
```

## 7. Limitations

* fp32 CPU artifacts: ~487 MB (encoder) and ~445 MB (NLI) on disk, ~1.1 GB for the
  reference mDeBERTa. Quantized exports exist upstream but were not evaluated here.
* `ort` fetches its ONNX Runtime binaries at build time (`download-binaries`), so the first
  build needs network. Offline builds require a vendored runtime path.
* Tokenization uses `tokenizers` with `onig`; `esaxx_fast` is disabled because its static
  CRT cannot link against ONNX Runtime's dynamic CRT on Windows. The pure-Rust Unigram
  fallback produced identical ids in the equivalence check.
* Only x86_64 Windows was exercised. Linux/macOS builds are prepared in CI configuration
  but not validated in this environment.

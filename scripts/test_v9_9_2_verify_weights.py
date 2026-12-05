"""Focused ALRSR1 weight comparison tests: python -m unittest scripts/test_v9_9_2_verify_weights.py"""

import base64
import hashlib
import json
import struct
import tempfile
import unittest
from pathlib import Path

import numpy as np

from scripts import v9_9_2_verify_weights as verifier


def matrix(rows, cols):
    return {
        "rows": rows, "cols": cols, "scales": [0.5] * rows,
        "data": base64.b64encode(bytes([2] * (rows * cols))).decode("ascii"),
    }


def floats(shape):
    if not shape:
        return 1.0
    return np.ones(shape, dtype=np.float32).tolist()


def spec():
    d = td = xd = eh = ch = 2
    layer = {"hidden_dir": 1, "ff_dim": 2}
    lq = {"w_ih_f": (3, d), "w_hh_f": (3, 1),
          "w_ih_b": (3, d), "w_hh_b": (3, 1),
          "proj_o": (d, 2), "ff_w1": (2, d), "ff_w2": (d, 2)}
    lf = {"b_ih_f": (3,), "b_hh_f": (3,),
          "b_ih_b": (3,), "b_hh_b": (3,),
          "proj_o_b": (d,), "ln_gru_g": (d,), "ln_gru_b": (d,),
          "ff_b1": (2,), "ff_b2": (d,), "ln_ff_g": (d,), "ln_ff_b": (d,)}
    layer.update({k: matrix(*shape) for k, shape in lq.items()})
    layer.update({k: floats(shape) for k, shape in lf.items()})
    v95 = {
        "schema": 1, "model_tag": "base", "dim": d, "tok_dim": td,
        "cross_dim": xd, "esim_hidden": eh, "cross_hidden": ch,
        "max_seq_len": 2, "unk_id": 0, "sp_pieces": ["a", "b"],
        "sp_scores": [0.0, 0.0], "layers": [layer], "choice_gate": {},
        "noul_cal": {}, "score_head": {},
        "v96": {"schema": 1, "sent_mean": [], "accept_weights_v96": [],
                "accept_bias_v96": 0.0, "accept_threshold_v96": 0.5,
                "min_pair_app_floor": 0.0, "min_cos_centered_floor": 0.0,
                "platt_a_v96": 1.0, "platt_b_v96": 0.0,
                "w_pair_app": [1.0, 1.0], "b_pair_app": 1.0,
                "noul_cross": {
                    "xa_proj": matrix(xd, d), "xa_bias": floats((xd,)),
                    "esim_w": matrix(eh, 4 * xd), "esim_b": floats((eh,)),
                    "cross_hidden_w": matrix(ch, 4 * eh),
                    "cross_hidden_b": floats((ch,)),
                }},
    }
    q = {"pos_emb": (2, d), "sent_proj": (384, d),
         "tok_proj": (td, d), "xa_proj": (xd, d),
         "esim_w": (eh, 4 * xd), "cross_hidden_w": (ch, 4 * eh)}
    f = {"emb_scale": (), "ln0_g": (d,), "ln0_b": (d,),
         "conv_w": (3 * d,), "conv_b": (d,), "ln1_g": (d,), "ln1_b": (d,),
         "attn_pool_w": (d,), "attn_pool_b": (), "cls_mix": (),
         "sent_bias": (384,), "tok_bias": (td,), "xa_bias": (xd,),
         "esim_b": (eh,), "cross_hidden_b": (ch,),
         "w_cross_choice": (ch,), "b_cross_choice": (),
         "w_nli": (3, ch), "b_nli": (3,),
         "w_cross_score": (ch,), "b_cross_score": ()}
    v95.update({k: matrix(*shape) for k, shape in q.items()})
    v95.update({k: floats(shape) for k, shape in f.items()})
    return {"repr_version": 7, "dim": d, "subword_buckets": 2,
            "subword_scales": [0.5, 0.5], "v95": v95,
            "provenance": {"seed": 11, "epochs": 2000}}


def artifact(path, metadata, *, version=1):
    encoded = json.dumps(metadata, separators=(",", ":")).encode()
    section = struct.pack("<I", len(encoded)) + encoded + bytes([2, 2, 2, 2])
    payload = verifier.MAGIC + struct.pack("<HI", version, len(section)) + section
    path.write_bytes(payload + hashlib.sha256(payload).digest())
    return path


class WeightsVerifierTest(unittest.TestCase):
    def test_metadata_shift_does_not_masquerade_as_learned_parameters(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            base_metadata = spec()
            candidate_metadata = spec()
            candidate_metadata["v95"]["model_tag"] = "new-candidate-name-with-longer-json"
            candidate_metadata["provenance"]["seed"] = 22
            base = verifier.parse_artifact(artifact(root / "base.alrsr1", base_metadata))
            candidate = verifier.parse_artifact(artifact(root / "cand.alrsr1", candidate_metadata))
            self.assertNotEqual(base["sha256"], candidate["sha256"])
            self.assertNotEqual(base["bytes"], candidate["bytes"])
            self.assertEqual(verifier.compare_tensors(base, candidate)["changed_tensor_count"], 0)

            candidate_metadata["v95"]["pos_emb"]["scales"][0] = 0.25
            candidate_metadata["v95"]["conv_b"][0] = 2.0
            changed = verifier.parse_artifact(artifact(root / "changed.alrsr1", candidate_metadata))
            report = verifier.compare_tensors(base, changed)
            self.assertEqual(report["changed_tensor_count"], 2)
            self.assertEqual(report["per_tensor"]["v95.pos_emb"]["scales_changed"], 1)
            self.assertEqual(report["per_tensor"]["v95.pos_emb"]["dequantized_values_changed"], 2)
            self.assertEqual(report["per_tensor"]["v95.conv_b"]["values_changed"], 1)

    def test_invalid_shapes_missing_fields_and_bad_envelope_fail_closed(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "invalid.alrsr1"
            metadata = spec()
            del metadata["v95"]["layers"][0]["ff_w1"]
            with self.assertRaisesRegex(ValueError, "missing=.*ff_w1"):
                verifier.parse_artifact(artifact(path, metadata))
            metadata = spec()
            metadata["v95"]["pos_emb"]["scales"] = [0.5]
            with self.assertRaisesRegex(ValueError, "expected finite float32 shape"):
                verifier.parse_artifact(artifact(path, metadata))
            metadata = spec()
            metadata["v95"]["pos_emb"]["data"] = "AAAA"
            with self.assertRaisesRegex(ValueError, "quantized bytes"):
                verifier.parse_artifact(artifact(path, metadata))
            with self.assertRaisesRegex(ValueError, "unsupported version"):
                verifier.parse_artifact(artifact(path, spec(), version=2))
            artifact(path, spec())
            path.write_bytes(path.read_bytes()[:-1] + b"!")
            with self.assertRaisesRegex(ValueError, "checksum mismatch"):
                verifier.parse_artifact(path)

    def test_missing_evidence_wrong_hash_and_metadata_only_change_fail_closed(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            base = artifact(root / "base.alrsr1", spec())
            base_hash = hashlib.sha256(base.read_bytes()).hexdigest()
            entries = []
            for seed in verifier.SEEDS:
                metadata = spec()
                metadata["provenance"]["seed"] = seed
                metadata["v95"]["model_tag"] = f"v9_9_2_candidate_seed{seed}"
                metadata["v95"]["conv_b"][0] = 2.0
                filename = f"v9_9_2_candidate_seed{seed}.alrsr1"
                path = artifact(root / filename, metadata)
                entries.append({
                    "seed": seed, "status": "success", "steps": 600,
                    "tag": metadata["v95"]["model_tag"],
                    "candidate": f"models/frozen/v9.9.2/candidates/{filename}",
                    "base_model_sha256": base_hash,
                    "candidate_sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
                    "candidate_bytes": path.stat().st_size,
                })
            runs = {
                "round": "v9.9.2", "steps": 600, "seeds": list(verifier.SEEDS),
                "runs": entries, "base_model_sha256": base_hash,
                "base_model_bytes": base.stat().st_size,
            }
            self.assertEqual(verifier.verify(runs, base, root)["status"], "verified")
            entries[0]["candidate_sha256"] = "0" * 64
            report = verifier.verify(runs, base, root)
            self.assertEqual(report["status"], "failed")
            self.assertIn("SHA-256", report["candidates"]["22"]["error"])
            entries[0]["candidate_sha256"] = hashlib.sha256(
                (root / "v9_9_2_candidate_seed22.alrsr1").read_bytes()
            ).hexdigest()
            metadata_only = spec()
            metadata_only["provenance"]["seed"] = 22
            metadata_only["provenance"]["epochs"] = 2001
            metadata_only["v95"]["model_tag"] = "v9_9_2_candidate_seed22"
            candidate_path = root / "v9_9_2_candidate_seed22.alrsr1"
            artifact(candidate_path, metadata_only)
            entries[0]["candidate_sha256"] = hashlib.sha256(candidate_path.read_bytes()).hexdigest()
            entries[0]["candidate_bytes"] = candidate_path.stat().st_size
            report = verifier.verify(runs, base, root)
            self.assertEqual(report["status"], "failed")
            self.assertIn("no dequantized/floating", report["candidates"]["22"]["error"])
            entries.pop()
            self.assertEqual(verifier.verify(runs, base, root)["status"], "failed")
            self.assertEqual(verifier.verify({}, base, root)["status"], "failed")


if __name__ == "__main__":
    unittest.main()

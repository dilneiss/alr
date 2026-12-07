"""Prepare an isolated full-engine candidate without mutating the Rust workspace."""
from pathlib import Path
import hashlib
import json

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "crates/alr-perception/src/cctv.rs"
OUT = ROOT / "target/c128-cctv-engine"


def candidate(source):
    old = "        if w == 0 || h == 0 {\n            return Vec::new();\n        }"
    new = """        let Some(expected_len) = w.checked_mul(h).and_then(|n| n.checked_mul(4)) else {
            return Vec::new();
        };
        if w == 0 || h == 0 || current_frame.data.len() != expected_len {
            return Vec::new();
        }"""
    assert source.count(old) == 1
    source = source.replace(old, new)
    start = source.index("        let mut x = 0usize;", source.index("let mut total_motion_pixels"))
    end = source.index("        // Se não houve nenhum pixel", start)
    old_scan = source[start:end]
    body_start = old_scan.index("            let dr = ")
    body_end = old_scan.index("\n            x += 1;", body_start)
    body = old_scan[body_start:body_end].rstrip()
    body = "\n".join("    " + line for line in body.splitlines())
    scan = """        for (y, (curr_row, prev_row)) in current_frame.data.chunks_exact(w * 4)
            .zip(prev.data.chunks_exact(w * 4)).enumerate() {
            if self.motion_threshold != 0 && curr_row == prev_row {
                continue;
            }
            let gy_offset = (y >> 2) * grid_w;
            let (curr_chunks, _) = curr_row.as_chunks::<4>();
            let (prev_chunks, _) = prev_row.as_chunks::<4>();
            for (x, (curr_px, prev_px)) in curr_chunks.iter().zip(prev_chunks).enumerate() {
""" + body + "\n            }\n        }\n\n"
    return source[:start] + scan + source[end:]


def main():
    raw = SOURCE.read_bytes()
    OUT.mkdir(parents=True, exist_ok=False)
    generated = candidate(raw.decode('utf8').replace('\r\n', '\n')).encode('utf8')
    (OUT / 'candidate.rs').write_bytes(generated)
    (OUT / 'baseline.rs').write_bytes(raw)
    print(json.dumps(dict(baseline_sha256=hashlib.sha256(raw).hexdigest(),
                          candidate_sha256=hashlib.sha256(generated).hexdigest())))


if __name__ == '__main__':
    main()

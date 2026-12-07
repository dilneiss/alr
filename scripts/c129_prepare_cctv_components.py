"""Stage a bounded-neighbor traversal experiment outside the Rust workspace."""
from pathlib import Path
import hashlib
import json

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / 'crates/alr-perception/src/cctv.rs'
OUT = ROOT / 'target/c129-cctv-components'


def candidate(source):
    start = source.index('                    for dy in -1i32..=1 {')
    end = source.index('\n                }\n\n                if comp_motion_count', start)
    replacement = '''                    // The center cell is already visited. Clipping the
                    // rectangle once avoids signed bounds checks per neighbor.
                    for ny in cy.saturating_sub(1)..=(cy + 1).min(grid_h - 1) {
                        let row_start = ny * grid_w;
                        for nx in cx.saturating_sub(1)..=(cx + 1).min(grid_w - 1) {
                            let n_idx = row_start + nx;
                            if self.cell_info[n_idx].count > 0 && !self.visited_cells[n_idx] {
                                self.visited_cells[n_idx] = true;
                                queue.push_back((nx, ny));
                            }
                        }
                    }'''
    return source[:start] + replacement + source[end:]


if __name__ == '__main__':
    raw = SOURCE.read_bytes()
    generated = candidate(raw.decode('utf8').replace('\r\n', '\n')).encode('utf8')
    OUT.mkdir(parents=True, exist_ok=False)
    (OUT / 'baseline.rs').write_bytes(raw)
    (OUT / 'candidate.rs').write_bytes(generated)
    print(json.dumps(dict(baseline_sha256=hashlib.sha256(raw).hexdigest(),
                          candidate_sha256=hashlib.sha256(generated).hexdigest())))

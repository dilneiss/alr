//! C152 research-only ALRLT001 parser and pretokenized scoring probe.
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, env, fs, hint::black_box, io::{self, Write}, time::Instant};

type Result<T> = std::result::Result<T, String>;
const MAX_BYTES: usize = 32 * 1024 * 1024;
const MIX: f64 = 0.25;

fn check(ok: bool, msg: &str) -> Result<()> {
    if ok { Ok(()) } else { Err(msg.into()) }
}
struct Cursor<'a> { data: &'a [u8], pos: usize }
impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or("offset overflow")?;
        let result = self.data.get(self.pos..end).ok_or("truncated artifact")?;
        self.pos = end;
        Ok(result)
    }
    fn u16(&mut self) -> Result<usize> { Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()) as usize) }
    fn u32(&mut self) -> Result<usize> { Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()) as usize) }
    fn f64(&mut self) -> Result<f64> { Ok(f64::from_le_bytes(self.take(8)?.try_into().unwrap())) }
    fn word(&mut self) -> Result<String> {
        let n = self.u16()?;
        check((1..=4096).contains(&n), "token length")?;
        let w = std::str::from_utf8(self.take(n)?).map_err(|_| "invalid UTF-8")?;
        // The caller supplies the Python-normalized tokens; no Rust casefold claim.
        check(w.chars().all(|c| c.is_alphanumeric() || c == '_'), "unsupported token")?;
        Ok(w.into())
    }
    fn probability(&mut self) -> Result<f64> {
        let v = self.f64()?;
        check(v.is_finite() && v > 0.0 && v <= 1.0, "invalid probability")?;
        Ok(v)
    }
}
struct Model {
    bg: Vec<f64>,
    query: BTreeMap<String, usize>,
    desc: BTreeMap<String, Vec<(usize, f64)>>,
}
impl Model {
    fn load(data: &[u8]) -> Result<Self> {
        check((60..=MAX_BYTES).contains(&data.len()), "artifact length")?;
        let (body, digest) = data.split_at(data.len() - 32);
        check(&Sha256::digest(body)[..] == digest, "checksum")?;
        let mut c = Cursor { data: body, pos: 0 };
        check(c.take(8)? == b"ALRLT001", "magic")?;
        let (nq, nd, ne) = (c.u32()?, c.u32()?, c.u32()?);
        check((1..=100_000).contains(&nq) && (1..=100_000).contains(&nd) && (1..=1_000_000).contains(&ne) && c.f64()? == MIX, "header")?;
        let mut query = BTreeMap::new();
        let mut bg = Vec::with_capacity(nq);
        for i in 0..nq {
            let w = c.word()?;
            check(query.last_key_value().is_none_or(|(prev, _)| prev < &w), "query token order")?;
            query.insert(w, i);
            bg.push(c.probability()?);
        }
        check((bg.iter().sum::<f64>() - 1.0).abs() < 1e-9, "background normalization")?;
        let mut desc = BTreeMap::new();
        let mut seen = 0;
        for _ in 0..nd {
            let w = c.word()?;
            let n = c.u32()?;
            check(desc.last_key_value().is_none_or(|(prev, _)| prev < &w) && n > 0 && n <= nq && n <= ne - seen, "channel header")?;
            let mut row: Vec<(usize, f64)> = Vec::with_capacity(n);
            for _ in 0..n {
                let i = c.u32()?;
                check(i < nq && row.last().is_none_or(|(prev, _)| *prev < i), "edge order")?;
                row.push((i, c.probability()?));
            }
            check((row.iter().map(|(_, v)| v).sum::<f64>() - 1.0).abs() < 1e-9, "channel normalization")?;
            desc.insert(w, row);
            seen += n;
        }
        check(seen == ne && c.pos == body.len(), "edge count or trailing data")?;
        Ok(Self { bg, query, desc })
    }

    fn score(&self, query: &str, desc: &str) -> f64 {
        let q: Vec<_> = query.split_whitespace().collect();
        let mut words: Vec<_> = desc.split_whitespace().collect();
        words.sort_unstable();
        words.dedup();
        if q.is_empty() || words.is_empty() { return 0.0; }
        let channels: Vec<_> = words.iter().map(|w| self.desc.get(*w)).collect();
        let mut score = 0.0;
        for word in &q {
            let Some(&idx) = self.query.get(*word) else { continue };
            let bg = self.bg[idx];
            let mass = channels.iter().map(|channel| match channel {
                None => bg,
                Some(row) => row.binary_search_by_key(&idx, |(i, _)| *i).map_or(0.0, |j| row[j].1),
            }).sum::<f64>() / channels.len() as f64;
            score += ((MIX * bg + (1.0 - MIX) * mass) / bg).ln();
        }
        score / q.len() as f64
    }
}
fn run() -> Result<()> {
    let args: Vec<_> = env::args().collect();
    check(args.len() == 3 || args.len() == 2, "usage: probe artifact [pairs.tsv]")?;
    check(fs::metadata(&args[1]).map_err(|e| e.to_string())?.len() <= MAX_BYTES as u64, "artifact too large")?;
    let bytes = fs::read(&args[1]).map_err(|e| e.to_string())?;
    let start = Instant::now();
    let model = Model::load(&bytes)?;
    let load_us = start.elapsed().as_secs_f64() * 1e6;
    drop(bytes);
    if args.len() == 2 { return Ok(()); }
    check(fs::metadata(&args[2]).map_err(|e| e.to_string())?.len() <= MAX_BYTES as u64, "pair file too large")?;
    let text = fs::read_to_string(&args[2]).map_err(|e| e.to_string())?;
    let pairs: Vec<_> = text.lines().map(|line| line.split_once('\t').ok_or("missing tab")).collect::<std::result::Result<_, _>>()?;
    check(!pairs.is_empty() && pairs.len() <= 100_000, "invalid pair count")?;
    let scores: Vec<_> = pairs.iter().map(|(q,d)| model.score(q,d)).collect();
    check(scores.iter().all(|v| v.is_finite()), "nonfinite score")?;
    let mut times = Vec::new();
    for _ in 0..7 {
        let start = Instant::now();
        for (q,d) in &pairs { black_box(model.score(black_box(q),black_box(d))); }
        times.push(start.elapsed().as_secs_f64() * 1e6 / pairs.len() as f64);
    }
    let mut out = io::BufWriter::new(io::stdout().lock());
    writeln!(out, "load_us\t{load_us:.9}").map_err(|e| e.to_string())?;
    writeln!(out, "batch_us_per_pair\t{}", times.iter().map(|v| format!("{v:.9}")).collect::<Vec<_>>().join(",")).map_err(|e| e.to_string())?;
    for score in scores { writeln!(out, "{score:.17e}").map_err(|e| e.to_string())?; }
    out.flush().map_err(|e| e.to_string())?;
    Ok(())
}
fn main() {
    if let Err(error) = run() { eprintln!("{error}"); std::process::exit(1); }
}

//! Bundles the Kit JEV app sources into the binary so the Playground can start
//! every interactive work and model frontend even when the executable runs
//! outside a repository checkout.

use flate2::write::GzEncoder;
use flate2::Compression;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            if matches!(
                name.as_ref(),
                "node_modules" | ".git" | "data-runtime" | "__pycache__" | "target"
            ) {
                continue;
            }
            collect_files(&path, out);
        } else if path.is_file() && name != ".DS_Store" {
            out.push(path);
        }
    }
}

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let repo_root = manifest.join("../..");
    let kit_root = repo_root.join("examples/kit-jev");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap_or_default());
    let bundle_path = out_dir.join("kit_jev_sources.bin.gz");

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", kit_root.join("apps").display());
    println!(
        "cargo:rerun-if-changed={}",
        kit_root.join("shared").display()
    );

    let mut files = Vec::new();
    collect_files(&kit_root.join("apps"), &mut files);
    collect_files(&kit_root.join("shared"), &mut files);
    files.sort();

    let file = File::create(&bundle_path).expect("create Kit JEV source bundle");
    let mut encoder = GzEncoder::new(BufWriter::new(file), Compression::best());
    encoder
        .write_all(b"ALRKS1\0")
        .expect("write Kit JEV bundle magic");
    for path in files {
        let Ok(relative) = path.strip_prefix(&kit_root) else {
            continue;
        };
        let relative = relative
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        let data = std::fs::read(&path).expect("read Kit JEV source file");
        encoder
            .write_all(&(relative.len() as u32).to_le_bytes())
            .expect("write Kit JEV path length");
        encoder
            .write_all(&(data.len() as u64).to_le_bytes())
            .expect("write Kit JEV data length");
        encoder
            .write_all(relative.as_bytes())
            .expect("write Kit JEV path");
        encoder.write_all(&data).expect("write Kit JEV source data");
    }
    encoder.finish().expect("finish Kit JEV source bundle");
}

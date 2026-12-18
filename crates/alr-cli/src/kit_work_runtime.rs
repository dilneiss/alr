//! Managed local runtime for every Kit JEV app (17 interactive works and 83
//! decision-model frontends).
//!
//! Each app runs in Node on a loopback port with its own data directory and a
//! temporary Playground session for `POST /v1/decide`. The Playground proxies the
//! app on the same origin so it stays embedded in the Playground page, including
//! when the Playground is reached through a remote host.

use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::net::TcpListener;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const EMBEDDED_SOURCES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/kit_jev_sources.bin.gz"));

struct RunningKitWork {
    child: Child,
    port: u16,
    session: String,
    proxy_url: String,
}

pub struct KitWorkRuntime {
    playground_port: u16,
    source_root: Result<PathBuf, String>,
    base_dir: PathBuf,
    works: Mutex<HashMap<String, RunningKitWork>>,
    cancelled: Mutex<HashSet<String>>,
}

fn find_source_root() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(configured) = std::env::var("ALR_KIT_WORK_ROOT") {
        if !configured.trim().is_empty() {
            candidates.push(PathBuf::from(configured));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        for ancestor in cwd.ancestors().take(5) {
            candidates.push(ancestor.to_path_buf());
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            for ancestor in parent.ancestors().take(6) {
                candidates.push(ancestor.to_path_buf());
            }
        }
    }
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    for candidate in candidates {
        if candidate.join("examples/kit-jev/apps").is_dir()
            && candidate.join("examples/kit-jev/shared").is_dir()
        {
            return candidate.canonicalize().ok().or(Some(candidate));
        }
    }
    None
}

fn bundle_fingerprint(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn read_u32(bytes: &[u8], cursor: &mut usize) -> Result<u32, String> {
    let end = cursor
        .checked_add(4)
        .filter(|end| *end <= bytes.len())
        .ok_or_else(|| "truncated Kit JEV source bundle".to_string())?;
    let value = u32::from_le_bytes(bytes[*cursor..end].try_into().unwrap_or([0; 4]));
    *cursor = end;
    Ok(value)
}

fn read_u64(bytes: &[u8], cursor: &mut usize) -> Result<u64, String> {
    let end = cursor
        .checked_add(8)
        .filter(|end| *end <= bytes.len())
        .ok_or_else(|| "truncated Kit JEV source bundle".to_string())?;
    let value = u64::from_le_bytes(bytes[*cursor..end].try_into().unwrap_or([0; 8]));
    *cursor = end;
    Ok(value)
}

/// Extracts the embedded Kit JEV sources once per binary fingerprint into the
/// runtime data directory. This keeps the Playground usable from a standalone
/// binary or any working directory outside the repository checkout.
fn extract_embedded_sources(base_dir: &Path) -> Result<PathBuf, String> {
    let target = base_dir.join("kit_sources");
    let marker = target.join(".bundle-fingerprint");
    let fingerprint = format!("{:016x}", bundle_fingerprint(EMBEDDED_SOURCES));
    if target.join("examples/kit-jev/apps").is_dir()
        && std::fs::read_to_string(&marker).ok().as_deref() == Some(fingerprint.as_str())
    {
        return Ok(target);
    }
    let _ = std::fs::remove_dir_all(&target);
    std::fs::create_dir_all(&target).map_err(|error| {
        format!("could not create the embedded Kit JEV source directory: {error}")
    })?;
    let mut decoder = flate2::read::GzDecoder::new(EMBEDDED_SOURCES);
    let mut archive = Vec::new();
    decoder
        .read_to_end(&mut archive)
        .map_err(|error| format!("could not decompress the embedded Kit JEV sources: {error}"))?;
    if !archive.starts_with(b"ALRKS1\0") {
        return Err("invalid embedded Kit JEV source bundle".to_string());
    }
    let mut cursor = 7usize;
    while cursor < archive.len() {
        let path_len = read_u32(&archive, &mut cursor)? as usize;
        let data_len = read_u64(&archive, &mut cursor)? as usize;
        let path_end = cursor
            .checked_add(path_len)
            .filter(|end| *end <= archive.len())
            .ok_or_else(|| "truncated Kit JEV source path".to_string())?;
        let relative = std::str::from_utf8(&archive[cursor..path_end])
            .map_err(|_| "invalid Kit JEV source path encoding".to_string())?;
        cursor = path_end;
        let data_end = cursor
            .checked_add(data_len)
            .filter(|end| *end <= archive.len())
            .ok_or_else(|| "truncated Kit JEV source data".to_string())?;
        let relative_path = Path::new(relative);
        if relative_path.is_absolute()
            || relative_path
                .components()
                .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Err(format!(
                "unsafe path in embedded Kit JEV sources: {relative}"
            ));
        }
        let destination = target.join("examples/kit-jev").join(relative_path);
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                format!("could not create embedded Kit JEV source folder: {error}")
            })?;
        }
        std::fs::write(&destination, &archive[cursor..data_end]).map_err(|error| {
            format!("could not write embedded Kit JEV source {relative}: {error}")
        })?;
        cursor = data_end;
    }
    std::fs::write(&marker, fingerprint)
        .map_err(|error| format!("could not write the Kit JEV bundle marker: {error}"))?;
    Ok(target)
}

fn is_valid_work_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn readiness_client() -> Result<&'static reqwest::Client, String> {
    static CLIENT: std::sync::OnceLock<Result<reqwest::Client, String>> =
        std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .timeout(Duration::from_millis(1500))
                .build()
                .map_err(|error| format!("could not create the readiness client: {error}"))
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn free_loopback_port() -> Result<u16, String> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .map_err(|error| format!("could not reserve a loopback port: {error}"))?;
    listener
        .local_addr()
        .map(|addr| addr.port())
        .map_err(|error| format!("could not read the loopback port: {error}"))
}

impl KitWorkRuntime {
    pub fn new(playground_port: u16, data_dir: &std::path::Path) -> Self {
        let base_dir = data_dir.join("kit_work_runtime");
        let _ = std::fs::create_dir_all(&base_dir);
        let source_root = find_source_root()
            .ok_or_else(|| "no Kit JEV checkout found".to_string())
            .or_else(|_| extract_embedded_sources(&base_dir));
        Self {
            playground_port,
            source_root,
            base_dir,
            works: Mutex::new(HashMap::new()),
            cancelled: Mutex::new(HashSet::new()),
        }
    }

    fn require_work_script(&self, id: &str) -> Result<(PathBuf, bool), String> {
        if !is_valid_work_id(id) {
            return Err("invalid kit work id".to_string());
        }
        let catalog = crate::kit_jev::load_catalog().map_err(|error| {
            format!("could not load the Kit JEV catalog to validate the work: {error}")
        })?;
        let app = catalog
            .apps
            .iter()
            .find(|app| app.id == id)
            .ok_or_else(|| format!("unknown Kit JEV app: {id}"))?;
        let root = self
            .source_root
            .as_ref()
            .map_err(|error| format!("Kit JEV work sources are unavailable: {error}"))?;
        let script = if app.modelo {
            root.join("examples")
                .join("kit-jev")
                .join("apps")
                .join("modelos")
                .join("server.mjs")
        } else {
            root.join("examples")
                .join("kit-jev")
                .join("apps")
                .join(id)
                .join("server.mjs")
        };
        if !script.is_file() {
            return Err(format!(
                "Kit JEV work source not found: {}",
                script.display()
            ));
        }
        Ok((script, app.modelo))
    }

    /// Data directory owned by one managed work. Tests write small local
    /// fixtures (for example a cached video record) inside this directory.
    pub fn work_data_dir(&self, id: &str) -> PathBuf {
        self.base_dir.join(id)
    }

    /// Returns the loopback port of a running work for same-origin proxying.
    pub fn running_port(&self, id: &str) -> Option<u16> {
        if !is_valid_work_id(id) {
            return None;
        }
        self.reap_stale(id);
        self.works.lock().get(id).map(|work| work.port)
    }

    fn release_work(&self, mut work: RunningKitWork) {
        let _ = work.child.kill();
        let _ = work.child.wait();
        crate::playground_server::revoke_internal_playground_session(&work.session);
    }

    fn reap_stale(&self, id: &str) {
        let stale = {
            let mut works = self.works.lock();
            let is_stale = match works.get_mut(id) {
                Some(work) => !matches!(work.child.try_wait(), Ok(None)),
                None => false,
            };
            if is_stale {
                works.remove(id)
            } else {
                None
            }
        };
        if let Some(work) = stale {
            self.release_work(work);
        }
    }

    /// Starts one Kit JEV app if it is not running and returns its local and proxied URLs.
    pub async fn start(&self, id: &str) -> Result<Value, String> {
        let (script, is_model) = self.require_work_script(id)?;
        self.reap_stale(id);
        self.cancelled.lock().remove(id);
        let proxy_url = if is_model {
            format!("/__kit_work/{id}/{id}/")
        } else {
            format!("/__kit_work/{id}/")
        };
        if let Some(work) = self.works.lock().get(id) {
            return Ok(json!({
                "ok": true,
                "id": id,
                "already_running": true,
                "url": proxy_url.clone(),
                "proxy_url": proxy_url,
                "local_url": format!("http://127.0.0.1:{}/", work.port),
                "port": work.port,
                "gateway_url": format!("http://127.0.0.1:{}", self.playground_port),
                "provider": "ALR local"
            }));
        }

        let port = free_loopback_port()?;
        let work_dir = self.base_dir.join(id);
        std::fs::create_dir_all(&work_dir)
            .map_err(|error| format!("could not create the work data directory: {error}"))?;
        if id == "comentarios" {
            crate::kit_work_tests::ensure_comentarios_fixture(self, id)?;
        }
        let log_path = work_dir.join("work.log");
        let log = std::fs::File::create(&log_path)
            .map_err(|error| format!("could not create the work log: {error}"))?;
        let log_err = log
            .try_clone()
            .map_err(|error| format!("could not clone the work log handle: {error}"))?;

        let session = crate::playground_server::create_internal_playground_session();
        let gateway_url = format!("http://127.0.0.1:{}", self.playground_port);
        let mut command = Command::new("node");
        command.arg(&script);
        if let Ok(root) = &self.source_root {
            command.current_dir(root);
        }
        for (key, _) in std::env::vars_os() {
            let upper = key.to_string_lossy().to_ascii_uppercase();
            if upper.starts_with("ALR_")
                || upper == "JEV_GATEWAY_URL"
                || upper == "JEV_GATEWAY_TOKEN"
                || upper == "JEV_GATEWAY_COOKIE"
            {
                command.env_remove(key);
            }
        }
        command.env("PORT", port.to_string());
        command.env("DATA_DIR", &work_dir);
        command.env("JEV_GATEWAY_URL", &gateway_url);
        command.env(
            "JEV_GATEWAY_COOKIE",
            format!("alr_playground_session={session}"),
        );
        command.stdin(Stdio::null());
        command.stdout(Stdio::from(log));
        command.stderr(Stdio::from(log_err));
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                crate::playground_server::revoke_internal_playground_session(&session);
                return Err(format!(
                    "could not start Node for work {id}: {error}. Install Node.js and keep it on PATH."
                ));
            }
        };

        let client = readiness_client()?;
        let health_url = format!("http://127.0.0.1:{port}/healthz");
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    crate::playground_server::revoke_internal_playground_session(&session);
                    return Err(format!(
                        "work {id} exited during startup with {status}; log: {}",
                        log_path.display()
                    ));
                }
                Ok(None) => {}
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    crate::playground_server::revoke_internal_playground_session(&session);
                    return Err(format!("could not check work {id} startup: {error}"));
                }
            }
            if let Ok(response) = client.get(&health_url).send().await {
                if response.status().is_success() {
                    break;
                }
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                crate::playground_server::revoke_internal_playground_session(&session);
                return Err(format!(
                    "work {id} did not become healthy within 15 seconds; log: {}",
                    log_path.display()
                ));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        let local_url = format!("http://127.0.0.1:{port}/");
        let work = RunningKitWork {
            child,
            port,
            session,
            proxy_url: proxy_url.clone(),
        };
        let replaced = {
            let mut works = self.works.lock();
            if self.cancelled.lock().remove(id) {
                drop(works);
                self.release_work(work);
                return Err(format!("work {id} was stopped before it finished starting"));
            }
            works.insert(id.to_string(), work)
        };
        if let Some(old) = replaced {
            self.release_work(old);
        }
        Ok(json!({
            "ok": true,
            "id": id,
            "already_running": false,
            "url": proxy_url.clone(),
            "proxy_url": proxy_url,
            "local_url": local_url,
            "port": port,
            "gateway_url": gateway_url,
            "provider": "ALR local"
        }))
    }

    pub fn status(&self, id: &str) -> Result<Value, String> {
        if !is_valid_work_id(id) {
            return Err("invalid kit work id".to_string());
        }
        self.reap_stale(id);
        let works = self.works.lock();
        if let Some(work) = works.get(id) {
            return Ok(json!({
                "ok": true,
                "id": id,
                "running": true,
                "url": work.proxy_url.clone(),
                "proxy_url": work.proxy_url.clone(),
                "local_url": format!("http://127.0.0.1:{}/", work.port),
                "port": work.port,
                "provider": "ALR local"
            }));
        }
        Ok(json!({ "ok": true, "id": id, "running": false }))
    }

    pub fn stop(&self, id: &str) -> Result<Value, String> {
        if !is_valid_work_id(id) {
            return Err("invalid kit work id".to_string());
        }
        let mut works = self.works.lock();
        let removed = works.remove(id);
        let stopped = removed.is_some();
        if !stopped {
            self.cancelled.lock().insert(id.to_string());
        }
        drop(works);
        if let Some(work) = removed {
            self.release_work(work);
        }
        Ok(json!({ "ok": true, "id": id, "stopped": stopped }))
    }
}

impl Drop for KitWorkRuntime {
    fn drop(&mut self) {
        let works: Vec<RunningKitWork> = std::mem::take(&mut *self.works.lock())
            .into_values()
            .collect();
        for work in works {
            self.release_work(work);
        }
    }
}

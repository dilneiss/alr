//! Revocation ledger, external checkpoint authority, and fail-closed restore quarantine (ALR V8.9).
//!
//! Guarantees that restoring a pre-revocation or stale backup cannot silently reactivate
//! revoked artifacts, revoked digests, revoked skills, or older generations:
//! - Monotonic revocation sequences (`revocation_seq`), explicit `restore_generation`, and
//!   `latest_generation` are tracked across both local storage (`revocation-ledger.jsonl` +
//!   `revocation-checkpoint.json`) and an optional external independent authority directory
//!   (`ALR_REVOCATION_AUTHORITY_DIR`) located outside the backed-up data directory.
//! - Local checksums/HMAC inside a backup directory cannot by themselves detect rollback of the
//!   entire directory; `AuthorityMode` reports explicitly whether an independent authority verified
//!   the state or whether only local tamper-evident state is present.
//! - Any discrepancy, missing ledger for prior state, corrupt checkpoint/HMAC, tenant mismatch,
//!   unavailable required authority, interrupted revocation/import marker, or revoked digest
//!   triggers fail-closed `RestoreStatus::Quarantined` until an authenticated Admin executes
//!   `POST /v1/artifacts/restore/reconcile`.

use alr_models::durable::{append_line, write_atomic};
use alr_models::knowledge_artifact::{now_iso8601, read_artifact_bounded, sha256_hex};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub const REVOCATION_LEDGER_FILE: &str = "revocation-ledger.jsonl";
pub const REVOCATION_CHECKPOINT_FILE: &str = "revocation-checkpoint.json";
pub const REVOCATION_PENDING_FILE: &str = "revocation-pending.json";
pub const IMPORT_INPROGRESS_FILE: &str = "import-inprogress.json";
pub const AUTHORITY_LEDGER_FILE: &str = "authority-ledger.jsonl";
pub const AUTHORITY_CHECKPOINT_FILE: &str = "authority-checkpoint.json";
pub const GENESIS_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";
const MAX_LEDGER_BYTES: usize = 64 * 1024 * 1024;
const MAX_CHECKPOINT_BYTES: usize = 64 * 1024 * 1024;
const MAX_INTENT_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RevocationKind {
    Artifact,
    Skill,
    LearningCandidate,
    Capability,
    ContinualAdapter,
    RestoreReconcile,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RevocationEntry {
    pub schema: u32,
    pub seq: u64,
    pub tenant: String,
    pub kind: RevocationKind,
    pub target_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_version: Option<u32>,
    pub generation: u64,
    pub restore_generation: u64,
    pub revoked_by: String,
    pub revoked_at: String,
    pub reason: String,
    pub prev_entry_hash: String,
    pub entry_hash: String,
}

impl RevocationEntry {
    fn compute_hash(&self) -> String {
        let canonical = json!({
            "schema": self.schema,
            "seq": self.seq,
            "tenant": self.tenant,
            "kind": self.kind,
            "target_id": self.target_id,
            "artifact_id": self.artifact_id,
            "sha256": self.sha256,
            "skill_id": self.skill_id,
            "skill_version": self.skill_version,
            "generation": self.generation,
            "restore_generation": self.restore_generation,
            "revoked_by": self.revoked_by,
            "revoked_at": self.revoked_at,
            "reason": self.reason,
            "prev_entry_hash": self.prev_entry_hash,
        });
        sha256_hex(canonical.to_string().as_bytes())
    }
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RevocationCheckpoint {
    pub schema: u32,
    pub tenant: String,
    pub authority_id: String,
    pub authority_configured: bool,
    pub revocation_seq: u64,
    pub restore_generation: u64,
    pub latest_generation: u64,
    pub ledger_tip_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_artifact_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_artifact_sha256: Option<String>,
    #[serde(default)]
    pub revoked_digests: BTreeSet<String>,
    #[serde(default)]
    pub revoked_artifact_ids: BTreeSet<String>,
    #[serde(default)]
    pub revoked_skill_ids: BTreeSet<String>,
    #[serde(default)]
    pub revoked_candidate_ids: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub latest_continual_generation: u64,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub revoked_continual_digests: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub revoked_continual_ids: BTreeSet<String>,
    /// Exact inventory of durable dataset registrations, including their trust
    /// state. Absent on legacy checkpoints; never implicitly adopt an inventory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dataset_inventory_sha256: Option<String>,
    pub updated_at: String,
    pub updated_by: String,
    pub checkpoint_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hmac_sha256: Option<String>,
}

impl RevocationCheckpoint {
    fn empty(tenant: &str, authority_id: &str, authority_configured: bool) -> Self {
        let mut cp = Self {
            schema: 1,
            tenant: tenant.to_string(),
            authority_id: authority_id.to_string(),
            authority_configured,
            revocation_seq: 0,
            restore_generation: 0,
            latest_generation: 0,
            ledger_tip_hash: GENESIS_HASH.to_string(),
            active_artifact_id: None,
            active_artifact_sha256: None,
            revoked_digests: BTreeSet::new(),
            revoked_artifact_ids: BTreeSet::new(),
            revoked_skill_ids: BTreeSet::new(),
            revoked_candidate_ids: BTreeSet::new(),
            latest_continual_generation: 0,
            revoked_continual_digests: BTreeSet::new(),
            revoked_continual_ids: BTreeSet::new(),
            dataset_inventory_sha256: None,
            updated_at: now_iso8601(),
            updated_by: "system".to_string(),
            checkpoint_sha256: String::new(),
            hmac_sha256: None,
        };
        cp.checkpoint_sha256 = cp.compute_sha256();
        cp
    }

    pub fn compute_sha256(&self) -> String {
        let mut canonical = if self.latest_continual_generation == 0
            && self.revoked_continual_digests.is_empty()
            && self.revoked_continual_ids.is_empty()
        {
            json!({
                "schema": self.schema,
                "tenant": self.tenant,
                "authority_id": self.authority_id,
                "authority_configured": self.authority_configured,
                "revocation_seq": self.revocation_seq,
                "restore_generation": self.restore_generation,
                "latest_generation": self.latest_generation,
                "ledger_tip_hash": self.ledger_tip_hash,
                "active_artifact_id": self.active_artifact_id,
                "active_artifact_sha256": self.active_artifact_sha256,
                "revoked_digests": self.revoked_digests,
                "revoked_artifact_ids": self.revoked_artifact_ids,
                "revoked_skill_ids": self.revoked_skill_ids,
                "revoked_candidate_ids": self.revoked_candidate_ids,
                "updated_at": self.updated_at,
                "updated_by": self.updated_by,
            })
        } else {
            json!({
                "schema": self.schema,
                "tenant": self.tenant,
                "authority_id": self.authority_id,
                "authority_configured": self.authority_configured,
                "revocation_seq": self.revocation_seq,
                "restore_generation": self.restore_generation,
                "latest_generation": self.latest_generation,
                "ledger_tip_hash": self.ledger_tip_hash,
                "active_artifact_id": self.active_artifact_id,
                "active_artifact_sha256": self.active_artifact_sha256,
                "revoked_digests": self.revoked_digests,
                "revoked_artifact_ids": self.revoked_artifact_ids,
                "revoked_skill_ids": self.revoked_skill_ids,
                "revoked_candidate_ids": self.revoked_candidate_ids,
                "latest_continual_generation": self.latest_continual_generation,
                "revoked_continual_digests": self.revoked_continual_digests,
                "revoked_continual_ids": self.revoked_continual_ids,
                "updated_at": self.updated_at,
                "updated_by": self.updated_by,
            })
        };
        if let Some(digest) = &self.dataset_inventory_sha256 {
            canonical["dataset_inventory_sha256"] = json!(digest);
        }
        sha256_hex(canonical.to_string().as_bytes())
    }

    fn seal(&mut self, hmac_key: Option<&str>) {
        self.checkpoint_sha256 = self.compute_sha256();
        self.hmac_sha256 =
            hmac_key.map(|key| hmac_sha256_hex(key.as_bytes(), self.checkpoint_sha256.as_bytes()));
    }

    fn verify(&self, expected_tenant: &str, hmac_key: Option<&str>) -> Result<(), String> {
        if self.schema != 1 {
            return Err(format!(
                "unsupported revocation checkpoint schema {}",
                self.schema
            ));
        }
        if self.tenant != expected_tenant {
            return Err(format!(
                "revocation checkpoint tenant `{}` does not match configured tenant `{expected_tenant}`",
                self.tenant
            ));
        }
        if self.ledger_tip_hash.len() != 64
            || !self
                .ledger_tip_hash
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err("invalid checkpoint ledger digest syntax".into());
        }
        if hmac_key.is_none() && self.hmac_sha256.is_some() {
            return Err("signed checkpoint requires its configured HMAC key".into());
        }
        if let Some(digest) = &self.dataset_inventory_sha256 {
            if hmac_key.is_none()
                || digest.len() != 64
                || !digest
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Err("dataset inventory requires an authenticated canonical digest".into());
            }
        }
        let expected_sha = self.compute_sha256();
        if self.checkpoint_sha256 != expected_sha {
            return Err("revocation checkpoint SHA-256 verification failed".to_string());
        }
        if let Some(key) = hmac_key {
            let expected_hmac = hmac_sha256_hex(key.as_bytes(), expected_sha.as_bytes());
            let provided = self
                .hmac_sha256
                .as_deref()
                .ok_or_else(|| "revocation checkpoint missing required HMAC".to_string())?;
            if !constant_time_eq(provided.as_bytes(), expected_hmac.as_bytes()) {
                return Err("revocation checkpoint HMAC verification failed".to_string());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingRevocationIntent {
    pub schema: u32,
    pub tenant: String,
    pub kind: RevocationKind,
    pub target_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    pub generation_before: u64,
    pub started_at: String,
    pub actor: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingImportIntent {
    pub schema: u32,
    pub tenant: String,
    pub artifact_id: String,
    pub sha256: String,
    pub started_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthorityMode {
    IndependentAuthority,
    LocalOnlyNoExternalAuthority,
    AuthorityUnavailable,
}

impl AuthorityMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::IndependentAuthority => "independent_authority",
            Self::LocalOnlyNoExternalAuthority => "local_only_no_external_authority",
            Self::AuthorityUnavailable => "authority_unavailable",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum RestoreStatus {
    Verified,
    Quarantined { reasons: Vec<String> },
}

#[derive(Debug, Clone)]
pub struct StartupContext<'a> {
    pub tenant: &'a str,
    pub registry_tenant: Option<&'a str>,
    pub registry_generation: u64,
    pub registry_has_prior_state: bool,
    pub active_artifact_id: Option<&'a str>,
    pub active_artifact_sha256: Option<&'a str>,
    pub previous_artifact_id: Option<&'a str>,
    pub previous_artifact_sha256: Option<&'a str>,
    pub blob_integrity_errors: &'a [String],
    pub active_skill_ids: &'a [String],
    pub active_learning_candidate_ids: &'a [String],
}

#[derive(Debug)]
pub struct RevocationGuard {
    tenant: String,
    local_root: PathBuf,
    authority_dir: Option<PathBuf>,
    require_authority: bool,
    authority_id: String,
    hmac_key: Option<String>,
    inner: Mutex<RevocationState>,
}

#[derive(Debug, Clone)]
struct RevocationState {
    authority_mode: AuthorityMode,
    restore_status: RestoreStatus,
    checkpoint: RevocationCheckpoint,
    ledger: Vec<RevocationEntry>,
    authority_checkpoint: Option<RevocationCheckpoint>,
    authority_ledger: Vec<RevocationEntry>,
}

impl RevocationGuard {
    pub fn open(
        local_root: &Path,
        authority_dir: Option<PathBuf>,
        require_authority: bool,
        authority_id: String,
        hmac_key: Option<String>,
        ctx: &StartupContext<'_>,
    ) -> Self {
        let local_ledger_path = local_root.join(REVOCATION_LEDGER_FILE);
        let local_cp_path = local_root.join(REVOCATION_CHECKPOINT_FILE);
        let pending_rev_path = local_root.join(REVOCATION_PENDING_FILE);
        let pending_import_path = local_root.join(IMPORT_INPROGRESS_FILE);

        let mut reasons: Vec<String> = Vec::new();
        for err in ctx.blob_integrity_errors {
            reasons.push(err.clone());
        }

        if let Some(reg_tenant) = ctx.registry_tenant {
            if reg_tenant != ctx.tenant {
                reasons.push(format!(
                    "registry tenant `{reg_tenant}` does not match runtime tenant `{}`",
                    ctx.tenant
                ));
            }
        }

        if pending_import_path.exists() {
            reasons.push(
                "incomplete artifact import marker detected (`import-inprogress.json`)".to_string(),
            );
        }
        if has_stray_temp_files(local_root) || has_stray_temp_files(&local_root.join("blobs")) {
            reasons.push(
                "incomplete temporary blob/registry files found in artifact directory".to_string(),
            );
        }

        let mut pending_revocation: Option<PendingRevocationIntent> = None;
        if pending_rev_path.exists() {
            reasons.push(
                "interrupted revocation persistence detected (`revocation-pending.json`)"
                    .to_string(),
            );
            match read_pending_intent(&pending_rev_path, ctx.tenant) {
                Ok(intent) => pending_revocation = Some(intent),
                Err(error) => reasons.push(error),
            }
        }

        let local_cp_existed = local_cp_path.exists();
        let local_ledger_existed = local_ledger_path.exists();
        if local_cp_existed != local_ledger_existed {
            reasons.push(
                "incomplete local revocation history; checkpoint and ledger must coexist".into(),
            );
        }
        let mut local_ledger: Vec<RevocationEntry> = Vec::new();
        let mut local_checkpoint: Option<RevocationCheckpoint> = None;

        if ctx.registry_has_prior_state && (!local_cp_existed || !local_ledger_existed) {
            reasons.push(
                "missing local revocation ledger or checkpoint for non-empty artifact registry"
                    .to_string(),
            );
        }

        if local_ledger_existed {
            match read_and_verify_ledger(&local_ledger_path, ctx.tenant) {
                Ok(entries) => local_ledger = entries,
                Err(err) => reasons.push(format!("local revocation ledger invalid: {err}")),
            }
        }
        if local_cp_existed {
            match read_and_verify_checkpoint(&local_cp_path, ctx.tenant, hmac_key.as_deref()) {
                Ok(cp) => {
                    if cp.authority_id != authority_id
                        || cp.authority_configured != authority_dir.is_some()
                    {
                        reasons.push(
                            "local checkpoint authority identity/configuration mismatch".into(),
                        );
                    }
                    if let Err(err) = verify_checkpoint_matches_ledger(&cp, &local_ledger) {
                        reasons.push(format!("local checkpoint vs ledger mismatch: {err}"));
                    }
                    local_checkpoint = Some(cp);
                }
                Err(err) => reasons.push(format!("local revocation checkpoint invalid: {err}")),
            }
        }

        let mut checkpoint = local_checkpoint.clone().unwrap_or_else(|| {
            RevocationCheckpoint::empty(ctx.tenant, &authority_id, authority_dir.is_some())
        });

        if let Some(intent) = &pending_revocation {
            if intent.kind != RevocationKind::Capability {
                if let Some(sha) = &intent.sha256 {
                    checkpoint.revoked_digests.insert(sha.clone());
                }
            }
            match intent.kind {
                RevocationKind::Artifact => {
                    checkpoint
                        .revoked_artifact_ids
                        .insert(intent.target_id.clone());
                }
                RevocationKind::Skill => {
                    checkpoint
                        .revoked_skill_ids
                        .insert(intent.target_id.clone());
                }
                RevocationKind::LearningCandidate => {
                    checkpoint
                        .revoked_candidate_ids
                        .insert(intent.target_id.clone());
                }
                RevocationKind::ContinualAdapter => {
                    checkpoint
                        .revoked_continual_ids
                        .insert(intent.target_id.clone());
                    if let Some(sha) = &intent.sha256 {
                        checkpoint.revoked_continual_digests.insert(sha.clone());
                    }
                }
                RevocationKind::Capability => {}
                RevocationKind::RestoreReconcile => {}
            }
        }

        // Cross-check registry generation / active identity against verified local checkpoint.
        if local_cp_existed && ctx.registry_generation < checkpoint.latest_generation {
            reasons.push(format!(
                "restored registry generation {} lags local checkpoint generation {}",
                ctx.registry_generation, checkpoint.latest_generation
            ));
        }
        if let Some(active_id) = ctx.active_artifact_id {
            if checkpoint.revoked_artifact_ids.contains(active_id) {
                reasons.push(format!(
                    "restored active artifact `{active_id}` is listed as revoked in local ledger"
                ));
            }
        }
        if let Some(active_sha) = ctx.active_artifact_sha256 {
            if checkpoint.revoked_digests.contains(active_sha) {
                reasons.push(format!(
                    "restored active artifact digest `{active_sha}` is blacklisted as revoked"
                ));
            }
        }
        if let Some(prev_id) = ctx.previous_artifact_id {
            if checkpoint.revoked_artifact_ids.contains(prev_id) {
                reasons.push(format!(
                    "restored rollback target `{prev_id}` is listed as revoked"
                ));
            }
        }
        if let Some(prev_sha) = ctx.previous_artifact_sha256 {
            if checkpoint.revoked_digests.contains(prev_sha) {
                reasons.push(format!(
                    "restored rollback digest `{prev_sha}` is listed as revoked"
                ));
            }
        }

        // Independent authority verification.
        let mut authority_mode = if authority_dir.is_some() {
            AuthorityMode::IndependentAuthority
        } else {
            AuthorityMode::LocalOnlyNoExternalAuthority
        };
        let mut auth_cp: Option<RevocationCheckpoint> = None;
        let mut auth_ledger: Vec<RevocationEntry> = Vec::new();

        if require_authority && authority_dir.is_none() {
            authority_mode = AuthorityMode::AuthorityUnavailable;
            reasons.push(
                "independent revocation authority is required (`ALR_REVOCATION_REQUIRE_AUTHORITY=true`) but not configured"
                    .to_string(),
            );
        } else if let Some(auth_root) = &authority_dir {
            let tenant_auth_dir = auth_root.join(ctx.tenant);
            let auth_cp_path = tenant_auth_dir.join(AUTHORITY_CHECKPOINT_FILE);
            let auth_ledger_path = tenant_auth_dir.join(AUTHORITY_LEDGER_FILE);
            let prior_expected = ctx.registry_has_prior_state
                || local_cp_existed
                || local_ledger_existed
                || local_checkpoint
                    .as_ref()
                    .is_some_and(|c| c.authority_configured);

            if !auth_root.exists() {
                authority_mode = AuthorityMode::AuthorityUnavailable;
                if require_authority || prior_expected {
                    reasons.push(format!(
                        "independent revocation authority `{}` is unavailable (unverified restore)",
                        auth_root.display()
                    ));
                }
            } else if !auth_cp_path.exists() && (prior_expected || auth_ledger_path.exists()) {
                authority_mode = AuthorityMode::AuthorityUnavailable;
                reasons.push(format!(
                    "independent revocation authority checkpoint missing at `{}` for existing/restored state",
                    auth_cp_path.display()
                ));
            } else if !auth_cp_path.exists() {
                // Clean first boot against a live authority mount; genesis checkpoint is written below.
            } else {
                if auth_ledger_path.exists() {
                    match read_and_verify_ledger(&auth_ledger_path, ctx.tenant) {
                        Ok(entries) => auth_ledger = entries,
                        Err(err) => {
                            authority_mode = AuthorityMode::AuthorityUnavailable;
                            reasons.push(format!("independent authority ledger corrupted: {err}"));
                        }
                    }
                } else {
                    authority_mode = AuthorityMode::AuthorityUnavailable;
                    reasons.push("independent authority ledger file is missing".to_string());
                }
                match read_and_verify_checkpoint(&auth_cp_path, ctx.tenant, hmac_key.as_deref()) {
                    Ok(cp) => {
                        if cp.authority_id != authority_id || !cp.authority_configured {
                            reasons.push(
                                "independent checkpoint authority identity/configuration mismatch"
                                    .into(),
                            );
                        }
                        if let Err(err) = verify_checkpoint_matches_ledger(&cp, &auth_ledger) {
                            authority_mode = AuthorityMode::AuthorityUnavailable;
                            reasons.push(format!("authority checkpoint vs ledger mismatch: {err}"));
                        } else {
                            // Anti-rollback comparisons between authoritative external state and local backup.
                            if cp.revocation_seq > checkpoint.revocation_seq {
                                reasons.push(format!(
                                    "restored revocation_seq ({}) lags independent authority ({}); pre-revocation backup rejected",
                                    checkpoint.revocation_seq, cp.revocation_seq
                                ));
                            }
                            if cp.restore_generation > checkpoint.restore_generation {
                                reasons.push(format!(
                                    "restored restore_generation ({}) is older than authority checkpoint ({})",
                                    checkpoint.restore_generation, cp.restore_generation
                                ));
                            }
                            if cp.latest_generation > checkpoint.latest_generation
                                || cp.latest_generation > ctx.registry_generation
                            {
                                reasons.push(format!(
                                    "restored generation (local={} registry={}) is older than authority generation ({})",
                                    checkpoint.latest_generation, ctx.registry_generation, cp.latest_generation
                                ));
                            }
                            if cp.ledger_tip_hash != checkpoint.ledger_tip_hash {
                                reasons.push(format!(
                                    "revocation ledger tip hash mismatch against independent authority (local={} authority={})",
                                    &checkpoint.ledger_tip_hash[..12],
                                    &cp.ledger_tip_hash[..12],
                                ));
                            }
                            if let Some(active_id) = ctx.active_artifact_id {
                                if cp.revoked_artifact_ids.contains(active_id) {
                                    reasons.push(format!(
                                        "restored active artifact `{active_id}` was revoked in independent authority"
                                    ));
                                }
                            }
                            if let Some(active_sha) = ctx.active_artifact_sha256 {
                                if cp.revoked_digests.contains(active_sha) {
                                    reasons.push(format!(
                                        "restored active artifact digest `{active_sha}` was revoked in independent authority"
                                    ));
                                }
                            }
                            if let Some(prev_id) = ctx.previous_artifact_id {
                                if cp.revoked_artifact_ids.contains(prev_id) {
                                    reasons.push(format!(
                                        "restored rollback target `{prev_id}` was revoked in independent authority"
                                    ));
                                }
                            }
                            if let Some(prev_sha) = ctx.previous_artifact_sha256 {
                                if cp.revoked_digests.contains(prev_sha) {
                                    reasons.push(format!(
                                        "restored rollback digest `{prev_sha}` was revoked in independent authority"
                                    ));
                                }
                            }
                            for skill_id in ctx.active_skill_ids {
                                if cp.revoked_skill_ids.contains(skill_id) {
                                    reasons.push(format!(
                                        "restored active skill `{skill_id}` was revoked in independent authority"
                                    ));
                                }
                            }
                            for cand_id in ctx.active_learning_candidate_ids {
                                if cp.revoked_candidate_ids.contains(cand_id) {
                                    reasons.push(format!(
                                        "restored active learning candidate `{cand_id}` was revoked in independent authority"
                                    ));
                                }
                            }
                            auth_cp = Some(cp);
                        }
                    }
                    Err(err) => {
                        authority_mode = AuthorityMode::AuthorityUnavailable;
                        reasons.push(format!("independent authority checkpoint invalid: {err}"));
                    }
                }
            }
        }

        // Check active skills/candidates against local checkpoint too.
        for skill_id in ctx.active_skill_ids {
            if checkpoint.revoked_skill_ids.contains(skill_id) {
                reasons.push(format!(
                    "restored active skill `{skill_id}` is marked revoked in local ledger"
                ));
            }
        }
        for cand_id in ctx.active_learning_candidate_ids {
            if checkpoint.revoked_candidate_ids.contains(cand_id) {
                reasons.push(format!(
                    "restored active learning candidate `{cand_id}` is marked revoked in local ledger"
                ));
            }
        }

        let mut restore_status = if reasons.is_empty() {
            RestoreStatus::Verified
        } else {
            RestoreStatus::Quarantined { reasons }
        };

        // Only initialize empty local/authority files on a genuinely clean cold start.
        if matches!(restore_status, RestoreStatus::Verified)
            && !local_cp_existed
            && !local_ledger_existed
            && !ctx.registry_has_prior_state
        {
            checkpoint.seal(hmac_key.as_deref());
            let init = (|| -> Result<(), String> {
                let bytes = checkpoint_bytes(&checkpoint)?;
                if let Some(auth_root) = &authority_dir {
                    if auth_root.exists() {
                        let dir = auth_root.join(ctx.tenant);
                        let cp = dir.join(AUTHORITY_CHECKPOINT_FILE);
                        let ledger = dir.join(AUTHORITY_LEDGER_FILE);
                        if auth_cp.is_none() {
                            if cp.try_exists().map_err(|e| e.to_string())?
                                || ledger.try_exists().map_err(|e| e.to_string())?
                            {
                                return Err(
                                    "authority history appeared during initialization".into()
                                );
                            }
                            write_atomic(&ledger, b"").map_err(|e| e.to_string())?;
                            write_atomic(&cp, &bytes).map_err(|e| e.to_string())?;
                            auth_cp = Some(checkpoint.clone());
                        }
                    }
                }
                if local_cp_path.try_exists().map_err(|e| e.to_string())?
                    || local_ledger_path.try_exists().map_err(|e| e.to_string())?
                {
                    return Err("local history appeared during initialization".into());
                }
                write_atomic(&local_ledger_path, b"").map_err(|e| e.to_string())?;
                write_atomic(&local_cp_path, &bytes).map_err(|e| e.to_string())?;
                Ok(())
            })();
            if let Err(error) = init {
                restore_status = RestoreStatus::Quarantined {
                    reasons: vec![format!("genesis persistence failed: {error}")],
                };
            }
        }

        Self {
            tenant: ctx.tenant.to_string(),
            local_root: local_root.to_path_buf(),
            authority_dir,
            require_authority,
            authority_id,
            hmac_key,
            inner: Mutex::new(RevocationState {
                authority_mode,
                restore_status,
                checkpoint,
                ledger: local_ledger,
                authority_checkpoint: auth_cp,
                authority_ledger: auth_ledger,
            }),
        }
    }

    pub fn is_quarantined(&self) -> bool {
        matches!(
            self.inner.lock().restore_status,
            RestoreStatus::Quarantined { .. }
        )
    }

    pub fn quarantine_reasons(&self) -> Vec<String> {
        match &self.inner.lock().restore_status {
            RestoreStatus::Verified => Vec::new(),
            RestoreStatus::Quarantined { reasons } => reasons.clone(),
        }
    }

    pub fn flag_quarantine(&self, reason: String) {
        let mut guard = self.inner.lock();
        match &mut guard.restore_status {
            RestoreStatus::Verified => {
                guard.restore_status = RestoreStatus::Quarantined {
                    reasons: vec![reason],
                };
            }
            RestoreStatus::Quarantined { reasons } => {
                if !reasons.contains(&reason) {
                    reasons.push(reason);
                }
            }
        }
    }

    pub fn status_json(&self) -> Value {
        let guard = self.inner.lock();
        let (state_str, reasons) = match &guard.restore_status {
            RestoreStatus::Verified => ("verified", Vec::new()),
            RestoreStatus::Quarantined { reasons } => ("quarantined", reasons.clone()),
        };
        json!({
            "state": state_str,
            "reasons": reasons,
            "authority_mode": guard.authority_mode.as_str(),
            "authority_required": self.require_authority,
            "authority_id": self.authority_id,
            "revocation_seq": guard.checkpoint.revocation_seq,
            "restore_generation": guard.checkpoint.restore_generation,
            "latest_generation": guard.checkpoint.latest_generation,
            "ledger_tip_hash": guard.checkpoint.ledger_tip_hash,
            "revoked_digests_count": guard.checkpoint.revoked_digests.len(),
            "revoked_artifacts_count": guard.checkpoint.revoked_artifact_ids.len(),
            "revoked_skills_count": guard.checkpoint.revoked_skill_ids.len(),
            "rollback_protection": match guard.authority_mode {
                AuthorityMode::IndependentAuthority => "external_checkpoint_verified",
                AuthorityMode::LocalOnlyNoExternalAuthority => "local_only_no_external_authority",
                AuthorityMode::AuthorityUnavailable => "authority_unavailable_fail_closed",
            }
        })
    }

    pub fn revocation_seq(&self) -> u64 {
        self.inner.lock().checkpoint.revocation_seq
    }

    pub fn restore_generation(&self) -> u64 {
        self.inner.lock().checkpoint.restore_generation
    }

    pub fn check_digest_or_id_revoked(
        &self,
        artifact_id: Option<&str>,
        sha256: Option<&str>,
    ) -> Option<String> {
        let guard = self.inner.lock();
        if let Some(sha) = sha256 {
            if guard.checkpoint.revoked_digests.contains(sha)
                || guard
                    .authority_checkpoint
                    .as_ref()
                    .is_some_and(|c| c.revoked_digests.contains(sha))
            {
                return Some(format!(
                    "artifact digest `{sha}` was permanently revoked and cannot be imported or activated under any identifier"
                ));
            }
        }
        if let Some(id) = artifact_id {
            if guard.checkpoint.revoked_artifact_ids.contains(id)
                || guard
                    .authority_checkpoint
                    .as_ref()
                    .is_some_and(|c| c.revoked_artifact_ids.contains(id))
            {
                return Some(format!(
                    "artifact identifier `{id}` was previously revoked and cannot be reactivated"
                ));
            }
        }
        None
    }

    pub fn check_skill_revoked(&self, skill_id: &str) -> bool {
        let guard = self.inner.lock();
        guard.checkpoint.revoked_skill_ids.contains(skill_id)
            || guard
                .authority_checkpoint
                .as_ref()
                .is_some_and(|c| c.revoked_skill_ids.contains(skill_id))
    }

    pub fn begin_import_intent(&self, artifact_id: &str, sha256: &str) -> std::io::Result<()> {
        let intent = PendingImportIntent {
            schema: 1,
            tenant: self.tenant.clone(),
            artifact_id: artifact_id.to_string(),
            sha256: sha256.to_string(),
            started_at: now_iso8601(),
        };
        let bytes = serde_json::to_vec_pretty(&intent).map_err(std::io::Error::other)?;
        write_atomic(&self.local_root.join(IMPORT_INPROGRESS_FILE), &bytes)
    }

    pub fn finish_import_intent(&self) {
        let _ = std::fs::remove_file(self.local_root.join(IMPORT_INPROGRESS_FILE));
    }

    pub fn begin_revocation_intent(
        &self,
        kind: RevocationKind,
        target_id: &str,
        sha256: Option<&str>,
        generation_before: u64,
        actor: &str,
        reason: &str,
    ) -> std::io::Result<()> {
        let intent = PendingRevocationIntent {
            schema: 1,
            tenant: self.tenant.clone(),
            kind,
            target_id: target_id.to_string(),
            sha256: sha256.map(str::to_string),
            generation_before,
            started_at: now_iso8601(),
            actor: actor.to_string(),
            reason: reason.to_string(),
        };
        let bytes = serde_json::to_vec_pretty(&intent).map_err(std::io::Error::other)?;
        let path = self.local_root.join(REVOCATION_PENDING_FILE);
        if path.try_exists()? || bytes.len() > MAX_INTENT_BYTES {
            return Err(std::io::Error::other(
                "pending revocation already exists or exceeds ceiling",
            ));
        }
        write_atomic(&path, &bytes)
    }

    pub fn finish_revocation_intent(&self) {
        let _ = std::fs::remove_file(self.local_root.join(REVOCATION_PENDING_FILE));
    }

    pub fn revoked_continual_sets(&self) -> (BTreeSet<String>, BTreeSet<String>) {
        let guard = self.inner.lock();
        let mut digests = guard.checkpoint.revoked_continual_digests.clone();
        let mut ids = guard.checkpoint.revoked_continual_ids.clone();
        if let Some(auth) = &guard.authority_checkpoint {
            digests.extend(auth.revoked_continual_digests.iter().cloned());
            ids.extend(auth.revoked_continual_ids.iter().cloned());
        }
        (digests, ids)
    }

    /// Record a non-revocation continual semantic generation transition into checkpoints.
    pub fn record_continual_generation_transition(
        &self,
        generation: u64,
        actor: &str,
    ) -> Result<(), String> {
        let mut guard = self.inner.lock();
        guard.checkpoint.latest_continual_generation =
            guard.checkpoint.latest_continual_generation.max(generation);
        guard.checkpoint.updated_at = now_iso8601();
        guard.checkpoint.updated_by = actor.to_string();
        guard.checkpoint.seal(self.hmac_key.as_deref());
        self.persist_checkpoints_locked(&guard)
    }

    /// Check a registry inventory against both authenticated checkpoint copies.
    /// Legacy empty inventories need no pin; nonempty legacy inventories are
    /// deliberately not adopted automatically. Local-only deployments cannot
    /// detect a coordinated restore of both registry and local checkpoint.
    pub(crate) fn verify_dataset_inventory(&self, digest: Option<&str>) -> Result<(), String> {
        let guard = self.inner.lock();
        self.verify_inventory_locked(&guard, digest)
    }

    fn verify_inventory_locked(
        &self,
        state: &RevocationState,
        digest: Option<&str>,
    ) -> Result<(), String> {
        let mismatch = || {
            "dataset inventory differs from its authority binding; restore matching registry/checkpoints or explicitly migrate offline".to_string()
        };
        if state.checkpoint.dataset_inventory_sha256.as_deref() != digest {
            return Err(mismatch());
        }
        if state
            .authority_checkpoint
            .as_ref()
            .is_some_and(|cp| cp.dataset_inventory_sha256.as_deref() != digest)
        {
            return Err(mismatch());
        }
        let local = self.local_root.join(REVOCATION_CHECKPOINT_FILE);
        let mut paths = vec![local];
        if let Some(root) = &self.authority_dir {
            paths.push(root.join(&self.tenant).join(AUTHORITY_CHECKPOINT_FILE));
        }
        for path in paths {
            match read_and_verify_checkpoint(&path, &self.tenant, self.hmac_key.as_deref()) {
                Ok(cp) if cp.dataset_inventory_sha256.as_deref() != digest => {
                    return Err(mismatch())
                }
                Ok(_) => {}
                Err(error) if digest.is_some() => {
                    return Err(format!("cannot verify bound dataset inventory: {error}"))
                }
                Err(_) => {}
            }
        }
        Ok(())
    }

    /// Called under the artifact lifecycle lock before publishing registry
    /// changes. An interrupted commit never authorizes the older inventory.
    pub(crate) fn bind_dataset_inventory(
        &self,
        old: Option<&str>,
        new: &str,
        actor: &str,
    ) -> Result<(), String> {
        let mut guard = self.inner.lock();
        self.verify_inventory_locked(&guard, old)?;
        let local = read_and_verify_checkpoint(
            &self.local_root.join(REVOCATION_CHECKPOINT_FILE),
            &self.tenant,
            self.hmac_key.as_deref(),
        )?;
        if local != guard.checkpoint {
            return Err("local authority changed before dataset inventory commit".into());
        }
        if self.hmac_key.as_deref().is_none_or(str::is_empty)
            || new.len() != 64
            || !new
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err("dataset inventory requires authenticated digest".into());
        }
        let mut cp = guard.checkpoint.clone();
        cp.dataset_inventory_sha256 = Some(new.into());
        cp.updated_at = now_iso8601();
        cp.updated_by = actor.into();
        cp.seal(self.hmac_key.as_deref());
        let result = (|| -> Result<(), String> {
            let bytes = checkpoint_bytes(&cp)?;
            if let Some(root) = &self.authority_dir {
                let path = root.join(&self.tenant).join(AUTHORITY_CHECKPOINT_FILE);
                let existing =
                    read_and_verify_checkpoint(&path, &self.tenant, self.hmac_key.as_deref())?;
                if existing != guard.checkpoint {
                    return Err("independent dataset inventory authority mismatch".into());
                }
                write_atomic(&path, &bytes).map_err(|e| e.to_string())?;
            }
            write_atomic(&self.local_root.join(REVOCATION_CHECKPOINT_FILE), &bytes)
                .map_err(|e| e.to_string())?;
            Ok(())
        })();
        if result.is_err() {
            guard.restore_status = RestoreStatus::Quarantined {
                reasons: vec!["dataset inventory commit incomplete".into()],
            };
            return result;
        }
        guard.checkpoint = cp.clone();
        if self.authority_dir.is_some() {
            guard.authority_checkpoint = Some(cp);
        }
        Ok(())
    }

    pub fn check_continual_revoked(
        &self,
        adapter_id: Option<&str>,
        bank_sha256: Option<&str>,
    ) -> Option<String> {
        let guard = self.inner.lock();
        if let Some(sha) = bank_sha256 {
            if guard.checkpoint.revoked_continual_digests.contains(sha)
                || guard
                    .authority_checkpoint
                    .as_ref()
                    .is_some_and(|c| c.revoked_continual_digests.contains(sha))
            {
                return Some(format!(
                    "continual semantic adapter digest `{sha}` was revoked and cannot be reactivated"
                ));
            }
        }
        if let Some(id) = adapter_id {
            if guard.checkpoint.revoked_continual_ids.contains(id)
                || guard
                    .authority_checkpoint
                    .as_ref()
                    .is_some_and(|c| c.revoked_continual_ids.contains(id))
            {
                return Some(format!(
                    "continual semantic adapter `{id}` was revoked and cannot be reactivated"
                ));
            }
        }
        None
    }

    /// Verify continual semantic store generation & active adapters at startup against local
    /// and external authority checkpoints, flagging fail-closed quarantine on stale backups or
    /// revoked continual adapters.
    pub fn verify_continual_startup(
        &self,
        continual_generation: u64,
        has_continual_state: bool,
        active_adapters: &[(String, String, String, u64)],
    ) {
        let guard = self.inner.lock();
        let mut new_reasons = Vec::new();
        if guard.checkpoint.latest_continual_generation > continual_generation {
            new_reasons.push(format!(
                "restored continual semantic generation ({continual_generation}) lags local checkpoint ({})",
                guard.checkpoint.latest_continual_generation
            ));
        }
        if let Some(auth_cp) = &guard.authority_checkpoint {
            if auth_cp.latest_continual_generation > continual_generation {
                new_reasons.push(format!(
                    "restored continual semantic generation ({continual_generation}) lags authority checkpoint ({})",
                    auth_cp.latest_continual_generation
                ));
            }
            if auth_cp.latest_continual_generation > 0 && !has_continual_state {
                new_reasons.push(
                    "restored continual semantic store is missing prior generation recorded by independent authority".to_string(),
                );
            }
        }
        for (domain, adapter_id, sha, _gen) in active_adapters {
            if guard.checkpoint.revoked_continual_ids.contains(adapter_id)
                || guard.checkpoint.revoked_continual_digests.contains(sha)
                || guard.authority_checkpoint.as_ref().is_some_and(|c| {
                    c.revoked_continual_ids.contains(adapter_id)
                        || c.revoked_continual_digests.contains(sha)
                })
            {
                new_reasons.push(format!(
                    "restored active continual semantic adapter `{adapter_id}` in domain `{domain}` was previously revoked"
                ));
            }
        }
        drop(guard);
        for reason in new_reasons {
            self.flag_quarantine(reason);
        }
    }

    /// Record a non-revocation generation transition (`promote`, `rollback`) into checkpoints.
    pub fn record_generation_transition(
        &self,
        generation: u64,
        active_artifact_id: Option<&str>,
        active_artifact_sha256: Option<&str>,
        actor: &str,
    ) -> Result<(), String> {
        let mut guard = self.inner.lock();
        guard.checkpoint.latest_generation = guard.checkpoint.latest_generation.max(generation);
        guard.checkpoint.active_artifact_id = active_artifact_id.map(str::to_string);
        guard.checkpoint.active_artifact_sha256 = active_artifact_sha256.map(str::to_string);
        guard.checkpoint.updated_at = now_iso8601();
        guard.checkpoint.updated_by = actor.to_string();
        guard.checkpoint.seal(self.hmac_key.as_deref());
        self.persist_checkpoints_locked(&guard)
    }

    /// Append a tamper-evident revocation entry to local + authority ledgers & checkpoints.
    #[allow(clippy::too_many_arguments)]
    pub fn record_revocation(
        &self,
        kind: RevocationKind,
        target_id: &str,
        artifact_id: Option<&str>,
        sha256: Option<&str>,
        skill_id: Option<&str>,
        skill_version: Option<u32>,
        generation: u64,
        active_artifact_id: Option<&str>,
        active_artifact_sha256: Option<&str>,
        actor: &str,
        reason: &str,
    ) -> Result<RevocationEntry, String> {
        let mut guard = self.inner.lock();
        let prior_status = guard.restore_status.clone();
        // Keep this fail-closed even for direct callers that do not wrap
        // revocation in the artifact lifecycle service. The lock prevents
        // readers seeing the temporary state on a successful commit.
        guard.restore_status = RestoreStatus::Quarantined {
            reasons: vec!["revocation commit incomplete".into()],
        };
        let seq = guard
            .checkpoint
            .revocation_seq
            .checked_add(1)
            .ok_or("revocation sequence exhausted")?;
        if guard.ledger.last().map_or(0, |e| e.seq) != guard.checkpoint.revocation_seq {
            return Err("checkpoint sequence does not match ledger; reconcile required".into());
        }
        let prev_entry_hash = guard.checkpoint.ledger_tip_hash.clone();
        let mut entry = RevocationEntry {
            schema: 1,
            seq,
            tenant: self.tenant.clone(),
            kind,
            target_id: target_id.to_string(),
            artifact_id: artifact_id.map(str::to_string),
            sha256: sha256.map(str::to_string),
            skill_id: skill_id.map(str::to_string),
            skill_version,
            generation,
            restore_generation: guard.checkpoint.restore_generation,
            revoked_by: actor.to_string(),
            revoked_at: now_iso8601(),
            reason: reason.to_string(),
            prev_entry_hash,
            entry_hash: String::new(),
        };
        entry.entry_hash = entry.compute_hash();

        let line = serde_json::to_string(&entry).map_err(|e| e.to_string())?;
        let local_ledger = self.local_root.join(REVOCATION_LEDGER_FILE);
        check_append_capacity(&local_ledger, &line)?;
        if let Some(root) = &self.authority_dir {
            if root.exists() {
                check_append_capacity(&root.join(&self.tenant).join(AUTHORITY_LEDGER_FILE), &line)?;
            } else if self.require_authority {
                return Err("required authority unavailable".into());
            }
        }
        append_line(&local_ledger, &line)
            .map_err(|e| format!("persist local revocation ledger: {e}"))?;

        if let Some(auth_root) = &self.authority_dir {
            if auth_root.exists() {
                let auth_dir = auth_root.join(&self.tenant);
                std::fs::create_dir_all(&auth_dir)
                    .map_err(|e| format!("create authority dir: {e}"))?;
                append_line(&auth_dir.join(AUTHORITY_LEDGER_FILE), &line)
                    .map_err(|e| format!("persist authority revocation ledger: {e}"))?;
            } else if self.require_authority {
                return Err(format!(
                    "independent revocation authority `{}` unavailable during revocation commit",
                    auth_root.display()
                ));
            }
        }

        if kind != RevocationKind::Capability {
            if let Some(sha) = sha256 {
                guard.checkpoint.revoked_digests.insert(sha.to_string());
            }
            if let Some(id) = artifact_id {
                guard.checkpoint.revoked_artifact_ids.insert(id.to_string());
            }
        }
        if let Some(sid) = skill_id {
            guard.checkpoint.revoked_skill_ids.insert(sid.to_string());
        }
        if matches!(kind, RevocationKind::LearningCandidate) {
            guard
                .checkpoint
                .revoked_candidate_ids
                .insert(target_id.to_string());
        }
        if matches!(kind, RevocationKind::ContinualAdapter) {
            guard
                .checkpoint
                .revoked_continual_ids
                .insert(target_id.to_string());
            if let Some(sha) = sha256 {
                guard
                    .checkpoint
                    .revoked_continual_digests
                    .insert(sha.to_string());
            }
            guard.checkpoint.latest_continual_generation =
                guard.checkpoint.latest_continual_generation.max(generation);
        }
        guard.checkpoint.revocation_seq = seq;
        if matches!(kind, RevocationKind::Artifact) {
            guard.checkpoint.latest_generation = guard.checkpoint.latest_generation.max(generation);
            guard.checkpoint.active_artifact_id = active_artifact_id.map(str::to_string);
            guard.checkpoint.active_artifact_sha256 = active_artifact_sha256.map(str::to_string);
        }
        guard.checkpoint.ledger_tip_hash = entry.entry_hash.clone();
        guard.checkpoint.updated_at = entry.revoked_at.clone();
        guard.checkpoint.updated_by = actor.to_string();
        guard.checkpoint.seal(self.hmac_key.as_deref());
        guard.ledger.push(entry.clone());

        self.persist_checkpoints_locked(&guard)?;
        guard.restore_status = prior_status;
        Ok(entry)
    }

    /// Reconcile restored or uncertain state under Admin authorization.
    ///
    /// Returns `(new_generation, new_restore_generation, revoked_digests, revoked_artifact_ids, revoked_skill_ids)`
    /// so `ArtifactService` and `KnowledgeService` can purge revoked targets and clear caches atomically.
    pub fn reconcile(
        &self,
        actor: &str,
        reason: &str,
        allow_unavailable_authority: bool,
        current_registry_generation: u64,
    ) -> Result<ReconcileOutcome, String> {
        let mut guard = self.inner.lock();
        if matches!(guard.restore_status, RestoreStatus::Verified) {
            guard.restore_status = RestoreStatus::Quarantined {
                reasons: vec!["revocation reconciliation incomplete".into()],
            };
        }
        if guard.checkpoint.authority_id != self.authority_id
            || guard.checkpoint.authority_configured != self.authority_dir.is_some()
            || (self.require_authority && self.authority_dir.is_none())
        {
            return Err(
                "authority identity/configuration mismatch; restore original configuration".into(),
            );
        }
        // Read disk again, not the startup snapshots: a complete append can
        // survive a failed checkpoint write or an out-of-band authority update.
        let local =
            read_optional_ledger(&self.local_root.join(REVOCATION_LEDGER_FILE), &self.tenant)?;
        let mut base_entries = extend_verified_chain(&guard.ledger, &local)?;
        base_entries = extend_verified_chain(&base_entries, &guard.authority_ledger)?;
        let cached_authority = guard.authority_checkpoint.clone();
        let pending_path = self.local_root.join(REVOCATION_PENDING_FILE);
        let pending = if pending_path.try_exists().map_err(|e| e.to_string())? {
            Some(read_pending_intent(&pending_path, &self.tenant)?)
        } else {
            None
        };

        let mut merged_digests = guard.checkpoint.revoked_digests.clone();
        let mut merged_artifacts = guard.checkpoint.revoked_artifact_ids.clone();
        let mut merged_skills = guard.checkpoint.revoked_skill_ids.clone();
        let mut merged_candidates = guard.checkpoint.revoked_candidate_ids.clone();
        let mut merged_continual_digests = guard.checkpoint.revoked_continual_digests.clone();
        let mut merged_continual_ids = guard.checkpoint.revoked_continual_ids.clone();
        let mut max_seq = guard.checkpoint.revocation_seq;
        let mut max_gen = guard
            .checkpoint
            .latest_generation
            .max(current_registry_generation);
        let mut max_continual_gen = guard.checkpoint.latest_continual_generation;
        let mut max_restore_gen = guard.checkpoint.restore_generation;
        // A previous recovery attempt may have durably advanced the local
        // checkpoint while the independent write failed.
        let local_cp_path = self.local_root.join(REVOCATION_CHECKPOINT_FILE);
        let local_checkpoint = if local_cp_path.try_exists().map_err(|e| e.to_string())? {
            Some(read_and_verify_checkpoint(
                &local_cp_path,
                &self.tenant,
                self.hmac_key.as_deref(),
            )?)
        } else {
            None
        };

        // Re-read authoritative state live in case authority came back online or advanced while running.
        let mut authority_reachable = false;
        if let Some(auth_root) = &self.authority_dir {
            let tenant_auth_dir = auth_root.join(&self.tenant);
            let auth_cp_path = tenant_auth_dir.join(AUTHORITY_CHECKPOINT_FILE);
            let auth_ledger_path = tenant_auth_dir.join(AUTHORITY_LEDGER_FILE);
            if auth_root.exists() {
                let fresh = read_optional_ledger(&auth_ledger_path, &self.tenant)?;
                base_entries = extend_verified_chain(&base_entries, &fresh)?;
            }
            if auth_root.exists() && auth_cp_path.exists() {
                match read_and_verify_checkpoint(
                    &auth_cp_path,
                    &self.tenant,
                    self.hmac_key.as_deref(),
                ) {
                    Ok(cp) => {
                        if cp.authority_id != self.authority_id || !cp.authority_configured {
                            return Err(
                                "independent authority identity/configuration mismatch".into()
                            );
                        }
                        authority_reachable = true;
                        merged_digests.extend(cp.revoked_digests.iter().cloned());
                        merged_artifacts.extend(cp.revoked_artifact_ids.iter().cloned());
                        merged_skills.extend(cp.revoked_skill_ids.iter().cloned());
                        merged_candidates.extend(cp.revoked_candidate_ids.iter().cloned());
                        merged_continual_digests
                            .extend(cp.revoked_continual_digests.iter().cloned());
                        merged_continual_ids.extend(cp.revoked_continual_ids.iter().cloned());
                        max_seq = max_seq.max(cp.revocation_seq);
                        max_gen = max_gen.max(cp.latest_generation);
                        max_continual_gen = max_continual_gen.max(cp.latest_continual_generation);
                        max_restore_gen = max_restore_gen.max(cp.restore_generation);
                        guard.authority_checkpoint = Some(cp);
                    }
                    Err(err) => {
                        if !allow_unavailable_authority {
                            return Err(format!(
                                "cannot reconcile while independent authority checkpoint is corrupt: {err}"
                            ));
                        }
                    }
                }
            } else if self.require_authority && !allow_unavailable_authority {
                return Err(
                    "cannot lift quarantine: independent revocation authority is still unavailable"
                        .to_string(),
                );
            } else if auth_root.exists() && !allow_unavailable_authority && !auth_cp_path.exists() {
                // Authority dir exists cleanly without prior checkpoint; allow operator reconcile to bootstrap authority if requested.
                authority_reachable = true;
            } else if !allow_unavailable_authority {
                return Err(
                    "independent revocation authority is unavailable; supply `allow_unavailable_authority: true` with admin authorization for break-glass local recovery"
                        .to_string(),
                );
            }
        }

        // Include every authenticated checkpoint available, even if its tail
        // was ahead/behind the other copy during a partial commit.
        for cp in local_checkpoint
            .iter()
            .chain(cached_authority.iter())
            .chain(guard.authority_checkpoint.iter())
        {
            if cp.dataset_inventory_sha256 != guard.checkpoint.dataset_inventory_sha256 {
                return Err("dataset inventory history mismatch; refusing to reconcile".into());
            }
            if cp.authority_id != self.authority_id
                || cp.authority_configured != self.authority_dir.is_some()
            {
                return Err("checkpoint authority identity/configuration mismatch".into());
            }
            if !checkpoint_is_prefix(cp, &base_entries) {
                return Err(
                    "checkpoint history is missing or divergent; operator repair required".into(),
                );
            }
            merged_digests.extend(cp.revoked_digests.iter().cloned());
            merged_artifacts.extend(cp.revoked_artifact_ids.iter().cloned());
            merged_skills.extend(cp.revoked_skill_ids.iter().cloned());
            merged_candidates.extend(cp.revoked_candidate_ids.iter().cloned());
            merged_continual_digests.extend(cp.revoked_continual_digests.iter().cloned());
            merged_continual_ids.extend(cp.revoked_continual_ids.iter().cloned());
            max_seq = max_seq.max(cp.revocation_seq);
            max_gen = max_gen.max(cp.latest_generation);
            max_restore_gen = max_restore_gen.max(cp.restore_generation);
            max_continual_gen = max_continual_gen.max(cp.latest_continual_generation);
        }
        if !checkpoint_is_prefix(&guard.checkpoint, &base_entries) {
            return Err(
                "local checkpoint history is missing or divergent; operator repair required".into(),
            );
        }
        if guard.checkpoint.dataset_inventory_sha256.is_some()
            && self.authority_dir.is_some()
            && !authority_reachable
        {
            return Err(
                "bound dataset inventory requires its independent authority for recovery".into(),
            );
        }
        if let Some(intent) = pending {
            if !base_entries.iter().any(|e| {
                e.kind == intent.kind
                    && e.target_id == intent.target_id
                    && e.sha256 == intent.sha256
                    && e.revoked_at >= intent.started_at
            }) {
                let generation = intent
                    .generation_before
                    .checked_add(1)
                    .ok_or("intent generation exhausted")?;
                let mut entry = RevocationEntry {
                    schema: 1,
                    seq: next_ledger_seq(&base_entries)?,
                    tenant: self.tenant.clone(),
                    kind: intent.kind,
                    target_id: intent.target_id.clone(),
                    artifact_id: (intent.kind == RevocationKind::Artifact)
                        .then(|| intent.target_id.clone()),
                    sha256: intent.sha256,
                    skill_id: (intent.kind == RevocationKind::Skill)
                        .then(|| intent.target_id.clone()),
                    skill_version: None,
                    generation,
                    restore_generation: max_restore_gen,
                    revoked_by: intent.actor,
                    revoked_at: intent.started_at,
                    reason: intent.reason,
                    prev_entry_hash: ledger_tip(&base_entries),
                    entry_hash: String::new(),
                };
                entry.entry_hash = entry.compute_hash();
                base_entries.push(entry);
            }
        }
        // Replay complete verified entries, not just checkpoint sets. This
        // preserves revocations appended immediately before a failed seal.
        for e in &base_entries {
            if e.kind != RevocationKind::Capability {
                merged_digests.extend(e.sha256.iter().cloned());
                merged_artifacts.extend(e.artifact_id.iter().cloned());
            }
            merged_skills.extend(e.skill_id.iter().cloned());
            match e.kind {
                RevocationKind::Artifact => {
                    merged_artifacts.insert(e.target_id.clone());
                    max_gen = max_gen.max(e.generation);
                }
                RevocationKind::Skill => {
                    merged_skills.insert(e.target_id.clone());
                }
                RevocationKind::LearningCandidate => {
                    merged_candidates.insert(e.target_id.clone());
                }
                RevocationKind::ContinualAdapter => {
                    merged_continual_ids.insert(e.target_id.clone());
                    merged_continual_digests.extend(e.sha256.iter().cloned());
                    max_continual_gen = max_continual_gen.max(e.generation);
                }
                RevocationKind::RestoreReconcile => {
                    max_gen = max_gen.max(e.generation);
                }
                RevocationKind::Capability => {}
            }
            max_restore_gen = max_restore_gen.max(e.restore_generation);
        }

        // Keep intents until the reconciled checkpoint is durably written.
        remove_temp_blobs(&self.local_root);
        remove_temp_blobs(&self.local_root.join("blobs"));

        // Ensure valid ledger chain locally (rebuild from combined verified history if corrupt).
        if max_seq > base_entries.last().map_or(0, |e| e.seq) {
            return Err(
                "revocation sequence exceeds available history; operator repair required".into(),
            );
        }
        let next_seq = next_ledger_seq(&base_entries)?;
        let next_gen = max_gen
            .checked_add(1)
            .ok_or("artifact generation exhausted")?;
        let next_restore_gen = max_restore_gen
            .checked_add(1)
            .ok_or("restore generation exhausted")?;
        let tip_hash = base_entries
            .last()
            .map(|e| e.entry_hash.clone())
            .unwrap_or_else(|| GENESIS_HASH.to_string());

        let mut reconcile_entry = RevocationEntry {
            schema: 1,
            seq: next_seq,
            tenant: self.tenant.clone(),
            kind: RevocationKind::RestoreReconcile,
            target_id: format!("restore-gen-{next_restore_gen}"),
            artifact_id: None,
            sha256: None,
            skill_id: None,
            skill_version: None,
            generation: next_gen,
            restore_generation: next_restore_gen,
            revoked_by: actor.to_string(),
            revoked_at: now_iso8601(),
            reason: reason.to_string(),
            prev_entry_hash: tip_hash,
            entry_hash: String::new(),
        };
        reconcile_entry.entry_hash = reconcile_entry.compute_hash();
        base_entries.push(reconcile_entry.clone());

        let ledger_text = base_entries
            .iter()
            .map(serde_json::to_string)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?
            .join("\n")
            + "\n";
        if ledger_text.len() > MAX_LEDGER_BYTES {
            return Err("reconciled ledger exceeds byte ceiling".into());
        }
        write_atomic(
            &self.local_root.join(REVOCATION_LEDGER_FILE),
            ledger_text.as_bytes(),
        )
        .map_err(|e| format!("rewrite local revocation ledger: {e}"))?;

        let mut cp = RevocationCheckpoint {
            schema: 1,
            tenant: self.tenant.clone(),
            authority_id: self.authority_id.clone(),
            authority_configured: self.authority_dir.is_some(),
            revocation_seq: reconcile_entry.seq,
            restore_generation: next_restore_gen,
            latest_generation: next_gen,
            ledger_tip_hash: reconcile_entry.entry_hash.clone(),
            active_artifact_id: None,
            active_artifact_sha256: None,
            revoked_digests: merged_digests.clone(),
            revoked_artifact_ids: merged_artifacts.clone(),
            revoked_skill_ids: merged_skills.clone(),
            revoked_candidate_ids: merged_candidates,
            latest_continual_generation: max_continual_gen,
            revoked_continual_digests: merged_continual_digests.clone(),
            revoked_continual_ids: merged_continual_ids.clone(),
            dataset_inventory_sha256: guard.checkpoint.dataset_inventory_sha256.clone(),
            updated_at: reconcile_entry.revoked_at.clone(),
            updated_by: actor.to_string(),
            checkpoint_sha256: String::new(),
            hmac_sha256: None,
        };
        cp.seal(self.hmac_key.as_deref());
        let cp_bytes = checkpoint_bytes(&cp)?;
        write_atomic(&self.local_root.join(REVOCATION_CHECKPOINT_FILE), &cp_bytes)
            .map_err(|e| format!("write local revocation checkpoint: {e}"))?;

        if let Some(auth_root) = &self.authority_dir {
            if authority_reachable || (allow_unavailable_authority && auth_root.exists()) {
                let auth_dir = auth_root.join(&self.tenant);
                std::fs::create_dir_all(&auth_dir)
                    .map_err(|e| format!("create authority directory: {e}"))?;
                write_atomic(
                    &auth_dir.join(AUTHORITY_LEDGER_FILE),
                    ledger_text.as_bytes(),
                )
                .map_err(|e| format!("reconcile authority ledger: {e}"))?;
                write_atomic(&auth_dir.join(AUTHORITY_CHECKPOINT_FILE), &cp_bytes)
                    .map_err(|e| format!("reconcile authority checkpoint: {e}"))?;
                guard.authority_checkpoint = Some(cp.clone());
                guard.authority_ledger = base_entries.clone();
                guard.authority_mode = AuthorityMode::IndependentAuthority;
            } else {
                guard.authority_mode = AuthorityMode::AuthorityUnavailable;
            }
        } else {
            guard.authority_mode = AuthorityMode::LocalOnlyNoExternalAuthority;
        }

        guard.checkpoint = cp;
        guard.ledger = base_entries;
        for name in [IMPORT_INPROGRESS_FILE, REVOCATION_PENDING_FILE] {
            if let Err(error) = std::fs::remove_file(self.local_root.join(name)) {
                if error.kind() != std::io::ErrorKind::NotFound {
                    return Err(format!("remove reconciled intent: {error}"));
                }
            }
        }
        guard.restore_status = RestoreStatus::Verified;

        Ok(ReconcileOutcome {
            generation: next_gen,
            continual_generation: max_continual_gen,
            restore_generation: next_restore_gen,
            revocation_seq: guard.checkpoint.revocation_seq,
            authority_mode: guard.authority_mode,
            revoked_digests: merged_digests,
            revoked_artifact_ids: merged_artifacts,
            revoked_skill_ids: merged_skills,
            revoked_continual_digests: merged_continual_digests,
            revoked_continual_ids: merged_continual_ids,
        })
    }

    /// Canonical revocation target key for `(capability, domain, task_profile)`.
    pub fn capability_revocation_key(capability: &str, domain: &str, task_profile: &str) -> String {
        format!("{capability}|{domain}|{task_profile}")
    }

    /// Record a permanent revocation scoped to one `(artifact_sha256, capability, domain, task_profile)`.
    #[allow(clippy::too_many_arguments)]
    pub fn record_capability_revocation(
        &self,
        actor: &str,
        artifact_id: &str,
        artifact_sha256: &str,
        capability: &str,
        domain: &str,
        task_profile: &str,
        generation: u64,
        reason: &str,
    ) -> Result<RevocationEntry, String> {
        let key = Self::capability_revocation_key(capability, domain, task_profile);
        self.record_revocation(
            RevocationKind::Capability,
            &key,
            Some(artifact_id),
            Some(artifact_sha256),
            None,
            None,
            generation,
            None,
            None,
            actor,
            reason,
        )
    }

    /// Returns `Some(reason)` when the artifact digest or `(capability, domain, task_profile)`
    /// grant has been revoked in either the local or authority ledger.
    pub fn check_capability_revoked(
        &self,
        artifact_sha256: &str,
        capability: &str,
        domain: &str,
        task_profile: &str,
    ) -> Option<String> {
        let key = Self::capability_revocation_key(capability, domain, task_profile);
        let guard = self.inner.lock();
        if guard.checkpoint.revoked_digests.contains(artifact_sha256) {
            return Some(format!(
                "artifact digest `{artifact_sha256}` is globally revoked"
            ));
        }
        for entry in guard.ledger.iter().rev() {
            if entry.kind == RevocationKind::Capability
                && entry.target_id == key
                && (entry.sha256.as_deref() == Some(artifact_sha256)
                    || entry.sha256.as_deref() == Some("*"))
            {
                return Some(format!(
                    "capability `{capability}` for domain `{domain}` task_profile `{task_profile}` \
                     was revoked at seq {} by `{}`: {}",
                    entry.seq, entry.revoked_by, entry.reason
                ));
            }
        }
        for entry in guard.authority_ledger.iter().rev() {
            if entry.kind == RevocationKind::Capability
                && entry.target_id == key
                && (entry.sha256.as_deref() == Some(artifact_sha256)
                    || entry.sha256.as_deref() == Some("*"))
            {
                return Some(format!(
                    "capability `{capability}` for domain `{domain}` task_profile `{task_profile}` \
                     is revoked in authority ledger (seq {})",
                    entry.seq
                ));
            }
        }
        None
    }

    /// All capability revocation entries persisted in the local revocation ledger.
    pub fn revoked_capability_entries(&self) -> Vec<(String, Option<String>, u64, String)> {
        let guard = self.inner.lock();
        guard
            .ledger
            .iter()
            .filter(|e| e.kind == RevocationKind::Capability)
            .map(|e| {
                (
                    e.target_id.clone(),
                    e.sha256.clone(),
                    e.seq,
                    e.reason.clone(),
                )
            })
            .collect()
    }

    fn persist_checkpoints_locked(&self, state: &RevocationState) -> Result<(), String> {
        self.verify_inventory_locked(state, state.checkpoint.dataset_inventory_sha256.as_deref())?;
        let bytes = checkpoint_bytes(&state.checkpoint)?;
        write_atomic(&self.local_root.join(REVOCATION_CHECKPOINT_FILE), &bytes)
            .map_err(|e| format!("persist local revocation checkpoint: {e}"))?;

        if let Some(auth_root) = &self.authority_dir {
            if auth_root.exists() {
                let auth_dir = auth_root.join(&self.tenant);
                std::fs::create_dir_all(&auth_dir)
                    .map_err(|e| format!("create authority dir: {e}"))?;
                write_atomic(&auth_dir.join(AUTHORITY_CHECKPOINT_FILE), &bytes)
                    .map_err(|e| format!("persist authority checkpoint: {e}"))?;
            } else if self.require_authority {
                return Err(format!(
                    "independent revocation authority `{}` is unavailable",
                    auth_root.display()
                ));
            }
        }
        Ok(())
    }
}

fn checkpoint_bytes(cp: &RevocationCheckpoint) -> Result<Vec<u8>, String> {
    let bytes = serde_json::to_vec_pretty(cp).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_CHECKPOINT_BYTES {
        return Err("checkpoint exceeds byte ceiling".into());
    }
    Ok(bytes)
}

fn check_append_capacity(path: &Path, line: &str) -> Result<(), String> {
    let metadata =
        std::fs::metadata(path).map_err(|e| format!("stat ledger {}: {e}", path.display()))?;
    if !metadata.is_file()
        || line.len() > MAX_INTENT_BYTES
        || metadata
            .len()
            .checked_add(line.len() as u64 + 1)
            .is_none_or(|n| n > MAX_LEDGER_BYTES as u64)
    {
        return Err("ledger append exceeds ceiling or is not a regular file".into());
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct ReconcileOutcome {
    pub generation: u64,
    pub continual_generation: u64,
    pub restore_generation: u64,
    pub revocation_seq: u64,
    pub authority_mode: AuthorityMode,
    pub revoked_digests: BTreeSet<String>,
    pub revoked_artifact_ids: BTreeSet<String>,
    pub revoked_skill_ids: BTreeSet<String>,
    pub revoked_continual_digests: BTreeSet<String>,
    pub revoked_continual_ids: BTreeSet<String>,
}

fn ledger_tip(entries: &[RevocationEntry]) -> String {
    entries
        .last()
        .map(|e| e.entry_hash.clone())
        .unwrap_or_else(|| GENESIS_HASH.into())
}

fn next_ledger_seq(entries: &[RevocationEntry]) -> Result<u64, String> {
    entries
        .last()
        .map_or(0, |e| e.seq)
        .checked_add(1)
        .ok_or_else(|| "revocation sequence exhausted".into())
}

fn extend_verified_chain(
    a: &[RevocationEntry],
    b: &[RevocationEntry],
) -> Result<Vec<RevocationEntry>, String> {
    if a.iter().zip(b).any(|(x, y)| x.entry_hash != y.entry_hash) {
        return Err("divergent revocation histories; refusing to overwrite either chain".into());
    }
    Ok(if a.len() >= b.len() {
        a.to_vec()
    } else {
        b.to_vec()
    })
}

fn checkpoint_is_prefix(cp: &RevocationCheckpoint, entries: &[RevocationEntry]) -> bool {
    if cp.revocation_seq == 0 {
        return cp.ledger_tip_hash == GENESIS_HASH;
    }
    usize::try_from(cp.revocation_seq - 1)
        .ok()
        .and_then(|i| entries.get(i))
        .is_some_and(|e| e.seq == cp.revocation_seq && e.entry_hash == cp.ledger_tip_hash)
}

fn read_optional_ledger(path: &Path, tenant: &str) -> Result<Vec<RevocationEntry>, String> {
    if path.try_exists().map_err(|e| e.to_string())? {
        read_and_verify_ledger(path, tenant)
    } else {
        Ok(Vec::new())
    }
}

fn read_pending_intent(path: &Path, tenant: &str) -> Result<PendingRevocationIntent, String> {
    let raw = read_artifact_bounded(path, MAX_INTENT_BYTES).map_err(|e| e.to_string())?;
    let intent: PendingRevocationIntent =
        serde_json::from_slice(&raw).map_err(|e| format!("invalid pending revocation: {e}"))?;
    if intent.schema != 1
        || intent.tenant != tenant
        || intent.target_id.trim().is_empty()
        || intent.actor.trim().is_empty()
        || intent.reason.trim().is_empty()
        || intent.started_at.trim().is_empty()
        || intent.kind == RevocationKind::RestoreReconcile
        || (intent.kind == RevocationKind::Capability
            && intent.sha256.as_deref().is_none_or(str::is_empty))
    {
        return Err("invalid pending revocation identity; operator repair required".into());
    }
    Ok(intent)
}

fn read_and_verify_ledger(
    path: &Path,
    expected_tenant: &str,
) -> Result<Vec<RevocationEntry>, String> {
    let raw = read_artifact_bounded(path, MAX_LEDGER_BYTES).map_err(|e| e.to_string())?;
    let raw = std::str::from_utf8(&raw).map_err(|e| e.to_string())?;
    let mut entries = Vec::new();
    let mut prev_hash = GENESIS_HASH.to_string();
    let mut expected_seq = 1u64;
    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let entry: RevocationEntry = serde_json::from_str(trimmed)
            .map_err(|e| format!("corrupt ledger line {}: {e}", idx + 1))?;
        if entry.schema != 1 {
            return Err(format!(
                "unsupported ledger schema {} on line {}",
                entry.schema,
                idx + 1
            ));
        }
        if entry.tenant != expected_tenant {
            return Err(format!(
                "tenant mismatch on ledger line {}: expected `{expected_tenant}`, found `{}`",
                idx + 1,
                entry.tenant
            ));
        }
        if entry.seq != expected_seq {
            return Err(format!(
                "non-monotonic sequence on ledger line {}: expected {expected_seq}, found {}",
                idx + 1,
                entry.seq
            ));
        }
        if entry.prev_entry_hash != prev_hash {
            return Err(format!("broken hash chain on ledger line {}", idx + 1));
        }
        if entry.entry_hash != entry.compute_hash() {
            return Err(format!("hash digest mismatch on ledger line {}", idx + 1));
        }
        prev_hash = entry.entry_hash.clone();
        expected_seq = expected_seq
            .checked_add(1)
            .ok_or("revocation sequence exhausted")?;
        entries.push(entry);
    }
    Ok(entries)
}

fn read_and_verify_checkpoint(
    path: &Path,
    expected_tenant: &str,
    hmac_key: Option<&str>,
) -> Result<RevocationCheckpoint, String> {
    let raw = read_artifact_bounded(path, MAX_CHECKPOINT_BYTES).map_err(|e| e.to_string())?;
    let cp: RevocationCheckpoint =
        serde_json::from_slice(&raw).map_err(|e| format!("parse {}: {e}", path.display()))?;
    cp.verify(expected_tenant, hmac_key)?;
    Ok(cp)
}

fn verify_checkpoint_matches_ledger(
    cp: &RevocationCheckpoint,
    ledger: &[RevocationEntry],
) -> Result<(), String> {
    let tip = ledger
        .last()
        .map(|e| e.entry_hash.as_str())
        .unwrap_or(GENESIS_HASH);
    if cp.ledger_tip_hash != tip {
        return Err("checkpoint ledger_tip_hash does not match revocation ledger tail".to_string());
    }
    if let Some(last) = ledger.last() {
        if cp.revocation_seq != last.seq {
            return Err(format!(
                "checkpoint revocation_seq ({}) differs from ledger tail ({})",
                cp.revocation_seq, last.seq
            ));
        }
        if cp.restore_generation < last.restore_generation {
            return Err("checkpoint restore_generation lags ledger tail".to_string());
        }
    } else if cp.revocation_seq != 0 && cp.ledger_tip_hash == GENESIS_HASH {
        // An empty ledger cannot claim revocations without entries unless reconciled cleanly with an entry.
        return Err("checkpoint claims non-zero revocation_seq with empty ledger".to_string());
    }
    for e in ledger {
        let common_missing = e.kind != RevocationKind::Capability
            && (e
                .sha256
                .as_ref()
                .is_some_and(|d| !cp.revoked_digests.contains(d))
                || e.artifact_id
                    .as_ref()
                    .is_some_and(|id| !cp.revoked_artifact_ids.contains(id)));
        let skill_missing = e
            .skill_id
            .as_ref()
            .is_some_and(|id| !cp.revoked_skill_ids.contains(id));
        let specific_missing = match e.kind {
            RevocationKind::LearningCandidate => !cp.revoked_candidate_ids.contains(&e.target_id),
            RevocationKind::ContinualAdapter => {
                !cp.revoked_continual_ids.contains(&e.target_id)
                    || e.sha256
                        .as_ref()
                        .is_some_and(|d| !cp.revoked_continual_digests.contains(d))
                    || cp.latest_continual_generation < e.generation
            }
            RevocationKind::Artifact | RevocationKind::RestoreReconcile => {
                cp.latest_generation < e.generation
            }
            _ => false,
        };
        if common_missing || skill_missing || specific_missing {
            return Err(format!(
                "checkpoint omits ledger revocation or generation at seq {}",
                e.seq
            ));
        }
    }
    Ok(())
}

fn has_stray_temp_files(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        name_str.contains(".tmp") || name_str.ends_with(".part")
    })
}

fn remove_temp_blobs(dir: &Path) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str.contains(".tmp") || name_str.ends_with(".part") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

fn hmac_sha256_hex(key: &[u8], data: &[u8]) -> String {
    let mut normalized_key = [0u8; 64];
    if key.len() > 64 {
        let digest = Sha256::digest(key);
        normalized_key[..32].copy_from_slice(&digest);
    } else {
        normalized_key[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= normalized_key[i];
        opad[i] ^= normalized_key[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    hex_encode(&outer.finalize())
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "alr-revocation-{name}-{}-{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn clean_context() -> StartupContext<'static> {
        StartupContext {
            tenant: "t1",
            registry_tenant: None,
            registry_generation: 0,
            registry_has_prior_state: false,
            active_artifact_id: None,
            active_artifact_sha256: None,
            previous_artifact_id: None,
            previous_artifact_sha256: None,
            blob_integrity_errors: &[],
            active_skill_ids: &[],
            active_learning_candidate_ids: &[],
        }
    }

    fn fixture_guard(local: &Path, authority: &Path) -> RevocationGuard {
        RevocationGuard::open(
            local,
            Some(authority.to_path_buf()),
            true,
            "fixture-authority".into(),
            Some("fixture-secret-not-production".into()),
            &clean_context(),
        )
    }

    #[test]
    fn c73_genesis_write_failure_does_not_report_verified() {
        let root = temp_dir("c73-genesis");
        let local = root.join("local");
        let auth = root.join("auth");
        std::fs::create_dir_all(&local).unwrap();
        std::fs::create_dir_all(auth.join("t1")).unwrap();
        let temp = auth.join("t1").join(format!(
            ".{}.tmp.{}",
            AUTHORITY_CHECKPOINT_FILE,
            std::process::id()
        ));
        std::fs::create_dir(&temp).unwrap();
        let guard = fixture_guard(&local, &auth);
        assert!(guard.is_quarantined());
        assert!(!local.join(REVOCATION_CHECKPOINT_FILE).exists());
        assert!(auth.join("t1").join(AUTHORITY_LEDGER_FILE).exists());
        drop(guard);
        std::fs::remove_dir(&temp).unwrap();
        let guard = fixture_guard(&local, &auth);
        assert!(guard.is_quarantined());
        assert!(guard
            .reconcile("admin", "recover partial genesis", false, 0)
            .is_err());
        assert!(guard.is_quarantined());
        guard
            .reconcile("admin", "explicitly recover partial genesis", true, 0)
            .unwrap();
        assert!(!guard.is_quarantined());
        drop(guard);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn c73_identity_and_key_downgrades_cannot_reseal_history() {
        let root = temp_dir("c73-identity");
        let local = root.join("local");
        let auth = root.join("auth");
        std::fs::create_dir_all(&local).unwrap();
        std::fs::create_dir_all(&auth).unwrap();
        let guard = fixture_guard(&local, &auth);
        assert!(!guard.is_quarantined());
        drop(guard);
        let path = local.join(REVOCATION_CHECKPOINT_FILE);
        let before = std::fs::read(&path).unwrap();
        for (dir, id, key) in [
            (
                Some(auth.clone()),
                "wrong-authority",
                Some("fixture-secret-not-production".into()),
            ),
            (
                None,
                "fixture-authority",
                Some("fixture-secret-not-production".into()),
            ),
            (Some(auth.clone()), "fixture-authority", None),
        ] {
            let guard = RevocationGuard::open(&local, dir, false, id.into(), key, &clean_context());
            assert!(guard.is_quarantined());
            assert!(guard
                .reconcile("admin", "attempt downgrade", true, 0)
                .is_err());
            assert_eq!(std::fs::read(&path).unwrap(), before);
        }
        let guard = fixture_guard(&local, &auth);
        assert!(!guard.is_quarantined());
        drop(guard);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn c73_append_ceiling_preflight_does_not_write_other_copy() {
        let root = temp_dir("c73-capacity");
        let local = root.join("local");
        let auth = root.join("auth");
        std::fs::create_dir_all(&local).unwrap();
        std::fs::create_dir_all(&auth).unwrap();
        let guard = fixture_guard(&local, &auth);
        let path = auth.join("t1").join(AUTHORITY_LEDGER_FILE);
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(MAX_LEDGER_BYTES as u64)
            .unwrap();
        assert!(guard
            .record_capability_revocation(
                "security", "artifact", "digest", "choice", "banking", "default", 0, "fixture"
            )
            .is_err());
        assert!(guard.is_quarantined());
        assert_eq!(
            std::fs::metadata(&path).unwrap().len(),
            MAX_LEDGER_BYTES as u64
        );
        assert_eq!(
            std::fs::metadata(local.join(REVOCATION_LEDGER_FILE))
                .unwrap()
                .len(),
            0
        );
        drop(guard);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn c72_partial_checkpoint_commit_preserves_complete_ledger_tail() {
        let root = temp_dir("c72-tail");
        let local = root.join("local");
        let auth = root.join("auth");
        std::fs::create_dir_all(&local).unwrap();
        std::fs::create_dir_all(&auth).unwrap();
        let guard = fixture_guard(&local, &auth);
        let cp = local.join(REVOCATION_CHECKPOINT_FILE);
        let temp = cp.with_file_name(format!(
            ".{}.tmp.{}",
            REVOCATION_CHECKPOINT_FILE,
            std::process::id()
        ));
        std::fs::create_dir(&temp).unwrap();
        assert!(guard
            .record_revocation(
                RevocationKind::Artifact,
                "lost",
                Some("lost"),
                Some("lost-digest"),
                None,
                None,
                1,
                None,
                None,
                "security",
                "fixture revocation"
            )
            .is_err());
        std::fs::remove_dir(&temp).unwrap();
        drop(guard);
        let guard = fixture_guard(&local, &auth);
        assert!(guard.is_quarantined());
        let out = guard
            .reconcile("admin", "recover completed append", false, 0)
            .unwrap();
        assert!(out.revoked_artifact_ids.contains("lost"));
        assert!(out.revoked_digests.contains("lost-digest"));
        assert_eq!(out.revocation_seq, 2);
        let chain = read_and_verify_ledger(&local.join(REVOCATION_LEDGER_FILE), "t1").unwrap();
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0].target_id, "lost");
        assert_eq!(
            chain,
            read_and_verify_ledger(&auth.join("t1").join(AUTHORITY_LEDGER_FILE), "t1").unwrap()
        );
        drop(guard);
        let ctx = StartupContext {
            registry_generation: out.generation,
            ..clean_context()
        };
        let guard = RevocationGuard::open(
            &local,
            Some(auth),
            true,
            "fixture-authority".into(),
            Some("fixture-secret-not-production".into()),
            &ctx,
        );
        assert!(!guard.is_quarantined());
        assert!(guard
            .check_digest_or_id_revoked(Some("lost"), None)
            .is_some());
        drop(guard);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn c72_missing_checkpoint_does_not_erase_existing_ledger() {
        let root = temp_dir("c72-missing-checkpoint");
        let local = root.join("local");
        let auth = root.join("auth");
        std::fs::create_dir_all(&local).unwrap();
        std::fs::create_dir_all(&auth).unwrap();
        let guard = fixture_guard(&local, &auth);
        guard
            .record_capability_revocation(
                "security", "artifact", "digest", "choice", "banking", "default", 0, "fixture",
            )
            .unwrap();
        let path = local.join(REVOCATION_LEDGER_FILE);
        let bytes = std::fs::read(&path).unwrap();
        drop(guard);
        std::fs::remove_file(local.join(REVOCATION_CHECKPOINT_FILE)).unwrap();
        let guard = RevocationGuard::open(
            &local,
            None,
            false,
            "fixture-authority".into(),
            Some("fixture-secret-not-production".into()),
            &clean_context(),
        );
        assert!(guard.is_quarantined());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        guard
            .reconcile("admin", "recover existing ledger", false, 0)
            .unwrap();
        assert!(guard
            .check_capability_revoked("digest", "choice", "banking", "default")
            .is_some());
        drop(guard);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn c72_live_authority_tail_and_pending_capability_survive_reconcile() {
        let root = temp_dir("c72-live");
        let local = root.join("local");
        let auth = root.join("auth");
        std::fs::create_dir_all(&local).unwrap();
        std::fs::create_dir_all(&auth).unwrap();
        let guard = fixture_guard(&local, &auth);
        // A second node advances the independent authority while the first
        // node still holds its old in-memory ledger snapshot.
        let second = root.join("second");
        std::fs::create_dir_all(&second).unwrap();
        for name in [REVOCATION_LEDGER_FILE, REVOCATION_CHECKPOINT_FILE] {
            std::fs::copy(local.join(name), second.join(name)).unwrap();
        }
        let writer = fixture_guard(&second, &auth);
        writer
            .record_capability_revocation(
                "security",
                "artifact",
                "digest",
                "choice",
                "banking",
                "default",
                0,
                "remote revocation",
            )
            .unwrap();
        guard
            .begin_revocation_intent(
                RevocationKind::Capability,
                "choice|other|default",
                Some("digest"),
                0,
                "security",
                "pending revocation",
            )
            .unwrap();
        let out = guard
            .reconcile("admin", "recover live tail and intent", false, 0)
            .unwrap();
        assert_eq!(out.revocation_seq, 3);
        assert!(guard
            .check_capability_revoked("digest", "choice", "banking", "default")
            .is_some());
        assert!(guard
            .check_capability_revoked("digest", "choice", "other", "default")
            .is_some());
        assert!(!local.join(REVOCATION_PENDING_FILE).exists());
        assert_eq!(guard.revoked_capability_entries().len(), 2);
        drop(writer);
        drop(guard);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn c72_divergent_chains_are_never_overwritten() {
        let root = temp_dir("c72-fork");
        let local = root.join("local");
        let auth = root.join("auth");
        std::fs::create_dir_all(&local).unwrap();
        std::fs::create_dir_all(&auth).unwrap();
        let guard = fixture_guard(&local, &auth);
        let mut fork = guard
            .record_capability_revocation(
                "security", "artifact", "digest", "choice", "banking", "default", 0, "original",
            )
            .unwrap();
        fork.target_id = "choice|other|default".into();
        fork.entry_hash = fork.compute_hash();
        let auth_path = auth.join("t1").join(AUTHORITY_LEDGER_FILE);
        let local_path = local.join(REVOCATION_LEDGER_FILE);
        let bytes = format!("{}\n", serde_json::to_string(&fork).unwrap());
        std::fs::write(&auth_path, &bytes).unwrap();
        let before = std::fs::read(&local_path).unwrap();
        assert!(guard.reconcile("admin", "refuse fork", false, 0).is_err());
        assert!(guard.is_quarantined());
        assert_eq!(std::fs::read(&auth_path).unwrap(), bytes.as_bytes());
        assert_eq!(std::fs::read(&local_path).unwrap(), before);
        drop(guard);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn c72_reconcile_write_failure_keeps_intent_and_retries_from_disk() {
        let root = temp_dir("c72-reconcile-failure");
        let local = root.join("local");
        let auth = root.join("auth");
        std::fs::create_dir_all(&local).unwrap();
        std::fs::create_dir_all(&auth).unwrap();
        let guard = fixture_guard(&local, &auth);
        guard
            .begin_revocation_intent(
                RevocationKind::Capability,
                "choice|banking|default",
                Some("digest"),
                0,
                "security",
                "pending fixture",
            )
            .unwrap();
        let cp = auth.join("t1").join(AUTHORITY_CHECKPOINT_FILE);
        let temp = cp.with_file_name(format!(
            ".{}.tmp.{}",
            AUTHORITY_CHECKPOINT_FILE,
            std::process::id()
        ));
        std::fs::create_dir(&temp).unwrap();
        assert!(guard
            .reconcile("admin", "first recovery", false, 0)
            .is_err());
        assert!(guard.is_quarantined());
        assert!(local.join(REVOCATION_PENDING_FILE).exists());
        std::fs::remove_dir(&temp).unwrap();
        let out = guard
            .reconcile("admin", "retry recovery", false, 0)
            .unwrap();
        assert_eq!(out.revocation_seq, 3);
        assert!(!guard.is_quarantined());
        assert!(!local.join(REVOCATION_PENDING_FILE).exists());
        assert_eq!(guard.revoked_capability_entries().len(), 1);
        assert!(guard
            .check_capability_revoked("digest", "choice", "banking", "default")
            .is_some());
        drop(guard);
        let ctx = StartupContext {
            registry_generation: out.generation,
            ..clean_context()
        };
        let reopened = RevocationGuard::open(
            &local,
            Some(auth),
            true,
            "fixture-authority".into(),
            Some("fixture-secret-not-production".into()),
            &ctx,
        );
        assert!(!reopened.is_quarantined());
        assert!(reopened
            .check_capability_revoked("digest", "choice", "banking", "default")
            .is_some());
        drop(reopened);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn authority_prevents_pre_revocation_backup_resurrection_and_reconciles() {
        let root = temp_dir("restore");
        let auth_dir = root.join("authority");
        let local_a = root.join("node_a");
        std::fs::create_dir_all(&auth_dir).unwrap();
        std::fs::create_dir_all(&local_a).unwrap();

        let ctx_clean = StartupContext {
            tenant: "t1",
            registry_tenant: None,
            registry_generation: 0,
            registry_has_prior_state: false,
            active_artifact_id: None,
            active_artifact_sha256: None,
            previous_artifact_id: None,
            previous_artifact_sha256: None,
            blob_integrity_errors: &[],
            active_skill_ids: &[],
            active_learning_candidate_ids: &[],
        };
        let guard_a = RevocationGuard::open(
            &local_a,
            Some(auth_dir.clone()),
            true,
            "auth-1".to_string(),
            Some("secret-hmac-key".to_string()),
            &ctx_clean,
        );
        assert!(!guard_a.is_quarantined());
        guard_a
            .record_generation_transition(1, Some("art-1"), Some("sha-1"), "promoter")
            .unwrap();

        // Take backup of local_a BEFORE revocation!
        let backup = root.join("backup_before_revoke");
        std::fs::create_dir_all(&backup).unwrap();
        std::fs::copy(
            local_a.join(REVOCATION_LEDGER_FILE),
            backup.join(REVOCATION_LEDGER_FILE),
        )
        .unwrap();
        std::fs::copy(
            local_a.join(REVOCATION_CHECKPOINT_FILE),
            backup.join(REVOCATION_CHECKPOINT_FILE),
        )
        .unwrap();

        // Now revoke art-1.
        guard_a
            .record_revocation(
                RevocationKind::Artifact,
                "art-1",
                Some("art-1"),
                Some("sha-1"),
                None,
                None,
                2,
                None,
                None,
                "sec-ops",
                "bad model",
            )
            .unwrap();
        assert!(guard_a
            .check_digest_or_id_revoked(Some("art-99"), Some("sha-1"))
            .is_some());

        // Restore pre-revocation backup pointing to the independent authority!
        let ctx_restored = StartupContext {
            tenant: "t1",
            registry_tenant: Some("t1"),
            registry_generation: 1,
            registry_has_prior_state: true,
            active_artifact_id: Some("art-1"),
            active_artifact_sha256: Some("sha-1"),
            previous_artifact_id: None,
            previous_artifact_sha256: None,
            blob_integrity_errors: &[],
            active_skill_ids: &[],
            active_learning_candidate_ids: &[],
        };
        let guard_restored = RevocationGuard::open(
            &backup,
            Some(auth_dir.clone()),
            true,
            "auth-1".to_string(),
            Some("secret-hmac-key".to_string()),
            &ctx_restored,
        );
        assert!(guard_restored.is_quarantined());

        // Authorized reconcile replays tombstones and keeps sha-1 blacklisted.
        let outcome = guard_restored
            .reconcile("admin-1", "authorized restore reconciliation", false, 1)
            .unwrap();
        assert!(!guard_restored.is_quarantined());
        assert!(outcome.revoked_digests.contains("sha-1"));
        assert!(guard_restored
            .check_digest_or_id_revoked(Some("renamed"), Some("sha-1"))
            .is_some());

        let _ = std::fs::remove_dir_all(&root);
    }
}

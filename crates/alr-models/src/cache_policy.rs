//! Versioned, tenant-isolated, revocation-safe decision cache (§19, P3).
//!
//! Replaces unsafe text-only FNV lookups with a bounded cache keyed on a
//! length-prefixed SHA-256 over ALL state dimensions that affect decision semantics:
//! tenant, model revision, active skill-bank generation, revoked skills set,
//! calibration artifact version, risk class / policy version, drift generation,
//! budget profile, and canonicalized input payload.

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap, VecDeque};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionCacheEpoch {
    pub tenant_id: String,
    pub model_revision: String,
    #[serde(default)]
    pub model_digest: String,
    #[serde(default)]
    pub tokenizer_digest: String,
    pub skill_bank_revision: u64,
    #[serde(default)]
    pub adapter_generation: u64,
    pub revoked_skills: BTreeSet<String>,
    #[serde(default)]
    pub revocation_epoch: u64,
    pub calibration_version: String,
    pub risk_class: String,
    pub policy_version: String,
    pub drift_generation: u64,
    pub budget_profile: String,
    #[serde(default)]
    pub runtime_memory_mode: String,
}

impl Default for DecisionCacheEpoch {
    fn default() -> Self {
        Self {
            tenant_id: "default".to_string(),
            model_revision: "alr-v7-canonical".to_string(),
            model_digest: String::new(),
            tokenizer_digest: String::new(),
            skill_bank_revision: 1,
            adapter_generation: 0,
            revoked_skills: BTreeSet::new(),
            revocation_epoch: 0,
            calibration_version: "none".to_string(),
            risk_class: "informational".to_string(),
            policy_version: "v7-default".to_string(),
            drift_generation: 0,
            budget_profile: "adaptive".to_string(),
            runtime_memory_mode: String::new(),
        }
    }
}

const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";

#[inline]
fn hash_len_prefixed_part(h: &mut Sha256, bytes: &[u8]) {
    h.update((bytes.len() as u64).to_le_bytes());
    h.update(bytes);
}

#[inline]
fn hash_u64_ascii_part(h: &mut Sha256, mut v: u64) {
    let mut buf = [0u8; 20];
    let mut pos = buf.len();
    if v == 0 {
        pos -= 1;
        buf[pos] = b'0';
    } else {
        while v > 0 {
            pos -= 1;
            buf[pos] = b'0' + (v % 10) as u8;
            v /= 10;
        }
    }
    hash_len_prefixed_part(h, &buf[pos..]);
}

#[inline]
fn encode_hex_stack(digest: &[u8; 32]) -> [u8; 64] {
    let mut out = [0u8; 64];
    for (i, &b) in digest.iter().enumerate() {
        out[i * 2] = HEX_LOWER[(b >> 4) as usize];
        out[i * 2 + 1] = HEX_LOWER[(b & 0x0f) as usize];
    }
    out
}

impl DecisionCacheEpoch {
    fn epoch_digest_bytes_with_risk(&self, risk_override: Option<&str>) -> [u8; 32] {
        let mut h = Sha256::new();
        hash_len_prefixed_part(&mut h, self.tenant_id.as_bytes());
        hash_len_prefixed_part(&mut h, self.model_revision.as_bytes());
        hash_len_prefixed_part(&mut h, self.model_digest.as_bytes());
        hash_len_prefixed_part(&mut h, self.tokenizer_digest.as_bytes());
        hash_u64_ascii_part(&mut h, self.skill_bank_revision);
        hash_u64_ascii_part(&mut h, self.adapter_generation);
        hash_u64_ascii_part(&mut h, self.revocation_epoch);
        hash_len_prefixed_part(&mut h, self.calibration_version.as_bytes());
        hash_len_prefixed_part(
            &mut h,
            risk_override.unwrap_or(self.risk_class.as_str()).as_bytes(),
        );
        hash_len_prefixed_part(&mut h, self.policy_version.as_bytes());
        hash_u64_ascii_part(&mut h, self.drift_generation);
        hash_len_prefixed_part(&mut h, self.budget_profile.as_bytes());
        hash_len_prefixed_part(&mut h, self.runtime_memory_mode.as_bytes());
        h.update((self.revoked_skills.len() as u64).to_le_bytes());
        for r in &self.revoked_skills {
            hash_len_prefixed_part(&mut h, r.as_bytes());
        }
        h.finalize().into()
    }

    pub fn epoch_digest_bytes(&self) -> [u8; 32] {
        self.epoch_digest_bytes_with_risk(None)
    }

    pub fn epoch_digest(&self) -> String {
        let digest = self.epoch_digest_bytes_with_risk(None);
        hex::encode(digest)
    }

    /// Allocation-minimal 32-byte key hash over the full epoch + canonical input payload.
    pub fn key_bytes_with_risk(
        &self,
        risk_override: Option<&str>,
        canonical_input: &str,
    ) -> [u8; 32] {
        let ep_digest = self.epoch_digest_bytes_with_risk(risk_override);
        let ep_hex = encode_hex_stack(&ep_digest);
        let mut h = Sha256::new();
        hash_len_prefixed_part(&mut h, &ep_hex);
        hash_len_prefixed_part(&mut h, canonical_input.as_bytes());
        h.finalize().into()
    }

    pub fn key_for_input(&self, canonical_input: &str) -> String {
        let key = self.key_bytes_with_risk(None, canonical_input);
        hex::encode(key)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DecisionCacheStats {
    pub hits: u64,
    pub misses: u64,
    pub invalidations: u64,
    pub evictions: u64,
    pub entries: usize,
    pub max_entries: usize,
    pub approx_bytes: usize,
}

#[derive(Debug)]
struct CacheEntry<V> {
    tenant_id: String,
    epoch_digest: [u8; 32],
    value: V,
    bytes: usize,
}

#[derive(Debug)]
struct InnerCache<V> {
    epoch_counts: HashMap<[u8; 32], usize>,
    map: HashMap<[u8; 32], CacheEntry<V>>,
    order: VecDeque<[u8; 32]>,
    max_entries: usize,
    max_bytes: usize,
    cur_bytes: usize,
    hits: u64,
    misses: u64,
    invalidations: u64,
    evictions: u64,
}

impl<V> InnerCache<V> {
    fn dec_epoch(&mut self, ep: &[u8; 32]) {
        if let Some(cnt) = self.epoch_counts.get_mut(ep) {
            if *cnt <= 1 {
                self.epoch_counts.remove(ep);
            } else {
                *cnt -= 1;
            }
        }
    }
}

/// Thread-safe, bounded, epoch-invalidating cache for canonical runtime decisions.
#[derive(Debug)]
pub struct VersionedDecisionCache<V> {
    inner: Mutex<InnerCache<V>>,
}

impl<V: Clone> VersionedDecisionCache<V> {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            inner: Mutex::new(InnerCache {
                epoch_counts: HashMap::new(),
                map: HashMap::new(),
                order: VecDeque::new(),
                max_entries: max_entries.max(1),
                max_bytes: max_bytes.max(1024),
                cur_bytes: 0,
                hits: 0,
                misses: 0,
                invalidations: 0,
                evictions: 0,
            }),
        }
    }

    pub fn get(&self, epoch: &DecisionCacheEpoch, canonical_input: &str) -> Option<V> {
        self.get_with_risk(epoch, None, canonical_input)
    }

    /// Allocation-minimal cache lookup allowing an in-place risk class override without cloning `epoch`.
    pub fn get_with_risk(
        &self,
        epoch: &DecisionCacheEpoch,
        risk_override: Option<&str>,
        canonical_input: &str,
    ) -> Option<V> {
        let key = epoch.key_bytes_with_risk(risk_override, canonical_input);
        let mut guard = self.inner.lock();
        if let Some(entry) = guard.map.get(&key) {
            let out = entry.value.clone();
            guard.hits += 1;
            Some(out)
        } else {
            guard.misses += 1;
            None
        }
    }

    pub fn insert(
        &self,
        epoch: &DecisionCacheEpoch,
        canonical_input: &str,
        value: V,
        est_bytes: usize,
    ) {
        self.insert_with_risk(epoch, None, canonical_input, value, est_bytes);
    }

    /// Bounded insertion allowing an in-place risk class override without cloning `epoch`.
    pub fn insert_with_risk(
        &self,
        epoch: &DecisionCacheEpoch,
        risk_override: Option<&str>,
        canonical_input: &str,
        value: V,
        est_bytes: usize,
    ) {
        let ep_digest = epoch.epoch_digest_bytes_with_risk(risk_override);
        let key = {
            let ep_hex = encode_hex_stack(&ep_digest);
            let mut h = Sha256::new();
            hash_len_prefixed_part(&mut h, &ep_hex);
            hash_len_prefixed_part(&mut h, canonical_input.as_bytes());
            let arr: [u8; 32] = h.finalize().into();
            arr
        };
        let entry_bytes = est_bytes.saturating_add(160);
        let mut guard = self.inner.lock();
        let inner = &mut *guard;
        if entry_bytes > inner.max_bytes {
            return;
        }
        if let Some(prev) = inner.map.get_mut(&key) {
            let old_b = prev.bytes;
            prev.value = value;
            prev.bytes = entry_bytes;
            inner.cur_bytes = inner
                .cur_bytes
                .saturating_sub(old_b)
                .saturating_add(entry_bytes);
            return;
        }
        while (inner.map.len() >= inner.max_entries
            || inner.cur_bytes + entry_bytes > inner.max_bytes)
            && !inner.order.is_empty()
        {
            if let Some(old_k) = inner.order.pop_front() {
                if let Some(old) = inner.map.remove(&old_k) {
                    inner.cur_bytes = inner.cur_bytes.saturating_sub(old.bytes);
                    inner.dec_epoch(&old.epoch_digest);
                    inner.evictions += 1;
                }
            }
        }
        *inner.epoch_counts.entry(ep_digest).or_insert(0) += 1;
        inner.order.push_back(key);
        inner.map.insert(
            key,
            CacheEntry {
                tenant_id: epoch.tenant_id.clone(),
                epoch_digest: ep_digest,
                value,
                bytes: entry_bytes,
            },
        );
        inner.cur_bytes = inner.cur_bytes.saturating_add(entry_bytes);
    }

    /// Explicitly invalidate entries (for example on tenant wipe, rollback, or drift alarm).
    pub fn invalidate_all(&self) {
        let mut guard = self.inner.lock();
        guard.invalidations += guard.map.len() as u64;
        guard.map.clear();
        guard.order.clear();
        guard.epoch_counts.clear();
        guard.cur_bytes = 0;
    }

    /// Invalidate all entries belonging to a specific tenant without disturbing other tenants.
    pub fn invalidate_tenant(&self, tenant_id: &str) {
        let mut guard = self.inner.lock();
        let to_drop: Vec<[u8; 32]> = guard
            .map
            .iter()
            .filter(|(_, entry)| entry.tenant_id == tenant_id)
            .map(|(k, _)| *k)
            .collect();
        for k in &to_drop {
            if let Some(old) = guard.map.remove(k) {
                guard.cur_bytes = guard.cur_bytes.saturating_sub(old.bytes);
                guard.dec_epoch(&old.epoch_digest);
                guard.invalidations += 1;
            }
        }
        if !to_drop.is_empty() {
            let drop_set: BTreeSet<[u8; 32]> = to_drop.into_iter().collect();
            guard.order.retain(|k| !drop_set.contains(k));
        }
    }

    /// Invalidate all entries matching a specific epoch without disturbing other tenants or epochs.
    pub fn invalidate_epoch(&self, epoch: &DecisionCacheEpoch) {
        let target = epoch.epoch_digest_bytes();
        let mut guard = self.inner.lock();
        let to_drop: Vec<[u8; 32]> = guard
            .map
            .iter()
            .filter(|(_, entry)| entry.epoch_digest == target)
            .map(|(k, _)| *k)
            .collect();
        for k in &to_drop {
            if let Some(old) = guard.map.remove(k) {
                guard.cur_bytes = guard.cur_bytes.saturating_sub(old.bytes);
                guard.dec_epoch(&old.epoch_digest);
                guard.invalidations += 1;
            }
        }
        if !to_drop.is_empty() {
            let drop_set: BTreeSet<[u8; 32]> = to_drop.into_iter().collect();
            guard.order.retain(|k| !drop_set.contains(k));
        }
    }

    pub fn stats(&self) -> DecisionCacheStats {
        let guard = self.inner.lock();
        DecisionCacheStats {
            hits: guard.hits,
            misses: guard.misses,
            invalidations: guard.invalidations,
            evictions: guard.evictions,
            entries: guard.map.len(),
            max_entries: guard.max_entries,
            approx_bytes: guard.cur_bytes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalidates_on_all_semantic_epoch_transitions() {
        let cache = VersionedDecisionCache::<String>::new(64, 65536);
        let base = DecisionCacheEpoch::default();
        cache.insert(&base, "cancel transfer", "cancel_transfer".into(), 64);
        assert_eq!(
            cache.get(&base, "cancel transfer").as_deref(),
            Some("cancel_transfer")
        );

        // Different tenant -> miss
        let mut e_tenant = base.clone();
        e_tenant.tenant_id = "tenant-b".into();
        assert!(cache.get(&e_tenant, "cancel transfer").is_none());

        // Skill promotion/rollback -> miss
        let mut e_skill = base.clone();
        e_skill.skill_bank_revision += 1;
        assert!(cache.get(&e_skill, "cancel transfer").is_none());

        // Adapter generation bump -> miss
        let mut e_adapter = base.clone();
        e_adapter.adapter_generation += 1;
        assert!(cache.get(&e_adapter, "cancel transfer").is_none());

        // Skill revocation or revocation_epoch bump -> miss
        let mut e_rev = base.clone();
        e_rev.revoked_skills.insert("cancel_transfer".into());
        assert!(cache.get(&e_rev, "cancel transfer").is_none());

        let mut e_rev_epoch = base.clone();
        e_rev_epoch.revocation_epoch += 1;
        assert!(cache.get(&e_rev_epoch, "cancel transfer").is_none());

        // Model / tokenizer digest change -> miss
        let mut e_mdig = base.clone();
        e_mdig.model_digest = "sha256:model-v2".into();
        assert!(cache.get(&e_mdig, "cancel transfer").is_none());

        let mut e_tdig = base.clone();
        e_tdig.tokenizer_digest = "sha256:tok-v2".into();
        assert!(cache.get(&e_tdig, "cancel transfer").is_none());

        // Calibration artifact change -> miss
        let mut e_cal = base.clone();
        e_cal.calibration_version = "v7@abc123".into();
        assert!(cache.get(&e_cal, "cancel transfer").is_none());

        // Risk class or policy version change -> miss
        let mut e_risk = base.clone();
        e_risk.risk_class = "financial".into();
        assert!(cache.get(&e_risk, "cancel transfer").is_none());

        let mut e_pol = base.clone();
        e_pol.policy_version = "strict-v2".into();
        assert!(cache.get(&e_pol, "cancel transfer").is_none());

        // Drift generation bump -> miss
        let mut e_drift = base.clone();
        e_drift.drift_generation += 1;
        assert!(cache.get(&e_drift, "cancel transfer").is_none());

        // Model version bump -> miss
        let mut e_model = base.clone();
        e_model.model_revision = "alr-v7-2".into();
        assert!(cache.get(&e_model, "cancel transfer").is_none());

        // Tenant-scoped explicit invalidation spares other tenants
        cache.insert(&e_tenant, "cancel transfer", "tenant_b_ans".into(), 64);
        cache.invalidate_tenant("default");
        assert!(cache.get(&base, "cancel transfer").is_none());
        assert_eq!(
            cache.get(&e_tenant, "cancel transfer").as_deref(),
            Some("tenant_b_ans")
        );

        // Oversized entries never breach max_bytes
        let small = VersionedDecisionCache::<String>::new(8, 1024);
        small.insert(&base, "huge", "x".repeat(4096), 4096);
        assert!(small.stats().approx_bytes <= 1024);
        assert_eq!(small.stats().entries, 0);
    }
}

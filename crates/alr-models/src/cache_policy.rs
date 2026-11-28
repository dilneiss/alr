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
    pub skill_bank_revision: u64,
    pub revoked_skills: BTreeSet<String>,
    pub calibration_version: String,
    pub risk_class: String,
    pub policy_version: String,
    pub drift_generation: u64,
    pub budget_profile: String,
}

impl Default for DecisionCacheEpoch {
    fn default() -> Self {
        Self {
            tenant_id: "default".to_string(),
            model_revision: "alr-v7-canonical".to_string(),
            skill_bank_revision: 1,
            revoked_skills: BTreeSet::new(),
            calibration_version: "none".to_string(),
            risk_class: "informational".to_string(),
            policy_version: "v7-default".to_string(),
            drift_generation: 0,
            budget_profile: "adaptive".to_string(),
        }
    }
}

impl DecisionCacheEpoch {
    pub fn epoch_digest(&self) -> String {
        let mut h = Sha256::new();
        for part in [
            self.tenant_id.as_str(),
            self.model_revision.as_str(),
            &self.skill_bank_revision.to_string(),
            self.calibration_version.as_str(),
            self.risk_class.as_str(),
            self.policy_version.as_str(),
            &self.drift_generation.to_string(),
            self.budget_profile.as_str(),
        ] {
            h.update((part.len() as u64).to_le_bytes());
            h.update(part.as_bytes());
        }
        h.update((self.revoked_skills.len() as u64).to_le_bytes());
        for r in &self.revoked_skills {
            h.update((r.len() as u64).to_le_bytes());
            h.update(r.as_bytes());
        }
        hex::encode(h.finalize())
    }

    pub fn key_for_input(&self, canonical_input: &str) -> String {
        let mut h = Sha256::new();
        let ep = self.epoch_digest();
        h.update((ep.len() as u64).to_le_bytes());
        h.update(ep.as_bytes());
        h.update((canonical_input.len() as u64).to_le_bytes());
        h.update(canonical_input.as_bytes());
        hex::encode(h.finalize())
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
struct InnerCache<V> {
    epoch_prefix: BTreeSet<String>,
    map: HashMap<String, (String, V, usize)>,
    order: VecDeque<String>,
    max_entries: usize,
    max_bytes: usize,
    cur_bytes: usize,
    hits: u64,
    misses: u64,
    invalidations: u64,
    evictions: u64,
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
                epoch_prefix: BTreeSet::new(),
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
        let key = epoch.key_for_input(canonical_input);
        let mut guard = self.inner.lock();
        if let Some((_, val, _)) = guard.map.get(&key).cloned() {
            guard.hits += 1;
            Some(val)
        } else {
            guard.misses += 1;
            None
        }
    }

    pub fn insert(&self, epoch: &DecisionCacheEpoch, canonical_input: &str, value: V, est_bytes: usize) {
        let ep_digest = epoch.epoch_digest();
        let key = epoch.key_for_input(canonical_input);
        let entry_bytes = est_bytes.saturating_add(160);
        let mut guard = self.inner.lock();
        let inner = &mut *guard;
        inner.epoch_prefix.insert(ep_digest);
        if let Some((_, prev_val, prev_b)) = inner.map.get_mut(&key) {
            let old_b = *prev_b;
            *prev_val = value;
            *prev_b = entry_bytes;
            inner.cur_bytes = inner.cur_bytes.saturating_sub(old_b).saturating_add(entry_bytes);
            return;
        }
        while (inner.map.len() >= inner.max_entries || inner.cur_bytes + entry_bytes > inner.max_bytes)
            && !inner.order.is_empty()
        {
            if let Some(old_k) = inner.order.pop_front() {
                if let Some((_, _, old_b)) = inner.map.remove(&old_k) {
                    inner.cur_bytes = inner.cur_bytes.saturating_sub(old_b);
                    inner.evictions += 1;
                }
            }
        }
        inner.order.push_back(key.clone());
        inner.map.insert(key, (epoch.tenant_id.clone(), value, entry_bytes));
        inner.cur_bytes = inner.cur_bytes.saturating_add(entry_bytes);
    }

    /// Explicitly invalidate entries (for example on tenant wipe, rollback, or drift alarm).
    pub fn invalidate_all(&self) {
        let mut guard = self.inner.lock();
        guard.invalidations += guard.map.len() as u64;
        guard.map.clear();
        guard.order.clear();
        guard.epoch_prefix.clear();
        guard.cur_bytes = 0;
    }

    /// Invalidate all entries belonging to a specific tenant without disturbing other tenants.
    pub fn invalidate_tenant(&self, tenant_id: &str) {
        let mut guard = self.inner.lock();
        let to_drop: Vec<String> = guard
            .map
            .iter()
            .filter(|(_, (tid, _, _))| tid == tenant_id)
            .map(|(k, _)| k.clone())
            .collect();
        for k in &to_drop {
            if let Some((_, _, b)) = guard.map.remove(k) {
                guard.cur_bytes = guard.cur_bytes.saturating_sub(b);
                guard.invalidations += 1;
            }
        }
        if !to_drop.is_empty() {
            let drop_set: BTreeSet<&String> = to_drop.iter().collect();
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
        assert_eq!(cache.get(&base, "cancel transfer").as_deref(), Some("cancel_transfer"));

        // Different tenant -> miss
        let mut e_tenant = base.clone();
        e_tenant.tenant_id = "tenant-b".into();
        assert!(cache.get(&e_tenant, "cancel transfer").is_none());

        // Skill promotion/rollback -> miss
        let mut e_skill = base.clone();
        e_skill.skill_bank_revision += 1;
        assert!(cache.get(&e_skill, "cancel transfer").is_none());

        // Skill revocation -> miss
        let mut e_rev = base.clone();
        e_rev.revoked_skills.insert("cancel_transfer".into());
        assert!(cache.get(&e_rev, "cancel transfer").is_none());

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
        assert_eq!(cache.get(&e_tenant, "cancel transfer").as_deref(), Some("tenant_b_ans"));
    }
}

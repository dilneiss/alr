//! Research-only authenticated ingestion. A trusted caller owns the verifier,
//! its symmetric key, clock and schema pin. Optional local durable replay is
//! separate from the default session-local mode. No authorization is granted.
use crate::decisions::{DecisionEvidenceItem, TrustTier};
use crate::research_schema_adapter::{evaluate_schema_case, AdapterOutcome, PinnedSchema};
use crate::research_typed_facts::{identifier, TypedFactCase};
use anyhow::{ensure, Result};
use chrono::DateTime;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

type HmacSha256 = Hmac<Sha256>;
const DOMAIN: &[u8] = b"ALR-RESEARCH-RECORD-V1\0";
const MAX_TTL: i64 = 300;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    tenant: String,
    source: String,
    key_id: String,
    schema_sha256: String,
    nonce: String,
    issued_at: i64,
    expires_at: i64,
    evidence_json: String,
    mac_hex: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedCase {
    pub request: TypedFactCase,
    pub envelopes: Vec<Envelope>,
}

#[derive(Serialize)]
pub struct AuthenticationTrace {
    nonce: String,
    evidence_sha256: String,
    issued_at: i64,
    expires_at: i64,
}

#[derive(Serialize)]
pub struct AuthenticatedOutcome {
    pub tenant: String,
    pub source: String,
    pub key_id: String,
    pub records: BTreeMap<String, AuthenticationTrace>,
    pub adapter: AdapterOutcome,
}

pub struct Verifier {
    tenant: String,
    source: String,
    key_id: String,
    key: [u8; 32],
    schema: PinnedSchema,
    capacity: usize,
    seen: BTreeMap<String, i64>,
    last_now: Option<i64>,
    #[cfg(feature = "research-durable-replay")]
    durable: Option<crate::research_replay_store::ReplayStore>,
}

impl Envelope {
    fn update_mac(&self, mac: &mut HmacSha256) {
        mac.update(DOMAIN);
        // Exact byte strings framed by 64-bit big-endian lengths; no JSON
        // reserialization or delimiter ambiguity in the signed message.
        for s in [
            &self.tenant,
            &self.source,
            &self.key_id,
            &self.schema_sha256,
            &self.nonce,
            &self.evidence_json,
        ] {
            mac.update(&(s.len() as u64).to_be_bytes());
            mac.update(s.as_bytes());
        }
        mac.update(&self.issued_at.to_be_bytes());
        mac.update(&self.expires_at.to_be_bytes());
    }
}

impl Verifier {
    pub fn new(
        tenant: String,
        source: String,
        key_id: String,
        key: [u8; 32],
        schema: PinnedSchema,
        capacity: usize,
    ) -> Result<Self> {
        ensure!(
            [&tenant, &source, &key_id]
                .into_iter()
                .all(|v| identifier(v)),
            "invalid verifier binding"
        );
        ensure!((1..=65536).contains(&capacity), "invalid replay capacity");
        Ok(Self {
            tenant,
            source,
            key_id,
            key,
            schema,
            capacity,
            seen: BTreeMap::new(),
            last_now: None,
            #[cfg(feature = "research-durable-replay")]
            durable: None,
        })
    }

    #[cfg(feature = "research-durable-replay")]
    pub fn with_durable_replay(mut self, path: &std::path::Path, provision: bool) -> Result<Self> {
        ensure!(
            self.last_now.is_none(),
            "cannot switch an active verifier to durable replay"
        );
        self.durable = Some(crate::research_replay_store::ReplayStore::open(
            path,
            provision,
            [
                &self.tenant,
                &self.source,
                &self.key_id,
                self.schema.digest(),
            ],
            self.capacity,
        )?);
        Ok(self)
    }

    pub fn evaluate(&mut self, input: &SignedCase, now: i64) -> Result<AuthenticatedOutcome> {
        ensure!(
            self.last_now.is_none_or(|last| now >= last),
            "clock rollback"
        );
        // Update even on failed requests. Expired nonce entries can never
        // become eligible again inside this verifier due to clock rollback.
        self.last_now = Some(now);
        self.seen.retain(|_, expiry| *expiry > now);
        #[cfg(feature = "research-durable-replay")]
        if let Some(store) = &mut self.durable {
            store.advance(now)?;
        }
        ensure!(
            input.request.case.evidence.is_empty(),
            "unsigned evidence forbidden"
        );
        let reference = DateTime::parse_from_rfc3339(&input.request.case.reference_time)?;
        ensure!(
            reference.timestamp() == now && reference.timestamp_subsec_nanos() == 0,
            "reference time differs from trusted clock"
        );
        ensure!(
            (1..=64).contains(&input.envelopes.len()),
            "invalid envelope count"
        );
        ensure!(
            self.seen.len() + input.envelopes.len() <= self.capacity,
            "replay capacity exhausted"
        );
        let mut staged = BTreeMap::new();
        let mut records = BTreeMap::new();
        let mut request = input.request.clone();
        for e in &input.envelopes {
            ensure!(
                e.tenant == self.tenant
                    && e.source == self.source
                    && e.key_id == self.key_id
                    && e.schema_sha256 == self.schema.digest(),
                "envelope binding mismatch"
            );
            ensure!(
                identifier(&e.nonce) && e.evidence_json.len() <= 16384 && e.mac_hex.len() == 64,
                "invalid envelope bounds"
            );
            ensure!(
                e.issued_at <= now
                    && now < e.expires_at
                    && e.expires_at
                        .checked_sub(e.issued_at)
                        .is_some_and(|d| (1..=MAX_TTL).contains(&d)),
                "envelope outside freshness window"
            );
            let mut mac = HmacSha256::new_from_slice(&self.key)?;
            e.update_mac(&mut mac);
            let tag = hex::decode(&e.mac_hex)?;
            mac.verify_slice(&tag)
                .map_err(|_| anyhow::anyhow!("record authentication failed"))?;
            ensure!(
                !self.seen.contains_key(&e.nonce)
                    && staged.insert(e.nonce.clone(), e.expires_at).is_none(),
                "replayed nonce"
            );
            let mut item: DecisionEvidenceItem = serde_json::from_str(&e.evidence_json)?;
            // A record sender cannot grant itself authority. Untrusted input
            // remains untrusted; other trust labels are downgraded.
            if item.trust_tier != TrustTier::Untrusted {
                item.trust_tier = TrustTier::Unverified;
            }
            let trace = AuthenticationTrace {
                nonce: e.nonce.clone(),
                evidence_sha256: hex::encode(Sha256::digest(e.evidence_json.as_bytes())),
                issued_at: e.issued_at,
                expires_at: e.expires_at,
            };
            ensure!(
                records.insert(item.id.clone(), trace).is_none(),
                "duplicate signed record ID"
            );
            request.case.evidence.push(item);
        }
        let adapter = evaluate_schema_case(&self.schema, &request)?;
        ensure!(
            adapter.outcome.excluded.is_empty() && adapter.records.len() == records.len(),
            "authenticated record rejected by schema or scope"
        );
        // Commit all nonces only after the complete request has passed.
        // An invalid mixed batch cannot burn a valid envelope's nonce.
        #[cfg(feature = "research-durable-replay")]
        if let Some(store) = &mut self.durable {
            store.commit(now, &staged)?;
        } else {
            self.seen.extend(staged);
        }
        #[cfg(not(feature = "research-durable-replay"))]
        self.seen.extend(staged);
        Ok(AuthenticatedOutcome {
            tenant: self.tenant.clone(),
            source: self.source.clone(),
            key_id: self.key_id.clone(),
            records,
            adapter,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mac_frames_are_unambiguous_and_bind_metadata() {
        let mut e = Envelope {
            tenant: "a".into(),
            source: "bc".into(),
            key_id: "k".into(),
            schema_sha256: "schema".into(),
            nonce: "n".into(),
            issued_at: 1,
            expires_at: 2,
            evidence_json: "{}".into(),
            mac_hex: String::new(),
        };
        let tag = |e: &Envelope| {
            let mut m = HmacSha256::new_from_slice(&[7; 32]).unwrap();
            e.update_mac(&mut m);
            m.finalize().into_bytes()
        };
        let a = tag(&e);
        e.tenant = "ab".into();
        e.source = "c".into();
        assert_ne!(a, tag(&e));
        e.tenant = "a".into();
        e.source = "bc".into();
        e.expires_at = 3;
        assert_ne!(a, tag(&e));
        e.expires_at = 2;
        e.evidence_json = "{ }".into();
        assert_ne!(a, tag(&e));
    }
}

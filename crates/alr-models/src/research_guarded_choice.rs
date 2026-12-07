//! Pinned, evidence-bound Choice research interface. The policy and schema
//! pins are owned by the caller, not the request. Text inference is a shadow
//! diagnostic only; typed records are required for a choice. This is not an
//! authentication protocol, serving endpoint, or action authorization.
use crate::decisions::{check_json_depth, DecisionEvidenceItem};
use crate::research_conditions::{
    evaluate_scoped_conditions, evaluate_scoped_conditions_with_model, Condition, ConditionState,
    ScopedConditionCase, ScopedConditionOutcome,
};
use crate::research_schema_adapter::{evaluate_schema_case, AdapterOutcome, PinnedSchema};
use crate::research_typed_facts::{identifier, Claim, TypedFactCase};
use crate::semantic_compiler::SemanticCompilerModel;
use anyhow::{ensure, Result};
use chrono::DateTime;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

fn sha(raw: &[u8]) -> String {
    hex::encode(Sha256::digest(raw))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Alternative {
    label: String,
    condition: Condition,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TextAtom {
    claim_id: String,
    proposition: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    version: u32,
    tenant: String,
    policy_id: String,
    schema_sha256: String,
    alternatives: Vec<Alternative>,
    claims: Vec<Claim>,
    text_atoms: Vec<TextAtom>,
}

pub struct PinnedChoicePolicy {
    tenant: String,
    id: String,
    digest: String,
    schema: PinnedSchema,
    alternatives: BTreeMap<String, Condition>,
    claims: Vec<Claim>,
    shadow: BTreeMap<String, Condition>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuardedChoiceRequest {
    pub tenant: String,
    pub policy_sha256: String,
    pub subject_id: String,
    pub reference_time: String,
    pub records: Vec<DecisionEvidenceItem>,
    #[serde(default)]
    pub text_records: Vec<DecisionEvidenceItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GuardReason {
    UniqueProven,
    RecordIntegrityFailure,
    ConflictingPremise,
    MultipleApplicable,
    UnknownPremise,
    NoApplicable,
}

#[derive(Serialize)]
pub struct GuardedChoiceOutcome {
    pub research_only: bool,
    pub formal_qualification: bool,
    pub action_authorized: bool,
    pub tenant: String,
    pub policy_id: String,
    pub policy_sha256: String,
    pub subject_id: String,
    pub reference_time: String,
    pub diagnostic_choice: Option<String>,
    pub reason: GuardReason,
    pub typed: AdapterOutcome,
    pub text_shadow: Option<ScopedConditionOutcome>,
    pub text_shadow_record_sha256: BTreeMap<String, String>,
}

fn shadow_condition(
    condition: &Condition,
    atoms: &BTreeMap<String, String>,
    used: &mut BTreeSet<String>,
) -> Result<Condition> {
    Ok(match condition {
        Condition::Atom { proposition } => {
            used.insert(proposition.clone());
            Condition::Atom {
                proposition: atoms
                    .get(proposition)
                    .ok_or_else(|| anyhow::anyhow!("missing text binding"))?
                    .clone(),
            }
        }
        Condition::All { terms } => Condition::All {
            terms: terms
                .iter()
                .map(|c| shadow_condition(c, atoms, used))
                .collect::<Result<_>>()?,
        },
        Condition::Any { terms } => Condition::Any {
            terms: terms
                .iter()
                .map(|c| shadow_condition(c, atoms, used))
                .collect::<Result<_>>()?,
        },
        Condition::Not { term } => Condition::Not {
            term: Box::new(shadow_condition(term, atoms, used)?),
        },
    })
}

fn scoped(
    subject: &str,
    time: &str,
    evidence: Vec<DecisionEvidenceItem>,
    alternatives: &BTreeMap<String, Condition>,
) -> ScopedConditionCase {
    ScopedConditionCase {
        subject_id: subject.into(),
        reference_time: time.into(),
        evidence,
        alternatives: alternatives.clone(),
    }
}

fn decide(out: &ScopedConditionOutcome) -> (Option<String>, GuardReason) {
    use ConditionState::*;
    if out.excluded.values().any(|r| {
        matches!(
            *r,
            "record_digest_mismatch"
                | "invalid_schema_record"
                | "invalid_typed_record"
                | "unsafe_or_empty_excerpt"
        )
    }) {
        return (None, GuardReason::RecordIntegrityFailure);
    }
    // A conflict is material even if an OR/AND masks it at the root. This
    // intentionally stricter policy never changes legacy condition semantics.
    if out.atoms.values().any(|a| a.state == Conflicting) {
        return (None, GuardReason::ConflictingPremise);
    }
    let count = out.states.values().filter(|s| **s == True).count();
    if count > 1 {
        return (None, GuardReason::MultipleApplicable);
    }
    if out
        .states
        .values()
        .any(|s| matches!(s, Unknown | Conflicting))
    {
        return (None, GuardReason::UnknownPremise);
    }
    if let Some(choice) = &out.diagnostic_choice {
        return (Some(choice.clone()), GuardReason::UniqueProven);
    }
    (None, GuardReason::NoApplicable)
}

impl PinnedChoicePolicy {
    pub fn load(
        raw: &[u8],
        expected_sha256: &str,
        expected_tenant: &str,
        schema_raw: &[u8],
    ) -> Result<Self> {
        ensure!(
            raw.len() <= 65536 && sha(raw) == expected_sha256,
            "policy digest mismatch or size exceeded"
        );
        check_json_depth(&serde_json::from_slice(raw)?, 24)?;
        // Decode the original bytes, not the intermediate Value: duplicate
        // struct fields must fail. Alternatives are a list with explicit IDs.
        let d: Definition = serde_json::from_slice(raw)?;
        ensure!(
            d.version == 1
                && identifier(&d.tenant)
                && d.tenant == expected_tenant
                && identifier(&d.policy_id),
            "policy identity mismatch"
        );
        let schema = PinnedSchema::load(schema_raw, &d.schema_sha256)?;
        ensure!(
            (2..=14).contains(&d.alternatives.len()),
            "invalid alternative inventory"
        );
        let mut alternatives = BTreeMap::new();
        for a in d.alternatives {
            ensure!(
                identifier(&a.label) && alternatives.insert(a.label, a.condition).is_none(),
                "duplicate or invalid alternative"
            );
        }
        // Validate the complete typed policy against the pinned schema before
        // accepting any request, including the exact claim inventory.
        let time = "2000-01-01T00:00:00Z";
        evaluate_schema_case(
            &schema,
            &TypedFactCase {
                case: scoped("validation", time, vec![], &alternatives),
                claims: d.claims.clone(),
            },
        )?;
        let mut atoms = BTreeMap::new();
        let mut propositions = BTreeSet::new();
        for a in d.text_atoms {
            ensure!(
                identifier(&a.claim_id)
                    && propositions.insert(a.proposition.clone())
                    && atoms.insert(a.claim_id, a.proposition).is_none(),
                "duplicate or invalid text binding"
            );
        }
        let mut used = BTreeSet::new();
        let shadow = alternatives
            .iter()
            .map(|(k, v)| Ok((k.clone(), shadow_condition(v, &atoms, &mut used)?)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        ensure!(
            used == atoms.keys().cloned().collect(),
            "text binding inventory mismatch"
        );
        evaluate_scoped_conditions(&scoped("validation", time, vec![], &shadow))?;
        Ok(Self {
            tenant: d.tenant,
            id: d.policy_id,
            digest: expected_sha256.into(),
            schema,
            alternatives,
            claims: d.claims,
            shadow,
        })
    }

    /// `trusted_time` must come from the caller's clock, not the request.
    /// Record scope/trust metadata remains asserted, not authenticated here.
    pub fn evaluate(
        &self,
        request: &GuardedChoiceRequest,
        trusted_time: &str,
        model: Option<&SemanticCompilerModel>,
    ) -> Result<GuardedChoiceOutcome> {
        ensure!(
            request.tenant == self.tenant
                && request.policy_sha256 == self.digest
                && identifier(&request.subject_id),
            "request binding mismatch"
        );
        ensure!(
            DateTime::parse_from_rfc3339(&request.reference_time)?
                == DateTime::parse_from_rfc3339(trusted_time)?,
            "reference time mismatch"
        );
        ensure!(
            request.records.len() <= 64 && request.text_records.len() <= 64,
            "record inventory too large"
        );
        let mut ids = BTreeSet::new();
        for record in request.records.iter().chain(&request.text_records) {
            ensure!(
                identifier(&record.id) && ids.insert(&record.id) && record.excerpt.len() <= 4096,
                "duplicate or invalid evidence ID"
            );
        }
        let typed = evaluate_schema_case(
            &self.schema,
            &TypedFactCase {
                case: scoped(
                    &request.subject_id,
                    trusted_time,
                    request.records.clone(),
                    &self.alternatives,
                ),
                claims: self.claims.clone(),
            },
        )?;
        let (diagnostic_choice, reason) = decide(&typed.outcome);
        // Text shadow is separately bound and can neither establish nor
        // override the typed decision. Digest mismatch is a request error.
        let mut hashes = BTreeMap::new();
        for r in &request.text_records {
            let digest = sha(r.excerpt.as_bytes());
            ensure!(
                r.sha256.as_deref() == Some(&digest),
                "text record digest mismatch"
            );
            hashes.insert(r.id.clone(), digest);
        }
        let text_shadow = if request.text_records.is_empty() {
            None
        } else {
            let c = scoped(
                &request.subject_id,
                trusted_time,
                request.text_records.clone(),
                &self.shadow,
            );
            Some(match model {
                Some(m) => evaluate_scoped_conditions_with_model(&c, m)?,
                None => evaluate_scoped_conditions(&c)?,
            })
        };
        Ok(GuardedChoiceOutcome {
            research_only: true,
            formal_qualification: false,
            action_authorized: false,
            tenant: self.tenant.clone(),
            policy_id: self.id.clone(),
            policy_sha256: self.digest.clone(),
            subject_id: request.subject_id.clone(),
            reference_time: trusted_time.into(),
            diagnostic_choice,
            reason,
            typed,
            text_shadow,
            text_shadow_record_sha256: hashes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn fixture() -> (Vec<u8>, Vec<u8>) {
        let schema=serde_json::to_vec(&json!({"id":"s","source_type":"database","subject_key":"subject","fields":[{"key":"ready","argument":"item","predicate":"ready","required":false,"kind":{"type":"boolean"}},{"key":"clear","argument":"item","predicate":"clear","required":false,"kind":{"type":"boolean"}}]})).unwrap();
        let policy=serde_json::to_vec(&json!({"version":1,"tenant":"t","policy_id":"p","schema_sha256":sha(&schema),"alternatives":[{"label":"a","condition":{"op":"atom","proposition":"a"}},{"label":"b","condition":{"op":"atom","proposition":"b"}}],"claims":[{"id":"a","argument":"item","predicate":"ready","comparison":"eq","value":{"type":"boolean","value":true}},{"id":"b","argument":"item","predicate":"clear","comparison":"eq","value":{"type":"boolean","value":true}}],"text_atoms":[{"claim_id":"a","proposition":"The item is ready."},{"claim_id":"b","proposition":"The item is clear."}]})).unwrap();
        (policy, schema)
    }
    const NOW: &str = "2026-12-06T12:00:00Z";
    fn request(policy: &[u8], raw: &str) -> GuardedChoiceRequest {
        serde_json::from_value(json!({"tenant":"t","policy_sha256":sha(policy),"subject_id":"x","reference_time":NOW,"records":[{"id":"r","source_type":"database","subject_id":"x","excerpt":raw,"sha256":sha(raw.as_bytes()),"valid_from":"2026-12-06T00:00:00Z","valid_until":"2026-12-07T00:00:00Z"}]})).unwrap()
    }
    #[test]
    fn policy_and_request_bindings_fail_closed() {
        let (p, s) = fixture();
        assert!(PinnedChoicePolicy::load(&p, "bad", "t", &s).is_err());
        assert!(PinnedChoicePolicy::load(&p, &sha(&p), "other", &s).is_err());
        let policy = PinnedChoicePolicy::load(&p, &sha(&p), "t", &s).unwrap();
        let mut r = request(&p, r#"{"subject":"x","ready":true,"clear":false}"#);
        let out = policy.evaluate(&r, NOW, None).unwrap();
        assert_eq!(out.diagnostic_choice.as_deref(), Some("a"));
        assert!(!out.action_authorized);
        assert!(policy.evaluate(&r, "2026-12-06T12:01:00Z", None).is_err());
        r.tenant = "other".into();
        assert!(policy.evaluate(&r, NOW, None).is_err());
    }
    #[test]
    fn missing_rival_and_corrupt_record_never_choose() {
        let (p, s) = fixture();
        let policy = PinnedChoicePolicy::load(&p, &sha(&p), "t", &s).unwrap();
        let mut r = request(&p, r#"{"subject":"x","ready":true}"#);
        assert_eq!(
            policy.evaluate(&r, NOW, None).unwrap().reason,
            GuardReason::UnknownPremise
        );
        r.records[0].excerpt = r#"{"subject":"x","ready":true,"clear":false}"#.into();
        assert_eq!(
            policy.evaluate(&r, NOW, None).unwrap().reason,
            GuardReason::RecordIntegrityFailure
        );
    }
    #[test]
    fn conflict_veto_survives_logical_short_circuit() {
        let (p, s) = fixture();
        let mut definition: serde_json::Value = serde_json::from_slice(&p).unwrap();
        definition["alternatives"][0]["condition"] = json!({"op":"any","terms":[{"op":"atom","proposition":"a"},{"op":"atom","proposition":"b"}]});
        definition["alternatives"][1]["condition"] =
            json!({"op":"not","term":{"op":"atom","proposition":"a"}});
        let p = serde_json::to_vec(&definition).unwrap();
        let policy = PinnedChoicePolicy::load(&p, &sha(&p), "t", &s).unwrap();
        let mut r = request(&p, r#"{"subject":"x","ready":true,"clear":true}"#);
        let mut second = r.records[0].clone();
        second.id = "s".into();
        second.excerpt = r#"{"subject":"x","clear":false}"#.into();
        second.sha256 = Some(sha(second.excerpt.as_bytes()));
        r.records.push(second);
        let out = policy.evaluate(&r, NOW, None).unwrap();
        assert_eq!(out.typed.outcome.diagnostic_choice.as_deref(), Some("a"));
        assert_eq!(out.reason, GuardReason::ConflictingPremise);
        assert!(out.diagnostic_choice.is_none());
    }
}

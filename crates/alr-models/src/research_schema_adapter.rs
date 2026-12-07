//! Offline schema-bound JSON ingestion. The schema is pinned independently
//! of the record. Digests attest byte integrity, not source authenticity.
use crate::research_conditions::{exclude, ScopedConditionOutcome};
use crate::research_typed_facts::{evaluate_typed_facts, identifier, Fact, Scalar, TypedFactCase};
use anyhow::{ensure, Result};
use chrono::DateTime;
use serde::{
    de::{MapAccess, Visitor},
    Deserialize, Deserializer, Serialize,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum FieldType {
    Boolean,
    Integer {
        unit: String,
    },
    Category {
        domain: String,
        allowed: Vec<String>,
    },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Field {
    key: String,
    argument: String,
    predicate: String,
    required: bool,
    kind: FieldType,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Schema {
    id: String,
    source_type: String,
    subject_key: String,
    fields: Vec<Field>,
}

pub struct PinnedSchema {
    schema: Schema,
    sha256: String,
}

fn sha(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

impl PinnedSchema {
    pub(crate) fn digest(&self) -> &str {
        &self.sha256
    }

    pub fn load(raw: &[u8], expected: &str) -> Result<Self> {
        ensure!(
            raw.len() <= 65536 && sha(raw) == expected,
            "schema digest mismatch or size exceeded"
        );
        let schema: Schema = serde_json::from_slice(raw)?;
        ensure!(
            identifier(&schema.id) && identifier(&schema.subject_key),
            "invalid schema identifier"
        );
        ensure!(
            matches!(
                schema.source_type.as_str(),
                "api"
                    | "database"
                    | "measurement"
                    | "inspection_record"
                    | "observation"
                    | "audit_report"
            ),
            "unsupported source type"
        );
        ensure!(
            (1..=32).contains(&schema.fields.len()),
            "invalid schema field count"
        );
        let mut keys = BTreeSet::from([schema.subject_key.as_str()]);
        let mut bindings = BTreeSet::new();
        for f in &schema.fields {
            ensure!(
                identifier(&f.key) && identifier(&f.argument) && identifier(&f.predicate),
                "invalid field binding"
            );
            ensure!(
                keys.insert(&f.key) && bindings.insert((&f.argument, &f.predicate)),
                "duplicate schema binding"
            );
            match &f.kind {
                FieldType::Boolean => {}
                FieldType::Integer { unit } => ensure!(identifier(unit), "invalid unit"),
                FieldType::Category { domain, allowed } => ensure!(
                    identifier(domain)
                        && (1..=64).contains(&allowed.len())
                        && allowed.iter().all(|x| identifier(x))
                        && allowed.iter().collect::<BTreeSet<_>>().len() == allowed.len(),
                    "invalid category domain"
                ),
            }
        }
        Ok(Self {
            schema,
            sha256: expected.into(),
        })
    }
}

// Do not use Value's object decoder for the record: repeated keys would be
// silently overwritten. Nested containers are rejected by the field types.
struct UniqueObject(BTreeMap<String, Value>);
impl<'de> Deserialize<'de> for UniqueObject {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct ObjectVisitor;
        impl<'de> Visitor<'de> for ObjectVisitor {
            type Value = UniqueObject;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a flat JSON object with unique keys")
            }
            fn visit_map<M: MapAccess<'de>>(
                self,
                mut m: M,
            ) -> std::result::Result<Self::Value, M::Error> {
                let mut fields = BTreeMap::new();
                while let Some((key, value)) = m.next_entry::<String, Value>()? {
                    if fields.len() >= 33 || fields.insert(key, value).is_some() {
                        return Err(serde::de::Error::custom(
                            "duplicate or excessive record keys",
                        ));
                    }
                }
                Ok(UniqueObject(fields))
            }
        }
        d.deserialize_map(ObjectVisitor)
    }
}

type FieldPaths = BTreeMap<String, (String, String)>;

fn convert(schema: &Schema, raw: &str, subject: &str) -> Result<(String, FieldPaths)> {
    ensure!(raw.len() <= 4096, "record size exceeded");
    let UniqueObject(mut fields) = serde_json::from_str(raw)?;
    ensure!(
        fields
            .remove(&schema.subject_key)
            .and_then(|x| x.as_str().map(str::to_owned))
            .as_deref()
            == Some(subject),
        "payload subject mismatch"
    );
    let mut facts = Vec::new();
    let mut paths = BTreeMap::new();
    for f in &schema.fields {
        let v = fields.remove(&f.key);
        if v.as_ref().is_none_or(Value::is_null) {
            ensure!(!f.required, "missing required field");
            continue;
        }
        let v = v.unwrap();
        let value = match &f.kind {
            FieldType::Boolean => Scalar::Boolean {
                value: v
                    .as_bool()
                    .ok_or_else(|| anyhow::anyhow!("expected boolean"))?,
            },
            FieldType::Integer { unit } => Scalar::Integer {
                value: v
                    .as_i64()
                    .ok_or_else(|| anyhow::anyhow!("expected exact integer"))?,
                unit: unit.clone(),
            },
            FieldType::Category { domain, allowed } => {
                let s = v
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("expected category"))?;
                ensure!(
                    allowed.iter().any(|x| x == s),
                    "category outside allowed domain"
                );
                Scalar::Category {
                    value: s.into(),
                    domain: domain.clone(),
                }
            }
        };
        facts.push(Fact {
            argument: f.argument.clone(),
            predicate: f.predicate.clone(),
            value,
        });
        paths.insert(
            format!("/{}", f.key),
            (f.argument.clone(), f.predicate.clone()),
        );
    }
    ensure!(fields.is_empty(), "unknown input field");
    ensure!(!facts.is_empty(), "no present fact fields");
    Ok((serde_json::to_string(&facts)?, paths))
}

#[derive(Serialize)]
pub struct RecordTrace {
    raw_sha256: String,
    typed_sha256: String,
    fields: FieldPaths,
}

#[derive(Serialize)]
pub struct AdapterOutcome {
    pub outcome: ScopedConditionOutcome,
    pub schema_id: String,
    pub schema_sha256: String,
    pub records: BTreeMap<String, RecordTrace>,
    pub raw_sha256: BTreeMap<String, String>,
}

pub fn evaluate_schema_case(
    schema: &PinnedSchema,
    input: &TypedFactCase,
) -> Result<AdapterOutcome> {
    for c in &input.claims {
        let f = schema
            .schema
            .fields
            .iter()
            .find(|f| f.argument == c.argument && f.predicate == c.predicate)
            .ok_or_else(|| anyhow::anyhow!("claim field not declared in schema"))?;
        let compatible = match (&f.kind, &c.value) {
            (FieldType::Boolean, Scalar::Boolean { .. }) => true,
            (FieldType::Integer { unit: a }, Scalar::Integer { unit: b, .. }) => a == b,
            (FieldType::Category { domain: a, allowed }, Scalar::Category { domain: b, value }) => {
                a == b && allowed.contains(value)
            }
            _ => false,
        };
        ensure!(compatible, "claim type, unit or domain mismatch");
    }
    let reference = DateTime::parse_from_rfc3339(&input.case.reference_time)?;
    ensure!(
        input.case.evidence.len() <= 64,
        "record inventory too large"
    );
    let mut case = input.clone();
    case.case.evidence.clear();
    let mut excluded = BTreeMap::new();
    let mut records = BTreeMap::new();
    let mut raw_sha256 = BTreeMap::new();
    for e in &input.case.evidence {
        ensure!(
            !e.id.trim().is_empty() && e.id.len() <= 128 && e.excerpt.len() <= 4096,
            "invalid evidence bounds"
        );
        let digest = sha(e.excerpt.as_bytes());
        ensure!(
            raw_sha256.insert(e.id.clone(), digest.clone()).is_none(),
            "duplicate evidence ID"
        );
        if let Some(reason) = exclude(e, &input.case.subject_id, reference) {
            excluded.insert(e.id.clone(), reason);
            continue;
        }
        if e.source_type != schema.schema.source_type {
            excluded.insert(e.id.clone(), "schema_source_mismatch");
            continue;
        }
        if e.sha256.as_deref() != Some(&digest) {
            excluded.insert(e.id.clone(), "record_digest_mismatch");
            continue;
        }
        match convert(&schema.schema, &e.excerpt, &input.case.subject_id) {
            Ok((typed, fields)) => {
                let mut item = e.clone();
                let typed_sha256 = sha(typed.as_bytes());
                item.excerpt = typed;
                item.sha256 = Some(typed_sha256.clone());
                records.insert(
                    e.id.clone(),
                    RecordTrace {
                        raw_sha256: digest,
                        typed_sha256,
                        fields,
                    },
                );
                case.case.evidence.push(item);
            }
            Err(_) => {
                excluded.insert(e.id.clone(), "invalid_schema_record");
            }
        }
    }
    let mut outcome = evaluate_typed_facts(&case)?;
    // A generated record must survive the downstream typed contract. Fail
    // closed rather than reporting a conversion as usable if it does not.
    ensure!(
        outcome.excluded.is_empty(),
        "generated fact record rejected downstream"
    );
    outcome.excluded = excluded;
    Ok(AdapterOutcome {
        outcome,
        schema_id: schema.schema.id.clone(),
        schema_sha256: schema.sha256.clone(),
        records,
        raw_sha256,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const SCHEMA: &str = r#"{"id":"v1","source_type":"api","subject_key":"id","fields":[{"key":"n","argument":"sensor","predicate":"count","required":true,"kind":{"type":"integer","unit":"count"}}]}"#;
    #[test]
    fn strict_schema_and_payload_integrity() {
        let s = PinnedSchema::load(SCHEMA.as_bytes(), &sha(SCHEMA.as_bytes())).unwrap();
        assert!(PinnedSchema::load(SCHEMA.as_bytes(), "wrong").is_err());
        let (typed, _) = convert(&s.schema, r#"{"id":"x","n":9007199254740993}"#, "x").unwrap();
        assert!(typed.contains("9007199254740993"));
        for bad in [
            r#"{"id":"x","n":1,"n":2}"#,
            r#"{"id":"x","n":1.0}"#,
            r#"{"id":"y","n":1}"#,
            r#"{"id":"x","n":null}"#,
            r#"{"id":"x","n":1,"extra":true}"#,
        ] {
            assert!(convert(&s.schema, bad, "x").is_err(), "{bad}");
        }
    }
}

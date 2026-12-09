//! Research-only exact arithmetic over source-bound learned programs.
//! Replaying arithmetic proves the computation, not that the operands,
//! units, temporal scope, or operation answer the natural-language question.
use crate::quantity::DecimalValue;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NumericRecord {
    pub(crate) id: String,
    pub(crate) text: String,
    pub(crate) sha256: String,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operand {
    Source {
        record: usize,
        start: usize,
        end: usize,
    },
    Constant {
        value: i64,
    },
    Step {
        index: usize,
    },
}
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    Add,
    Subtract,
    Multiply,
    Divide,
    Greater,
    Less,
    Equal,
    AtMost,
    AtLeast,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Instruction {
    pub(crate) op: Operation,
    pub(crate) args: [Operand; 2],
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NumericProgram {
    pub(crate) records: Vec<NumericRecord>,
    pub(crate) program: Vec<Instruction>,
}

#[derive(Debug, Clone, Copy)]
struct Rational {
    n: i128,
    d: i128,
}
fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}
impl Rational {
    fn new(mut n: i128, mut d: i128) -> Result<Self> {
        ensure!(d != 0, "division by zero");
        if d < 0 {
            n = n.checked_neg().context("numerator overflow")?;
            d = d.checked_neg().context("denominator overflow")?;
        }
        let g = gcd(n.unsigned_abs(), d as u128) as i128;
        Ok(Self { n: n / g, d: d / g })
    }
    fn decimal(v: DecimalValue) -> Result<Self> {
        Self::new(v.mantissa, 10i128.pow(v.scale as u32))
    }
    fn add(self, b: Self, subtract: bool) -> Result<Self> {
        let g = gcd(self.d as u128, b.d as u128) as i128;
        let x = self.n.checked_mul(b.d / g).context("numerator overflow")?;
        let y = b.n.checked_mul(self.d / g).context("numerator overflow")?;
        let n = if subtract {
            x.checked_sub(y)
        } else {
            x.checked_add(y)
        }
        .context("sum overflow")?;
        Self::new(
            n,
            (self.d / g)
                .checked_mul(b.d)
                .context("denominator overflow")?,
        )
    }
    fn mul(self, b: Self) -> Result<Self> {
        let a = gcd(self.n.unsigned_abs(), b.d as u128) as i128;
        let c = gcd(b.n.unsigned_abs(), self.d as u128) as i128;
        Self::new(
            (self.n / a)
                .checked_mul(b.n / c)
                .context("numerator overflow")?,
            (self.d / c)
                .checked_mul(b.d / a)
                .context("denominator overflow")?,
        )
    }
    fn div(self, b: Self) -> Result<Self> {
        self.mul(Self::new(b.d, b.n)?)
    }
    fn compare(self, b: Self) -> Result<std::cmp::Ordering> {
        let g = gcd(self.d as u128, b.d as u128) as i128;
        Ok(self
            .n
            .checked_mul(b.d / g)
            .context("comparison overflow")?
            .cmp(&b.n.checked_mul(self.d / g).context("comparison overflow")?))
    }
}
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum NumericResult {
    Rational {
        numerator: String,
        denominator: String,
        approximate: f64,
    },
    Boolean {
        value: bool,
    },
}
impl From<Rational> for NumericResult {
    fn from(v: Rational) -> Self {
        Self::Rational {
            numerator: v.n.to_string(),
            denominator: v.d.to_string(),
            approximate: v.n as f64 / v.d as f64,
        }
    }
}
#[derive(Debug, Serialize)]
pub struct NumericTrace {
    op: Operation,
    args: [Operand; 2],
    result: NumericResult,
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct SourceOperandTrace {
    pub record: usize,
    pub start: usize,
    pub end: usize,
}
#[derive(Debug, Serialize)]
pub struct NumericReplay {
    pub(crate) result: NumericResult,
    program_sha256: String,
    steps: Vec<NumericTrace>,
    pub(crate) final_source_spans: Vec<SourceOperandTrace>,
    pub(crate) used_steps: Vec<usize>,
    record_digests: Vec<(String, String)>,
    arithmetic_verified: bool,
    semantic_verified: bool,
    action_authorized: bool,
    status: &'static str,
}
fn digest(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

fn parse_english(raw: &str) -> Result<Rational> {
    ensure!(!raw.is_empty() && raw.len() <= 48, "numeric length");
    let (number, percent) = raw.strip_suffix('%').map_or((raw, false), |v| (v, true));
    let unsigned = number.strip_prefix(['+', '-']).unwrap_or(number);
    let (whole, fraction) = unsigned
        .split_once('.')
        .map_or((unsigned, None), |(a, b)| (a, Some(b)));
    ensure!(
        !whole.is_empty()
            && fraction.is_none_or(|f| !f.is_empty() && f.chars().all(|c| c.is_ascii_digit())),
        "numeric format"
    );
    let groups: Vec<_> = whole.split(',').collect();
    ensure!(
        groups
            .iter()
            .all(|g| !g.is_empty() && g.chars().all(|c| c.is_ascii_digit())),
        "numeric group"
    );
    ensure!(
        groups.len() == 1 || (groups[0].len() <= 3 && groups[1..].iter().all(|g| g.len() == 3)),
        "invalid grouping"
    );
    let dec = DecimalValue::from_str_exact(&number.replace(',', ""))?;
    let value = Rational::decimal(dec)?;
    if percent {
        value.div(Rational::new(100, 1)?)
    } else {
        Ok(value)
    }
}
fn source_value(record: &NumericRecord, start: usize, end: usize) -> Result<Rational> {
    let text = &record.text;
    let raw = text.get(start..end).context("invalid utf8 span")?;
    ensure!(start < end, "empty span");
    let prev = text[..start].chars().next_back();
    let next = text[end..].chars().next();
    ensure!(
        !prev.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | ',' | '+' | '-')),
        "partial numeric start"
    );
    ensure!(
        !next.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '%' | '+' | '-')),
        "partial numeric end"
    );
    if matches!(next, Some('.' | ',')) {
        ensure!(
            !text[end + 1..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit()),
            "partial decimal"
        );
    }
    parse_english(raw)
}

/// Approximation used only by the experimental learned pointer features.
/// All replayed conclusions continue to use exact Rational arithmetic.
pub(crate) fn source_numeric_feature(
    record: &NumericRecord,
    start: usize,
    end: usize,
) -> Result<f64> {
    let v = source_value(record, start, end)?;
    Ok(v.n as f64 / v.d as f64)
}
pub fn execute_numeric(input: &NumericProgram) -> Result<NumericReplay> {
    ensure!(
        !input.records.is_empty()
            && input.records.len() <= 128
            && !input.program.is_empty()
            && input.program.len() <= 6,
        "program budget"
    );
    let mut ids = BTreeSet::new();
    ensure!(
        input.records.iter().all(|r| !r.id.is_empty()
            && r.id.len() <= 128
            && ids.insert(&r.id)
            && r.text.len() <= 16384
            && digest(&r.text) == r.sha256),
        "record integrity"
    );
    let mut values = Vec::new();
    let mut steps = Vec::new();
    let mut dependencies: Vec<(BTreeSet<SourceOperandTrace>, BTreeSet<usize>)> = Vec::new();
    for (i, instruction) in input.program.iter().enumerate() {
        let resolve = |arg: &Operand| match arg {
            Operand::Source { record, start, end } => source_value(
                input.records.get(*record).context("unknown record")?,
                *start,
                *end,
            ),
            Operand::Constant { value } => {
                ensure!(
                    (-1..=10).contains(value) || matches!(*value, 100 | 1000 | 100000 | 1000000),
                    "unsupported constant"
                );
                Rational::new(*value as i128, 1)
            }
            Operand::Step { index } => values.get(*index).copied().context("forward reference"),
        };
        let a = resolve(&instruction.args[0])?;
        let b = resolve(&instruction.args[1])?;
        let mut sources = BTreeSet::new();
        let mut used = BTreeSet::from([i]);
        for arg in &instruction.args {
            match arg {
                Operand::Source { record, start, end } => {
                    sources.insert(SourceOperandTrace {
                        record: *record,
                        start: *start,
                        end: *end,
                    });
                }
                Operand::Step { index } => {
                    let (prior_sources, prior_steps) =
                        dependencies.get(*index).context("dependency unavailable")?;
                    sources.extend(prior_sources.iter().cloned());
                    used.extend(prior_steps);
                }
                Operand::Constant { .. } => {}
            }
        }
        let result = match instruction.op {
            Operation::Greater
            | Operation::Less
            | Operation::Equal
            | Operation::AtMost
            | Operation::AtLeast => {
                ensure!(i + 1 == input.program.len(), "boolean intermediate");
                let order = a.compare(b)?;
                NumericResult::Boolean {
                    value: match instruction.op {
                        Operation::Greater => order.is_gt(),
                        Operation::Less => order.is_lt(),
                        Operation::Equal => order.is_eq(),
                        Operation::AtMost => !order.is_gt(),
                        Operation::AtLeast => !order.is_lt(),
                        _ => unreachable!(),
                    },
                }
            }
            _ => {
                let v = match instruction.op {
                    Operation::Add => a.add(b, false)?,
                    Operation::Subtract => a.add(b, true)?,
                    Operation::Multiply => a.mul(b)?,
                    Operation::Divide => a.div(b)?,
                    _ => unreachable!(),
                };
                values.push(v);
                v.into()
            }
        };
        steps.push(NumericTrace {
            op: instruction.op,
            args: instruction.args.clone(),
            result,
        });
        dependencies.push((sources, used));
    }
    let (final_sources, used_steps) = dependencies.pop().context("missing final dependencies")?;
    Ok(NumericReplay {
        result: steps.last().context("empty program")?.result.clone(),
        program_sha256: digest(&serde_json::to_string(&input.program)?),
        steps,
        final_source_spans: final_sources.into_iter().collect(),
        used_steps: used_steps.into_iter().collect(),
        record_digests: input
            .records
            .iter()
            .map(|r| (r.id.clone(), r.sha256.clone()))
            .collect(),
        arithmetic_verified: true,
        semantic_verified: false,
        action_authorized: false,
        status: "conditional_on_unverified_numeric_program",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn record(id: &str, text: &str) -> NumericRecord {
        NumericRecord {
            id: id.into(),
            text: text.into(),
            sha256: digest(text),
        }
    }
    #[test]
    fn exact_ratio_and_chained_source_arithmetic() {
        let r = record("a", "Sales 1,200.50 rose by 10%");
        let program = NumericProgram {
            records: vec![r],
            program: vec![
                Instruction {
                    op: Operation::Multiply,
                    args: [
                        Operand::Source {
                            record: 0,
                            start: 6,
                            end: 14,
                        },
                        Operand::Source {
                            record: 0,
                            start: 23,
                            end: 26,
                        },
                    ],
                },
                Instruction {
                    op: Operation::Add,
                    args: [
                        Operand::Step { index: 0 },
                        Operand::Source {
                            record: 0,
                            start: 6,
                            end: 14,
                        },
                    ],
                },
            ],
        };
        let r = execute_numeric(&program).unwrap();
        match r.result {
            NumericResult::Rational {
                numerator,
                denominator,
                ..
            } => {
                assert_eq!(numerator, "26411");
                assert_eq!(denominator, "20");
            }
            _ => panic!(),
        }
        assert!(r.arithmetic_verified && !r.semantic_verified && !r.action_authorized);
    }
    #[test]
    fn reject_partial_literals_and_forward_references() {
        let r = record("x", "-12.5%");
        assert!(source_value(&r, 1, 6).is_err());
        assert!(source_value(&r, 0, 5).is_err());
        assert!(source_value(&r, 0, 3).is_err());
        assert_eq!(source_value(&r, 0, 6).unwrap().n, -1);
        let mut p = NumericProgram {
            records: vec![r],
            program: vec![Instruction {
                op: Operation::Divide,
                args: [Operand::Constant { value: 1 }, Operand::Step { index: 0 }],
            }],
        };
        assert!(execute_numeric(&p).is_err());
        p.program[0].args[1] = Operand::Constant { value: 0 };
        assert!(execute_numeric(&p).is_err());
        p.program[0].args[1] = Operand::Constant { value: 3 };
        let r = execute_numeric(&p).unwrap();
        match r.result {
            NumericResult::Rational {
                numerator,
                denominator,
                ..
            } => {
                assert_eq!(numerator, "1");
                assert_eq!(denominator, "3");
            }
            _ => panic!(),
        }
    }
    #[test]
    fn trace_binds_operations_and_final_dependencies() {
        let mut p = NumericProgram {
            records: vec![record("a", "12"), record("b", "3")],
            program: vec![
                Instruction {
                    op: Operation::Add,
                    args: [
                        Operand::Source {
                            record: 0,
                            start: 0,
                            end: 2,
                        },
                        Operand::Constant { value: 1 },
                    ],
                },
                Instruction {
                    op: Operation::Multiply,
                    args: [
                        Operand::Source {
                            record: 1,
                            start: 0,
                            end: 1,
                        },
                        Operand::Constant { value: 2 },
                    ],
                },
            ],
        };
        let r = execute_numeric(&p).unwrap();
        assert_eq!(r.used_steps, vec![1]);
        assert_eq!(
            r.final_source_spans,
            vec![SourceOperandTrace {
                record: 1,
                start: 0,
                end: 1
            }]
        );
        assert_eq!(serde_json::to_value(&r.steps[1]).unwrap()["op"], "multiply");
        p.program[1].op = Operation::Add;
        assert_ne!(
            r.program_sha256,
            execute_numeric(&p).unwrap().program_sha256
        );
        let unicode = record("u", "\u{e9}12 5\u{e9}");
        assert!(source_value(&unicode, 2, 4).is_err());
        assert!(source_value(&unicode, 5, 6).is_err());
    }
}

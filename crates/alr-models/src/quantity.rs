//! Canonical typed quantitative representation, unit conversion, locale handling,
//! entity/temporal scoping, and deterministic arithmetic reasoning.
//!
//! Shared across Noul proposition evaluation, typed predicates (`noul_predicates`),
//! dynamic rubric scoring (`dynamic_score` / `semantic_v94`), and dynamic Choice.

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};

const MAX_DECIMAL_SCALE: u8 = 12;

/// Indicates whether separator parsing in a numeric token was unambiguous or ambiguous
/// across English (`.` decimal, `,` thousands) vs Portuguese/European (`,` decimal, `.` thousands).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocaleAmbiguity {
    Unambiguous,
    EnLikely,
    PtLikely,
    Ambiguous,
}

/// Exact scaled integer decimal (`mantissa * 10^(-scale)`), rejecting non-finite or overflow values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecimalValue {
    pub mantissa: i128,
    pub scale: u8,
}

impl DecimalValue {
    pub fn from_i128(v: i128) -> Self {
        Self {
            mantissa: v,
            scale: 0,
        }
    }

    pub fn from_scaled(mantissa: i128, scale: u8) -> Result<Self> {
        if scale > MAX_DECIMAL_SCALE {
            bail!("decimal scale {scale} exceeds max {MAX_DECIMAL_SCALE}");
        }
        Ok(Self { mantissa, scale }.normalized())
    }

    pub fn from_f64_rounded(v: f64, scale: u8) -> Result<Self> {
        if !v.is_finite() {
            bail!("non-finite float cannot be converted to DecimalValue");
        }
        let sc = scale.min(9);
        let pow = 10f64.powi(i32::from(sc));
        let scaled = (v * pow).round();
        if !scaled.is_finite() || scaled.abs() > (i128::MAX as f64 * 0.5) {
            bail!("float value {v} overflows DecimalValue");
        }
        Ok(Self {
            mantissa: scaled as i128,
            scale: sc,
        }
        .normalized())
    }

    pub fn from_str_exact(raw: &str) -> Result<Self> {
        let s = raw.trim();
        if s.is_empty() {
            bail!("empty decimal string");
        }
        let (neg, unsigned) = if let Some(rest) = s.strip_prefix('-') {
            (true, rest)
        } else if let Some(rest) = s.strip_prefix('+') {
            (false, rest)
        } else {
            (false, s)
        };
        if unsigned.is_empty() {
            bail!("missing digits in decimal '{s}'");
        }
        let parts: Vec<&str> = unsigned.split('.').collect();
        if parts.len() > 2 {
            bail!("multiple decimal dots in '{s}'");
        }
        let int_str = if parts[0].is_empty() { "0" } else { parts[0] };
        if !int_str.chars().all(|c| c.is_ascii_digit()) {
            bail!("invalid integer part in '{s}'");
        }
        let frac_str = if parts.len() == 2 { parts[1] } else { "" };
        if !frac_str.chars().all(|c| c.is_ascii_digit()) {
            bail!("invalid fractional part in '{s}'");
        }
        if frac_str.len() > MAX_DECIMAL_SCALE as usize {
            bail!("fractional precision exceeds {MAX_DECIMAL_SCALE} digits in '{s}'");
        }
        let scale = frac_str.len() as u8;
        let combined = format!("{int_str}{frac_str}");
        let mag: i128 = combined
            .parse()
            .map_err(|_| anyhow::anyhow!("decimal overflow parsing '{s}'"))?;
        let mantissa = if neg {
            mag.checked_neg()
                .ok_or_else(|| anyhow::anyhow!("negation overflow"))?
        } else {
            mag
        };
        Ok(Self { mantissa, scale }.normalized())
    }

    pub fn normalized(mut self) -> Self {
        if self.mantissa == 0 {
            return Self {
                mantissa: 0,
                scale: 0,
            };
        }
        while self.scale > 0 && self.mantissa % 10 == 0 {
            self.mantissa /= 10;
            self.scale -= 1;
        }
        self
    }

    pub fn to_f64(self) -> f64 {
        (self.mantissa as f64) / 10f64.powi(i32::from(self.scale))
    }

    pub fn rescale(self, target_scale: u8) -> Result<Self> {
        let s = self.normalized();
        if s.scale >= target_scale {
            return Ok(s);
        }
        let diff = u32::from(target_scale - s.scale);
        let factor = 10i128
            .checked_pow(diff)
            .ok_or_else(|| anyhow::anyhow!("scale factor overflow"))?;
        let mantissa = s
            .mantissa
            .checked_mul(factor)
            .ok_or_else(|| anyhow::anyhow!("rescale mantissa overflow"))?;
        Ok(Self {
            mantissa,
            scale: target_scale,
        })
    }

    pub fn checked_add(self, rhs: Self) -> Result<Self> {
        let scale = self.scale.max(rhs.scale);
        let a = self.rescale(scale)?;
        let b = rhs.rescale(scale)?;
        let m = a
            .mantissa
            .checked_add(b.mantissa)
            .ok_or_else(|| anyhow::anyhow!("decimal addition overflow"))?;
        Ok(Self { mantissa: m, scale }.normalized())
    }

    pub fn checked_sub(self, rhs: Self) -> Result<Self> {
        let scale = self.scale.max(rhs.scale);
        let a = self.rescale(scale)?;
        let b = rhs.rescale(scale)?;
        let m = a
            .mantissa
            .checked_sub(b.mantissa)
            .ok_or_else(|| anyhow::anyhow!("decimal subtraction overflow"))?;
        Ok(Self { mantissa: m, scale }.normalized())
    }

    pub fn checked_mul(self, rhs: Self) -> Result<Self> {
        let m = self
            .mantissa
            .checked_mul(rhs.mantissa)
            .ok_or_else(|| anyhow::anyhow!("decimal multiplication overflow"))?;
        let total_scale = self.scale.saturating_add(rhs.scale);
        if total_scale <= MAX_DECIMAL_SCALE {
            return Ok(Self {
                mantissa: m,
                scale: total_scale,
            }
            .normalized());
        }
        let drop = u32::from(total_scale - MAX_DECIMAL_SCALE);
        let div = 10i128
            .checked_pow(drop)
            .ok_or_else(|| anyhow::anyhow!("scale divisor overflow"))?;
        let half = div / 2;
        let rounded = if m >= 0 {
            (m + half) / div
        } else {
            (m - half) / div
        };
        Ok(Self {
            mantissa: rounded,
            scale: MAX_DECIMAL_SCALE,
        }
        .normalized())
    }

    pub fn checked_div(self, rhs: Self, result_scale: u8) -> Result<Self> {
        if rhs.mantissa == 0 {
            bail!("division by zero in DecimalValue");
        }
        let target_scale = result_scale.min(MAX_DECIMAL_SCALE);
        let shift = i32::from(target_scale) + i32::from(rhs.scale) - i32::from(self.scale);
        let num = if shift >= 0 {
            let pow = 10i128
                .checked_pow(shift as u32)
                .ok_or_else(|| anyhow::anyhow!("division scale overflow"))?;
            self.mantissa
                .checked_mul(pow)
                .ok_or_else(|| anyhow::anyhow!("division numerator overflow"))?
        } else {
            let pow = 10i128
                .checked_pow((-shift) as u32)
                .ok_or_else(|| anyhow::anyhow!("division downscale overflow"))?;
            self.mantissa / pow
        };
        Ok(Self {
            mantissa: num / rhs.mantissa,
            scale: target_scale,
        }
        .normalized())
    }

    pub fn cmp_exact(&self, other: &Self) -> Result<std::cmp::Ordering> {
        let scale = self.scale.max(other.scale);
        let a = self.rescale(scale)?;
        let b = other.rescale(scale)?;
        Ok(a.mantissa.cmp(&b.mantissa))
    }
}

/// Currency identifier used to strictly prohibit cross-currency equivalence without FX.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CurrencyCode {
    Usd,
    Brl,
    Eur,
    Gbp,
    GenericCurrency,
}

impl CurrencyCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Usd => "usd",
            Self::Brl => "brl",
            Self::Eur => "eur",
            Self::Gbp => "gbp",
            Self::GenericCurrency => "currency",
        }
    }
}

/// Coarse typed physical/semantic quantity domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitFamily {
    Mass,
    Distance,
    Duration,
    DataSize,
    Money(CurrencyCode),
    Percentage,
    PercentagePoint,
    Temperature,
    Rate,
    Count,
    Dimensionless,
    Volume,
}

impl UnitFamily {
    pub fn canonical_tag(self) -> String {
        match self {
            Self::Mass => "grams".to_string(),
            Self::Distance => "meters".to_string(),
            Self::Volume => "liters".to_string(),
            Self::Duration => "seconds".to_string(),
            Self::DataSize => "megabytes".to_string(),
            Self::Money(c) => c.as_str().to_string(),
            Self::Percentage => "percent".to_string(),
            Self::PercentagePoint => "percentage_point".to_string(),
            Self::Temperature => "celsius".to_string(),
            Self::Rate => "rate".to_string(),
            Self::Count => "count".to_string(),
            Self::Dimensionless => "scalar".to_string(),
        }
    }

    /// True if `lhs` and `rhs` can be meaningfully compared without ungrounded conversion.
    pub fn is_compatible(self, rhs: Self) -> bool {
        if self == rhs {
            return true;
        }
        match (self, rhs) {
            // Unqualified currency matches any currency ONLY when explicitly generic (not USD vs BRL!).
            (Self::Money(CurrencyCode::GenericCurrency), Self::Money(_))
            | (Self::Money(_), Self::Money(CurrencyCode::GenericCurrency)) => true,
            (Self::Money(_), Self::Money(_)) => false,
            // Relative `%` and percentage points `pp` are strictly distinct.
            (Self::Percentage, Self::PercentagePoint)
            | (Self::PercentagePoint, Self::Percentage) => false,
            (Self::Dimensionless, _) | (_, Self::Dimensionless) => true,
            _ => false,
        }
    }
}

/// Canonical unit tag with exact affine conversion to the family base unit (`base = raw * mul + add`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitId {
    Milligram,
    Gram,
    Kilogram,
    Tonne,
    Pound,
    Ounce,
    Millimeter,
    Centimeter,
    Meter,
    Kilometer,
    Mile,
    Foot,
    Inch,
    Millisecond,
    Second,
    Minute,
    Hour,
    Day,
    Week,
    Byte,
    Kilobyte,
    Megabyte,
    Gigabyte,
    Terabyte,
    Kibibyte,
    Mebibyte,
    Gibibyte,
    Tebibyte,
    CurrencyMajor(CurrencyCode),
    CurrencyCents(CurrencyCode),
    Percent,
    PercentagePoint,
    Celsius,
    Fahrenheit,
    Kelvin,
    PerSecond,
    PerMinute,
    PerHour,
    CountUnit,
    Dimensionless,
    Milliliter,
    Liter,
    CubicMeter,
}

impl UnitId {
    pub fn family(self) -> UnitFamily {
        match self {
            Self::Milligram
            | Self::Gram
            | Self::Kilogram
            | Self::Tonne
            | Self::Pound
            | Self::Ounce => UnitFamily::Mass,
            Self::Millimeter
            | Self::Centimeter
            | Self::Meter
            | Self::Kilometer
            | Self::Mile
            | Self::Foot
            | Self::Inch => UnitFamily::Distance,
            Self::Milliliter | Self::Liter | Self::CubicMeter => UnitFamily::Volume,
            Self::Millisecond
            | Self::Second
            | Self::Minute
            | Self::Hour
            | Self::Day
            | Self::Week => UnitFamily::Duration,
            Self::Byte
            | Self::Kilobyte
            | Self::Megabyte
            | Self::Gigabyte
            | Self::Terabyte
            | Self::Kibibyte
            | Self::Mebibyte
            | Self::Gibibyte
            | Self::Tebibyte => UnitFamily::DataSize,
            Self::CurrencyMajor(c) | Self::CurrencyCents(c) => UnitFamily::Money(c),
            Self::Percent => UnitFamily::Percentage,
            Self::PercentagePoint => UnitFamily::PercentagePoint,
            Self::Celsius | Self::Fahrenheit | Self::Kelvin => UnitFamily::Temperature,
            Self::PerSecond | Self::PerMinute | Self::PerHour => UnitFamily::Rate,
            Self::CountUnit => UnitFamily::Count,
            Self::Dimensionless => UnitFamily::Dimensionless,
        }
    }

    /// Affine conversion to canonical family base:
    /// - Mass -> grams
    /// - Distance -> meters
    /// - Volume -> liters
    /// - Duration -> seconds
    /// - DataSize -> megabytes (SI 10^6 bytes)
    /// - Money -> major units
    /// - Temperature -> Celsius
    /// - Rate -> per-second
    pub fn to_base(self, val: DecimalValue) -> Result<DecimalValue> {
        let mul_num = |num: i128, scale: u8| -> Result<DecimalValue> {
            val.checked_mul(DecimalValue::from_scaled(num, scale)?)
        };
        match self {
            Self::Milligram => mul_num(1, 3),
            Self::Gram => Ok(val),
            Self::Kilogram => mul_num(1000, 0),
            Self::Tonne => mul_num(1_000_000, 0),
            Self::Pound => mul_num(453_59237, 5),
            Self::Ounce => mul_num(28_349523125, 9),
            Self::Millimeter => mul_num(1, 3),
            Self::Centimeter => mul_num(1, 2),
            Self::Meter => Ok(val),
            Self::Kilometer => mul_num(1000, 0),
            Self::Mile => mul_num(1_609_344, 3),
            Self::Foot => mul_num(3048, 4),
            Self::Inch => mul_num(254, 4),
            Self::Milliliter => mul_num(1, 3),
            Self::Liter => Ok(val),
            Self::CubicMeter => mul_num(1000, 0),
            Self::Millisecond => mul_num(1, 3),
            Self::Second => Ok(val),
            Self::Minute => mul_num(60, 0),
            Self::Hour => mul_num(3600, 0),
            Self::Day => mul_num(86400, 0),
            Self::Week => mul_num(604_800, 0),
            Self::Byte => mul_num(1, 6),
            Self::Kilobyte => mul_num(1, 3),
            Self::Megabyte => Ok(val),
            Self::Gigabyte => mul_num(1000, 0),
            Self::Terabyte => mul_num(1_000_000, 0),
            Self::Kibibyte => mul_num(1024, 6),
            Self::Mebibyte => mul_num(1_048_576, 6),
            Self::Gibibyte => mul_num(1_073_741_824, 6),
            Self::Tebibyte => mul_num(1_099_511_627_776, 6),
            Self::CurrencyMajor(_) => Ok(val),
            Self::CurrencyCents(_) => mul_num(1, 2),
            Self::Percent | Self::PercentagePoint | Self::CountUnit | Self::Dimensionless => {
                Ok(val)
            }
            Self::Celsius => Ok(val),
            Self::Fahrenheit => {
                let shifted = val.checked_sub(DecimalValue::from_i128(32))?;
                let five_ninths =
                    DecimalValue::from_i128(5).checked_div(DecimalValue::from_i128(9), 8)?;
                shifted.checked_mul(five_ninths)
            }
            Self::Kelvin => val.checked_sub(DecimalValue::from_scaled(27_315, 2)?),
            Self::PerSecond => Ok(val),
            Self::PerMinute => val.checked_div(DecimalValue::from_i128(60), 8),
            Self::PerHour => val.checked_div(DecimalValue::from_i128(3600), 8),
        }
    }

    pub fn from_base(self, base: DecimalValue) -> Result<DecimalValue> {
        let div_num = |num: i128, scale: u8| -> Result<DecimalValue> {
            base.checked_div(DecimalValue::from_scaled(num, scale)?, 8)
        };
        match self {
            Self::Milligram => div_num(1, 3),
            Self::Gram => Ok(base),
            Self::Kilogram => div_num(1000, 0),
            Self::Tonne => div_num(1_000_000, 0),
            Self::Pound => div_num(453_59237, 5),
            Self::Ounce => div_num(28_349523125, 9),
            Self::Millimeter => div_num(1, 3),
            Self::Centimeter => div_num(1, 2),
            Self::Meter => Ok(base),
            Self::Kilometer => div_num(1000, 0),
            Self::Mile => div_num(1_609_344, 3),
            Self::Foot => div_num(3048, 4),
            Self::Inch => div_num(254, 4),
            Self::Milliliter => div_num(1, 3),
            Self::Liter => Ok(base),
            Self::CubicMeter => div_num(1000, 0),
            Self::Millisecond => div_num(1, 3),
            Self::Second => Ok(base),
            Self::Minute => div_num(60, 0),
            Self::Hour => div_num(3600, 0),
            Self::Day => div_num(86400, 0),
            Self::Week => div_num(604_800, 0),
            Self::Byte => div_num(1, 6),
            Self::Kilobyte => div_num(1, 3),
            Self::Megabyte => Ok(base),
            Self::Gigabyte => div_num(1000, 0),
            Self::Terabyte => div_num(1_000_000, 0),
            Self::Kibibyte => div_num(1024, 6),
            Self::Mebibyte => div_num(1_048_576, 6),
            Self::Gibibyte => div_num(1_073_741_824, 6),
            Self::Tebibyte => div_num(1_099_511_627_776, 6),
            Self::CurrencyMajor(_) => Ok(base),
            Self::CurrencyCents(_) => base.checked_mul(DecimalValue::from_i128(100)),
            Self::Percent | Self::PercentagePoint | Self::CountUnit | Self::Dimensionless => {
                Ok(base)
            }
            Self::Celsius => Ok(base),
            Self::Fahrenheit => {
                let ratio = DecimalValue::from_scaled(18, 1)?;
                base.checked_mul(ratio)?
                    .checked_add(DecimalValue::from_i128(32))
            }
            Self::Kelvin => base.checked_add(DecimalValue::from_scaled(27_315, 2)?),
            Self::PerSecond => Ok(base),
            Self::PerMinute => base.checked_mul(DecimalValue::from_i128(60)),
            Self::PerHour => base.checked_mul(DecimalValue::from_i128(3600)),
        }
    }
}

/// Convert `val` from `src` to `dst`, rejecting cross-family and cross-currency conversions.
pub fn convert_quantity_decimal(
    val: DecimalValue,
    src: UnitId,
    dst: UnitId,
) -> Result<DecimalValue> {
    if src == dst {
        return Ok(val);
    }
    let sf = src.family();
    let df = dst.family();
    if !sf.is_compatible(df) {
        bail!("incompatible unit families: {:?} vs {:?}", sf, df);
    }
    let base = src.to_base(val)?;
    dst.from_base(base)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComparatorKind {
    Exact,
    GreaterThan,
    AtLeast,
    LessThan,
    AtMost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuantityRole {
    PolicyUpperBound,
    PolicyLowerBound,
    ObservedValue,
    BeforeValue,
    AfterValue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TemporalScope {
    Current,
    Historical,
    Planned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceTrustTag {
    Authoritative,
    ReportedClaim,
    ConditionalHypothetical,
    Correction,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuantityEvidence {
    pub raw_token: String,
    pub raw_value: DecimalValue,
    pub canonical_value: DecimalValue,
    pub canonical_f64: f64,
    pub alternate_value: Option<DecimalValue>,
    pub locale_ambiguity: LocaleAmbiguity,
    pub unit_id: UnitId,
    pub unit_family: UnitFamily,
    pub comparator: ComparatorKind,
    pub role: QuantityRole,
    pub temporal_scope: TemporalScope,
    pub source_tag: EvidenceTrustTag,
    pub clause_index: usize,
    pub entity_slots: BTreeSet<String>,
    pub context_stems: HashSet<String>,
    pub is_delta_query: bool,
}

/// Fold accented PT-BR/ASCII characters to lowercase ASCII for tokenization.
pub fn fold_lower_ascii(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        for lc in ch.to_lowercase() {
            let mapped = match lc {
                'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
                'é' | 'ê' | 'è' | 'ë' => 'e',
                'í' | 'ì' | 'î' | 'ï' => 'i',
                'ó' | 'ô' | 'õ' | 'ò' | 'ö' => 'o',
                'ú' | 'ù' | 'û' | 'ü' => 'u',
                'ç' => 'c',
                'ñ' => 'n',
                _ => lc,
            };
            out.push(mapped);
        }
    }
    out
}

fn stem_slot_token(tok: &str) -> String {
    let mut t = tok.to_string();
    for suf in [
        "amentos", "amento", "mente", "acoes", "acao", "idades", "idade", "ing", "ed", "ies", "es",
        "os", "as", "s",
    ] {
        if t.len() > suf.len() + 3 && t.ends_with(suf) {
            t.truncate(t.len() - suf.len());
            break;
        }
    }
    t
}

fn is_quant_stopword(w: &str) -> bool {
    matches!(
        w,
        "the"
            | "a"
            | "an"
            | "of"
            | "to"
            | "in"
            | "on"
            | "at"
            | "by"
            | "for"
            | "from"
            | "with"
            | "is"
            | "are"
            | "was"
            | "were"
            | "be"
            | "been"
            | "has"
            | "have"
            | "had"
            | "do"
            | "does"
            | "did"
            | "will"
            | "would"
            | "could"
            | "should"
            | "and"
            | "or"
            | "not"
            | "that"
            | "this"
            | "o"
            | "os"
            | "as"
            | "um"
            | "uma"
            | "de"
            | "da"
            | "das"
            | "dos"
            | "em"
            | "no"
            | "na"
            | "nos"
            | "nas"
            | "para"
            | "por"
            | "com"
            | "e"
            | "eh"
            | "foi"
            | "esta"
            | "estao"
            | "que"
            | "se"
            | "ao"
            | "aos"
    )
}

/// Parse number string honoring EN (`1,250.50`) and PT/EU (`1.250,50`) separators and detecting
/// genuine `.`-only 3-digit locale ambiguity (e.g. standalone `"1.500"`).
pub fn parse_localized_decimal(
    raw_num: &str,
    has_strong_pt_cue: bool,
    has_strong_en_cue: bool,
) -> Option<(DecimalValue, LocaleAmbiguity, Option<DecimalValue>)> {
    let trimmed = raw_num.trim();
    if trimmed.is_empty() || !trimmed.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let filtered: String = trimmed
        .chars()
        .filter(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-'))
        .collect();
    if filtered.is_empty() || filtered == "-" || filtered == "." || filtered == "," {
        return None;
    }
    let neg = filtered.starts_with('-');
    let body = filtered.trim_start_matches('-');
    if body.contains('-') {
        return None;
    }

    let has_dot = body.contains('.');
    let has_comma = body.contains(',');

    if has_dot && has_comma {
        let last_d = body.rfind('.').unwrap_or(0);
        let last_c = body.rfind(',').unwrap_or(0);
        let (canonical, amb) = if last_c > last_d {
            (
                body.replace('.', "").replace(',', "."),
                LocaleAmbiguity::PtLikely,
            )
        } else {
            (body.replace(',', ""), LocaleAmbiguity::EnLikely)
        };
        let signed = if neg {
            format!("-{canonical}")
        } else {
            canonical
        };
        let dec = DecimalValue::from_str_exact(&signed).ok()?;
        return Some((dec, amb, None));
    }

    if has_comma {
        let parts: Vec<&str> = body.split(',').collect();
        if parts.len() == 2 && parts[1].len() == 3 && !has_strong_pt_cue && has_strong_en_cue {
            let thousands = body.replace(',', "");
            let dec_pt = body.replace(',', ".");
            let v_en = DecimalValue::from_str_exact(&if neg {
                format!("-{thousands}")
            } else {
                thousands
            })
            .ok()?;
            let v_pt =
                DecimalValue::from_str_exact(&if neg { format!("-{dec_pt}") } else { dec_pt })
                    .ok()?;
            return Some((v_en, LocaleAmbiguity::EnLikely, Some(v_pt)));
        }
        if parts.len() > 2
            || (parts.len() == 2
                && parts[1].len() == 3
                && parts[0].len() <= 3
                && !has_strong_pt_cue)
        {
            if parts.len() == 2 && parts[1].len() == 3 && !has_strong_en_cue && !has_strong_pt_cue {
                let v_en = DecimalValue::from_str_exact(&if neg {
                    format!("-{}", body.replace(',', ""))
                } else {
                    body.replace(',', "")
                })
                .ok()?;
                let v_pt = DecimalValue::from_str_exact(&if neg {
                    format!("-{}", body.replace(',', "."))
                } else {
                    body.replace(',', ".")
                })
                .ok()?;
                return Some((v_en, LocaleAmbiguity::Ambiguous, Some(v_pt)));
            }
            let thousands = body.replace(',', "");
            let v = DecimalValue::from_str_exact(&if neg {
                format!("-{thousands}")
            } else {
                thousands
            })
            .ok()?;
            return Some((v, LocaleAmbiguity::EnLikely, None));
        }
        let dec_pt = body.replace(',', ".");
        let v =
            DecimalValue::from_str_exact(&if neg { format!("-{dec_pt}") } else { dec_pt }).ok()?;
        return Some((v, LocaleAmbiguity::PtLikely, None));
    }

    if has_dot {
        let parts: Vec<&str> = body.split('.').collect();
        if parts.len() > 2 {
            let thousands = body.replace('.', "");
            let v = DecimalValue::from_str_exact(&if neg {
                format!("-{thousands}")
            } else {
                thousands
            })
            .ok()?;
            return Some((v, LocaleAmbiguity::PtLikely, None));
        }
        if parts.len() == 2 && parts[1].len() == 3 && !parts[0].is_empty() {
            // Standalone digits like "1.500" without explicit currency/dec context can mean 1.5 (EN) or 1500 (PT).
            if parts[0].parse::<u64>().is_ok_and(|x| x > 0)
                && !has_strong_en_cue
                && !has_strong_pt_cue
            {
                let v_dec = DecimalValue::from_str_exact(&if neg {
                    format!("-{body}")
                } else {
                    body.to_string()
                })
                .ok()?;
                let v_thou = DecimalValue::from_str_exact(&if neg {
                    format!("-{}", body.replace('.', ""))
                } else {
                    body.replace('.', "")
                })
                .ok()?;
                return Some((v_dec, LocaleAmbiguity::Ambiguous, Some(v_thou)));
            }
            if has_strong_pt_cue && !has_strong_en_cue {
                let v_thou = DecimalValue::from_str_exact(&if neg {
                    format!("-{}", body.replace('.', ""))
                } else {
                    body.replace('.', "")
                })
                .ok()?;
                return Some((v_thou, LocaleAmbiguity::PtLikely, None));
            }
        }
        let v = DecimalValue::from_str_exact(&if neg {
            format!("-{body}")
        } else {
            body.to_string()
        })
        .ok()?;
        return Some((v, LocaleAmbiguity::Unambiguous, None));
    }

    let v = DecimalValue::from_str_exact(&if neg {
        format!("-{body}")
    } else {
        body.to_string()
    })
    .ok()?;
    Some((v, LocaleAmbiguity::Unambiguous, None))
}

/// Map a normalized unit string and currency context to a typed `UnitId`.
pub fn parse_unit_id(unit_raw: &str, currency_hint: Option<CurrencyCode>) -> UnitId {
    let u = fold_lower_ascii(unit_raw).trim().to_string();
    let cur = currency_hint.unwrap_or(CurrencyCode::GenericCurrency);
    match u.as_str() {
        "mg" | "milligram" | "milligrams" | "miligrama" | "miligramas" => UnitId::Milligram,
        "g" | "gram" | "grams" | "grama" | "gramas" => UnitId::Gram,
        "kg" | "kilo" | "kilos" | "kilogram" | "kilograms" | "quilograma" | "quilogramas" => {
            UnitId::Kilogram
        }
        "ton" | "tons" | "tonne" | "tonnes" | "t" | "tonelada" | "toneladas" => UnitId::Tonne,
        "lb" | "lbs" | "pound" | "pounds" | "libra" | "libras" => UnitId::Pound,
        "oz" | "ounce" | "ounces" | "onca" | "oncas" => UnitId::Ounce,

        "mm" | "millimeter" | "millimeters" | "milimetro" | "milimetros" => UnitId::Millimeter,
        "cm" | "centimeter" | "centimeters" | "centimetro" | "centimetros" => UnitId::Centimeter,
        "m" | "meter" | "meters" | "metro" | "metros" => UnitId::Meter,
        "km" | "kilometer" | "kilometers" | "kilometre" | "quilometro" | "quilometros" => {
            UnitId::Kilometer
        }
        "mi" | "mile" | "miles" | "milha" | "milhas" => UnitId::Mile,
        "ft" | "foot" | "feet" | "pe" | "pes" => UnitId::Foot,
        "in" | "inch" | "inches" | "polegada" | "polegadas" => UnitId::Inch,
        "ml" | "milliliter" | "milliliters" | "millilitre" | "millilitres" | "mililitro"
        | "mililitros" => UnitId::Milliliter,
        "l" | "liter" | "liters" | "litre" | "litres" | "litro" | "litros" => UnitId::Liter,
        "m³" | "m3" | "cubic meter" | "cubic meters" | "metro cubico" | "metros cubicos" => {
            UnitId::CubicMeter
        }

        "ms" | "millisec" | "millisecond" | "milliseconds" | "milissegundo" | "milissegundos" => {
            UnitId::Millisecond
        }
        "s" | "sec" | "secs" | "second" | "seconds" | "segundo" | "segundos" => UnitId::Second,
        "min" | "mins" | "minute" | "minutes" | "minuto" | "minutos" => UnitId::Minute,
        "h" | "hr" | "hrs" | "hour" | "hours" | "hora" | "horas" => UnitId::Hour,
        "d" | "day" | "days" | "dia" | "dias" => UnitId::Day,
        "wk" | "wks" | "week" | "weeks" | "semana" | "semanas" => UnitId::Week,

        "b" | "byte" | "bytes" => UnitId::Byte,
        "kb" | "kilobyte" | "kilobytes" => UnitId::Kilobyte,
        "mb" | "megabyte" | "megabytes" => UnitId::Megabyte,
        "gb" | "gigabyte" | "gigabytes" => UnitId::Gigabyte,
        "tb" | "terabyte" | "terabytes" => UnitId::Terabyte,
        "kib" | "kibibyte" | "kibibytes" => UnitId::Kibibyte,
        "mib" | "mebibyte" | "mebibytes" => UnitId::Mebibyte,
        "gib" | "gibibyte" | "gibibytes" => UnitId::Gibibyte,
        "tib" | "tebibyte" | "tebibytes" => UnitId::Tebibyte,

        "pp" | "p.p" | "p.p." | "percentage_point" | "percentage point" | "percentage points"
        | "pontos percentuais" | "ponto percentual" => UnitId::PercentagePoint,
        "%" | "pct" | "percent" | "porcento" | "porcento(s)" => UnitId::Percent,

        "usd" | "dollar" | "dollars" | "dolar" | "dolares" => {
            UnitId::CurrencyMajor(CurrencyCode::Usd)
        }
        "brl" | "r$" | "real" | "reais" => UnitId::CurrencyMajor(CurrencyCode::Brl),
        "eur" | "euro" | "euros" | "€" => UnitId::CurrencyMajor(CurrencyCode::Eur),
        "gbp" | "£" => UnitId::CurrencyMajor(CurrencyCode::Gbp),
        "currency" | "$" => UnitId::CurrencyMajor(cur),
        "cent" | "cents" | "centavo" | "centavos" => UnitId::CurrencyCents(cur),

        "c" | "°c" | "celsius" | "grau" | "graus" | "degree" | "degrees" => UnitId::Celsius,
        "f" | "°f" | "fahrenheit" => UnitId::Fahrenheit,
        "k" | "kelvin" => UnitId::Kelvin,

        "rps" | "req/s" | "/s" => UnitId::PerSecond,
        "rpm" | "/min" => UnitId::PerMinute,
        "rph" | "/h" | "km/h" | "mph" => UnitId::PerHour,

        "credit" | "credits" | "credito" | "creditos" | "item" | "items" | "ticket" | "tickets"
        | "point" | "points" | "ponto" | "pontos" | "attempt" | "attempts" | "tentativa"
        | "tentativas" => UnitId::CountUnit,

        _ => UnitId::Dimensionless,
    }
}

/// Parse a numeric + unit value expression such as `"R$ 1.250,50"`, `"12.5%"`, `"36 hours"`, `"$500"`.
pub fn parse_value_with_typed_unit(raw: &str) -> Option<(DecimalValue, UnitId, LocaleAmbiguity)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let folded = fold_lower_ascii(trimmed);
    let mut currency_hint = None;
    let has_r_dollar = folded.contains("r$") || folded.contains("brl") || folded.contains("reais");
    let has_dollar = !has_r_dollar
        && (folded.contains('$') || folded.contains("usd") || folded.contains("dollar"));
    let has_eur = folded.contains("eur") || folded.contains('€');
    let has_gbp = folded.contains("gbp") || folded.contains('£');
    if has_r_dollar {
        currency_hint = Some(CurrencyCode::Brl);
    } else if has_dollar {
        currency_hint = Some(CurrencyCode::Usd);
    } else if has_eur {
        currency_hint = Some(CurrencyCode::Eur);
    } else if has_gbp {
        currency_hint = Some(CurrencyCode::Gbp);
    }

    // Separate leading currency symbols and extract core numeric slice + trailing unit.
    let mut num_start = None;
    let mut num_end = 0usize;
    for (idx, ch) in folded.char_indices() {
        if num_start.is_none() {
            if ch.is_ascii_digit()
                || (ch == '-'
                    && folded[idx + 1..]
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_digit()))
            {
                num_start = Some(idx);
                num_end = idx + ch.len_utf8();
            }
        } else if ch.is_ascii_digit() || matches!(ch, '.' | ',') {
            num_end = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    let ns = num_start?;
    let num_slice = folded[ns..num_end].trim_end_matches(['.', ',']);
    let tail_unit = folded[num_end..].trim();

    let strong_pt = has_r_dollar
        || folded.contains("milhao")
        || folded.contains("reais")
        || folded.contains("centavos")
        || folded.contains("porcento")
        || folded.contains("pontos percentuais");
    let strong_en = has_dollar || has_gbp || folded.contains("percent") || folded.contains("cents");

    let (dec, amb, _) = parse_localized_decimal(num_slice, strong_pt, strong_en)?;
    let unit_id = if tail_unit == "percentage points"
        || tail_unit == "percentage point"
        || tail_unit == "pontos percentuais"
        || tail_unit == "ponto percentual"
    {
        UnitId::PercentagePoint
    } else if !tail_unit.is_empty() {
        let u = parse_unit_id(tail_unit, currency_hint);
        if matches!(u, UnitId::Dimensionless) {
            if let Some(c) = currency_hint {
                UnitId::CurrencyMajor(c)
            } else {
                UnitId::Dimensionless
            }
        } else {
            u
        }
    } else if let Some(c) = currency_hint {
        UnitId::CurrencyMajor(c)
    } else {
        UnitId::Dimensionless
    };
    Some((dec, unit_id, amb))
}

/// Extract leading/attached unit + decimal from a single folded whitespace token, handling
/// fused tokens like `"8c"`, `"11.4c"`, `"60-minute"`, `"5-meter"`, `"$500"`, `"r$100,00"`, `"12.5%"`.
fn split_token_number_and_unit(
    tok: &str,
) -> Option<(String, Option<String>, Option<CurrencyCode>)> {
    let mut s = tok;
    let mut cur_prefix = None;
    if let Some(rest) = s.strip_prefix("r$") {
        cur_prefix = Some(CurrencyCode::Brl);
        s = rest;
    } else if let Some(rest) = s.strip_prefix("us$") {
        cur_prefix = Some(CurrencyCode::Usd);
        s = rest;
    } else if let Some(rest) = s.strip_prefix('$') {
        cur_prefix = Some(CurrencyCode::Usd);
        s = rest;
    } else if let Some(rest) = s.strip_prefix('€') {
        cur_prefix = Some(CurrencyCode::Eur);
        s = rest;
    } else if let Some(rest) = s.strip_prefix('£') {
        cur_prefix = Some(CurrencyCode::Gbp);
        s = rest;
    }

    if let Some(rest) = s.strip_prefix('+') {
        s = rest;
    }
    if s.is_empty() || !s.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let bytes = s.as_bytes();
    let mut i = 0usize;
    if bytes[0] == b'-' && bytes.len() > 1 && bytes[1].is_ascii_digit() {
        i = 1;
    }
    while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.' || bytes[i] == b',') {
        i += 1;
    }
    if i == 0 || (i == 1 && bytes[0] == b'-') {
        return None;
    }
    let num_part = s[..i].trim_end_matches(['.', ',']).to_string();
    let rem = s[i..].trim_start_matches('-').trim();
    let att_unit = if rem.is_empty() {
        None
    } else {
        Some(rem.to_string())
    };
    Some((num_part, att_unit, cur_prefix))
}

fn is_identifier_prefix(prev: &str) -> bool {
    matches!(
        prev,
        "order"
            | "pedido"
            | "ticket"
            | "id"
            | "invoice"
            | "fatura"
            | "account"
            | "conta"
            | "plan"
            | "plano"
            | "tier"
            | "version"
            | "versao"
            | "protocol"
            | "protocolo"
            | "contract"
            | "contrato"
            | "node"
            | "region"
            | "user"
            | "port"
            | "porta"
            | "code"
            | "codigo"
            | "container"
            | "conteiner"
            | "lote"
            | "lot"
            | "batch"
            | "sector"
            | "setor"
            | "pallet"
            | "unit"
            | "unidade"
            | "room"
            | "sala"
            | "box"
            | "caixa"
            | "gate"
            | "rack"
            | "slot"
    )
}

fn is_calendar_year_token(num_part: &str, prev: &str) -> bool {
    num_part.len() == 4
        && num_part.bytes().all(|b| b.is_ascii_digit())
        && num_part
            .parse::<u16>()
            .is_ok_and(|yr| (1900..=2100).contains(&yr))
        && matches!(
            prev,
            "for" | "in" | "em" | "de" | "ano" | "year" | "since" | "desde" | "during" | "durante"
        )
}

// Exact IDs are not lexical stems or measured magnitudes. Keep the entity
// type in the key, so order 101 cannot stand for account 101.
fn quantity_scope_key(noun: &str, token: &str) -> Option<String> {
    let kind = match noun {
        "order" | "pedido" => "order",
        "account" | "conta" => "account",
        "invoice" | "fatura" => "invoice",
        "ticket" => "ticket",
        "product" | "produto" => "product",
        "contract" | "contrato" => "contract",
        "container" | "conteiner" => "container",
        "batch" | "lot" | "lote" => "lot",
        _ => return None,
    };
    let id =
        token.trim_matches(|c: char| matches!(c, '#' | ':' | ',' | '.' | '?' | '!' | '(' | ')'));
    if id.is_empty()
        || !id.bytes().any(|b| b.is_ascii_digit())
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        || parse_unit_id(id, None) != UnitId::Dimensionless
    {
        return None;
    }
    Some(format!("@id:{kind}:{id}"))
}

fn explicit_quantity_scopes(text: &str) -> BTreeSet<String> {
    let folded = fold_lower_ascii(text);
    let words: Vec<_> = folded.split_whitespace().collect();
    words
        .windows(2)
        .filter_map(|pair| quantity_scope_key(pair[0], pair[1]))
        .collect()
}

fn quantity_scopes(slots: &BTreeSet<String>) -> BTreeSet<&str> {
    slots
        .iter()
        .filter(|slot| slot.starts_with("@id:"))
        .map(String::as_str)
        .collect()
}

fn same_quantity_scope(a: &QuantityEvidence, b: &QuantityEvidence) -> bool {
    quantity_scopes(&a.entity_slots) == quantity_scopes(&b.entity_slots)
}

fn looks_like_entity_slot_word(w: &str) -> bool {
    !w.is_empty()
        && w.len() >= 3
        && !w.chars().any(|c| c.is_ascii_digit())
        && !is_quant_stopword(w)
        && !matches!(
            w,
            "is" | "are"
                | "was"
                | "were"
                | "above"
                | "below"
                | "under"
                | "over"
                | "exceed"
                | "exceeds"
                | "exceeded"
                | "least"
                | "most"
                | "more"
                | "less"
                | "than"
                | "equal"
                | "max"
                | "maximum"
                | "min"
                | "minimum"
                | "cap"
                | "limit"
                | "limite"
                | "within"
                | "dentro"
                | "acima"
                | "abaixo"
                | "ate"
                | "no"
                | "requires"
                | "permits"
                | "exige"
                | "inclui"
                | "mandates"
                | "measured"
                | "measures"
                | "logged"
                | "recorded"
                | "registrou"
                | "Durou"
                | "durou"
                | "climbed"
                | "consumed"
                | "graduated"
                | "mede"
                | "moved"
                | "from"
                | "to"
                | "percent"
                | "percentage"
                | "point"
                | "points"
                | "porcento"
                | "pontos"
                | "percentuais"
                | "graus"
                | "minutes"
                | "minute"
                | "minutos"
                | "minuto"
                | "hours"
                | "hour"
                | "horas"
                | "hora"
                | "meters"
                | "meter"
                | "metros"
                | "metro"
                | "gigabytes"
                | "creditos"
                | "credits"
                | "reais"
                | "dollars"
                | "brl"
                | "usd"
                | "eur"
        )
}

fn quantity_clauses(folded_all: &str) -> Vec<String> {
    // Split ONLY on true clause boundaries (semicolon, newline, period + non-digit), preserving decimals like `11.4` and `1.500`.
    let mut clauses = Vec::new();
    let mut start = 0usize;
    let chars: Vec<(usize, char)> = folded_all.char_indices().collect();
    for k in 0..chars.len() {
        let (pos, ch) = chars[k];
        let next_ch = chars.get(k + 1).map(|x| x.1);
        let prev_ch = k.checked_sub(1).and_then(|j| chars.get(j)).map(|x| x.1);
        let is_break = ch == ';'
            || ch == '\n'
            || (ch == '.'
                && !(prev_ch.is_some_and(|c| c.is_ascii_digit())
                    && next_ch.is_some_and(|c| c.is_ascii_digit())));
        if is_break {
            let slice = folded_all[start..pos].trim();
            if !slice.is_empty() {
                clauses.push(slice.to_string());
            }
            start = pos + ch.len_utf8();
        }
    }
    if start < folded_all.len() {
        let tail = folded_all[start..].trim();
        if !tail.is_empty() {
            clauses.push(tail.to_string());
        }
    }

    clauses
}

// Relative time labels are scoped to a clause. Do not turn yesterday's
// measurement into today's merely because it shares the same entity and unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum QuantityTimeWindow {
    Current,
    Historical,
    Yesterday,
    LastWeek,
    LastMonth,
    LastYear,
    Planned,
    Ambiguous,
}

pub(crate) fn quantity_time_window(text: &str) -> QuantityTimeWindow {
    use QuantityTimeWindow::*;
    let folded = fold_lower_ascii(text);
    let words: Vec<_> = folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    let has = |tokens: &[&str]| words.windows(tokens.len()).any(|w| w == tokens);
    let mut precise = Vec::new();
    for (period, markers) in [
        (Yesterday, &[&["yesterday"][..], &["ontem"]][..]),
        (
            LastWeek,
            &[&["last", "week"][..], &["semana", "passada"]][..],
        ),
        (
            LastMonth,
            &[&["last", "month"][..], &["mes", "passado"]][..],
        ),
        (LastYear, &[&["last", "year"][..], &["ano", "passado"]][..]),
    ] {
        if markers.iter().any(|marker| has(marker)) {
            precise.push(period);
        }
    }
    let past = !precise.is_empty()
        || words.iter().any(|w| {
            matches!(
                *w,
                "previously" | "formerly" | "anteriormente" | "antigamente" | "ago"
            )
        });
    let present = words.iter().any(|w| {
        matches!(
            *w,
            "currently" | "today" | "now" | "presently" | "hoje" | "agora" | "atualmente"
        )
    });
    let planned = words.iter().any(|w| {
        matches!(
            *w,
            "planned" | "scheduled" | "previsto" | "prevista" | "tomorrow" | "amanha"
        )
    }) || [
        &["next", "week"][..],
        &["next", "month"],
        &["next", "year"],
        &["proxima", "semana"],
        &["proximo", "mes"],
        &["proximo", "ano"],
    ]
    .iter()
    .any(|marker| has(marker));
    if precise.len() > 1 || (past && (present || planned)) || (present && planned) {
        Ambiguous
    } else if planned {
        Planned
    } else if past {
        precise.first().copied().unwrap_or(Historical)
    } else {
        Current
    }
}

/// Extract typed `QuantityEvidence` entries clause-by-clause with unit, comparator, role,
/// temporal scope, locale ambiguity, and bounded entity slots.
pub fn extract_quantity_evidence(text: &str) -> Vec<QuantityEvidence> {
    extract_quantity_evidence_impl(text, false)
}

// Shared symbolic comparator vocabulary for exact-bound evaluation paths.
fn symbolic_comparator_prefix(token: &str) -> Option<(ComparatorKind, &str)> {
    for (prefix, kind) in [
        ("<=", ComparatorKind::AtMost),
        (">=", ComparatorKind::AtLeast),
        ("≤", ComparatorKind::AtMost),
        ("≥", ComparatorKind::AtLeast),
        ("<", ComparatorKind::LessThan),
        (">", ComparatorKind::GreaterThan),
        ("=", ComparatorKind::Exact),
    ] {
        if let Some(rest) = token.strip_prefix(prefix) {
            return Some((kind, rest));
        }
    }
    None
}

fn extract_quantity_evidence_impl(text: &str, symbolic: bool) -> Vec<QuantityEvidence> {
    let folded_all = fold_lower_ascii(text);
    let has_text_pt_cue = folded_all.contains("r$")
        || folded_all.contains("reais")
        || folded_all.contains("graus")
        || folded_all.contains("minutos")
        || folded_all.contains("metros")
        || folded_all.contains("ate ")
        || folded_all.contains("exige")
        || folded_all.contains("saldo")
        || folded_all.contains("franquia");
    let has_text_en_cue = folded_all.contains("the ")
        || folded_all.contains("minutes")
        || folded_all.contains("hours")
        || folded_all.contains("meters")
        || folded_all.contains("balance")
        || folded_all.contains("roaming");
    let mut results = Vec::new();
    let clauses = quantity_clauses(&folded_all);
    for (clause_idx, clause) in clauses.iter().enumerate() {
        let raw_toks: Vec<String> = clause
            .split_whitespace()
            .map(|s| {
                let trimmed = s.trim_matches(|c: char| {
                    matches!(c, '(' | ')' | '[' | ']' | '"' | '\'' | ',' | ':' | '?')
                        || (!symbolic && c == '!')
                });
                // A leading bang may be part of an unsupported inequality
                // operator. Never strip it into an equality sign.
                if symbolic && trimmed.chars().any(char::is_alphanumeric) {
                    trimmed.trim_end_matches('!').to_string()
                } else {
                    trimmed.to_string()
                }
            })
            .filter(|s| !s.is_empty())
            .collect();

        let source_tag = if clause.starts_with("update:")
            || clause.starts_with("correction:")
            || clause.starts_with("correcao:")
            || clause.starts_with("atualizacao:")
        {
            EvidenceTrustTag::Correction
        } else if clause.contains(" says ")
            || clause.contains(" reported ")
            || clause.contains(" diz ") | clause.contains(" informou ")
        {
            EvidenceTrustTag::ReportedClaim
        } else if clause.starts_with("if ")
            || clause.starts_with("se ")
            || clause.contains("would ")
            || clause.contains("seria ")
        {
            EvidenceTrustTag::ConditionalHypothetical
        } else {
            EvidenceTrustTag::Authoritative
        };

        let temporal_scope = match quantity_time_window(clause) {
            QuantityTimeWindow::Current => TemporalScope::Current,
            QuantityTimeWindow::Planned => TemporalScope::Planned,
            _ => TemporalScope::Historical,
        };

        let is_delta_clause = clause.contains("increase")
            || clause.contains("decrease")
            || clause.contains("dropped by")
            || clause.contains("fell by")
            || clause.contains("rose by")
            || clause.contains("reduced by")
            || clause.contains("moved from")
            || clause.contains("dropped from")
            || clause.contains("rose from")
            || clause.contains("subiu de")
            || clause.contains("caiu de")
            || clause.contains("caiu em")
            || clause.contains("passou de")
            || clause.contains("variacao")
            || clause.contains("delta");

        for (idx, w) in raw_toks.iter().enumerate() {
            let prev = idx
                .checked_sub(1)
                .and_then(|i| raw_toks.get(i))
                .map(String::as_str)
                .unwrap_or("");
            let prev2 = idx
                .checked_sub(2)
                .and_then(|i| raw_toks.get(i))
                .map(String::as_str)
                .unwrap_or("");
            let prev3 = idx
                .checked_sub(3)
                .and_then(|i| raw_toks.get(i))
                .map(String::as_str)
                .unwrap_or("");
            let next = raw_toks.get(idx + 1).map(String::as_str).unwrap_or("");
            let next2 = raw_toks.get(idx + 2).map(String::as_str).unwrap_or("");

            if w.starts_with('#')
                || is_identifier_prefix(prev)
                || quantity_scope_key(prev, w).is_some()
            {
                continue;
            }
            let mut number = w.as_str();
            let mut symbol = None;
            if symbolic {
                let has_operator =
                    |token: &str| token.contains(['<', '>', '=', '≤', '≥', '≠', '!', '≈']);
                if let Some((kind, rest)) = symbolic_comparator_prefix(number) {
                    if rest.is_empty() || has_operator(rest) || has_operator(prev) {
                        continue;
                    }
                    number = rest;
                    symbol = Some(kind);
                } else if has_operator(number) {
                    continue;
                } else if has_operator(prev) {
                    match symbolic_comparator_prefix(prev) {
                        Some((kind, "")) if !has_operator(prev2) => symbol = Some(kind),
                        _ => continue,
                    }
                }
            }
            let Some((num_part, att_unit_opt, prefix_cur)) = split_token_number_and_unit(number)
            else {
                continue;
            };

            let mut cur_hint = prefix_cur;
            if cur_hint.is_none() {
                cur_hint = match prev {
                    "r$" | "brl" => Some(CurrencyCode::Brl),
                    "$" | "us$" | "usd" => Some(CurrencyCode::Usd),
                    "eur" | "€" => Some(CurrencyCode::Eur),
                    "gbp" | "£" => Some(CurrencyCode::Gbp),
                    _ => match next {
                        "reais" | "brl" | "r$" => Some(CurrencyCode::Brl),
                        "dollars" | "dollar" | "usd" => Some(CurrencyCode::Usd),
                        "euros" | "euro" | "eur" => Some(CurrencyCode::Eur),
                        "gbp" => Some(CurrencyCode::Gbp),
                        _ => None,
                    },
                };
            }

            let two_word_unit = if !next.is_empty() && !next2.is_empty() {
                format!("{next} {next2}")
            } else {
                String::new()
            };

            let unit_id = if two_word_unit == "percentage points"
                || two_word_unit == "percentage point"
                || two_word_unit == "pontos percentuais"
                || two_word_unit == "ponto percentual"
            {
                UnitId::PercentagePoint
            } else if let Some(ref au) = att_unit_opt {
                let mut parsed_u = parse_unit_id(au, cur_hint);
                if matches!(parsed_u, UnitId::Dimensionless) && !next.is_empty() {
                    parsed_u = parse_unit_id(next, cur_hint);
                }
                parsed_u
            } else if !next.is_empty() {
                let u = parse_unit_id(next, cur_hint);
                if matches!(u, UnitId::Dimensionless) {
                    if let Some(c) = cur_hint {
                        UnitId::CurrencyMajor(c)
                    } else {
                        UnitId::Dimensionless
                    }
                } else {
                    u
                }
            } else if let Some(c) = cur_hint {
                UnitId::CurrencyMajor(c)
            } else {
                UnitId::Dimensionless
            };

            if matches!(unit_id, UnitId::Dimensionless)
                && att_unit_opt.is_none()
                && cur_hint.is_none()
                && is_calendar_year_token(&num_part, prev)
            {
                continue;
            }

            let strong_pt = cur_hint == Some(CurrencyCode::Brl) || has_text_pt_cue;
            let strong_en = matches!(cur_hint, Some(CurrencyCode::Usd | CurrencyCode::Gbp))
                || (has_text_en_cue && !has_text_pt_cue);

            let Some((raw_dec, amb, alt_dec)) =
                parse_localized_decimal(&num_part, strong_pt, strong_en)
            else {
                continue;
            };

            let canonical_dec = unit_id.to_base(raw_dec).unwrap_or(raw_dec);
            let window_prev = format!("{prev3} {prev2} {prev}");
            let cmp = if let Some(kind) = symbol {
                kind
            } else if window_prev.contains("at most")
                || window_prev.contains("no more than")
                || window_prev.contains("up to")
                || window_prev.contains("does not exceed")
                || window_prev.contains("at or below")
                || window_prev.contains("no maximo")
                || window_prev.contains("maximo de")
                || prev == "max"
                || prev == "maximum"
                || prev == "ate"
                || next == "cap"
                || next == "limit"
            {
                ComparatorKind::AtMost
            } else if window_prev.contains("at least")
                || window_prev.contains("greater than or equal")
                || window_prev.contains("pelo menos")
                || window_prev.contains("no minimo")
                || window_prev.contains("minimo de")
                || window_prev.contains("ao menos")
                || prev == "minimum"
                || prev == "min"
            {
                ComparatorKind::AtLeast
            } else if window_prev.contains("more than")
                || window_prev.contains("greater than")
                || window_prev.contains("mais de")
                || window_prev.contains("maior que")
                || window_prev.contains("acima de")
                || window_prev.contains("superior a")
                || matches!(
                    prev,
                    "above"
                        | "over"
                        | "exceed"
                        | "exceeds"
                        | "exceeded"
                        | "exceeding"
                        | "acima"
                        | "ultrapassou"
                        | "excedeu"
                )
            {
                ComparatorKind::GreaterThan
            } else if window_prev.contains("less than")
                || window_prev.contains("fewer than")
                || window_prev.contains("menos de")
                || window_prev.contains("menor que")
                || window_prev.contains("abaixo de")
                || window_prev.contains("inferior a")
                || matches!(prev, "under" | "below" | "abaixo")
            {
                ComparatorKind::LessThan
            } else {
                ComparatorKind::Exact
            };

            // Sub-clause span delimited by neighboring numbers or true clause conjunctions.
            // Note: folded PT "e" can mean copula "é" ("e de 120 minutos") when not preceded by another quantity.
            let has_earlier_digit_before = |pos: usize| -> bool {
                raw_toks[..pos]
                    .iter()
                    .any(|t| t.chars().any(|c| c.is_ascii_digit()))
            };
            let is_subclause_sep = |pos: usize, scan_left: bool| -> bool {
                let tok = raw_toks[pos].as_str();
                if tok.chars().any(|c| c.is_ascii_digit()) {
                    return true;
                }
                if matches!(
                    tok,
                    "and" | "but" | "mas" | "while" | "whereas" | "enquanto"
                ) {
                    return true;
                }
                if tok == "e" {
                    if scan_left {
                        return has_earlier_digit_before(pos);
                    } else {
                        let nxt = raw_toks.get(pos + 1).map(String::as_str).unwrap_or("");
                        return !matches!(
                            nxt,
                            "de" | "no" | "na" | "ao" | "ate" | "em" | "um" | "uma"
                        );
                    }
                }
                false
            };
            let mut sub_lo = idx;
            while sub_lo > 0 && !is_subclause_sep(sub_lo - 1, true) {
                sub_lo -= 1;
            }
            let mut sub_hi = idx + 1;
            while sub_hi < raw_toks.len() && !is_subclause_sep(sub_hi, false) {
                sub_hi += 1;
            }
            let local_span = raw_toks[sub_lo..sub_hi].join(" ");

            let is_from_before = prev == "from"
                || (prev == "de" && (clause.contains(" to ") || clause.contains(" para ")));
            let is_to_after = (prev == "to" && clause.contains(" from "))
                || (prev == "para" && clause.contains(" de "));
            let is_policy_span = local_span.contains("limit")
                || local_span.contains("cap")
                || local_span.contains("permits")
                || local_span.contains("allows")
                || local_span.contains("allowed")
                || local_span.contains("requires")
                || local_span.contains("mandates")
                || local_span.contains("ordinance")
                || local_span.contains("exige")
                || local_span.contains("tolerancia")
                || local_span.contains("inclui")
                || local_span.contains("franquia")
                || local_span.contains("obrigatorio")
                || local_span.contains("limite")
                || local_span.contains("maxima")
                || local_span.contains("minimo")
                || local_span.contains("threshold");
            let is_observed_span = local_span.contains("climbed")
                || local_span.contains("logged")
                || local_span.contains("consumed")
                || local_span.contains("graduated")
                || local_span.contains("measures")
                || local_span.contains("measured")
                || local_span.contains("registrou")
                || local_span.contains("durou")
                || local_span.contains("acumulado")
                || local_span.contains("integralizou")
                || local_span.contains("mede");

            let role = if is_from_before {
                QuantityRole::BeforeValue
            } else if is_to_after {
                QuantityRole::AfterValue
            } else if !is_observed_span
                && !matches!(cmp, ComparatorKind::AtLeast)
                && (matches!(cmp, ComparatorKind::AtMost | ComparatorKind::LessThan)
                    || (is_policy_span
                        && (local_span.contains("below")
                            || local_span.contains("maximum")
                            || local_span.contains("maxima")
                            || local_span.contains("cap")
                            || local_span.contains("limit")
                            || local_span.contains("threshold")
                            || local_span.contains("tolerancia")
                            || local_span.contains("franquia")
                            || local_span.contains("inclui")
                            || local_span.contains("permits"))))
            {
                QuantityRole::PolicyUpperBound
            } else if !is_observed_span
                && (matches!(cmp, ComparatorKind::AtLeast | ComparatorKind::GreaterThan)
                    || (is_policy_span
                        && (local_span.contains("least")
                            || local_span.contains("minimo")
                            || local_span.contains("requires")
                            || local_span.contains("mandates")
                            || local_span.contains("obrigatorio"))))
            {
                QuantityRole::PolicyLowerBound
            } else {
                QuantityRole::ObservedValue
            };

            // Bind entity/attribute slots strictly within the current clause around this token
            // (stopping before another number inside the same clause).
            let mut entity_slots = BTreeSet::new();
            let mut left_i = idx;
            while left_i > 0 {
                left_i -= 1;
                if raw_toks[left_i].chars().any(|c| c.is_ascii_digit()) {
                    if let Some(key) = left_i
                        .checked_sub(1)
                        .and_then(|i| quantity_scope_key(&raw_toks[i], &raw_toks[left_i]))
                    {
                        entity_slots.insert(key);
                        entity_slots.insert(stem_slot_token(&raw_toks[left_i - 1]));
                    }
                    break;
                }
                let t = raw_toks[left_i].as_str();
                if looks_like_entity_slot_word(t) {
                    entity_slots.insert(stem_slot_token(t));
                }
            }
            if entity_slots.is_empty() {
                for t in &raw_toks {
                    if looks_like_entity_slot_word(t) {
                        entity_slots.insert(stem_slot_token(t));
                    }
                }
            }
            // A from/to transition can inherit its single explicitly named
            // entity within this clause, never from another record.
            if role == QuantityRole::AfterValue {
                let scopes = explicit_quantity_scopes(clause);
                if scopes.len() == 1 {
                    entity_slots.extend(scopes);
                }
            }

            let mut context_stems = HashSet::new();
            let lo = idx.saturating_sub(4);
            let hi = (idx + 5).min(raw_toks.len());
            for cw in &raw_toks[lo..hi] {
                if !cw.chars().any(|c| c.is_ascii_digit())
                    && !is_quant_stopword(cw)
                    && cw.len() >= 3
                {
                    context_stems.insert(stem_slot_token(cw));
                }
            }

            results.push(QuantityEvidence {
                raw_token: w.clone(),
                raw_value: raw_dec,
                canonical_value: canonical_dec,
                canonical_f64: canonical_dec.to_f64(),
                alternate_value: alt_dec.map(|a| unit_id.to_base(a).unwrap_or(a)),
                locale_ambiguity: amb,
                unit_id,
                unit_family: unit_id.family(),
                comparator: cmp,
                role,
                temporal_scope,
                source_tag,
                clause_index: clause_idx,
                entity_slots,
                context_stems,
                is_delta_query: is_delta_clause,
            });
        }
    }

    results
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuantitativeVerdict {
    True,
    False,
    ConflictingEvidence,
    Unknown,
    NotApplicable,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuantitativeComparisonOutcome {
    pub verdict: QuantitativeVerdict,
    pub reason: String,
    pub entail_flag: bool,
    pub contradict_flag: bool,
    pub conflict_flag: bool,
    pub unknown_flag: bool,
}

impl QuantitativeComparisonOutcome {
    pub fn not_applicable() -> Self {
        Self {
            verdict: QuantitativeVerdict::NotApplicable,
            reason: "not_applicable".to_string(),
            entail_flag: false,
            contradict_flag: false,
            conflict_flag: false,
            unknown_flag: false,
        }
    }

    fn unknown_scope() -> Self {
        Self {
            verdict: QuantitativeVerdict::Unknown,
            reason: "unresolved_quantity_entity_scope".to_string(),
            entail_flag: false,
            contradict_flag: false,
            conflict_flag: false,
            unknown_flag: true,
        }
    }

    fn unknown_time() -> Self {
        Self {
            verdict: QuantitativeVerdict::Unknown,
            reason: "unresolved_quantity_temporal_scope".to_string(),
            entail_flag: false,
            contradict_flag: false,
            conflict_flag: false,
            unknown_flag: true,
        }
    }
}

/// A deliberately bounded cardinality parser for an explicit leading count
/// of a noun phrase, rather than bare numeric identifiers or money amounts.
/// Only a stated exact count can disprove a larger requested count. A smaller
/// count without an exactness marker is not treated as an exhaustive total.
pub(crate) fn explicit_count_mismatch(premise: &str, hypothesis: &str) -> bool {
    fn count(word: &str) -> Option<u8> {
        match word {
            "nenhum" | "nenhuma" => Some(0),
            "single" | "one" | "unico" | "unica" => Some(1),
            "two" | "dois" | "duas" => Some(2),
            "three" | "tres" => Some(3),
            "four" | "quatro" => Some(4),
            "five" | "cinco" => Some(5),
            _ => None,
        }
    }
    fn parse(text: &str) -> Option<(u8, bool, Vec<String>)> {
        if text.contains(['?', '"', '\u{201c}', '\u{201d}', '\u{00ab}', '\u{00bb}']) {
            return None;
        }
        let folded = fold_lower_ascii(text);
        let words: Vec<_> = folded
            .split(|c: char| !c.is_alphanumeric() && c != '-')
            .filter(|word| !word.is_empty())
            .collect();
        let mut index = 0;
        while words
            .get(index)
            .is_some_and(|w| matches!(*w, "a" | "an" | "the" | "o" | "um" | "uma"))
        {
            index += 1;
        }
        let marked_exact = words
            .get(index)
            .is_some_and(|w| matches!(*w, "exactly" | "only" | "exatamente" | "apenas"));
        if marked_exact {
            index += 1;
        }
        let marker = *words.get(index)?;
        let value = count(marker)?;
        let tail = &words[index + 1..];
        // Recognize a bounded Portuguese past-passive frame before treating
        // the contraction "no" (em + o) as a locative preposition.
        let pt_aux = matches!(
            marker,
            "nenhum"
                | "nenhuma"
                | "unico"
                | "unica"
                | "dois"
                | "duas"
                | "tres"
                | "quatro"
                | "cinco"
        )
        .then(|| {
            let i = tail.iter().position(|w| matches!(*w, "foi" | "foram"))?;
            let part = *tail.get(i + 1)?;
            let part = part.strip_suffix('s').unwrap_or(part);
            ((1..=2).contains(&i)
                && part.len() > 4
                && part.chars().all(char::is_alphabetic)
                && ["ado", "ada", "ido", "ida"]
                    .iter()
                    .any(|suffix| part.ends_with(suffix)))
            .then_some(i)
        })
        .flatten();
        if value == 0 && (pt_aux.is_none() || index != 0) {
            return None;
        }
        if words.iter().enumerate().any(|(position, word)| {
            if *word == "no"
                && pt_aux.is_some_and(|i| position > index + i + 2)
                && words
                    .get(position + 1)
                    .is_some_and(|next| next.chars().all(char::is_alphabetic))
            {
                return false;
            }
            if matches!(*word, "nenhum" | "nenhuma") && position != index {
                return true;
            }
            matches!(
                *word,
                "not"
                    | "no"
                    | "never"
                    | "without"
                    | "nao"
                    | "nunca"
                    | "sem"
                    | "if"
                    | "unless"
                    | "when"
                    | "whenever"
                    | "se"
                    | "caso"
                    | "quando"
                    | "may"
                    | "might"
                    | "could"
                    | "would"
                    | "should"
                    | "must"
                    | "perhaps"
                    | "maybe"
                    | "talvez"
                    | "pode"
                    | "deve"
                    | "at-least"
                    | "approximately"
                    | "cerca"
                    | "about"
                    | "or"
                    | "ou"
                    | "and"
                    | "e"
                    | "but"
                    | "mas"
                    | "yesterday"
                    | "today"
                    | "tomorrow"
                    | "previously"
                    | "currently"
                    | "ontem"
                    | "hoje"
                    | "amanha"
                    | "anteriormente"
                    | "atualmente"
                    | "before"
                    | "after"
                    | "antes"
                    | "depois"
                    | "except"
                    | "exceto"
            )
        }) {
            return None;
        }
        let exact = marked_exact || value == 0 || matches!(marker, "single" | "unico" | "unica");
        // Two shared leading content words anchor the generic counted phrase.
        // A validated Portuguese passive has its own explicit predicate anchor.
        // Refuse units, another count, and underspecified bare quantities.
        let anchor_len = pt_aux.unwrap_or(2);
        if tail.len() < 2
            || tail[..anchor_len].iter().any(|w| {
                is_quant_stopword(w)
                    || w.len() < 3
                    || !w.chars().all(char::is_alphabetic)
                    || count(w).is_some()
                    || parse_unit_id(w, None) != UnitId::Dimensionless
            })
        {
            return None;
        }
        // Preserve scope-bearing words instead of deleting prepositions and
        // accepting arbitrary additional restrictions. Retain the established
        // shipment-reference equivalence only for an explicit shipment ID.
        let rest = tail
            .iter()
            .enumerate()
            .map(|(index, w)| {
                if pt_aux == Some(index) {
                    return "foi".to_string();
                }
                if pt_aux.is_some_and(|i| index < i) && w.ends_with("ores") {
                    return w.strip_suffix("es").unwrap_or(w).to_string();
                }
                // Past passive agreement changes with noun cardinality, not
                // with event identity. Do not normalize other tense forms.
                if matches!(*w, "was" | "were")
                    && tail.get(index + 1).is_some_and(|next| {
                        next.len() > 4
                            && next.ends_with("ed")
                            && next.chars().all(char::is_alphabetic)
                    })
                {
                    return "was".to_string();
                }
                if *w == "under"
                    && tail.get(index + 1) == Some(&"shipment")
                    && tail.get(index + 2).is_some_and(|id| {
                        id.chars().any(|c| c.is_ascii_digit())
                            && id.chars().any(|c| c.is_ascii_alphabetic())
                    })
                {
                    return "for".to_string();
                }
                if w.len() > 4 && !w.ends_with("ss") && w.chars().all(char::is_alphabetic) {
                    w.strip_suffix('s').unwrap_or(w).to_string()
                } else {
                    (*w).to_string()
                }
            })
            .collect::<Vec<_>>();
        Some((value, exact, rest))
    }
    let Some((wanted, _, query)) = parse(hypothesis) else {
        return false;
    };
    let mut matched = false;
    // Preserve question punctuation and reject quoted content rather than
    // interpreting a quoted fragment as an independent count assertion.
    if premise.contains(['"', '\u{201c}', '\u{201d}', '\u{00ab}', '\u{00bb}']) {
        return false;
    }
    for clause in premise.split_inclusive(['.', ';', '!', '?', '\n']) {
        let Some((observed, exact, facts)) = parse(clause) else {
            continue;
        };
        // Exact cardinality of a restricted subset cannot disprove the
        // cardinality of the larger set. Require the same bounded surface.
        if facts != query {
            continue;
        }
        // A competing same-scope assertion blocks this narrow exact-count proof.
        if !exact || observed >= wanted {
            return false;
        }
        matched = true;
    }
    matched
}

fn check_numeric_relation(
    pv: f64,
    pq_cmp: ComparatorKind,
    hv: f64,
    hq_cmp: ComparatorKind,
) -> (bool, bool) {
    let tol = (hv.abs() * 1e-4).max(1e-6);
    match hq_cmp {
        ComparatorKind::GreaterThan => {
            if pv > hv + tol {
                (true, false)
            } else if matches!(
                pq_cmp,
                ComparatorKind::Exact | ComparatorKind::LessThan | ComparatorKind::AtMost
            ) {
                (false, true)
            } else {
                (false, false)
            }
        }
        ComparatorKind::AtLeast => {
            if pv + tol >= hv {
                (true, false)
            } else if matches!(
                pq_cmp,
                ComparatorKind::Exact | ComparatorKind::LessThan | ComparatorKind::AtMost
            ) {
                (false, true)
            } else {
                (false, false)
            }
        }
        ComparatorKind::LessThan => {
            if pv + tol < hv {
                (true, false)
            } else if matches!(
                pq_cmp,
                ComparatorKind::Exact | ComparatorKind::GreaterThan | ComparatorKind::AtLeast
            ) {
                (false, true)
            } else {
                (false, false)
            }
        }
        ComparatorKind::AtMost => {
            if pv <= hv + tol {
                (true, false)
            } else if matches!(
                pq_cmp,
                ComparatorKind::Exact | ComparatorKind::GreaterThan | ComparatorKind::AtLeast
            ) {
                (false, true)
            } else {
                (false, false)
            }
        }
        ComparatorKind::Exact => {
            if matches!(pq_cmp, ComparatorKind::Exact) {
                if (pv - hv).abs() <= tol {
                    (true, false)
                } else {
                    (false, true)
                }
            } else if (matches!(pq_cmp, ComparatorKind::GreaterThan) && hv <= pv + tol)
                || (matches!(pq_cmp, ComparatorKind::LessThan) && hv + tol >= pv)
                || (matches!(pq_cmp, ComparatorKind::AtLeast) && hv + tol < pv)
                || (matches!(pq_cmp, ComparatorKind::AtMost) && hv > pv + tol)
            {
                (false, true)
            } else {
                (false, false)
            }
        }
    }
}

/// Compare direct bounded quantities as sets, not as endpoint observations.
/// Exact-point comparisons retain the existing numerical compatibility policy.
fn direct_quantity_relation(evidence: &QuantityEvidence, claim: &QuantityEvidence) -> (bool, bool) {
    if evidence.comparator == ComparatorKind::Exact && claim.comparator == ComparatorKind::Exact {
        return check_numeric_relation(
            evidence.canonical_f64,
            evidence.comparator,
            claim.canonical_f64,
            claim.comparator,
        );
    }
    if evidence.locale_ambiguity == LocaleAmbiguity::Ambiguous
        || claim.locale_ambiguity == LocaleAmbiguity::Ambiguous
    {
        return (false, false);
    }
    let order = if evidence.unit_id == claim.unit_id {
        evidence.raw_value.cmp_exact(&claim.raw_value)
    } else {
        let (Some(a), Some(b)) = (score_exact_base(evidence), score_exact_base(claim)) else {
            return (false, false);
        };
        a.cmp_exact(&b)
    };
    order.map_or((false, false), |order| {
        score_comparator_relation(order, evidence.comparator, claim.comparator)
    })
}

/// Detect numerical comparison syntax, including unsupported combinations.
/// Do not let those expressions silently become exact observations.
pub(crate) fn has_symbolic_numeric_comparison(text: &str) -> bool {
    // A single pass also bounds the cost of long malformed operator runs.
    let mut after_operator = false;
    for c in text.chars() {
        if matches!(c, '<' | '>' | '=' | '≤' | '≥' | '≠' | '≈') {
            after_operator = true;
        } else if after_operator && c.is_ascii_digit() {
            return true;
        } else if !c.is_whitespace() && !matches!(c, '+' | '-' | '$' | '€' | '£') {
            after_operator = false;
        }
    }
    false
}

/// A bounded direct measurement frame. Match the complete subject, require a
/// recognized unit and forbid modifiers, extra clauses and implicit arguments.
fn simple_symbolic_measurement(text: &str) -> Option<(&str, QuantityEvidence)> {
    let text = text.trim();
    let text = text.strip_suffix('.').unwrap_or(text);
    let (subject, value) = text.split_once(" is ").or_else(|| text.split_once(" é "))?;
    let words: Vec<_> = subject.split_whitespace().collect();
    let noun = match words.as_slice() {
        [noun] => *noun,
        [article, noun] if matches!(*article, "The" | "the" | "A" | "a" | "O" | "o") => *noun,
        _ => return None,
    };
    if noun.len() < 3 || !noun.chars().all(char::is_alphabetic) {
        return None;
    }
    let value = value.trim();
    let (expected_cmp, value) =
        symbolic_comparator_prefix(value).unwrap_or((ComparatorKind::Exact, value));
    let mut parts = value.split_whitespace();
    let number = parts.next()?;
    let unit = parts.next()?;
    if parts.next().is_some() || parse_unit_id(unit, None) == UnitId::Dimensionless {
        return None;
    }
    let digits = number.strip_prefix(['+', '-']).unwrap_or(number);
    if !digits.starts_with(|ch: char| ch.is_ascii_digit())
        || !digits.ends_with(|ch: char| ch.is_ascii_digit())
        || !digits
            .chars()
            .all(|ch| ch.is_ascii_digit() || matches!(ch, '.' | ','))
    {
        return None;
    }
    let mut quantities = extract_quantity_evidence_impl(text, true);
    if quantities.len() != 1 {
        return None;
    }
    let quantity = quantities.pop()?;
    if quantity.comparator != expected_cmp
        || quantity.locale_ambiguity == LocaleAmbiguity::Ambiguous
        || quantity.unit_id != parse_unit_id(unit, None)
        || quantity.source_tag != EvidenceTrustTag::Authoritative
        || quantity.is_delta_query
    {
        return None;
    }
    Some((subject, quantity))
}

pub(crate) fn symbolic_measurement_relation(
    premise: &str,
    hypothesis: &str,
) -> QuantitativeComparisonOutcome {
    let relation = || {
        let a = simple_symbolic_measurement(premise)?;
        let b = simple_symbolic_measurement(hypothesis)?;
        symbolic_pair_relation(&a, &b)
    };
    let (entail, contradict) = relation().unwrap_or((false, false));
    QuantitativeComparisonOutcome {
        verdict: if entail {
            QuantitativeVerdict::True
        } else if contradict {
            QuantitativeVerdict::False
        } else {
            QuantitativeVerdict::Unknown
        },
        reason: "typed_quantity_comparison".to_string(),
        entail_flag: entail,
        contradict_flag: contradict,
        conflict_flag: false,
        unknown_flag: !entail && !contradict,
    }
}

fn symbolic_pair_relation(
    a: &(&str, QuantityEvidence),
    b: &(&str, QuantityEvidence),
) -> Option<(bool, bool)> {
    let ((a_subject, a), (b_subject, b)) = (a, b);
    if a_subject != b_subject || a.unit_family != b.unit_family {
        return None;
    }
    let order = if a.unit_id == b.unit_id {
        a.raw_value.cmp_exact(&b.raw_value)
    } else {
        score_exact_base(a)?.cmp_exact(&score_exact_base(b)?)
    }
    .ok()?;
    Some(score_comparator_relation(order, a.comparator, b.comparator))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SymbolicOptionProof {
    NotApplicable,
    Unresolved,
    Unique(usize),
}

/// A narrow factual alternative inventory, not a generic routing classifier.
/// Every active record must describe the same exact set of possible values.
/// A winner must be entailed and every rival must be explicitly disjoint.
pub(crate) fn symbolic_measurement_options(
    records: &[&str],
    alternatives: &[&str],
) -> SymbolicOptionProof {
    use SymbolicOptionProof::*;
    if alternatives.len() < 2
        || !alternatives
            .iter()
            .any(|s| has_symbolic_numeric_comparison(s))
    {
        return NotApplicable;
    }
    let Some(options) = alternatives
        .iter()
        .map(|s| simple_symbolic_measurement(s))
        .collect::<Option<Vec<_>>>()
    else {
        return NotApplicable;
    };
    let first = &options[0];
    if options
        .iter()
        .any(|o| o.0 != first.0 || o.1.unit_family != first.1.unit_family)
    {
        return NotApplicable;
    }
    if records.is_empty() || records.len() > 8 {
        return Unresolved;
    }
    let Some(observations) = records
        .iter()
        .map(|s| simple_symbolic_measurement(s))
        .collect::<Option<Vec<_>>>()
    else {
        return Unresolved;
    };
    let observation = &observations[0];
    if observations.iter().skip(1).any(|other| {
        symbolic_pair_relation(observation, other) != Some((true, false))
            || symbolic_pair_relation(other, observation) != Some((true, false))
    }) {
        return Unresolved;
    }
    let mut winner = None;
    for (idx, option) in options.iter().enumerate() {
        match symbolic_pair_relation(observation, option) {
            Some((true, false)) if winner.is_none() => winner = Some(idx),
            Some((false, true)) => {}
            _ => return Unresolved,
        }
    }
    winner.map_or(Unresolved, Unique)
}

fn strip_source_markers(slots: &BTreeSet<String>) -> BTreeSet<String> {
    slots
        .iter()
        .filter(|s| {
            !matches!(
                s.as_str(),
                "bill"
                    | "billing"
                    | "log"
                    | "gateway"
                    | "payment"
                    | "sensor"
                    | "monitor"
                    | "ledger"
                    | "report"
                    | "stat"
                    | "stated"
                    | "state"
                    | "states"
                    | "says"
                    | "show"
                    | "shows"
                    | "system"
                    | "audit"
                    | "extrato"
                    | "fatura"
                    | "sistema"
            )
        })
        .cloned()
        .collect()
}

fn entity_slot_overlap(a: &BTreeSet<String>, b: &BTreeSet<String>) -> (usize, usize) {
    let shared = a.intersection(b).count();
    let sym_diff = a.symmetric_difference(b).count();
    (shared, sym_diff)
}

/// Evaluate structured quantitative consistency, threshold/limit compliance, percentage vs
/// percentage-point transitions, entity slot binding, and currency safety.
pub fn evaluate_quantitative_entailment(
    premise: &str,
    hypothesis: &str,
) -> QuantitativeComparisonOutcome {
    if has_symbolic_numeric_comparison(premise) || has_symbolic_numeric_comparison(hypothesis) {
        return symbolic_measurement_relation(premise, hypothesis);
    }
    if explicit_count_mismatch(premise, hypothesis) {
        return QuantitativeComparisonOutcome {
            verdict: QuantitativeVerdict::False,
            reason: "explicit_exact_cardinality_mismatch".to_string(),
            entail_flag: false,
            contradict_flag: true,
            conflict_flag: false,
            unknown_flag: false,
        };
    }
    let mut p_ev = extract_quantity_evidence(premise);
    let h_ev = extract_quantity_evidence(hypothesis);
    if p_ev.is_empty() && h_ev.is_empty() {
        return QuantitativeComparisonOutcome::not_applicable();
    }

    let h_fold = fold_lower_ascii(hypothesis);
    let asks_within = h_fold.contains("within ")
        || h_fold.contains("stay below")
        || h_fold.contains("under the limit")
        || h_fold.contains("below limit")
        || h_fold.contains("below the")
        || h_fold.contains("met the")
        || h_fold.contains("meet the")
        || h_fold.contains("complies")
        || h_fold.contains("compliant")
        || h_fold.contains("passed")
        || h_fold.contains("sufficient")
        || h_fold.contains("atende")
        || h_fold.contains("cumpriu")
        || h_fold.contains("respeit")
        || h_fold.contains("dentro d")
        || h_fold.contains("abaixo do limite")
        || h_fold.contains("suficiente")
        || h_fold.contains("atingiu o minimo")
        || h_fold.contains("no limite");
    let asks_exceeded = h_fold.contains("exceed")
        || h_fold.contains("over the limit")
        || h_fold.contains("above limit")
        || h_fold.contains("violat")
        || h_fold.contains("ultrapass")
        || h_fold.contains("exced")
        || h_fold.contains("acima do limite")
        || h_fold.contains("fora do limite")
        || h_fold.contains("insufficient")
        || h_fold.contains("insuficiente");

    // Scope every observation, limit and transition before choosing any
    // comparison pair. Unmarked quantities retain the existing current scope.
    // Mixed time labels in one clause are unresolved, rather than guessed.
    let query_time = quantity_time_window(hypothesis);
    let periods: Vec<_> = quantity_clauses(&fold_lower_ascii(premise))
        .iter()
        .map(|clause| quantity_time_window(clause))
        .collect();
    let had_quantities = !p_ev.is_empty();
    p_ev.retain(|q| {
        query_time != QuantityTimeWindow::Ambiguous
            && periods.get(q.clause_index) == Some(&query_time)
    });
    if had_quantities && p_ev.is_empty() && (!h_ev.is_empty() || asks_within || asks_exceeded) {
        return QuantitativeComparisonOutcome::unknown_time();
    }

    let query_scopes = explicit_quantity_scopes(hypothesis);
    let matches_query_scope = |q: &QuantityEvidence| {
        query_scopes.is_empty()
            || (query_scopes.len() == 1
                && quantity_scopes(&q.entity_slots)
                    .iter()
                    .copied()
                    .eq(query_scopes.iter().map(String::as_str)))
    };
    let relevant_scope_exists = p_ev.iter().any(matches_query_scope);
    if !query_scopes.is_empty()
        && !p_ev.is_empty()
        && (!h_ev.is_empty() || asks_within || asks_exceeded)
        && !relevant_scope_exists
    {
        return QuantitativeComparisonOutcome::unknown_scope();
    }

    // 1. Check percentage vs percentage-point before/after transition queries (e.g. 10% -> 12% vs "+20 pp").
    let before_pct = p_ev
        .iter()
        .find(|q| q.role == QuantityRole::BeforeValue && q.unit_family == UnitFamily::Percentage);
    let after_pct = p_ev
        .iter()
        .find(|q| q.role == QuantityRole::AfterValue && q.unit_family == UnitFamily::Percentage);
    if let (Some(b), Some(a)) = (before_pct, after_pct) {
        if let Some(hq) = h_ev.first() {
            if (hq.unit_family == UnitFamily::PercentagePoint
                || (hq.unit_family == UnitFamily::Percentage && hq.is_delta_query))
                && (!same_quantity_scope(b, a) || !matches_query_scope(b))
            {
                return QuantitativeComparisonOutcome::unknown_scope();
            }
            let pp_delta = a.canonical_f64 - b.canonical_f64;
            let rel_delta = if b.canonical_f64.abs() > 1e-9 {
                ((a.canonical_f64 - b.canonical_f64) / b.canonical_f64) * 100.0
            } else {
                0.0
            };
            if hq.unit_family == UnitFamily::PercentagePoint {
                let (e, c) = check_numeric_relation(
                    pp_delta.abs(),
                    ComparatorKind::Exact,
                    hq.canonical_f64.abs(),
                    hq.comparator,
                );
                return QuantitativeComparisonOutcome {
                    verdict: if e {
                        QuantitativeVerdict::True
                    } else if c {
                        QuantitativeVerdict::False
                    } else {
                        QuantitativeVerdict::Unknown
                    },
                    reason: "percentage_point_delta_check".to_string(),
                    entail_flag: e,
                    contradict_flag: c,
                    conflict_flag: false,
                    unknown_flag: !e && !c,
                };
            } else if hq.unit_family == UnitFamily::Percentage && hq.is_delta_query {
                let explicit_pp_conflation = p_ev.iter().any(|pq| {
                    pq.unit_family == UnitFamily::PercentagePoint
                        && (pq.canonical_f64.abs() - hq.canonical_f64.abs()).abs() <= 1e-4
                });
                let (e, c) = check_numeric_relation(
                    rel_delta.abs(),
                    ComparatorKind::Exact,
                    hq.canonical_f64.abs(),
                    hq.comparator,
                );
                if explicit_pp_conflation && !e {
                    return QuantitativeComparisonOutcome {
                        verdict: QuantitativeVerdict::Unknown,
                        reason: "pp_vs_percent_incompatibility".to_string(),
                        entail_flag: false,
                        contradict_flag: false,
                        conflict_flag: false,
                        unknown_flag: true,
                    };
                }
                return QuantitativeComparisonOutcome {
                    verdict: if e {
                        QuantitativeVerdict::True
                    } else if c {
                        QuantitativeVerdict::False
                    } else {
                        QuantitativeVerdict::Unknown
                    },
                    reason: "relative_percentage_delta_check".to_string(),
                    entail_flag: e,
                    contradict_flag: c,
                    conflict_flag: false,
                    unknown_flag: !e && !c,
                };
            }
        }
    }

    // 2. Priority check: premise policy bound vs observed measurement (handles BOTH no-number hypotheses
    // AND compliance hypotheses that repeat the bound e.g. "within the 10 GB roaming limit").
    if asks_within || asks_exceeded {
        let upper_bounds: Vec<&QuantityEvidence> = p_ev
            .iter()
            .filter(|q| q.role == QuantityRole::PolicyUpperBound && matches_query_scope(q))
            .collect();
        let lower_bounds: Vec<&QuantityEvidence> = p_ev
            .iter()
            .filter(|q| q.role == QuantityRole::PolicyLowerBound && matches_query_scope(q))
            .collect();
        let observed: Vec<&QuantityEvidence> = p_ev
            .iter()
            .filter(|q| q.role == QuantityRole::ObservedValue && matches_query_scope(q))
            .collect();

        if let (Some(bound), Some(obs)) = (upper_bounds.first(), observed.last()) {
            if bound.unit_family.is_compatible(obs.unit_family) && same_quantity_scope(bound, obs) {
                let ok = if matches!(bound.comparator, ComparatorKind::LessThan) {
                    obs.canonical_f64 < bound.canonical_f64 - 1e-6
                } else {
                    obs.canonical_f64 <= bound.canonical_f64 + 1e-6
                };
                let holds = if asks_within { ok } else { !ok };
                return QuantitativeComparisonOutcome {
                    verdict: if holds {
                        QuantitativeVerdict::True
                    } else {
                        QuantitativeVerdict::False
                    },
                    reason: "premise_upper_bound_compliance".to_string(),
                    entail_flag: holds,
                    contradict_flag: !holds,
                    conflict_flag: false,
                    unknown_flag: false,
                };
            }
        }
        if let (Some(bound), Some(obs)) = (lower_bounds.first(), observed.last()) {
            if bound.unit_family.is_compatible(obs.unit_family) && same_quantity_scope(bound, obs) {
                let ok = obs.canonical_f64 + 1e-6 >= bound.canonical_f64;
                let holds = if asks_within { ok } else { !ok };
                return QuantitativeComparisonOutcome {
                    verdict: if holds {
                        QuantitativeVerdict::True
                    } else {
                        QuantitativeVerdict::False
                    },
                    reason: "premise_lower_bound_compliance".to_string(),
                    entail_flag: holds,
                    contradict_flag: !holds,
                    conflict_flag: false,
                    unknown_flag: false,
                };
            }
        }
        if h_ev.is_empty()
            && !p_ev.is_empty()
            && (!query_scopes.is_empty()
                || (p_ev
                    .iter()
                    .any(|q| !quantity_scopes(&q.entity_slots).is_empty())
                    && (!upper_bounds.is_empty() || !lower_bounds.is_empty())
                    && !observed.is_empty()))
        {
            return QuantitativeComparisonOutcome::unknown_scope();
        }
    }

    if p_ev.is_empty() || h_ev.is_empty() {
        return QuantitativeComparisonOutcome::not_applicable();
    }

    // 3. Direct hypothesis comparison with strict currency check, locale ambiguity bracketing,
    // and entity slot filtering (`primary account` != `secondary account`).
    let mut best_match: Option<(usize, i32, &QuantityEvidence, &QuantityEvidence)> = None;
    for hq in &h_ev {
        // Explicit cross-currency mismatch (e.g. BRL R$ 100 vs USD $100) must never pass as compatible.
        for pq in &p_ev {
            if !matches_query_scope(pq) {
                continue;
            }
            if let (UnitFamily::Money(pc), UnitFamily::Money(hc)) = (pq.unit_family, hq.unit_family)
            {
                if pc != CurrencyCode::GenericCurrency
                    && hc != CurrencyCode::GenericCurrency
                    && pc != hc
                {
                    let (shared, _) = entity_slot_overlap(&pq.entity_slots, &hq.entity_slots);
                    if shared > 0 || p_ev.len() == 1 {
                        return QuantitativeComparisonOutcome {
                            verdict: if matches!(hq.comparator, ComparatorKind::Exact) {
                                QuantitativeVerdict::False
                            } else {
                                QuantitativeVerdict::Unknown
                            },
                            reason: "incompatible_currency_units".to_string(),
                            entail_flag: false,
                            contradict_flag: matches!(hq.comparator, ComparatorKind::Exact),
                            conflict_flag: false,
                            unknown_flag: !matches!(hq.comparator, ComparatorKind::Exact),
                        };
                    }
                }
            }

            if !pq.unit_family.is_compatible(hq.unit_family) {
                continue;
            }
            let (shared, sym_diff) = entity_slot_overlap(&pq.entity_slots, &hq.entity_slots);
            // If premise has multiple quantities with distinct entities (e.g. primary vs secondary), require positive entity overlap when hypothesis specifies entities.
            if p_ev.len() > 1 && !hq.entity_slots.is_empty() && shared == 0 {
                continue;
            }
            let unit_exact_bonus = i32::from(
                pq.unit_family == hq.unit_family && pq.unit_family != UnitFamily::Dimensionless,
            ) * 3;
            let score = (shared as i32) * 10 - (sym_diff as i32) + unit_exact_bonus;
            if best_match.is_none_or(|b| (score, shared) > (b.1, b.0)) {
                best_match = Some((shared, score, pq, hq));
            }
        }
    }

    let Some((_, _, pq, hq)) = best_match else {
        return QuantitativeComparisonOutcome::not_applicable();
    };

    // Locale ambiguity guard: if either quantity is ambiguous (`1.500`) and its primary vs alternate
    // interpretations produce DIFFERENT answers against the comparison target, abstain cleanly!
    if pq.locale_ambiguity == LocaleAmbiguity::Ambiguous {
        if let Some(alt_p) = pq.alternate_value {
            let r1 = check_numeric_relation(
                pq.canonical_f64,
                pq.comparator,
                hq.canonical_f64,
                hq.comparator,
            );
            let r2 = check_numeric_relation(
                alt_p.to_f64(),
                pq.comparator,
                hq.canonical_f64,
                hq.comparator,
            );
            if r1 != r2 {
                return QuantitativeComparisonOutcome {
                    verdict: QuantitativeVerdict::Unknown,
                    reason: "locale_decimal_thousands_ambiguity".to_string(),
                    entail_flag: false,
                    contradict_flag: false,
                    conflict_flag: false,
                    unknown_flag: true,
                };
            }
        }
    }
    if hq.locale_ambiguity == LocaleAmbiguity::Ambiguous {
        if let Some(alt_h) = hq.alternate_value {
            let r1 = check_numeric_relation(
                pq.canonical_f64,
                pq.comparator,
                hq.canonical_f64,
                hq.comparator,
            );
            let r2 = check_numeric_relation(
                pq.canonical_f64,
                pq.comparator,
                alt_h.to_f64(),
                hq.comparator,
            );
            if r1 != r2 {
                return QuantitativeComparisonOutcome {
                    verdict: QuantitativeVerdict::Unknown,
                    reason: "locale_decimal_thousands_ambiguity".to_string(),
                    entail_flag: false,
                    contradict_flag: false,
                    conflict_flag: false,
                    unknown_flag: true,
                };
            }
        }
    }

    let competing_observed: Vec<&QuantityEvidence> = p_ev
        .iter()
        .filter(|q| {
            q.role == QuantityRole::ObservedValue
                && q.unit_family.is_compatible(pq.unit_family)
                && q.temporal_scope == pq.temporal_scope
        })
        .collect();
    if competing_observed.len() >= 2 && pq.role == QuantityRole::ObservedValue {
        let pq_topic = strip_source_markers(&pq.entity_slots);
        let mut distinct_verdicts = BTreeSet::new();
        distinct_verdicts.insert(direct_quantity_relation(pq, hq));
        for obs in &competing_observed {
            let obs_topic = strip_source_markers(&obs.entity_slots);
            let same_topic = obs_topic == pq_topic
                || (!pq_topic.is_empty()
                    && !obs_topic.is_empty()
                    && (obs_topic.is_subset(&pq_topic) || pq_topic.is_subset(&obs_topic)));
            if obs.clause_index != pq.clause_index && same_topic && same_quantity_scope(obs, pq) {
                distinct_verdicts.insert(direct_quantity_relation(obs, hq));
            }
        }
        if distinct_verdicts.len() > 1 {
            return QuantitativeComparisonOutcome {
                verdict: QuantitativeVerdict::ConflictingEvidence,
                reason: "conflicting_same_slot_observations".to_string(),
                entail_flag: false,
                contradict_flag: false,
                conflict_flag: true,
                unknown_flag: false,
            };
        }
    }

    let (entail, contra) = direct_quantity_relation(pq, hq);
    // Bare exact unitless numbers without inequality comparators (e.g. version strings like
    // `TLS 1.3`, document IDs like `ISO 27001` or `Invoice 900`) are topic identifiers, not
    // settled magnitudes; never let matching identifiers override negation or polarity in Noul.
    if pq.unit_family == UnitFamily::Dimensionless
        && hq.unit_family == UnitFamily::Dimensionless
        && matches!(pq.comparator, ComparatorKind::Exact)
        && matches!(hq.comparator, ComparatorKind::Exact)
        && !asks_within
        && !asks_exceeded
        && entail
        && !contra
    {
        return QuantitativeComparisonOutcome::not_applicable();
    }
    QuantitativeComparisonOutcome {
        verdict: if entail {
            QuantitativeVerdict::True
        } else if contra {
            QuantitativeVerdict::False
        } else {
            QuantitativeVerdict::Unknown
        },
        reason: "typed_quantity_comparison".to_string(),
        entail_flag: entail,
        contradict_flag: contra,
        conflict_flag: false,
        unknown_flag: !entail && !contra,
    }
}

/// Detect whether two quantities across separate clauses actually represent conflicting facts on the
/// SAME entity/slot/role/temporal scope (never flagging policy limits vs measurements or entity transitions).
pub fn has_genuine_quantity_conflict(premise: &str) -> bool {
    let ev = extract_quantity_evidence(premise);
    let periods: Vec<_> = quantity_clauses(&fold_lower_ascii(premise))
        .iter()
        .map(|clause| quantity_time_window(clause))
        .collect();
    let observed: Vec<&QuantityEvidence> = ev
        .iter()
        .filter(|q| q.role == QuantityRole::ObservedValue)
        .collect();
    for i in 0..observed.len() {
        for j in (i + 1)..observed.len() {
            let a = observed[i];
            let b = observed[j];
            if a.clause_index == b.clause_index
                || periods.get(a.clause_index) != periods.get(b.clause_index)
                || periods.get(a.clause_index) == Some(&QuantityTimeWindow::Ambiguous)
                || !same_quantity_scope(a, b)
                || a.temporal_scope != b.temporal_scope
                || !a.unit_family.is_compatible(b.unit_family)
                || matches!(
                    (a.unit_family, b.unit_family),
                    (UnitFamily::Money(ca), UnitFamily::Money(cb)) if ca != cb
                )
            {
                continue;
            }
            if a.locale_ambiguity == LocaleAmbiguity::Ambiguous
                || b.locale_ambiguity == LocaleAmbiguity::Ambiguous
            {
                continue;
            }
            let a_topic = strip_source_markers(&a.entity_slots);
            let b_topic = strip_source_markers(&b.entity_slots);
            let same_entity = a_topic == b_topic
                || (!a_topic.is_empty()
                    && !b_topic.is_empty()
                    && (a_topic.is_subset(&b_topic) || b_topic.is_subset(&a_topic)));
            if !same_entity {
                continue;
            }
            let tol = (a.canonical_f64.abs().max(b.canonical_f64.abs()) * 0.01).max(1e-6);
            if (a.canonical_f64 - b.canonical_f64).abs() > tol {
                return true;
            }
        }
    }
    false
}

/// Quantitative threshold alignment score between a text input and a rubric level description
/// (returns `(matched_score, contradicted_penalty)` in `[0.0, 1.0]`).
fn score_exact_base(q: &QuantityEvidence) -> Option<DecimalValue> {
    // Maximum fractional precision added by the finite factors in to_base.
    // Reject a conversion that could require rounding rather than comparing
    // the rounded value as if it were an exact boundary.
    let extra_scale = match q.unit_id {
        UnitId::Ounce => 9,
        UnitId::Pound => 5,
        UnitId::Foot | UnitId::Inch => 4,
        UnitId::Milligram
        | UnitId::Millimeter
        | UnitId::Mile
        | UnitId::Millisecond
        | UnitId::Kilobyte => 3,
        UnitId::Centimeter | UnitId::CurrencyCents(_) => 2,
        UnitId::Byte
        | UnitId::Kibibyte
        | UnitId::Mebibyte
        | UnitId::Gibibyte
        | UnitId::Tebibyte => 6,
        UnitId::Fahrenheit | UnitId::Kelvin | UnitId::PerMinute | UnitId::PerHour => return None,
        _ => 0,
    };
    if q.raw_value.normalized().scale.saturating_add(extra_scale) > MAX_DECIMAL_SCALE {
        return None;
    }
    q.unit_id.to_base(q.raw_value).ok()
}

/// Relate nonempty point/half-line sets. Optional endpoints store whether
/// the boundary is inclusive. Partial overlap proves neither relation.
fn score_comparator_relation(
    order: std::cmp::Ordering,
    evidence: ComparatorKind,
    claim: ComparatorKind,
) -> (bool, bool) {
    use std::cmp::Ordering::{Equal, Greater, Less};
    let bounds = |kind| match kind {
        ComparatorKind::Exact => (Some(true), Some(true)),
        ComparatorKind::GreaterThan => (Some(false), None),
        ComparatorKind::AtLeast => (Some(true), None),
        ComparatorKind::LessThan => (None, Some(false)),
        ComparatorKind::AtMost => (None, Some(true)),
    };
    let (el, eu) = bounds(evidence);
    let (cl, cu) = bounds(claim);
    let lower_contained =
        cl.is_none_or(|c| el.is_some_and(|e| order == Greater || (order == Equal && (!e || c))));
    let upper_contained =
        cu.is_none_or(|c| eu.is_some_and(|e| order == Less || (order == Equal && (!e || c))));
    let disjoint = eu
        .zip(cl)
        .is_some_and(|(e, c)| order == Less || (order == Equal && !(e && c)))
        || el
            .zip(cu)
            .is_some_and(|(e, c)| order == Greater || (order == Equal && !(e && c)));
    (lower_contained && upper_contained, disjoint)
}

/// Quantitative threshold alignment for a rubric level. Exact finite unit
/// comparisons preserve open/closed boundaries and incomplete knowledge.
pub fn score_rubric_quantitative_alignment(input_text: &str, level_desc: &str) -> (f64, f64) {
    let mut raw_in = extract_quantity_evidence_impl(input_text, true);
    let lvl_q = extract_quantity_evidence_impl(level_desc, true);
    if raw_in.is_empty() || lvl_q.is_empty() {
        return (0.0, 0.0);
    }
    // Use the same precise clause-level windows as quantitative Noul.
    // TemporalScope alone conflates yesterday, last week and last month.
    let periods = |text: &str| {
        quantity_clauses(&fold_lower_ascii(text))
            .iter()
            .map(|clause| quantity_time_window(clause))
            .collect::<Vec<_>>()
    };
    let input_clauses = quantity_clauses(&fold_lower_ascii(input_text));
    let input_periods: Vec<_> = input_clauses
        .iter()
        .map(|clause| quantity_time_window(clause))
        .collect();
    // A number in an interrogative or hypothetical clause is not a measured
    // value. Keep the original clause indices so filtering cannot shift scope.
    let observed_clauses: Vec<_> = input_clauses
        .iter()
        .map(|clause| {
            !clause.contains('?')
                && !["if ", "se ", "caso ", "unless ", "a menos que "]
                    .iter()
                    .any(|prefix| clause.starts_with(prefix))
                && !crate::noul_evidence::has_epistemic_uncertainty(clause)
                && !crate::noul_evidence::has_explicit_future_projection(clause)
        })
        .collect();
    raw_in.retain(|q| {
        q.source_tag != EvidenceTrustTag::ConditionalHypothetical
            && observed_clauses.get(q.clause_index) == Some(&true)
    });
    if raw_in.is_empty() {
        return (0.0, 0.0);
    }
    let level_periods = periods(level_desc);
    // When both observed measurements and SLA/policy limit bounds exist in the input text
    // (e.g. "resolved in 96 hours breaching 72 hour limit"), evaluate rubric thresholds strictly
    // against the observed performance values.
    let has_obs = raw_in.iter().any(|q| q.role == QuantityRole::ObservedValue);
    let has_policy = raw_in.iter().any(|q| {
        matches!(
            q.role,
            QuantityRole::PolicyUpperBound | QuantityRole::PolicyLowerBound
        )
    });
    let in_q: Vec<QuantityEvidence> = if has_obs && has_policy {
        raw_in
            .into_iter()
            .filter(|q| q.role == QuantityRole::ObservedValue)
            .collect()
    } else {
        raw_in
    };
    let mut hits = 0.0f64;
    let mut misses = 0.0f64;
    let mut checked = 0usize;
    for lq in &lvl_q {
        for iq in &in_q {
            let Some(period) = level_periods.get(lq.clause_index) else {
                continue;
            };
            if *period == QuantityTimeWindow::Ambiguous
                || input_periods.get(iq.clause_index) != Some(period)
                || !same_quantity_scope(iq, lq)
            {
                continue;
            }
            // Identified entities may carry several measurements of the same
            // physical dimension (total, shipping, tax, balance, fee). Require
            // matching extracted slots rather than borrowing another property.
            if !quantity_scopes(&lq.entity_slots).is_empty() && iq.entity_slots != lq.entity_slots {
                continue;
            }
            if !iq.unit_family.is_compatible(lq.unit_family) {
                continue;
            }
            if iq.unit_family == UnitFamily::Dimensionless
                && lq.unit_family != UnitFamily::Dimensionless
            {
                continue;
            }
            if lq.unit_family == UnitFamily::Dimensionless
                && iq.unit_family != UnitFamily::Dimensionless
            {
                continue;
            }
            if iq.locale_ambiguity == LocaleAmbiguity::Ambiguous
                || lq.locale_ambiguity == LocaleAmbiguity::Ambiguous
            {
                continue;
            }
            let relation = if iq.unit_id != lq.unit_id
                && matches!(iq.unit_family, UnitFamily::Rate | UnitFamily::Temperature)
            {
                // Preserve legacy cross-unit point comparisons. Approximate
                // conversions must not establish implication between bounds.
                if iq.comparator != ComparatorKind::Exact {
                    continue;
                }
                check_numeric_relation(
                    iq.canonical_f64,
                    iq.comparator,
                    lq.canonical_f64,
                    lq.comparator,
                )
            } else {
                let order = if iq.unit_id == lq.unit_id {
                    iq.raw_value.cmp_exact(&lq.raw_value)
                } else {
                    let (Some(a), Some(b)) = (score_exact_base(iq), score_exact_base(lq)) else {
                        continue;
                    };
                    a.cmp_exact(&b)
                };
                let Ok(order) = order else {
                    continue;
                };
                score_comparator_relation(order, iq.comparator, lq.comparator)
            };
            checked += 1;
            let (e, c) = relation;
            if e && !c {
                hits += 1.0;
            } else if c {
                misses += 1.0;
            }
        }
    }
    if checked == 0 {
        return (0.0, 0.0);
    }
    (
        (hits / checked as f64).clamp(0.0, 1.0),
        (misses / checked as f64).clamp(0.0, 1.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noul_symbolic_measurements_require_exact_scope_and_boundaries() {
        use QuantitativeVerdict::{False, True, Unknown};
        for (premise, claim, expected) in [
            ("Latency is 10 seconds.", "Latency is <10 seconds.", False),
            ("Latency is 10 seconds.", "Latency is ≤ 10 seconds.", True),
            (
                "Latency is <20 seconds.",
                "Latency is >10 seconds.",
                Unknown,
            ),
            ("Latency is <10 seconds.", "Latency is >=10 seconds.", False),
            (
                "Latency is <=10 seconds.",
                "Latency is >=10 seconds.",
                Unknown,
            ),
            ("Latency is 10001 ms.", "Latency is >10 seconds.", True),
            (
                "Latency is 10.0001 seconds.",
                "Latency is =10 seconds.",
                False,
            ),
            (
                "A latência é 10 segundos.",
                "A latência é ≥10 segundos.",
                True,
            ),
            (
                "Latency is 10 seconds.",
                "Duration is <=10 seconds.",
                Unknown,
            ),
            (
                "Latency is 10 seconds?",
                "Latency is <=10 seconds.",
                Unknown,
            ),
            (
                "If latency is 10 seconds.",
                "Latency is <=10 seconds.",
                Unknown,
            ),
            (
                "Latency is 10 seconds yesterday.",
                "Latency is <=10 seconds.",
                Unknown,
            ),
            (
                "Latency is 10 seconds.",
                "Latency is !=10 seconds.",
                Unknown,
            ),
            (
                "Latency is 10 seconds.",
                "Latency is < = 10 seconds.",
                Unknown,
            ),
            (
                "Latency is 1.500 seconds.",
                "Latency is >10 seconds.",
                Unknown,
            ),
            (
                "Latency is 10 seconds.",
                "Latency is <=10 kilograms.",
                Unknown,
            ),
            (
                "Latency is 10 seconds. Latency is 20 seconds.",
                "Latency is <=10 seconds.",
                Unknown,
            ),
        ] {
            assert_eq!(
                evaluate_quantitative_entailment(premise, claim).verdict,
                expected,
                "{premise} / {claim}"
            );
        }
    }

    #[test]
    fn noul_direct_bounds_require_set_inclusion_or_disjointness() {
        use QuantitativeVerdict::{False, True, Unknown};
        for (evidence, claim, expected) in [
            (
                "Latency is less than 20 seconds.",
                "Latency is more than 10 seconds.",
                Unknown,
            ),
            (
                "Latency is more than 10 seconds.",
                "Latency is less than 20 seconds.",
                Unknown,
            ),
            (
                "Latency is more than 10 seconds.",
                "Latency is more than 10 seconds.",
                True,
            ),
            (
                "Latency is at most 10 seconds.",
                "Latency is at least 10 seconds.",
                Unknown,
            ),
            (
                "Latency is less than 10 seconds.",
                "Latency is at least 10 seconds.",
                False,
            ),
            (
                "Latency is 10.0001 seconds.",
                "Latency is more than 10 seconds.",
                True,
            ),
            (
                "Latency is 9.9999 seconds.",
                "Latency is at least 10 seconds.",
                False,
            ),
            (
                "Latency is less than 10000 ms.",
                "Latency is at least 10 seconds.",
                False,
            ),
            (
                "Latency is more than 9999 ms.",
                "Latency is at least 10 seconds.",
                Unknown,
            ),
            (
                "A latência é menor que 20 segundos.",
                "A latência é maior que 10 segundos.",
                Unknown,
            ),
            (
                "A latência é maior que 10 segundos.",
                "A latência é pelo menos 10 segundos.",
                True,
            ),
        ] {
            assert_eq!(
                evaluate_quantitative_entailment(evidence, claim).verdict,
                expected,
                "{evidence} / {claim}"
            );
        }
    }

    #[test]
    fn score_symbolic_bounds_preserve_strict_and_inclusive_boundaries() {
        for (operator, expected) in [
            ("<", (0.0, 1.0)),
            ("<=", (1.0, 0.0)),
            ("≤", (1.0, 0.0)),
            (">", (0.0, 1.0)),
            (">=", (1.0, 0.0)),
            ("≥", (1.0, 0.0)),
        ] {
            for separator in ["", " "] {
                let level = format!("Latency is {operator}{separator}10 seconds.");
                assert_eq!(
                    score_rubric_quantitative_alignment("Latency is 10 seconds.", &level),
                    expected,
                    "{level}"
                );
            }
        }
        assert_eq!(
            score_rubric_quantitative_alignment(
                "Latency is <= 10 seconds.",
                "Latency is >= 10 seconds."
            ),
            (0.0, 0.0)
        );
        assert_eq!(
            score_rubric_quantitative_alignment(
                "Latency is < 10 seconds.",
                "Latency is >= 10 seconds."
            ),
            (0.0, 1.0)
        );
        assert_eq!(
            score_rubric_quantitative_alignment(
                "Latency is 10 seconds.",
                "Latency is != 10 seconds."
            ),
            (0.0, 0.0)
        );
        assert_eq!(
            score_rubric_quantitative_alignment(
                "Latency is 10 seconds.",
                "Latency is < = 10 seconds."
            ),
            (0.0, 0.0)
        );
    }

    #[test]
    fn score_comparator_relation_matches_finite_witness_oracle() {
        let comparators = [
            ComparatorKind::Exact,
            ComparatorKind::GreaterThan,
            ComparatorKind::AtLeast,
            ComparatorKind::LessThan,
            ComparatorKind::AtMost,
        ];
        let holds = |x: i32, boundary: i32, comparator| match comparator {
            ComparatorKind::Exact => x == boundary,
            ComparatorKind::GreaterThan => x > boundary,
            ComparatorKind::AtLeast => x >= boundary,
            ComparatorKind::LessThan => x < boundary,
            ComparatorKind::AtMost => x <= boundary,
        };
        // Samples on, between and outside both endpoints cover every
        // membership cell for points and half-lines.
        for evidence in comparators {
            for claim in comparators {
                for boundary in [-2, 0, 2] {
                    let witnesses: Vec<_> = (-4..=4).filter(|&x| holds(x, 0, evidence)).collect();
                    assert!(!witnesses.is_empty());
                    let entail = witnesses.iter().all(|&x| holds(x, boundary, claim));
                    let contradict = witnesses.iter().all(|&x| !holds(x, boundary, claim));
                    assert_eq!(
                        score_comparator_relation(0.cmp(&boundary), evidence, claim),
                        (entail, contradict),
                        "{evidence:?} / {claim:?} / {boundary}"
                    );
                }
            }
        }
    }

    #[test]
    fn score_quantities_require_observations_not_questions_or_hypotheses() {
        let level = "Latency is less than 10 seconds.";
        for input in [
            "Latency is 5 seconds?",
            "Is latency 5 seconds?",
            "If latency is 5 seconds, proceed.",
            "Latency might be 5 seconds.",
            "Latency could be 5 seconds.",
            "Perhaps latency is 5 seconds.",
            "Latency will be 5 seconds tomorrow.",
            "Latency is 20 seconds?",
        ] {
            assert_eq!(
                score_rubric_quantitative_alignment(input, level),
                (0.0, 0.0),
                "{input}"
            );
        }
        for input in [
            "A latência é 5 segundos?",
            "Se a latência é 5 segundos, prossiga.",
            "Talvez a latência seja 5 segundos.",
        ] {
            assert_eq!(
                score_rubric_quantitative_alignment(input, "A latência é menor que 10 segundos."),
                (0.0, 0.0),
                "{input}"
            );
        }
        assert_eq!(
            score_rubric_quantitative_alignment("Latency is 5 seconds.", level),
            (1.0, 0.0)
        );
        assert_eq!(
            score_rubric_quantitative_alignment(
                "Latency is 20 seconds?; Latency is 5 seconds.",
                level
            ),
            (1.0, 0.0)
        );
        assert_eq!(
            score_rubric_quantitative_alignment(
                "Latency is 5 seconds?; Latency is 20 seconds.",
                level
            ),
            (0.0, 1.0)
        );
    }

    #[test]
    fn score_quantity_bounds_require_implication_or_disjointness() {
        for (evidence, level, expected) in [
            (
                "Latency is more than 10 seconds.",
                "Latency is more than 20 seconds.",
                (0.0, 0.0),
            ),
            (
                "Latency is less than 20 seconds.",
                "Latency is less than 10 seconds.",
                (0.0, 0.0),
            ),
            (
                "Latency is more than 20 seconds.",
                "Latency is more than 10 seconds.",
                (1.0, 0.0),
            ),
            (
                "Latency is less than 10 seconds.",
                "Latency is less than 20 seconds.",
                (1.0, 0.0),
            ),
            (
                "Latency is at least 10 seconds.",
                "Latency is more than 10 seconds.",
                (0.0, 0.0),
            ),
            (
                "Latency is more than 10 seconds.",
                "Latency is at least 10 seconds.",
                (1.0, 0.0),
            ),
            (
                "Latency is at least 10 seconds.",
                "Latency is less than 10 seconds.",
                (0.0, 1.0),
            ),
            (
                "Latency is at most 10 seconds.",
                "Latency is at least 10 seconds.",
                (0.0, 0.0),
            ),
            (
                "Latency is less than 10 seconds.",
                "Latency is 10 seconds.",
                (0.0, 1.0),
            ),
            (
                "Latency is at most 10 seconds.",
                "Latency is 10 seconds.",
                (0.0, 0.0),
            ),
            (
                "Latency is more than 9999 ms.",
                "Latency is at least 10 seconds.",
                (0.0, 0.0),
            ),
            (
                "Latency is less than 10000 ms.",
                "Latency is at least 10 seconds.",
                (0.0, 1.0),
            ),
        ] {
            assert_eq!(
                score_rubric_quantitative_alignment(evidence, level),
                expected,
                "{evidence} / {level}"
            );
        }
    }

    #[test]
    fn score_quantities_do_not_transfer_between_properties_of_one_id() {
        for (evidence, level, expected) in [
            (
                "Order 101 shipping is $180.",
                "Order 101 total exceeds $150.",
                (0.0, 0.0),
            ),
            (
                "Account 101 balance is $120. Account 101 fee is $180.",
                "Account 101 balance exceeds $150.",
                (0.0, 1.0),
            ),
            (
                "Account 101 fee is $180. Account 101 balance is $120.",
                "Account 101 balance exceeds $150.",
                (0.0, 1.0),
            ),
            (
                "Order 101 total is $180.",
                "Order 101 total exceeds $150.",
                (1.0, 0.0),
            ),
            (
                "Order 101 is $180.",
                "Order 101 total exceeds $150.",
                (0.0, 0.0),
            ),
            (
                "O pedido 101 frete é R$ 180.",
                "O pedido 101 total é maior que R$ 150.",
                (0.0, 0.0),
            ),
        ] {
            assert_eq!(
                score_rubric_quantitative_alignment(evidence, level),
                expected,
                "{evidence} / {level}"
            );
        }
    }

    #[test]
    fn score_quantity_point_comparisons_preserve_strict_boundaries() {
        for (evidence, level, expected) in [
            (
                "The response time is 9999 ms.",
                "The response time is less than 10 seconds.",
                (1.0, 0.0),
            ),
            (
                "The response time is 99999 ms.",
                "The response time is at least 100 seconds.",
                (0.0, 1.0),
            ),
            (
                "The response time is 100000 ms.",
                "The response time is at least 100 seconds.",
                (1.0, 0.0),
            ),
            (
                "The response time is 100001 ms.",
                "The response time is greater than 100 seconds.",
                (1.0, 0.0),
            ),
            (
                "The response time is 100000 ms.",
                "The response time is greater than 100 seconds.",
                (0.0, 1.0),
            ),
        ] {
            assert_eq!(
                score_rubric_quantitative_alignment(evidence, level),
                expected,
                "{evidence} / {level}"
            );
        }
    }

    #[test]
    fn score_exact_conversion_rejects_rounding_and_overflow() {
        let mut q = extract_quantity_evidence("The distance is 1 millimeters.").remove(0);
        q.raw_value = DecimalValue::from_str_exact("0.000000000001").unwrap();
        assert!(score_exact_base(&q).is_none());
        q.raw_value = DecimalValue::from_str_exact("0.000000001").unwrap();
        assert_eq!(
            score_exact_base(&q),
            Some(DecimalValue::from_str_exact("0.000000000001").unwrap())
        );
        q.unit_id = UnitId::Kilometer;
        q.raw_value = DecimalValue::from_i128(i128::MAX);
        assert!(score_exact_base(&q).is_none());
        assert_eq!(
            score_rubric_quantitative_alignment("Latency measured at 1.500", "Latency above 2"),
            (0.0, 0.0)
        );
    }

    #[test]
    fn score_quantitative_alignment_respects_explicit_identity_and_period() {
        for (evidence, level, expected) in [
            (
                "Order 101 total is $180.",
                "Order 102 total exceeds $150.",
                (0.0, 0.0),
            ),
            (
                "Order 101 total is $180.",
                "Order 101 total exceeds $150.",
                (1.0, 0.0),
            ),
            (
                "Order 101 total is $120. Order 102 total is $180.",
                "Order 101 total exceeds $150.",
                (0.0, 1.0),
            ),
            (
                "Order 101 total is $120. Order 102 total is $180.",
                "Order 102 total exceeds $150.",
                (1.0, 0.0),
            ),
            (
                "Order total is $180.",
                "Order 102 total exceeds $150.",
                (0.0, 0.0),
            ),
            (
                "Order 101 total was $180 yesterday.",
                "Order 101 total currently exceeds $150.",
                (0.0, 0.0),
            ),
            (
                "Order 101 total was $180 last week.",
                "Order 101 total exceeded $150 yesterday.",
                (0.0, 0.0),
            ),
            (
                "Order 101 total was $180 yesterday.",
                "Order 101 total exceeded $150 yesterday.",
                (1.0, 0.0),
            ),
            (
                "Order 101 total was $180 yesterday and today.",
                "Order 101 total exceeds $150.",
                (0.0, 0.0),
            ),
            (
                "O pedido 101 totaliza R$ 180.",
                "O pedido 102 excede R$ 150.",
                (0.0, 0.0),
            ),
        ] {
            assert_eq!(
                score_rubric_quantitative_alignment(evidence, level),
                expected,
                "{evidence} / {level}"
            );
        }
    }

    #[test]
    fn exact_decimal_arithmetic_and_overflow_guards() {
        let a = DecimalValue::from_str_exact("12.50").unwrap();
        let b = DecimalValue::from_str_exact("0.25").unwrap();
        assert_eq!(a.checked_add(b).unwrap().to_f64(), 12.75);
        assert_eq!(a.checked_sub(b).unwrap().to_f64(), 12.25);
        assert!(DecimalValue::from_f64_rounded(f64::NAN, 2).is_err());
        assert!(DecimalValue::from_f64_rounded(f64::INFINITY, 2).is_err());
        let big = DecimalValue::from_i128(i128::MAX);
        assert!(big.checked_add(DecimalValue::from_i128(1)).is_err());
    }

    #[test]
    fn exact_cardinality_of_a_subset_does_not_refute_the_total() {
        let claim = "Two sealed packages appear for shipment AB-17";
        for subset in [
            "A single sealed package appears for shipment AB-17 in warehouse A.",
            "A single sealed package appears for shipment AB-17 on the upper shelf.",
            "A single sealed package appears for shipment AB-17 in the morning.",
            "A single sealed package appears from shipment AB-17.",
        ] {
            assert!(!explicit_count_mismatch(subset, claim), "{subset}");
            assert_ne!(
                evaluate_quantitative_entailment(subset, claim).verdict,
                QuantitativeVerdict::False,
                "{subset}"
            );
        }
        assert!(!explicit_count_mismatch(
            "Uma única caixa lacrada para pedido AB-17 no depósito central",
            "Duas caixas lacradas para pedido AB-17"
        ));
        assert!(explicit_count_mismatch(
            "A single sealed package appears under shipment AB-17.",
            claim
        ));
    }

    #[test]
    fn portuguese_zero_count_requires_same_passive_event_scope() {
        for (claim, denial) in [
            (
                "Dois sensores foram instalados no painel QZ-82",
                "Nenhum sensor foi instalado no painel QZ-82.",
            ),
            (
                "Duas placas foram removidas na oficina QZ-82",
                "Nenhuma placa foi removida na oficina QZ-82.",
            ),
        ] {
            assert!(explicit_count_mismatch(denial, claim), "{denial} / {claim}");
            assert_eq!(
                crate::noul_evidence::analyze(denial, claim).outcome().0,
                "negative"
            );
        }
        let claim = "Dois sensores foram instalados no painel QZ-82";
        for contextual in [
            "Nenhum sensor foi instalado no painel QZ-83.",
            "Nenhum sensor foi instalado no painel QZ-82 no lado esquerdo.",
            "Nenhum sensor foi instalado no painel QZ-82?",
            "Nenhum sensor foi instalado no painel QZ-82 ontem.",
            "Nenhum sensor foi removido no painel QZ-82.",
            "Nenhum sensor foi instalado no painel QZ-82 ou no QZ-83.",
            "Nenhum sensor foi instalado no painel QZ-82. Dois sensores foram instalados no painel QZ-82.",
        ] {
            assert!(!explicit_count_mismatch(contextual, claim), "{contextual}");
        }
    }

    #[test]
    fn exact_count_passive_agreement_preserves_scope_and_assertion() {
        let claim = "Two steel brackets were installed in cabinet TZ-81";
        let exact = "Exactly one steel bracket was installed in cabinet TZ-81.";
        assert!(explicit_count_mismatch(exact, claim));
        assert_eq!(
            crate::noul_evidence::analyze(exact, claim).outcome().0,
            "negative"
        );
        for contextual in [
            "One steel bracket was installed in cabinet TZ-81.",
            "Exactly one steel bracket was installed in cabinet TZ-82.",
            "Exactly one steel bracket was installed in cabinet TZ-81 on the upper shelf.",
            "Exactly one steel bracket was installed in cabinet TZ-81 yesterday.",
            "Exactly one steel bracket might be installed in cabinet TZ-81.",
            "Exactly one steel bracket was installed in cabinet TZ-81?",
            "The report asks: \"Exactly one steel bracket was installed in cabinet TZ-81.\"",
            "Exactly one steel bracket will be installed in cabinet TZ-81.",
        ] {
            assert!(!explicit_count_mismatch(contextual, claim), "{contextual}");
        }
        let conflict = format!("{exact} {claim}.");
        assert!(!explicit_count_mismatch(&conflict, claim));
        assert_eq!(
            crate::noul_evidence::analyze(&conflict, claim).outcome().0,
            "conflicting"
        );
    }

    #[test]
    fn exact_cardinality_requires_matching_counted_phrase_and_scope() {
        let claim = "Two sealed packages appear for shipment AB-17";
        let observed = "A single sealed package appears under shipment AB-17.";
        assert!(explicit_count_mismatch(observed, claim));
        assert_eq!(
            evaluate_quantitative_entailment(observed, claim).verdict,
            QuantitativeVerdict::False
        );
        for unrelated in [
            "A single sealed package appears under shipment AB-18.",
            "A single damaged package appears under shipment AB-17.",
            "One sealed package appears under shipment AB-17.",
            "A single sealed package appeared yesterday under shipment AB-17.",
            "A single sealed package might appear under shipment AB-17.",
            "A single sealed package appears under shipment AB-17. Two sealed packages appear for shipment AB-17.",
        ] {
            assert!(!explicit_count_mismatch(unrelated, claim), "{unrelated}");
        }
        assert!(explicit_count_mismatch(
            "Uma única caixa lacrada para pedido AB-17",
            "Duas caixas lacradas para pedido AB-17"
        ));
    }

    #[test]
    fn unit_conversions_and_strict_currency_and_pp_isolation() {
        let mins = DecimalValue::from_i128(90);
        let hrs = convert_quantity_decimal(mins, UnitId::Minute, UnitId::Hour).unwrap();
        assert!((hrs.to_f64() - 1.5).abs() < 1e-6);

        let kg = DecimalValue::from_i128(2);
        let g = convert_quantity_decimal(kg, UnitId::Kilogram, UnitId::Gram).unwrap();
        assert_eq!(g.mantissa, 2000);

        let c = DecimalValue::from_i128(8);
        let f = convert_quantity_decimal(c, UnitId::Celsius, UnitId::Fahrenheit).unwrap();
        assert!((f.to_f64() - 46.4).abs() < 1e-6);

        assert!(convert_quantity_decimal(
            DecimalValue::from_i128(100),
            UnitId::CurrencyMajor(CurrencyCode::Brl),
            UnitId::CurrencyMajor(CurrencyCode::Usd),
        )
        .is_err());

        let pp_out = evaluate_quantitative_entailment(
            "Churn rate moved from 10% to 12%.",
            "Did churn increase by 20 percentage points?",
        );
        assert_eq!(pp_out.verdict, QuantitativeVerdict::False);

        let rel_out = evaluate_quantitative_entailment(
            "Churn rate moved from 10% to 12%.",
            "Did churn increase by 20%?",
        );
        assert_eq!(rel_out.verdict, QuantitativeVerdict::True);
    }

    #[test]
    fn quantitative_observations_require_compatible_time_periods() {
        for (premise, hypothesis, expected) in [
            (
                "Yesterday account 101 balance was $180.",
                "Account 101 balance currently exceeds $150.",
                QuantitativeVerdict::Unknown,
            ),
            (
                "Yesterday account 101 balance was $180. Currently account 101 balance is $120.",
                "Account 101 balance exceeds $150.",
                QuantitativeVerdict::False,
            ),
            (
                "Currently account 101 balance is $120. Yesterday account 101 balance was $180.",
                "Account 101 balance exceeds $150.",
                QuantitativeVerdict::False,
            ),
            (
                "Currently account 101 balance is $120. Yesterday account 101 balance was $180.",
                "Yesterday account 101 balance exceeded $150.",
                QuantitativeVerdict::True,
            ),
            (
                "Last week account 101 balance was $180.",
                "Yesterday account 101 balance exceeded $150.",
                QuantitativeVerdict::Unknown,
            ),
            (
                "Ontem a conta 101 tinha saldo de R$ 180.",
                "Hoje a conta 101 tem saldo acima de R$ 150.",
                QuantitativeVerdict::Unknown,
            ),
            (
                "The order total is planned at $180.",
                "Order total exceeds $150.",
                QuantitativeVerdict::Unknown,
            ),
            (
                "Yesterday account 101 limit was $100. Currently account 101 balance is $180.",
                "Account 101 currently exceeds the limit.",
                QuantitativeVerdict::Unknown,
            ),
            (
                "Currently account 101 limit is $100. Currently account 101 balance is $180.",
                "Account 101 currently exceeds the limit.",
                QuantitativeVerdict::True,
            ),
        ] {
            let result = evaluate_quantitative_entailment(premise, hypothesis);
            assert_eq!(
                result.verdict, expected,
                "{premise} | {hypothesis}: {result:?}"
            );
        }
    }

    #[test]
    fn explicit_quantity_identifiers_do_not_leak_between_entities() {
        for (premise, hypothesis, expected) in [
            (
                "Order 101 total is $180.",
                "Order 102 total exceeds $150.",
                QuantitativeVerdict::Unknown,
            ),
            (
                "Order A17 total is $120. Order B29 total is $180.",
                "Order B29 total exceeds $150.",
                QuantitativeVerdict::True,
            ),
            (
                "Order B29 total is $180. Order A17 total is $120.",
                "Order B29 total exceeds $150.",
                QuantitativeVerdict::True,
            ),
            (
                "Order A17 total is $120. Order B29 total is $180.",
                "Order A17 total exceeds $150.",
                QuantitativeVerdict::False,
            ),
            (
                "O pedido 101 totaliza R$ 180.",
                "O pedido 102 excede R$ 150.",
                QuantitativeVerdict::Unknown,
            ),
            (
                "Account 101 balance is $120. Account 101 balance is $180.",
                "Account 101 balance exceeds $150.",
                QuantitativeVerdict::ConflictingEvidence,
            ),
            (
                "Account 101 limit is $100. Account 102 balance is $180.",
                "Account 102 exceeds the limit.",
                QuantitativeVerdict::Unknown,
            ),
            (
                "Account 101 limit is $100. Account 101 balance is $180.",
                "Account 101 exceeds the limit.",
                QuantitativeVerdict::True,
            ),
        ] {
            let result = evaluate_quantitative_entailment(premise, hypothesis);
            assert_eq!(
                result.verdict, expected,
                "{premise} | {hypothesis}: {result:?}"
            );
        }
        assert!(!has_genuine_quantity_conflict(
            "Order A17 total is $120. Order B29 total is $180."
        ));
        assert!(has_genuine_quantity_conflict(
            "Order A17 total is $120. Order A17 total is $180."
        ));
    }

    #[test]
    fn entity_scoping_locale_ambiguity_and_bound_compliance() {
        let ent = evaluate_quantitative_entailment(
            "Primary account balance is $500; secondary account balance is $2,000.",
            "Is the primary account balance above $1,000?",
        );
        assert_eq!(ent.verdict, QuantitativeVerdict::False);

        let usd_brl = evaluate_quantitative_entailment(
            "The invoice total is R$ 100,00.",
            "The invoice total is $100.",
        );
        assert_eq!(usd_brl.verdict, QuantitativeVerdict::False);

        let amb = evaluate_quantitative_entailment(
            "Measured latency threshold is 1.500",
            "Measured latency exceeds 200.",
        );
        assert_eq!(amb.verdict, QuantitativeVerdict::Unknown);

        let roam = evaluate_quantitative_entailment(
            "Monthly roaming cap is 10 GB; the subscriber already consumed 13.5 GB.",
            "is the subscriber within the 10 GB roaming limit?",
        );
        assert_eq!(roam.verdict, QuantitativeVerdict::False);

        let exc = evaluate_quantitative_entailment(
            "Maximum allowed excursion is 60 minutes; telemetry logged a 35-minute excursion.",
            "did the temperature excursion stay below the 60-minute cap?",
        );
        assert_eq!(exc.verdict, QuantitativeVerdict::True);

        let pt_single_sentence_bounds = [
            (
                "A tolerancia maxima fora da energia e de 120 minutos e a queda durou 75 minutos.",
                "a queda de energia respeitou a tolerancia de 120 minutos?",
                QuantitativeVerdict::True,
            ),
            (
                "O pacote inclui ate 15 gigabytes de roaming e o uso acumulado esta em 19 gigabytes.",
                "o consumo esta dentro da franquia de 15 gigabytes?",
                QuantitativeVerdict::False,
            ),
            (
                "A formatura exige minimo de 240 creditos e o estudante integralizou 252 creditos.",
                "o estudante atingiu o minimo de creditos?",
                QuantitativeVerdict::True,
            ),
            (
                "O recuo frontal obrigatorio e de no minimo 4 metros e a planta mede 4,5 metros.",
                "a planta atende ao recuo minimo?",
                QuantitativeVerdict::True,
            ),
        ];
        for (st, prop, exp) in pt_single_sentence_bounds {
            assert_eq!(
                evaluate_quantitative_entailment(st, prop).verdict,
                exp,
                "failed on {st} | {prop}"
            );
        }
    }
}

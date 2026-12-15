//! Bounded JSON DOM parser for archive migration and external manifest reads.

use curvebook_math::SafeClamp;

use crate::error::FormatError;

const MAX_MIGRATION_JSON_NODES: usize = 1_000_000;
const MIN_MIGRATION_JSON_BYTES: usize = 1_048_576;
const MAX_MIGRATION_JSON_BYTES: usize = 64 * 1024 * 1024;

pub(super) struct JsonDomBudget {
    remaining_nodes: usize,
    remaining_bytes: usize,
    pub(super) budget_exceeded: bool,
}

impl JsonDomBudget {
    pub(super) fn for_doc_len(doc_bytes_len: usize) -> Self {
        let max_bytes = doc_bytes_len.saturating_mul(6).clamp_or_lo(MIN_MIGRATION_JSON_BYTES, MAX_MIGRATION_JSON_BYTES);
        Self { remaining_nodes: MAX_MIGRATION_JSON_NODES, remaining_bytes: max_bytes, budget_exceeded: false }
    }

    pub(super) fn charge(&mut self, nodes: usize, bytes: usize) -> Result<(), String> {
        if nodes > self.remaining_nodes {
            self.budget_exceeded = true;
            return Err(format!("JSON DOM node count exceeds migration limit {MAX_MIGRATION_JSON_NODES}"));
        }
        if bytes > self.remaining_bytes {
            self.budget_exceeded = true;
            return Err(String::from("JSON DOM allocation exceeds migration memory budget"));
        }
        self.remaining_nodes -= nodes;
        self.remaining_bytes -= bytes;
        Ok(())
    }
}

pub(crate) enum BoundedJsonOutcome {
    Value(serde_json::Value),
    BudgetExceeded(FormatError),
    SyntaxOrType(FormatError),
}

pub(super) struct BoundedValueSeed<'a>(pub(super) &'a mut JsonDomBudget);

impl<'de> serde::de::DeserializeSeed<'de> for BoundedValueSeed<'_> {
    type Value = serde_json::Value;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_any(BoundedValueVisitor(self.0))
    }
}

pub(super) struct BoundedValueVisitor<'a>(pub(super) &'a mut JsonDomBudget);

impl<'de> serde::de::Visitor<'de> for BoundedValueVisitor<'_> {
    type Value = serde_json::Value;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("any valid bounded JSON value")
    }

    fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<Self::Value, E> {
        self.0.charge(1, std::mem::size_of::<serde_json::Value>()).map_err(serde::de::Error::custom)?;
        Ok(serde_json::Value::Bool(v))
    }

    fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
        self.0.charge(1, std::mem::size_of::<serde_json::Value>()).map_err(serde::de::Error::custom)?;
        Ok(serde_json::Value::from(v))
    }

    fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
        self.0.charge(1, std::mem::size_of::<serde_json::Value>()).map_err(serde::de::Error::custom)?;
        Ok(serde_json::Value::from(v))
    }

    fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Self::Value, E> {
        self.0.charge(1, std::mem::size_of::<serde_json::Value>()).map_err(serde::de::Error::custom)?;
        serde_json::Number::from_f64(v).map(serde_json::Value::Number).ok_or_else(|| serde::de::Error::custom("non-finite JSON number"))
    }

    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
        self.0.charge(1, std::mem::size_of::<serde_json::Value>().saturating_add(v.len())).map_err(serde::de::Error::custom)?;
        Ok(serde_json::Value::String(v.to_owned()))
    }

    fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Self::Value, E> {
        self.0.charge(1, std::mem::size_of::<serde_json::Value>().saturating_add(v.len())).map_err(serde::de::Error::custom)?;
        Ok(serde_json::Value::String(v))
    }

    fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
        self.0.charge(1, std::mem::size_of::<serde_json::Value>()).map_err(serde::de::Error::custom)?;
        Ok(serde_json::Value::Null)
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
        self.0.charge(1, std::mem::size_of::<serde_json::Value>()).map_err(serde::de::Error::custom)?;
        Ok(serde_json::Value::Null)
    }

    fn visit_some<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        serde::de::DeserializeSeed::deserialize(BoundedValueSeed(self.0), deserializer)
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        self.0.charge(1, std::mem::size_of::<serde_json::Value>()).map_err(serde::de::Error::custom)?;
        let mut vec = Vec::new();
        while let Some(elem) = seq.next_element_seed(BoundedValueSeed(self.0))? {
            vec.push(elem);
        }
        Ok(serde_json::Value::Array(vec))
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        self.0.charge(1, std::mem::size_of::<serde_json::Value>()).map_err(serde::de::Error::custom)?;
        let mut obj = serde_json::Map::new();
        while let Some(key) = map.next_key::<String>()? {
            self.0.charge(0, key.len().saturating_add(64)).map_err(serde::de::Error::custom)?;
            let val = map.next_value_seed(BoundedValueSeed(self.0))?;
            obj.insert(key, val);
        }
        Ok(serde_json::Value::Object(obj))
    }
}

pub(crate) fn parse_bounded_json_outcome(doc_bytes: &[u8]) -> BoundedJsonOutcome {
    let mut budget = JsonDomBudget::for_doc_len(doc_bytes.len());
    let mut de = serde_json::Deserializer::from_slice(doc_bytes);
    match serde::de::DeserializeSeed::deserialize(BoundedValueSeed(&mut budget), &mut de) {
        Ok(val) => match de.end() {
            Ok(()) => BoundedJsonOutcome::Value(val),
            Err(err) => BoundedJsonOutcome::SyntaxOrType(FormatError::from(err)),
        },
        Err(err) => {
            let formatted = FormatError::from(err);
            if budget.budget_exceeded { BoundedJsonOutcome::BudgetExceeded(formatted) } else { BoundedJsonOutcome::SyntaxOrType(formatted) }
        }
    }
}

//! Bounded JSON DOM parsing and streaming `ProjectDocument` deserialization
//! for large archives and legacy schema migrations.

use std::collections::{HashMap, HashSet};

use curvebook_doc::{
    AnalysisSpec, CURRENT_SCHEMA_VERSION, CellExclusionNote, ChecklistItem, DataSheet, DocError, FittedCurveOverlay, FloatingNote, GraphSheet,
    ImageMimeKind, InfoSheet, LayoutSheet, LegacyLinkRef, LinkedDataRegion, MAX_PROJECT_IMAGE_ASSET_BYTES, MAX_PROJECT_IMAGE_ASSETS,
    MAX_RESULT_TAB_CELLS, MAX_ROWS, MAX_SHEET_CELLS, MAX_SHEETS_PER_PROJECT, NamedCheckpoint, ObservationAccounting, PairwiseComparisonRecord,
    PlateCellOrigin, ProjectDocument, ProjectImageAsset, ResultBootstrapDistribution, ResultCellDetail, ResultProvenance, ResultScalarEntry,
    ResultSheet, ResultStatus, ResultTab, SheetId, SheetOrigin, SourceCellId, TableArchetype, ValidationMode, validate_project_cells,
    validate_title_with_mode,
};
use curvebook_math::SafeClamp;

use crate::error::FormatError;

use super::io::clamp_peek_schema_version;
use super::migration::{migrate_document_json, migrate_v8_streamed_data_sheets};
use super::validation::{MAX_CHECKPOINTS_PER_PROJECT, validate_post_parse_document};
use super::{ASSETS_DIR, AssetManifestEntry};

const MAX_MIGRATION_JSON_NODES: usize = 1_000_000;
const MIN_MIGRATION_JSON_BYTES: usize = 1_048_576;
const MAX_MIGRATION_JSON_BYTES: usize = 64 * 1024 * 1024;
/// Cumulative JSON sequence elements permitted across an entire streamed `ProjectDocument`.
///
/// Paired with the per-tab cell ceiling ([`MAX_RESULT_TAB_CELLS`], 4M cells per `ResultTab`),
/// 20M JSON sequence elements provides headroom for large multi-sheet workbooks up to the 256 MiB
/// entry limit while capping empty-array and nested-table amplification during streaming parses.
const MAX_PROJECT_STREAMED_SEQ_ELEMS: usize = 20_000_000;
/// Maximum keys allowed inside any single JSON object during bounded typed deserialization.
const MAX_SINGLE_MAP_KEYS: usize = 100_000;

#[derive(serde::Deserialize)]
pub(super) struct DocumentSchemaPeek {
    #[serde(default)]
    pub(super) schema_version: Option<u64>,
}

/// Fast bounded prefix scan for `"schema_version": <uint>` as the first key of a JSON object
/// (`CB-1195`). Returns `None` if not found within the leading 512 bytes so callers fall back to
/// full `DocumentSchemaPeek` parsing.
pub(super) fn peek_schema_version_prefix(bytes: &[u8]) -> Option<u32> {
    let slice = bytes.get(..bytes.len().min(512))?;
    let mut i = 0_usize;
    if slice.starts_with(&[0xEF, 0xBB, 0xBF]) {
        i = 3;
    }
    let skip_ws = |idx: &mut usize| {
        while let Some(&b) = slice.get(*idx) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                *idx += 1;
            } else {
                break;
            }
        }
    };
    skip_ws(&mut i);
    if slice.get(i).copied() != Some(b'{') {
        return None;
    }
    i += 1;
    skip_ws(&mut i);
    const KEY: &[u8] = b"\"schema_version\"";
    if !slice.get(i..)?.starts_with(KEY) {
        return None;
    }
    i += KEY.len();
    skip_ws(&mut i);
    if slice.get(i).copied() != Some(b':') {
        return None;
    }
    i += 1;
    skip_ws(&mut i);
    let num_start = i;
    while let Some(&b) = slice.get(i) {
        if b.is_ascii_digit() {
            i += 1;
        } else {
            break;
        }
    }
    if i == num_start {
        return None;
    }
    let digits = std::str::from_utf8(slice.get(num_start..i)?).ok()?;
    let next = slice.get(i).copied()?;
    if !matches!(next, b',' | b'}' | b' ' | b'\t' | b'\r' | b'\n') {
        return None;
    }
    let raw = digits.parse::<u64>().ok().unwrap_or(u64::MAX);
    Some(clamp_peek_schema_version(raw))
}

struct JsonDomBudget {
    remaining_nodes: usize,
    remaining_bytes: usize,
    budget_exceeded: bool,
}

impl JsonDomBudget {
    fn charge(&mut self, nodes: usize, bytes: usize) -> Result<(), String> {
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

struct BoundedValueSeed<'a>(&'a mut JsonDomBudget);

impl<'de> serde::de::DeserializeSeed<'de> for BoundedValueSeed<'_> {
    type Value = serde_json::Value;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_any(BoundedValueVisitor(self.0))
    }
}

struct BoundedValueVisitor<'a>(&'a mut JsonDomBudget);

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
    let max_bytes = doc_bytes.len().saturating_mul(6).clamp_or_lo(MIN_MIGRATION_JSON_BYTES, MAX_MIGRATION_JSON_BYTES);
    let mut budget = JsonDomBudget { remaining_nodes: MAX_MIGRATION_JSON_NODES, remaining_bytes: max_bytes, budget_exceeded: false };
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

#[derive(Default)]
pub(crate) struct StreamedResultHeavyParts {
    pub(crate) analyzable_data: Option<DataSheet>,
    pub(crate) has_tabs: bool,
    pub(crate) tabs: Vec<ResultTab>,
    pub(crate) has_fitted_curves: bool,
    pub(crate) fitted_curves: Vec<FittedCurveOverlay>,
    pub(crate) has_eliminated_outliers: bool,
    pub(crate) eliminated_outliers: Vec<SourceCellId>,
    pub(crate) has_bootstrap_distributions: bool,
    pub(crate) bootstrap_distributions: Vec<ResultBootstrapDistribution>,
}

pub(crate) struct StreamedHeavyParts {
    pub(crate) data_sheets: Vec<DataSheet>,
    pub(crate) result_heavy_parts: Vec<StreamedResultHeavyParts>,
}

pub(crate) struct StreamedProjectDocument {
    pub(crate) meta_doc: serde_json::Value,
    pub(crate) has_data_sheets_key: bool,
    pub(crate) heavy: StreamedHeavyParts,
    pub(crate) warnings: Vec<String>,
}

pub(crate) enum StreamedDocumentOutcome {
    Parsed(Box<StreamedProjectDocument>),
    NonObject,
    BudgetExceeded(FormatError),
    DataError(FormatError),
    SyntaxOrType(FormatError),
}

struct StreamedDocContext {
    dom_budget: JsonDomBudget,
    seq_budget_exceeded: bool,
    saw_data_sheets_key: bool,
    used_project_cells: usize,
    remaining_project_seq_elems: usize,
    validation_mode: ValidationMode,
    warnings: Vec<String>,
    legacy_waffle_count: usize,
}

impl StreamedDocContext {
    fn new(doc_bytes_len: usize, mode: ValidationMode) -> Self {
        let max_bytes = doc_bytes_len.saturating_mul(6).clamp_or_lo(MIN_MIGRATION_JSON_BYTES, MAX_MIGRATION_JSON_BYTES);
        Self {
            dom_budget: JsonDomBudget { remaining_nodes: MAX_MIGRATION_JSON_NODES, remaining_bytes: max_bytes, budget_exceeded: false },
            seq_budget_exceeded: false,
            saw_data_sheets_key: false,
            used_project_cells: 0,
            remaining_project_seq_elems: MAX_PROJECT_STREAMED_SEQ_ELEMS,
            validation_mode: mode,
            warnings: Vec::new(),
            legacy_waffle_count: 0,
        }
    }

    fn run_with_seq_budget<R>(
        &mut self,
        max_single_seq: usize,
        max_total_elems: usize,
        watch_waffle_layout: bool,
        f: impl FnOnce(&mut SeqBudget, ValidationMode, &mut Vec<String>) -> R,
    ) -> R {
        let initial_total = max_total_elems.min(self.remaining_project_seq_elems);
        let mut seq_budget = SeqBudget::new(max_single_seq, initial_total);
        seq_budget.watch_waffle_layout = watch_waffle_layout;
        let res = f(&mut seq_budget, self.validation_mode, &mut self.warnings);
        let consumed = initial_total.saturating_sub(seq_budget.remaining_total);
        self.remaining_project_seq_elems = self.remaining_project_seq_elems.saturating_sub(consumed);
        self.legacy_waffle_count = self.legacy_waffle_count.saturating_add(seq_budget.waffle_layout_count);
        if seq_budget.exceeded {
            self.seq_budget_exceeded = true;
        }
        res
    }
}

struct SeqBudget {
    max_single_seq: usize,
    remaining_total: usize,
    max_map_keys: usize,
    exceeded: bool,
    watch_waffle_layout: bool,
    waffle_layout_count: usize,
}

impl SeqBudget {
    fn new(max_single_seq: usize, remaining_total: usize) -> Self {
        Self {
            max_single_seq,
            remaining_total,
            max_map_keys: MAX_SINGLE_MAP_KEYS,
            exceeded: false,
            watch_waffle_layout: false,
            waffle_layout_count: 0,
        }
    }

    fn charge_item<E: serde::de::Error>(&mut self, seq_count: usize) -> Result<(), E> {
        if seq_count > self.max_single_seq {
            self.exceeded = true;
            return Err(serde::de::Error::custom(format!("JSON array length exceeds limit {}", self.max_single_seq)));
        }
        if self.remaining_total == 0 {
            self.exceeded = true;
            return Err(serde::de::Error::custom("JSON table element count exceeds sheet migration limit"));
        }
        self.remaining_total -= 1;
        Ok(())
    }

    fn charge_map_key<E: serde::de::Error>(&mut self, map_count: usize) -> Result<(), E> {
        if map_count > self.max_map_keys {
            self.exceeded = true;
            return Err(serde::de::Error::custom(format!("JSON object key count exceeds limit {}", self.max_map_keys)));
        }
        Ok(())
    }
}

struct BoundedSeqDeserializer<'a, D> {
    inner: D,
    budget: &'a mut SeqBudget,
}

struct BoundedSeqVisitor<'a, V> {
    inner: V,
    budget: &'a mut SeqBudget,
}

struct BoundedSeqAccess<'a, A> {
    inner: A,
    budget: &'a mut SeqBudget,
    count: usize,
}

struct BoundedMapAccess<'a, A> {
    inner: A,
    budget: &'a mut SeqBudget,
    count: usize,
}

struct BoundedSeed<'a, S> {
    inner: S,
    budget: &'a mut SeqBudget,
}

impl<'de, S> serde::de::DeserializeSeed<'de> for BoundedSeed<'_, S>
where
    S: serde::de::DeserializeSeed<'de>,
{
    type Value = S::Value;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        self.inner.deserialize(BoundedSeqDeserializer { inner: deserializer, budget: self.budget })
    }
}

impl<'de, A> serde::de::SeqAccess<'de> for BoundedSeqAccess<'_, A>
where
    A: serde::de::SeqAccess<'de>,
{
    type Error = A::Error;

    fn next_element_seed<T>(&mut self, seed: T) -> Result<Option<T::Value>, Self::Error>
    where
        T: serde::de::DeserializeSeed<'de>,
    {
        let next = self.inner.next_element_seed(BoundedSeed { inner: seed, budget: self.budget })?;
        if next.is_some() {
            self.count = self.count.saturating_add(1);
            self.budget.charge_item(self.count)?;
        }
        Ok(next)
    }

    fn size_hint(&self) -> Option<usize> {
        self.inner.size_hint().map(|hint| hint.min(self.budget.max_single_seq.saturating_sub(self.count)).min(self.budget.remaining_total))
    }
}

impl<'de, A> serde::de::MapAccess<'de> for BoundedMapAccess<'_, A>
where
    A: serde::de::MapAccess<'de>,
{
    type Error = A::Error;

    fn next_key_seed<K>(&mut self, seed: K) -> Result<Option<K::Value>, Self::Error>
    where
        K: serde::de::DeserializeSeed<'de>,
    {
        let next = self.inner.next_key_seed(BoundedSeed { inner: seed, budget: self.budget })?;
        if next.is_some() {
            self.count = self.count.saturating_add(1);
            self.budget.charge_map_key(self.count)?;
        }
        Ok(next)
    }

    fn next_value_seed<V>(&mut self, seed: V) -> Result<V::Value, Self::Error>
    where
        V: serde::de::DeserializeSeed<'de>,
    {
        self.inner.next_value_seed(BoundedSeed { inner: seed, budget: self.budget })
    }

    fn next_entry_seed<K, V>(&mut self, kseed: K, vseed: V) -> Result<Option<(K::Value, V::Value)>, Self::Error>
    where
        K: serde::de::DeserializeSeed<'de>,
        V: serde::de::DeserializeSeed<'de>,
    {
        match self.next_key_seed(kseed)? {
            Some(key) => Ok(Some((key, self.next_value_seed(vseed)?))),
            None => Ok(None),
        }
    }

    fn size_hint(&self) -> Option<usize> {
        self.inner.size_hint().map(|hint| hint.min(self.budget.max_map_keys.saturating_sub(self.count)))
    }
}

macro_rules! forward_visit_val {
    ($($method:ident($ty:ty)),* $(,)?) => {
        $(
            fn $method<E: serde::de::Error>(self, v: $ty) -> Result<Self::Value, E> {
                self.inner.$method(v)
            }
        )*
    };
}

macro_rules! forward_deser_direct {
    ($($method:ident),* $(,)?) => {
        $(
            fn $method<V: serde::de::Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
                self.inner.$method(visitor)
            }
        )*
    };
}

macro_rules! forward_deser_wrapped {
    ($($method:ident),* $(,)?) => {
        $(
            fn $method<V: serde::de::Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
                self.inner.$method(BoundedSeqVisitor { inner: visitor, budget: self.budget })
            }
        )*
    };
}

impl<'de, 'a, V> serde::de::Visitor<'de> for BoundedSeqVisitor<'a, V>
where
    V: serde::de::Visitor<'de>,
{
    type Value = V::Value;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.inner.expecting(formatter)
    }

    forward_visit_val!(
        visit_bool(bool),
        visit_i64(i64),
        visit_i128(i128),
        visit_u64(u64),
        visit_u128(u128),
        visit_f64(f64),
        visit_str(&str),
        visit_borrowed_str(&'de str),
        visit_string(String),
        visit_bytes(&[u8]),
        visit_borrowed_bytes(&'de [u8]),
        visit_byte_buf(Vec<u8>),
    );

    fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
        self.inner.visit_none()
    }

    fn visit_some<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        self.inner.visit_some(BoundedSeqDeserializer { inner: deserializer, budget: self.budget })
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
        self.inner.visit_unit()
    }

    fn visit_newtype_struct<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        self.inner.visit_newtype_struct(BoundedSeqDeserializer { inner: deserializer, budget: self.budget })
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
        self.inner.visit_seq(BoundedSeqAccess { inner: seq, budget: self.budget, count: 0 })
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        self.inner.visit_map(BoundedMapAccess { inner: map, budget: self.budget, count: 0 })
    }
}

struct BoundedEnumAccessRef<'a, E> {
    inner: E,
    budget: &'a mut SeqBudget,
    inspect_waffle_layout: bool,
}

struct BoundedVariantAccessRef<'a, V> {
    inner: V,
    budget: &'a mut SeqBudget,
}

struct WaffleVariantSeed<'a, S> {
    inner: S,
    waffle_layout_count: &'a mut usize,
}

struct WaffleSpyDeserializer<'a, D> {
    inner: D,
    waffle_layout_count: &'a mut usize,
}

struct WaffleSpyVisitor<'a, V> {
    inner: V,
    waffle_layout_count: &'a mut usize,
}

macro_rules! waffle_visit {
    ($($method:ident($ty:ty, $needle:expr)),* $(,)?) => {
        $(
            fn $method<E: serde::de::Error>(self, v: $ty) -> Result<Self::Value, E> {
                if v == $needle {
                    *self.waffle_layout_count += 1;
                }
                self.inner.$method(v)
            }
        )*
    };
}

macro_rules! waffle_deser {
    ($($method:ident),* $(,)?) => {
        $(
            fn $method<V: serde::de::Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
                self.inner.$method(WaffleSpyVisitor { inner: visitor, waffle_layout_count: self.waffle_layout_count })
            }
        )*
    };
}

impl<'de, V> serde::de::Visitor<'de> for WaffleSpyVisitor<'_, V>
where
    V: serde::de::Visitor<'de>,
{
    type Value = V::Value;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.inner.expecting(formatter)
    }

    waffle_visit!(
        visit_str(&str, "Waffle10x10"),
        visit_borrowed_str(&'de str, "Waffle10x10"),
        visit_string(String, "Waffle10x10"),
        visit_bytes(&[u8], b"Waffle10x10"),
        visit_borrowed_bytes(&'de [u8], b"Waffle10x10"),
        visit_byte_buf(Vec<u8>, b"Waffle10x10"),
    );

    fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
        self.inner.visit_u64(v)
    }
}

impl<'de, D> serde::Deserializer<'de> for WaffleSpyDeserializer<'_, D>
where
    D: serde::Deserializer<'de>,
{
    type Error = D::Error;

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char
        unit unit_struct newtype_struct seq tuple tuple_struct map struct enum ignored_any option
    }

    waffle_deser!(deserialize_any, deserialize_str, deserialize_string, deserialize_bytes, deserialize_byte_buf, deserialize_identifier);
}

impl<'de, S> serde::de::DeserializeSeed<'de> for WaffleVariantSeed<'_, S>
where
    S: serde::de::DeserializeSeed<'de>,
{
    type Value = S::Value;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        self.inner.deserialize(WaffleSpyDeserializer { inner: deserializer, waffle_layout_count: self.waffle_layout_count })
    }
}

impl<'de, 'a, E> serde::de::EnumAccess<'de> for BoundedEnumAccessRef<'a, E>
where
    E: serde::de::EnumAccess<'de>,
{
    type Error = E::Error;
    type Variant = BoundedVariantAccessRef<'a, E::Variant>;

    fn variant_seed<V>(self, seed: V) -> Result<(V::Value, Self::Variant), Self::Error>
    where
        V: serde::de::DeserializeSeed<'de>,
    {
        let (val, var) = if self.inspect_waffle_layout {
            self.inner.variant_seed(WaffleVariantSeed { inner: seed, waffle_layout_count: &mut self.budget.waffle_layout_count })?
        } else {
            self.inner.variant_seed(seed)?
        };
        Ok((val, BoundedVariantAccessRef { inner: var, budget: self.budget }))
    }
}

impl<'de, 'a, V> serde::de::VariantAccess<'de> for BoundedVariantAccessRef<'a, V>
where
    V: serde::de::VariantAccess<'de>,
{
    type Error = V::Error;

    fn unit_variant(self) -> Result<(), Self::Error> {
        self.inner.unit_variant()
    }

    fn newtype_variant_seed<T>(self, seed: T) -> Result<T::Value, Self::Error>
    where
        T: serde::de::DeserializeSeed<'de>,
    {
        self.inner.newtype_variant_seed(BoundedSeed { inner: seed, budget: self.budget })
    }

    fn tuple_variant<W>(self, len: usize, visitor: W) -> Result<W::Value, Self::Error>
    where
        W: serde::de::Visitor<'de>,
    {
        self.inner.tuple_variant(len, BoundedSeqVisitor { inner: visitor, budget: self.budget })
    }

    fn struct_variant<W>(self, fields: &'static [&'static str], visitor: W) -> Result<W::Value, Self::Error>
    where
        W: serde::de::Visitor<'de>,
    {
        self.inner.struct_variant(fields, BoundedSeqVisitor { inner: visitor, budget: self.budget })
    }
}

impl<'de, 'a, D> serde::Deserializer<'de> for BoundedSeqDeserializer<'a, D>
where
    D: serde::Deserializer<'de>,
{
    type Error = D::Error;

    forward_deser_direct!(
        deserialize_bool,
        deserialize_i8,
        deserialize_i16,
        deserialize_i32,
        deserialize_i64,
        deserialize_u8,
        deserialize_u16,
        deserialize_u32,
        deserialize_u64,
        deserialize_f32,
        deserialize_f64,
        deserialize_char,
        deserialize_str,
        deserialize_string,
        deserialize_bytes,
        deserialize_byte_buf,
        deserialize_unit,
        deserialize_identifier,
    );

    forward_deser_wrapped!(deserialize_any, deserialize_option, deserialize_seq, deserialize_map, deserialize_ignored_any);

    fn deserialize_unit_struct<V: serde::de::Visitor<'de>>(self, name: &'static str, visitor: V) -> Result<V::Value, Self::Error> {
        self.inner.deserialize_unit_struct(name, visitor)
    }

    fn deserialize_newtype_struct<V: serde::de::Visitor<'de>>(self, name: &'static str, visitor: V) -> Result<V::Value, Self::Error> {
        self.inner.deserialize_newtype_struct(name, BoundedSeqVisitor { inner: visitor, budget: self.budget })
    }

    fn deserialize_tuple<V: serde::de::Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Self::Error> {
        self.inner.deserialize_tuple(len, BoundedSeqVisitor { inner: visitor, budget: self.budget })
    }

    fn deserialize_tuple_struct<V: serde::de::Visitor<'de>>(self, name: &'static str, len: usize, visitor: V) -> Result<V::Value, Self::Error> {
        self.inner.deserialize_tuple_struct(name, len, BoundedSeqVisitor { inner: visitor, budget: self.budget })
    }

    fn deserialize_struct<V: serde::de::Visitor<'de>>(
        self,
        name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.inner.deserialize_struct(name, fields, BoundedSeqVisitor { inner: visitor, budget: self.budget })
    }

    fn deserialize_enum<V: serde::de::Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        struct EnumWrapperVisitor<'a, V> {
            inner: V,
            budget: &'a mut SeqBudget,
            inspect_waffle_layout: bool,
        }
        impl<'de, 'a, V> serde::de::Visitor<'de> for EnumWrapperVisitor<'a, V>
        where
            V: serde::de::Visitor<'de>,
        {
            type Value = V::Value;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.inner.expecting(formatter)
            }

            fn visit_enum<A: serde::de::EnumAccess<'de>>(self, data: A) -> Result<Self::Value, A::Error> {
                self.inner.visit_enum(BoundedEnumAccessRef { inner: data, budget: self.budget, inspect_waffle_layout: self.inspect_waffle_layout })
            }
        }
        let inspect_waffle_layout = self.budget.watch_waffle_layout && name == "PartsOfWholeLayout";
        self.inner.deserialize_enum(name, variants, EnumWrapperVisitor { inner: visitor, budget: self.budget, inspect_waffle_layout })
    }
}

struct BoundedTypedSeed<'a, T> {
    ctx: &'a mut StreamedDocContext,
    max_single_seq: usize,
    max_total_elems: usize,
    _marker: std::marker::PhantomData<T>,
}

impl<'a, T> BoundedTypedSeed<'a, T> {
    fn new(ctx: &'a mut StreamedDocContext, max_single_seq: usize, max_total_elems: usize) -> Self {
        Self { ctx, max_single_seq, max_total_elems, _marker: std::marker::PhantomData }
    }
}

impl<'de, T> serde::de::DeserializeSeed<'de> for BoundedTypedSeed<'_, T>
where
    T: serde::Deserialize<'de>,
{
    type Value = T;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        self.ctx.run_with_seq_budget(self.max_single_seq, self.max_total_elems, false, |budget, _, _| {
            T::deserialize(BoundedSeqDeserializer { inner: deserializer, budget })
        })
    }
}

struct LegacyDataSheetSeed<'a>(&'a mut StreamedDocContext);

impl<'de> serde::de::DeserializeSeed<'de> for LegacyDataSheetSeed<'_> {
    type Value = DataSheet;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct DataSheetVisitor<'a>(&'a mut StreamedDocContext);

        impl<'de> serde::de::Visitor<'de> for DataSheetVisitor<'_> {
            type Value = DataSheet;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a DataSheet JSON object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut id: Option<SheetId> = None;
                let mut title: Option<String> = None;
                let mut archetype: Option<TableArchetype> = None;
                let mut frozen: Option<bool> = None;
                let mut info_sheet_id: Option<Option<SheetId>> = None;
                let mut linked_regions: Option<Vec<LinkedDataRegion>> = None;
                let mut floating_notes: Option<Vec<FloatingNote>> = None;
                let mut color_tag: Option<Option<curvebook_palette::Rgba8>> = None;
                let mut exclusion_notes: Option<Vec<CellExclusionNote>> = None;
                let mut plate_well_origins: Option<Vec<PlateCellOrigin>> = None;
                let mut origin: Option<Option<curvebook_doc::SheetOrigin>> = None;

                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "id" => id = Some(map.next_value()?),
                        "title" => title = Some(map.next_value()?),
                        "archetype" => {
                            let max_total = MAX_SHEET_CELLS.saturating_mul(4).saturating_add(MAX_ROWS.saturating_mul(4));
                            archetype = Some(map.next_value_seed(BoundedTypedSeed::<TableArchetype>::new(self.0, MAX_ROWS, max_total))?);
                        }
                        "frozen" => frozen = Some(map.next_value()?),
                        "info_sheet_id" => info_sheet_id = Some(map.next_value()?),
                        "linked_regions" => {
                            linked_regions = Some(map.next_value_seed(BoundedTypedSeed::<Vec<LinkedDataRegion>>::new(self.0, 10_000, 100_000))?);
                        }
                        "floating_notes" => {
                            floating_notes = Some(map.next_value_seed(BoundedTypedSeed::<Vec<FloatingNote>>::new(self.0, 10_000, 100_000))?);
                        }
                        "color_tag" => color_tag = Some(map.next_value()?),
                        "exclusion_notes" => {
                            let max_total = MAX_SHEET_CELLS.saturating_mul(2);
                            exclusion_notes =
                                Some(map.next_value_seed(BoundedTypedSeed::<Vec<CellExclusionNote>>::new(self.0, MAX_SHEET_CELLS, max_total))?);
                        }
                        "plate_well_origins" => {
                            let max_total = MAX_SHEET_CELLS.saturating_mul(2);
                            plate_well_origins =
                                Some(map.next_value_seed(BoundedTypedSeed::<Vec<PlateCellOrigin>>::new(self.0, MAX_SHEET_CELLS, max_total))?);
                        }
                        "origin" => origin = Some(map.next_value()?),
                        _ => {
                            self.0.dom_budget.charge(0, key.len().saturating_add(64)).map_err(serde::de::Error::custom)?;
                            let _ = map.next_value_seed(BoundedValueSeed(&mut self.0.dom_budget))?;
                        }
                    }
                }

                let mut sheet = DataSheet {
                    id: id.ok_or_else(|| serde::de::Error::missing_field("id"))?,
                    title: title.ok_or_else(|| serde::de::Error::missing_field("title"))?,
                    archetype: archetype.ok_or_else(|| serde::de::Error::missing_field("archetype"))?,
                    frozen: frozen.unwrap_or(false),
                    info_sheet_id: info_sheet_id.unwrap_or(None),
                    linked_regions: linked_regions.unwrap_or_default(),
                    floating_notes: floating_notes.unwrap_or_default(),
                    color_tag: color_tag.unwrap_or(None),
                    exclusion_notes: exclusion_notes.unwrap_or_default(),
                    plate_well_origins: plate_well_origins.unwrap_or_default(),
                    origin: origin.unwrap_or(None),
                };
                sheet.validate_with_mode(self.0.validation_mode, &mut self.0.warnings).map_err(serde::de::Error::custom)?;
                sheet.validate_finite_metadata_with_mode(self.0.validation_mode, &mut self.0.warnings).map_err(serde::de::Error::custom)?;
                self.0.used_project_cells =
                    validate_project_cells(self.0.used_project_cells, sheet.archetype.allocated_cell_slots()).map_err(serde::de::Error::custom)?;
                Ok(sheet)
            }
        }

        deserializer.deserialize_map(DataSheetVisitor(self.0))
    }
}

struct OptionLegacyDataSheetSeed<'a>(&'a mut StreamedDocContext);

impl<'de> serde::de::DeserializeSeed<'de> for OptionLegacyDataSheetSeed<'_> {
    type Value = Option<DataSheet>;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct OptVisitor<'a>(&'a mut StreamedDocContext);
        impl<'de> serde::de::Visitor<'de> for OptVisitor<'_> {
            type Value = Option<DataSheet>;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("null or a DataSheet JSON object")
            }

            fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(None)
            }

            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(None)
            }

            fn visit_some<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
                serde::de::DeserializeSeed::deserialize(LegacyDataSheetSeed(self.0), deserializer).map(Some)
            }
        }
        deserializer.deserialize_option(OptVisitor(self.0))
    }
}

#[derive(Clone, Copy)]
enum SeqOverflowPolicy {
    TooManySheets,
    BudgetExceeded(&'static str),
}

trait SeqItemReader<T> {
    fn read_next<'de, A: serde::de::SeqAccess<'de>>(&self, ctx: &mut StreamedDocContext, seq: &mut A) -> Result<Option<T>, A::Error>;
}

struct BoundedSeqSeed<'a, T, R> {
    ctx: &'a mut StreamedDocContext,
    max_items: usize,
    overflow: SeqOverflowPolicy,
    reader: R,
    _marker: std::marker::PhantomData<T>,
}

impl<'a, T, R> BoundedSeqSeed<'a, T, R> {
    fn new(ctx: &'a mut StreamedDocContext, max_items: usize, overflow: SeqOverflowPolicy, reader: R) -> Self {
        Self { ctx, max_items, overflow, reader, _marker: std::marker::PhantomData }
    }
}

impl<'de, T, R> serde::de::DeserializeSeed<'de> for BoundedSeqSeed<'_, T, R>
where
    R: SeqItemReader<T>,
{
    type Value = Vec<T>;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct SeqVisitor<'a, T, R> {
            ctx: &'a mut StreamedDocContext,
            max_items: usize,
            overflow: SeqOverflowPolicy,
            reader: R,
            _marker: std::marker::PhantomData<T>,
        }

        impl<'de, T, R> serde::de::Visitor<'de> for SeqVisitor<'_, T, R>
        where
            R: SeqItemReader<T>,
        {
            type Value = Vec<T>;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a bounded JSON array")
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut items = Vec::new();
                loop {
                    if items.len() >= self.max_items {
                        if seq.next_element::<serde::de::IgnoredAny>()?.is_some() {
                            return Err(match self.overflow {
                                SeqOverflowPolicy::TooManySheets => {
                                    serde::de::Error::custom(DocError::TooManySheets { count: self.max_items + 1, max: self.max_items })
                                }
                                SeqOverflowPolicy::BudgetExceeded(label) => {
                                    self.ctx.seq_budget_exceeded = true;
                                    serde::de::Error::custom(format!("JSON array length exceeds limit {} ({label})", self.max_items))
                                }
                            });
                        }
                        break;
                    }
                    let Some(item) = self.reader.read_next(self.ctx, &mut seq)? else {
                        break;
                    };
                    items.push(item);
                }
                Ok(items)
            }
        }

        deserializer.deserialize_seq(SeqVisitor {
            ctx: self.ctx,
            max_items: self.max_items,
            overflow: self.overflow,
            reader: self.reader,
            _marker: std::marker::PhantomData,
        })
    }
}

struct DataSheetItemReader;
impl SeqItemReader<DataSheet> for DataSheetItemReader {
    fn read_next<'de, A: serde::de::SeqAccess<'de>>(&self, ctx: &mut StreamedDocContext, seq: &mut A) -> Result<Option<DataSheet>, A::Error> {
        seq.next_element_seed(LegacyDataSheetSeed(ctx))
    }
}

struct ResultTabItemReader;
impl SeqItemReader<ResultTab> for ResultTabItemReader {
    fn read_next<'de, A: serde::de::SeqAccess<'de>>(&self, ctx: &mut StreamedDocContext, seq: &mut A) -> Result<Option<ResultTab>, A::Error> {
        let per_tab_seq_cap = MAX_RESULT_TAB_CELLS.saturating_add(MAX_ROWS).saturating_add(65_536);
        let Some(tab) = seq.next_element_seed(BoundedTypedSeed::<ResultTab>::new(ctx, MAX_ROWS, per_tab_seq_cap))? else {
            return Ok(None);
        };
        let tab_cells: usize = tab.rows.iter().try_fold(0usize, |acc, row| acc.checked_add(row.len())).unwrap_or(usize::MAX);
        if tab_cells > MAX_RESULT_TAB_CELLS {
            return Err(serde::de::Error::custom(DocError::TooManyCells { count: tab_cells, max: MAX_RESULT_TAB_CELLS }));
        }
        Ok(Some(tab))
    }
}

struct TypedItemReader {
    max_single_seq: usize,
    max_total_elems: usize,
}
impl<T: serde::de::DeserializeOwned> SeqItemReader<T> for TypedItemReader {
    fn read_next<'de, A: serde::de::SeqAccess<'de>>(&self, ctx: &mut StreamedDocContext, seq: &mut A) -> Result<Option<T>, A::Error> {
        seq.next_element_seed(BoundedTypedSeed::<T>::new(ctx, self.max_single_seq, self.max_total_elems))
    }
}

struct CurrentResultSheetItemReader;
impl SeqItemReader<ResultSheet> for CurrentResultSheetItemReader {
    fn read_next<'de, A: serde::de::SeqAccess<'de>>(&self, ctx: &mut StreamedDocContext, seq: &mut A) -> Result<Option<ResultSheet>, A::Error> {
        seq.next_element_seed(CurrentResultSheetSeed(ctx))
    }
}

struct ModeSheetItemReader {
    watch_waffle_layout: bool,
}
impl<T: ModeDeserializable> SeqItemReader<T> for ModeSheetItemReader {
    fn read_next<'de, A: serde::de::SeqAccess<'de>>(&self, ctx: &mut StreamedDocContext, seq: &mut A) -> Result<Option<T>, A::Error> {
        seq.next_element_seed(ModeSheetItemSeed::<T> {
            ctx,
            max_single_seq: 100_000,
            max_total_elems: 200_000,
            watch_waffle_layout: self.watch_waffle_layout,
            _marker: std::marker::PhantomData,
        })
    }
}

fn data_sheets_seq_seed(ctx: &mut StreamedDocContext) -> BoundedSeqSeed<'_, DataSheet, DataSheetItemReader> {
    BoundedSeqSeed::new(ctx, MAX_SHEETS_PER_PROJECT, SeqOverflowPolicy::TooManySheets, DataSheetItemReader)
}

fn result_tabs_seq_seed(ctx: &mut StreamedDocContext, max_tabs: usize) -> BoundedSeqSeed<'_, ResultTab, ResultTabItemReader> {
    BoundedSeqSeed::new(ctx, max_tabs, SeqOverflowPolicy::BudgetExceeded("tabs"), ResultTabItemReader)
}

fn bounded_typed_vec_seed<'a, T: serde::de::DeserializeOwned>(
    ctx: &'a mut StreamedDocContext,
    max_items: usize,
    item_max_single_seq: usize,
    item_max_total_elems: usize,
    limit_label: &'static str,
) -> BoundedSeqSeed<'a, T, TypedItemReader> {
    BoundedSeqSeed::new(
        ctx,
        max_items,
        SeqOverflowPolicy::BudgetExceeded(limit_label),
        TypedItemReader { max_single_seq: item_max_single_seq, max_total_elems: item_max_total_elems },
    )
}

fn normalized_sheet_vec_seed<'a, T: ModeDeserializable>(
    ctx: &'a mut StreamedDocContext,
    limit_label: &'static str,
    watch_waffle_layout: bool,
) -> BoundedSeqSeed<'a, T, ModeSheetItemReader> {
    BoundedSeqSeed::new(ctx, MAX_SHEETS_PER_PROJECT, SeqOverflowPolicy::BudgetExceeded(limit_label), ModeSheetItemReader { watch_waffle_layout })
}

macro_rules! forward_bounded_non_map {
    ($wrap:expr) => {
        fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<Self::Value, E> {
            Ok($wrap(BoundedValueVisitor(&mut self.0.dom_budget).visit_bool(v)?))
        }

        fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
            Ok($wrap(BoundedValueVisitor(&mut self.0.dom_budget).visit_i64(v)?))
        }

        fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
            Ok($wrap(BoundedValueVisitor(&mut self.0.dom_budget).visit_u64(v)?))
        }

        fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Self::Value, E> {
            Ok($wrap(BoundedValueVisitor(&mut self.0.dom_budget).visit_f64(v)?))
        }

        fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
            Ok($wrap(BoundedValueVisitor(&mut self.0.dom_budget).visit_str(v)?))
        }

        fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Self::Value, E> {
            Ok($wrap(BoundedValueVisitor(&mut self.0.dom_budget).visit_string(v)?))
        }

        fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok($wrap(BoundedValueVisitor(&mut self.0.dom_budget).visit_none()?))
        }

        fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok($wrap(BoundedValueVisitor(&mut self.0.dom_budget).visit_unit()?))
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
            Ok($wrap(BoundedValueVisitor(&mut self.0.dom_budget).visit_seq(seq)?))
        }
    };
}

struct ResultSheetMigrationSeed<'a>(&'a mut StreamedDocContext);

impl<'de> serde::de::DeserializeSeed<'de> for ResultSheetMigrationSeed<'_> {
    type Value = (serde_json::Value, StreamedResultHeavyParts);

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct ResultVisitor<'a>(&'a mut StreamedDocContext);

        impl<'de> serde::de::Visitor<'de> for ResultVisitor<'_> {
            type Value = (serde_json::Value, StreamedResultHeavyParts);

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a ResultSheet JSON object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                self.0.dom_budget.charge(1, std::mem::size_of::<serde_json::Value>()).map_err(serde::de::Error::custom)?;
                let mut meta_obj = serde_json::Map::new();
                let mut heavy = StreamedResultHeavyParts::default();
                let max_tab_total = MAX_SHEET_CELLS.saturating_mul(4).saturating_add(MAX_ROWS.saturating_mul(4));

                while let Some(key) = map.next_key::<String>()? {
                    self.0.dom_budget.charge(0, key.len().saturating_add(64)).map_err(serde::de::Error::custom)?;
                    match key.as_str() {
                        "analyzable_data" => {
                            heavy.analyzable_data = map.next_value_seed(OptionLegacyDataSheetSeed(self.0))?;
                            meta_obj.insert(key, serde_json::Value::Null);
                        }
                        "tabs" => {
                            heavy.tabs = map.next_value_seed(result_tabs_seq_seed(self.0, MAX_SHEET_CELLS))?;
                            heavy.has_tabs = true;
                            meta_obj.insert(key, serde_json::Value::Array(Vec::new()));
                        }
                        "fitted_curves" => {
                            heavy.fitted_curves =
                                map.next_value_seed(BoundedTypedSeed::<Vec<FittedCurveOverlay>>::new(self.0, MAX_SHEET_CELLS, max_tab_total))?;
                            heavy.has_fitted_curves = true;
                            meta_obj.insert(key, serde_json::Value::Array(Vec::new()));
                        }
                        "eliminated_outliers" => {
                            heavy.eliminated_outliers =
                                map.next_value_seed(BoundedTypedSeed::<Vec<SourceCellId>>::new(self.0, MAX_SHEET_CELLS, max_tab_total))?;
                            heavy.has_eliminated_outliers = true;
                            meta_obj.insert(key, serde_json::Value::Array(Vec::new()));
                        }
                        "bootstrap_distributions" => {
                            heavy.bootstrap_distributions = map.next_value_seed(BoundedTypedSeed::<Vec<ResultBootstrapDistribution>>::new(
                                self.0,
                                MAX_SHEET_CELLS,
                                max_tab_total,
                            ))?;
                            heavy.has_bootstrap_distributions = true;
                            meta_obj.insert(key, serde_json::Value::Array(Vec::new()));
                        }
                        _ => {
                            let val = map.next_value_seed(BoundedValueSeed(&mut self.0.dom_budget))?;
                            meta_obj.insert(key, val);
                        }
                    }
                }
                Ok((serde_json::Value::Object(meta_obj), heavy))
            }

            forward_bounded_non_map!(|v| (v, StreamedResultHeavyParts::default()));
        }

        deserializer.deserialize_any(ResultVisitor(self.0))
    }
}

struct ResultSheetsSeqSeed<'a>(&'a mut StreamedDocContext);

impl<'de> serde::de::DeserializeSeed<'de> for ResultSheetsSeqSeed<'_> {
    type Value = (Vec<serde_json::Value>, Vec<StreamedResultHeavyParts>);

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct SeqVisitor<'a>(&'a mut StreamedDocContext);
        impl<'de> serde::de::Visitor<'de> for SeqVisitor<'_> {
            type Value = (Vec<serde_json::Value>, Vec<StreamedResultHeavyParts>);

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a sequence of ResultSheet objects")
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                self.0.dom_budget.charge(1, std::mem::size_of::<serde_json::Value>()).map_err(serde::de::Error::custom)?;
                let mut metas = Vec::new();
                let mut heavies = Vec::new();
                while let Some((meta, heavy)) = seq.next_element_seed(ResultSheetMigrationSeed(self.0))? {
                    metas.push(meta);
                    heavies.push(heavy);
                    if metas.len() > MAX_SHEETS_PER_PROJECT {
                        return Err(serde::de::Error::custom(DocError::TooManySheets { count: metas.len(), max: MAX_SHEETS_PER_PROJECT }));
                    }
                }
                Ok((metas, heavies))
            }
        }
        deserializer.deserialize_seq(SeqVisitor(self.0))
    }
}

struct HybridDocumentSeed<'a>(&'a mut StreamedDocContext);

impl<'de> serde::de::DeserializeSeed<'de> for HybridDocumentSeed<'_> {
    type Value = Option<StreamedProjectDocument>;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct RootVisitor<'a>(&'a mut StreamedDocContext);

        impl<'de> serde::de::Visitor<'de> for RootVisitor<'_> {
            type Value = Option<StreamedProjectDocument>;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a ProjectDocument JSON object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                self.0.dom_budget.charge(1, std::mem::size_of::<serde_json::Value>()).map_err(serde::de::Error::custom)?;
                let mut meta_obj = serde_json::Map::new();
                let mut data_sheets = Vec::new();
                let mut result_heavy_parts = Vec::new();
                let mut has_data_sheets_key = false;

                while let Some(key) = map.next_key::<String>()? {
                    self.0.dom_budget.charge(0, key.len().saturating_add(64)).map_err(serde::de::Error::custom)?;
                    match key.as_str() {
                        "data_sheets" => {
                            has_data_sheets_key = true;
                            self.0.saw_data_sheets_key = true;
                            data_sheets = map.next_value_seed(data_sheets_seq_seed(self.0))?;
                            meta_obj.insert(key, serde_json::Value::Array(Vec::new()));
                        }
                        "result_sheets" => {
                            let (metas, heavies) = map.next_value_seed(ResultSheetsSeqSeed(self.0))?;
                            result_heavy_parts = heavies;
                            meta_obj.insert(key, serde_json::Value::Array(metas));
                        }
                        _ => {
                            let val = map.next_value_seed(BoundedValueSeed(&mut self.0.dom_budget))?;
                            meta_obj.insert(key, val);
                        }
                    }
                }

                Ok(Some(StreamedProjectDocument {
                    meta_doc: serde_json::Value::Object(meta_obj),
                    has_data_sheets_key,
                    heavy: StreamedHeavyParts { data_sheets, result_heavy_parts },
                    warnings: std::mem::take(&mut self.0.warnings),
                }))
            }

            forward_bounded_non_map!(|_v| None);
        }

        deserializer.deserialize_any(RootVisitor(self.0))
    }
}

struct CurrentResultSheetSeed<'a>(&'a mut StreamedDocContext);

impl<'de> serde::de::DeserializeSeed<'de> for CurrentResultSheetSeed<'_> {
    type Value = ResultSheet;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct ResultSheetVisitor<'a>(&'a mut StreamedDocContext);

        impl<'de> serde::de::Visitor<'de> for ResultSheetVisitor<'_> {
            type Value = ResultSheet;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a ResultSheet JSON object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut id: Option<SheetId> = None;
                let mut analysis: Option<AnalysisSpec> = None;
                let mut status: Option<ResultStatus> = None;
                let mut provenance: Option<ResultProvenance> = None;
                let mut analyzable_data: Option<Option<DataSheet>> = None;
                let mut tabs: Option<Vec<ResultTab>> = None;
                let mut scalars: Option<Vec<ResultScalarEntry>> = None;
                let mut pairwise_comparisons: Option<Vec<PairwiseComparisonRecord>> = None;
                let mut fitted_curves: Option<Vec<FittedCurveOverlay>> = None;
                let mut eliminated_outliers: Option<Vec<SourceCellId>> = None;
                let mut checklist: Option<Vec<ChecklistItem>> = None;
                let mut cell_details: Option<Vec<ResultCellDetail>> = None;
                let mut observation_accounting: Option<Option<ObservationAccounting>> = None;
                let mut p_value_method: Option<Option<curvebook_doc::RuntimePValueMethod>> = None;
                let mut bootstrap_distributions: Option<Vec<ResultBootstrapDistribution>> = None;
                let mut floating_notes: Option<Vec<FloatingNote>> = None;
                let mut color_tag: Option<Option<curvebook_palette::Rgba8>> = None;
                let mut origin: Option<Option<SheetOrigin>> = None;

                let max_heavy_total = MAX_PROJECT_STREAMED_SEQ_ELEMS;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "id" => id = Some(map.next_value()?),
                        "analysis" => {
                            analysis = Some(map.next_value_seed(BoundedTypedSeed::<AnalysisSpec>::new(self.0, 100_000, 500_000))?);
                        }
                        "status" => status = Some(map.next_value()?),
                        "provenance" => provenance = Some(map.next_value()?),
                        "analyzable_data" => analyzable_data = Some(map.next_value_seed(OptionLegacyDataSheetSeed(self.0))?),
                        "tabs" => {
                            tabs = Some(map.next_value_seed(result_tabs_seq_seed(self.0, MAX_ROWS))?);
                        }
                        "scalars" => {
                            scalars = Some(map.next_value_seed(BoundedTypedSeed::<Vec<ResultScalarEntry>>::new(self.0, 200_000, 500_000))?);
                        }
                        "pairwise_comparisons" => {
                            pairwise_comparisons =
                                Some(map.next_value_seed(BoundedTypedSeed::<Vec<PairwiseComparisonRecord>>::new(self.0, 500_000, 1_000_000))?);
                        }
                        "fitted_curves" => {
                            fitted_curves =
                                Some(map.next_value_seed(BoundedTypedSeed::<Vec<FittedCurveOverlay>>::new(self.0, MAX_ROWS, max_heavy_total))?);
                        }
                        "eliminated_outliers" => {
                            eliminated_outliers =
                                Some(map.next_value_seed(BoundedTypedSeed::<Vec<SourceCellId>>::new(self.0, MAX_ROWS, max_heavy_total))?);
                        }
                        "checklist" => {
                            checklist = Some(map.next_value_seed(BoundedTypedSeed::<Vec<ChecklistItem>>::new(self.0, 100_000, 200_000))?);
                        }
                        "cell_details" => {
                            cell_details =
                                Some(map.next_value_seed(BoundedTypedSeed::<Vec<ResultCellDetail>>::new(self.0, MAX_ROWS, max_heavy_total))?);
                        }
                        "observation_accounting" => {
                            observation_accounting =
                                Some(map.next_value_seed(BoundedTypedSeed::<Option<ObservationAccounting>>::new(self.0, 100_000, 200_000))?);
                        }
                        "p_value_method" => {
                            p_value_method = Some(
                                map.next_value_seed(BoundedTypedSeed::<Option<curvebook_doc::RuntimePValueMethod>>::new(self.0, 10_000, 50_000))?,
                            );
                        }
                        "bootstrap_distributions" => {
                            bootstrap_distributions = Some(map.next_value_seed(BoundedTypedSeed::<Vec<ResultBootstrapDistribution>>::new(
                                self.0,
                                MAX_ROWS,
                                max_heavy_total,
                            ))?);
                        }
                        "floating_notes" => {
                            floating_notes = Some(map.next_value_seed(BoundedTypedSeed::<Vec<FloatingNote>>::new(self.0, 10_000, 100_000))?);
                        }
                        "color_tag" => color_tag = Some(map.next_value()?),
                        "origin" => origin = Some(map.next_value()?),
                        _ => {
                            let _ = map.next_value_seed(BoundedTypedSeed::<serde::de::IgnoredAny>::new(self.0, MAX_ROWS, max_heavy_total))?;
                        }
                    }
                }

                let mut sheet = ResultSheet {
                    id: id.ok_or_else(|| serde::de::Error::missing_field("id"))?,
                    analysis: analysis.ok_or_else(|| serde::de::Error::missing_field("analysis"))?,
                    status: status.ok_or_else(|| serde::de::Error::missing_field("status"))?,
                    provenance: provenance.unwrap_or_default(),
                    analyzable_data: analyzable_data.unwrap_or(None),
                    tabs: tabs.ok_or_else(|| serde::de::Error::missing_field("tabs"))?.into(),
                    scalars: scalars.ok_or_else(|| serde::de::Error::missing_field("scalars"))?,
                    pairwise_comparisons: pairwise_comparisons.ok_or_else(|| serde::de::Error::missing_field("pairwise_comparisons"))?,
                    fitted_curves: fitted_curves.ok_or_else(|| serde::de::Error::missing_field("fitted_curves"))?.into(),
                    eliminated_outliers: eliminated_outliers.unwrap_or_default(),
                    checklist: checklist.ok_or_else(|| serde::de::Error::missing_field("checklist"))?,
                    cell_details: cell_details.unwrap_or_default(),
                    observation_accounting: observation_accounting.unwrap_or(None),
                    p_value_method: p_value_method.unwrap_or(None),
                    bootstrap_distributions: bootstrap_distributions.unwrap_or_default().into(),
                    floating_notes: floating_notes.ok_or_else(|| serde::de::Error::missing_field("floating_notes"))?,
                    color_tag: color_tag.unwrap_or(None),
                    origin: origin.unwrap_or(None),
                };
                sheet.validate_with_mode(self.0.validation_mode, &mut self.0.warnings).map_err(serde::de::Error::custom)?;
                sheet.sort_cell_details();
                Ok(sheet)
            }
        }

        deserializer.deserialize_map(ResultSheetVisitor(self.0))
    }
}

trait ModeDeserializable: Sized {
    fn deserialize_with_mode<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
        mode: ValidationMode,
        warnings: &mut Vec<String>,
    ) -> Result<Self, D::Error>;
}

macro_rules! impl_mode_deserializable {
    ($($ty:ty),* $(,)?) => {
        $(
            impl ModeDeserializable for $ty {
                fn deserialize_with_mode<'de, D: serde::Deserializer<'de>>(
                    deserializer: D,
                    mode: ValidationMode,
                    warnings: &mut Vec<String>,
                ) -> Result<Self, D::Error> {
                    <$ty>::deserialize_with_mode(deserializer, mode, warnings)
                }
            }
        )*
    };
}

impl_mode_deserializable!(InfoSheet, GraphSheet, LayoutSheet);

struct ModeSheetItemSeed<'a, T> {
    ctx: &'a mut StreamedDocContext,
    max_single_seq: usize,
    max_total_elems: usize,
    watch_waffle_layout: bool,
    _marker: std::marker::PhantomData<T>,
}

impl<'de, T> serde::de::DeserializeSeed<'de> for ModeSheetItemSeed<'_, T>
where
    T: ModeDeserializable,
{
    type Value = T;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        self.ctx.run_with_seq_budget(self.max_single_seq, self.max_total_elems, self.watch_waffle_layout, |budget, mode, warnings| {
            T::deserialize_with_mode(BoundedSeqDeserializer { inner: deserializer, budget }, mode, warnings)
        })
    }
}

struct CurrentDocumentSeed<'a>(&'a mut StreamedDocContext);

impl<'de> serde::de::DeserializeSeed<'de> for CurrentDocumentSeed<'_> {
    type Value = ProjectDocument;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct RootVisitor<'a>(&'a mut StreamedDocContext);

        impl<'de> serde::de::Visitor<'de> for RootVisitor<'_> {
            type Value = ProjectDocument;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a schema-v9 ProjectDocument JSON object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut schema_version: Option<u32> = None;
                let mut title: Option<String> = None;
                let mut data_sheets: Option<Vec<DataSheet>> = None;
                let mut info_sheets: Option<Vec<InfoSheet>> = None;
                let mut result_sheets: Option<Vec<ResultSheet>> = None;
                let mut graph_sheets: Option<Vec<GraphSheet>> = None;
                let mut layout_sheets: Option<Vec<LayoutSheet>> = None;
                let mut active_sheet_id: Option<Option<SheetId>> = None;
                let mut family_anchor_sheet_id: Option<Option<SheetId>> = None;
                let mut checkpoints: Option<Vec<NamedCheckpoint>> = None;
                let mut image_assets: Option<Vec<ProjectImageAsset>> = None;
                let mut legacy_unverified_links: Option<Vec<LegacyLinkRef>> = None;
                let mut figure_style: Option<Option<curvebook_doc::FigureStyle>> = None;
                let mut axis_link_groups: Option<Vec<curvebook_doc::AxisLinkGroup>> = None;

                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "schema_version" => {
                            let raw: u64 = map.next_value()?;
                            let v = clamp_peek_schema_version(raw);
                            if v > CURRENT_SCHEMA_VERSION {
                                return Err(serde::de::Error::custom(format!(
                                    "unsupported schema_version {v} (max supported {CURRENT_SCHEMA_VERSION})"
                                )));
                            }
                            schema_version = Some(v);
                        }
                        "title" => title = Some(map.next_value()?),
                        "data_sheets" => {
                            self.0.saw_data_sheets_key = true;
                            data_sheets = Some(map.next_value_seed(data_sheets_seq_seed(self.0))?);
                        }
                        "info_sheets" => {
                            info_sheets = Some(map.next_value_seed(normalized_sheet_vec_seed::<InfoSheet>(self.0, "info_sheets", false))?);
                        }
                        "result_sheets" => {
                            result_sheets = Some(map.next_value_seed(BoundedSeqSeed::new(
                                self.0,
                                MAX_SHEETS_PER_PROJECT,
                                SeqOverflowPolicy::TooManySheets,
                                CurrentResultSheetItemReader,
                            ))?);
                        }
                        "graph_sheets" => {
                            graph_sheets = Some(map.next_value_seed(normalized_sheet_vec_seed::<GraphSheet>(self.0, "graph_sheets", true))?);
                        }
                        "layout_sheets" => {
                            layout_sheets = Some(map.next_value_seed(normalized_sheet_vec_seed::<LayoutSheet>(self.0, "layout_sheets", false))?);
                        }
                        "active_sheet_id" => active_sheet_id = Some(map.next_value()?),
                        "family_anchor_sheet_id" => family_anchor_sheet_id = Some(map.next_value()?),
                        "checkpoints" => {
                            checkpoints = Some(map.next_value_seed(bounded_typed_vec_seed::<NamedCheckpoint>(
                                self.0,
                                MAX_CHECKPOINTS_PER_PROJECT + 1,
                                1_000,
                                4_000,
                                "checkpoints",
                            ))?);
                        }
                        "image_assets" => {
                            image_assets = Some(map.next_value_seed(bounded_typed_vec_seed::<ProjectImageAsset>(
                                self.0,
                                MAX_PROJECT_IMAGE_ASSETS + 1,
                                1_000,
                                4_000,
                                "image_assets",
                            ))?);
                        }
                        "legacy_unverified_links" => {
                            legacy_unverified_links = Some(map.next_value_seed(bounded_typed_vec_seed::<LegacyLinkRef>(
                                self.0,
                                100_000,
                                1_000,
                                100_000,
                                "legacy_unverified_links",
                            ))?);
                        }
                        "figure_style" => {
                            figure_style = Some(map.next_value()?);
                        }
                        "axis_link_groups" => {
                            axis_link_groups = Some(map.next_value_seed(bounded_typed_vec_seed::<curvebook_doc::AxisLinkGroup>(
                                self.0,
                                curvebook_doc::MAX_AXIS_LINK_GROUPS + 1,
                                1_000,
                                4_000,
                                "axis_link_groups",
                            ))?);
                        }
                        _ => {
                            let _ = map.next_value_seed(BoundedTypedSeed::<serde::de::IgnoredAny>::new(
                                self.0,
                                MAX_ROWS,
                                MAX_PROJECT_STREAMED_SEQ_ELEMS,
                            ))?;
                        }
                    }
                }

                let mut doc = ProjectDocument {
                    schema_version: schema_version.ok_or_else(|| serde::de::Error::missing_field("schema_version"))?,
                    title: title.ok_or_else(|| serde::de::Error::missing_field("title"))?,
                    data_sheets: data_sheets.ok_or_else(|| serde::de::Error::missing_field("data_sheets"))?,
                    info_sheets: info_sheets.ok_or_else(|| serde::de::Error::missing_field("info_sheets"))?,
                    result_sheets: result_sheets.ok_or_else(|| serde::de::Error::missing_field("result_sheets"))?,
                    graph_sheets: graph_sheets.ok_or_else(|| serde::de::Error::missing_field("graph_sheets"))?,
                    layout_sheets: layout_sheets.ok_or_else(|| serde::de::Error::missing_field("layout_sheets"))?,
                    active_sheet_id: active_sheet_id.unwrap_or(None),
                    family_anchor_sheet_id: family_anchor_sheet_id.unwrap_or(None),
                    checkpoints: checkpoints.unwrap_or_default(),
                    image_assets: image_assets.unwrap_or_default(),
                    legacy_unverified_links: legacy_unverified_links.unwrap_or_default(),
                    figure_style: figure_style.flatten(),
                    axis_link_groups: axis_link_groups.unwrap_or_default(),
                };
                if let Some(style) = &doc.figure_style {
                    style.validate().map_err(serde::de::Error::custom)?;
                }
                // Same document-level checks as `ProjectDocument::deserialize_with_mode` (`CB-855`).
                doc.validate_axis_link_groups().map_err(serde::de::Error::custom)?;
                doc.schema_version = CURRENT_SCHEMA_VERSION;
                if self.0.validation_mode == ValidationMode::Normalize {
                    validate_title_with_mode(&mut doc.title, "project title", self.0.validation_mode, &mut self.0.warnings)
                        .map_err(serde::de::Error::custom)?;
                }
                doc.validate_structural_limits().map_err(serde::de::Error::custom)?;
                Ok(doc)
            }
        }

        deserializer.deserialize_map(RootVisitor(self.0))
    }
}

fn parse_current_document(doc_bytes: &[u8], mode: ValidationMode, warnings: &mut Vec<String>) -> Result<ProjectDocument, FormatError> {
    let mut ctx = StreamedDocContext::new(doc_bytes.len(), mode);
    let mut de = serde_json::Deserializer::from_slice(doc_bytes);
    let doc = serde::de::DeserializeSeed::deserialize(CurrentDocumentSeed(&mut ctx), &mut de)?;
    de.end()?;
    warnings.extend(ctx.warnings);
    if ctx.legacy_waffle_count > 0 {
        warnings.push(format!("normalized {} legacy `Waffle10x10` Parts-of-Whole series to `Donut` layout", ctx.legacy_waffle_count));
    }
    Ok(doc)
}

pub(crate) fn parse_streamed_document_outcome(doc_bytes: &[u8]) -> StreamedDocumentOutcome {
    parse_streamed_document_outcome_with_mode(doc_bytes, ValidationMode::Normalize)
}

fn parse_streamed_document_outcome_with_mode(doc_bytes: &[u8], mode: ValidationMode) -> StreamedDocumentOutcome {
    let mut ctx = StreamedDocContext::new(doc_bytes.len(), mode);
    let mut de = serde_json::Deserializer::from_slice(doc_bytes);
    match serde::de::DeserializeSeed::deserialize(HybridDocumentSeed(&mut ctx), &mut de) {
        Ok(Some(doc)) => match de.end() {
            Ok(()) => StreamedDocumentOutcome::Parsed(Box::new(doc)),
            Err(err) => StreamedDocumentOutcome::SyntaxOrType(FormatError::from(err)),
        },
        Ok(None) => match de.end() {
            Ok(()) => StreamedDocumentOutcome::NonObject,
            Err(err) => StreamedDocumentOutcome::SyntaxOrType(FormatError::from(err)),
        },
        Err(err) => {
            let is_data_err = err.is_data();
            let formatted = FormatError::from(err);
            if ctx.dom_budget.budget_exceeded || ctx.seq_budget_exceeded {
                StreamedDocumentOutcome::BudgetExceeded(formatted)
            } else if ctx.saw_data_sheets_key && is_data_err {
                StreamedDocumentOutcome::DataError(formatted)
            } else {
                StreamedDocumentOutcome::SyntaxOrType(formatted)
            }
        }
    }
}

pub(crate) fn finalize_and_migrate_streamed_document(
    migrated_meta: serde_json::Value,
    heavy: StreamedHeavyParts,
    doc_version: u32,
    mode: ValidationMode,
    warnings: &mut Vec<String>,
) -> Result<ProjectDocument, FormatError> {
    let mut doc = finalize_migrated_document_with_mode(migrated_meta, heavy, mode, warnings)?;
    if doc_version <= 8 {
        migrate_v8_streamed_data_sheets(&mut doc.data_sheets, warnings);
    }
    if doc_version <= 9 {
        for ds in &doc.data_sheets {
            for region in &ds.linked_regions {
                if region.owned_cells.is_none() && !doc.legacy_unverified_links.iter().any(|l| l.sheet_id == ds.id && l.region_id == region.id) {
                    doc.legacy_unverified_links.push(LegacyLinkRef { sheet_id: ds.id.clone(), region_id: region.id.clone() });
                }
            }
        }
    }
    Ok(doc)
}

fn finalize_migrated_document_with_mode(
    migrated_meta: serde_json::Value,
    heavy: StreamedHeavyParts,
    mode: ValidationMode,
    warnings: &mut Vec<String>,
) -> Result<ProjectDocument, FormatError> {
    let mut doc = ProjectDocument::deserialize_with_mode(migrated_meta, mode, warnings)?;
    doc.data_sheets = heavy.data_sheets;
    for ds in &mut doc.data_sheets {
        ds.validate_with_mode(mode, warnings)?;
        ds.validate_finite_metadata_with_mode(mode, warnings)?;
    }
    for (rs, parts) in doc.result_sheets.iter_mut().zip(heavy.result_heavy_parts) {
        rs.analyzable_data = parts.analyzable_data;
        if parts.has_tabs {
            rs.tabs = parts.tabs.into();
        }
        if parts.has_fitted_curves {
            rs.fitted_curves = parts.fitted_curves.into();
        }
        if parts.has_eliminated_outliers {
            rs.eliminated_outliers = parts.eliminated_outliers;
        }
        if parts.has_bootstrap_distributions {
            rs.bootstrap_distributions = parts.bootstrap_distributions.into();
        }
        rs.validate_with_mode(mode, warnings)?;
    }
    doc.validate_structural_limits()?;
    Ok(doc)
}

pub(crate) fn count_legacy_waffle_layouts_in_json(value: &serde_json::Value) -> usize {
    let mut count = 0_usize;
    let Some(graphs) = value.get("graph_sheets").and_then(serde_json::Value::as_array) else {
        return 0;
    };
    for gs in graphs {
        let Some(series) = gs.pointer("/spec/series").and_then(serde_json::Value::as_array) else {
            continue;
        };
        for s in series {
            if s.pointer("/gdo/PartsOfWhole/layout").and_then(serde_json::Value::as_str) == Some("Waffle10x10") {
                count += 1;
            }
        }
    }
    count
}

pub(super) fn normalize_legacy_waffle_in_graph(gs: &mut serde_json::Value) -> usize {
    let mut normalized = 0_usize;
    let Some(series) = gs.pointer_mut("/spec/series").and_then(serde_json::Value::as_array_mut) else {
        return 0;
    };
    for s in series {
        if let Some(layout) = s.pointer_mut("/gdo/PartsOfWhole/layout")
            && layout.as_str() == Some("Waffle10x10")
        {
            *layout = serde_json::Value::String(String::from("Donut"));
            normalized += 1;
        }
    }
    normalized
}

pub(super) fn parse_and_migrate_document_with_mode(
    doc_bytes: &[u8],
    manifest_schema_version: u32,
    mode: ValidationMode,
) -> Result<(ProjectDocument, Vec<String>, bool), FormatError> {
    let mut warnings = Vec::new();
    let prefix_version = peek_schema_version_prefix(doc_bytes);
    let (doc_version, has_explicit_version) = if let Some(v) = prefix_version {
        (v, true)
    } else {
        let peek: DocumentSchemaPeek = serde_json::from_slice(doc_bytes).map_err(|err| FormatError::json_context(super::DOCUMENT_PATH, &err))?;
        (peek.schema_version.map(clamp_peek_schema_version).unwrap_or(manifest_schema_version), peek.schema_version.is_some())
    };
    if doc_version > CURRENT_SCHEMA_VERSION {
        return Err(FormatError::UnsupportedSchemaVersion { version: doc_version, max_supported: CURRENT_SCHEMA_VERSION });
    }
    if doc_version == CURRENT_SCHEMA_VERSION && has_explicit_version {
        let doc = parse_current_document(doc_bytes, mode, &mut warnings)?;
        Ok((doc, warnings, true))
    } else {
        let streamed = match parse_streamed_document_outcome_with_mode(doc_bytes, mode) {
            StreamedDocumentOutcome::Parsed(doc) => *doc,
            StreamedDocumentOutcome::NonObject => {
                return Err(FormatError::Json(String::from("expected ProjectDocument JSON object")));
            }
            StreamedDocumentOutcome::BudgetExceeded(err) | StreamedDocumentOutcome::DataError(err) | StreamedDocumentOutcome::SyntaxOrType(err) => {
                return Err(err);
            }
        };
        warnings.extend(streamed.warnings);
        let waffle_count = count_legacy_waffle_layouts_in_json(&streamed.meta_doc);
        if waffle_count > 0 {
            warnings.push(format!("normalized {waffle_count} legacy `Waffle10x10` Parts-of-Whole series to `Donut` layout"));
        }
        let migrated_value = migrate_document_json(streamed.meta_doc, doc_version)?;
        let doc = finalize_and_migrate_streamed_document(migrated_value, streamed.heavy, doc_version, mode, &mut warnings)?;
        Ok((doc, warnings, false))
    }
}

pub(super) fn hydrate_archive_image_assets(
    doc: &mut ProjectDocument,
    manifest_assets: &[AssetManifestEntry],
    mut loaded_assets: HashMap<String, (ImageMimeKind, Vec<u8>)>,
) -> Result<(), FormatError> {
    if doc.image_assets.len() > MAX_PROJECT_IMAGE_ASSETS {
        return Err(FormatError::Doc(curvebook_doc::DocError::TooManyImageAssets { count: doc.image_assets.len(), max: MAX_PROJECT_IMAGE_ASSETS }));
    }
    let mut seen_ids = HashSet::with_capacity(doc.image_assets.len());
    let mut total_asset_bytes = 0_usize;
    for asset in &mut doc.image_assets {
        if !seen_ids.insert(asset.asset_id.clone()) {
            return Err(FormatError::DuplicateEntry { path: asset.asset_id.clone() });
        }
        let expected_path = manifest_assets
            .iter()
            .find(|e| e.asset_id == asset.asset_id)
            .map_or_else(|| format!("{ASSETS_DIR}/{}.{}", asset.asset_id, asset.media_type.extension()), |e| e.path.clone());
        let Some((loaded_mime, loaded_bytes)) = loaded_assets.remove(&asset.asset_id) else {
            return Err(FormatError::MissingArchiveEntry { path: expected_path });
        };
        if loaded_mime != asset.media_type {
            return Err(FormatError::Json(format!(
                "image asset `{}` media_type {:?} in document.json disagrees with {:?} in manifest.json",
                asset.asset_id, asset.media_type, loaded_mime
            )));
        }
        if !asset.bytes.is_empty() && asset.bytes != loaded_bytes {
            return Err(FormatError::Json(format!("image asset `{}` inline bytes in document.json disagree with archive payload", asset.asset_id)));
        }
        total_asset_bytes = total_asset_bytes.saturating_add(loaded_bytes.len());
        if total_asset_bytes > MAX_PROJECT_IMAGE_ASSET_BYTES {
            return Err(FormatError::Doc(DocError::ImageAssetsTooLarge { total_bytes: total_asset_bytes, max_bytes: MAX_PROJECT_IMAGE_ASSET_BYTES }));
        }
        asset.bytes = loaded_bytes;
    }
    if let Some(orphan) = manifest_assets.iter().find(|entry| loaded_assets.contains_key(&entry.asset_id)) {
        return Err(FormatError::Json(format!(
            "manifest.json declares image asset `{}` (`{}`) missing from document.json",
            orphan.asset_id, orphan.path
        )));
    }
    Ok(())
}

pub(super) fn decode_and_validate_document_inner(
    doc_bytes: &[u8],
    manifest_schema_version: u32,
    validate_checkpoint_entries: bool,
    mode: ValidationMode,
) -> Result<(ProjectDocument, Vec<String>), FormatError> {
    let (mut doc, mut warnings, sheets_already_validated) = parse_and_migrate_document_with_mode(doc_bytes, manifest_schema_version, mode)?;
    validate_post_parse_document(&mut doc, validate_checkpoint_entries, sheets_already_validated, mode, &mut warnings)?;
    Ok((doc, warnings))
}

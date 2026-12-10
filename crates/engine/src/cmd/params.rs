//! Draft 2020-12 JSON Schema builders and RFC-6901 validating decoder for command parameters.

use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::{EngineError, ErrorCode};

const MAX_SCHEMA_DEPTH: usize = 32;

/// Schema for commands taking no parameters (an empty object).
#[must_use]
pub fn empty_object_schema() -> Value {
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "type": "object",
        "properties": {},
        "additionalProperties": false
    })
}

/// Generate a self-contained Draft 2020-12 command parameter schema from `T`.
///
/// Inlines all local `$defs` references so command registry consumers
/// (`summarize_schema_properties`, docs generation, and parameter validators)
/// can inspect top-level `type`, `properties`, and `required` directly, ensures
/// closed object schemas carry `"additionalProperties": false`, and preserves
/// open maps/catch-all fields.
#[must_use]
pub fn command_schema<T: JsonSchema>() -> Value {
    let mut root = SchemaSettings::draft2020_12().into_generator().into_root_schema_for::<T>().to_value();
    postprocess_command_schema(&mut root);
    root
}

/// Marker type for `#[schemars(with = "NonEmptyStrSchema")]` (and inside `Vec<NonEmptyStrSchema>`)
/// to emit `{ "type": "string", "minLength": 1 }` without duplicating custom schema closures.
pub(crate) struct NonEmptyStrSchema;

impl JsonSchema for NonEmptyStrSchema {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("NonEmptyString")
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "minLength": 1
        })
    }
}

fn postprocess_command_schema(root: &mut Value) {
    let defs = root
        .as_object_mut()
        .and_then(|obj| {
            obj.remove("title");
            obj.remove("$defs").or_else(|| obj.remove("definitions"))
        })
        .and_then(|v| match v {
            Value::Object(map) => Some(map),
            _ => None,
        })
        .unwrap_or_default();

    let mut visiting = Vec::new();
    inline_and_close_schema(root, &defs, &mut visiting, 0, true);
}

fn schema_allows_object(obj: &Map<String, Value>) -> bool {
    match obj.get("type") {
        Some(Value::String(s)) => s == "object",
        Some(Value::Array(arr)) => arr.iter().any(|v| v.as_str() == Some("object")),
        _ => false,
    }
}

fn inline_and_close_schema(schema: &mut Value, defs: &Map<String, Value>, visiting: &mut Vec<String>, depth: usize, is_root: bool) {
    if depth >= MAX_SCHEMA_DEPTH {
        return;
    }
    let Some(obj) = schema.as_object_mut() else {
        return;
    };

    if !is_root {
        obj.remove("$schema");
        obj.remove("title");
    }

    if let Some(def_name) = obj.get("$ref").and_then(Value::as_str).and_then(|r| r.strip_prefix("#/$defs/")).map(str::to_owned)
        && !visiting.iter().any(|seen| seen == &def_name)
        && let Some(mut resolved) = defs.get(&def_name).cloned()
    {
        visiting.push(def_name);
        inline_and_close_schema(&mut resolved, defs, visiting, depth.saturating_add(1), false);
        visiting.pop();
        obj.remove("$ref");
        if let Value::Object(resolved_map) = resolved {
            for (k, v) in resolved_map {
                obj.entry(k).or_insert(v);
            }
        }
    }

    for key in ["anyOf", "oneOf", "allOf"] {
        if let Some(Value::Array(items)) = obj.get_mut(key) {
            for item in items.iter_mut() {
                inline_and_close_schema(item, defs, visiting, depth.saturating_add(1), false);
            }
        }
    }

    if let Some(Value::Object(props)) = obj.get_mut("properties") {
        for prop in props.values_mut() {
            inline_and_close_schema(prop, defs, visiting, depth.saturating_add(1), false);
        }
        if schema_allows_object(obj) && !obj.contains_key("additionalProperties") {
            obj.insert(String::from("additionalProperties"), Value::Bool(false));
        }
    } else if schema_allows_object(obj)
        && (obj.get("additionalProperties") == Some(&Value::Bool(false)) || (is_root && obj.get("additionalProperties") == Some(&Value::Bool(true))))
    {
        obj.insert(String::from("properties"), Value::Object(Map::new()));
    }

    for key in ["items", "additionalProperties"] {
        if let Some(child) = obj.get_mut(key) {
            inline_and_close_schema(child, defs, visiting, depth.saturating_add(1), false);
        }
    }
    if let Some(Value::Array(prefix)) = obj.get_mut("prefixItems") {
        for item in prefix.iter_mut() {
            inline_and_close_schema(item, defs, visiting, depth.saturating_add(1), false);
        }
    }
}

/// Build a Draft 2020-12 object schema from `(field_name, property_schema)` pairs.
#[cfg(test)]
#[must_use]
pub(crate) fn obj_schema(props: Vec<(&str, Value)>, required: &[&str], additional_properties: bool) -> Value {
    let mut prop_map = Map::new();
    for (name, schema) in props {
        prop_map.insert(name.to_owned(), schema);
    }
    let req_arr: Vec<Value> = required.iter().map(|r| Value::String((*r).to_owned())).collect();
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "type": "object",
        "properties": Value::Object(prop_map),
        "required": Value::Array(req_arr),
        "additionalProperties": additional_properties
    })
}

/// Build a string property schema.
#[cfg(test)]
#[must_use]
pub(crate) fn str_schema(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

/// Build a non-empty string (`minLength: 1`) property schema.
#[cfg(test)]
#[must_use]
pub(crate) fn non_empty_str_schema(description: &str) -> Value {
    json!({ "type": "string", "minLength": 1, "description": description })
}

/// Build an integer property schema with optional inclusive bounds.
#[cfg(test)]
#[must_use]
pub(crate) fn int_schema(description: &str, min: Option<i64>, max: Option<i64>) -> Value {
    let mut map = Map::new();
    map.insert(String::from("type"), json!("integer"));
    map.insert(String::from("description"), json!(description));
    if let Some(v) = min {
        map.insert(String::from("minimum"), json!(v));
    }
    if let Some(v) = max {
        map.insert(String::from("maximum"), json!(v));
    }
    Value::Object(map)
}

/// Build an array property schema with optional length bounds.
#[cfg(test)]
#[must_use]
pub(crate) fn array_schema(description: &str, items: Value, min_items: Option<usize>, max_items: Option<usize>) -> Value {
    let mut map = Map::new();
    map.insert(String::from("type"), json!("array"));
    map.insert(String::from("description"), json!(description));
    map.insert(String::from("items"), items);
    if let Some(v) = min_items {
        map.insert(String::from("minItems"), json!(v));
    }
    if let Some(v) = max_items {
        map.insert(String::from("maxItems"), json!(v));
    }
    Value::Object(map)
}

/// Allow `null` alongside `inner` using `anyOf`.
#[cfg(test)]
#[must_use]
pub(crate) fn nullable_schema(inner: Value) -> Value {
    json!({ "anyOf": [inner, { "type": "null" }] })
}

#[derive(Clone, Copy)]
enum PointerSeg<'a> {
    Key(&'a str),
    Index(usize),
}

#[derive(Clone, Copy)]
enum PointerPath<'a> {
    Root(&'a str),
    Child { parent: &'a PointerPath<'a>, seg: PointerSeg<'a> },
}

impl<'a> PointerPath<'a> {
    fn format_rfc6901(self) -> String {
        let mut segs: Vec<PointerSeg<'a>> = Vec::new();
        let mut cur = &self;
        let root = loop {
            match cur {
                Self::Root(r) => break *r,
                Self::Child { parent, seg } => {
                    segs.push(*seg);
                    cur = parent;
                }
            }
        };
        let mut out = String::from(root);
        for seg in segs.into_iter().rev() {
            out.push('/');
            match seg {
                PointerSeg::Key(k) => {
                    if k.contains('~') || k.contains('/') {
                        for ch in k.chars() {
                            match ch {
                                '~' => out.push_str("~0"),
                                '/' => out.push_str("~1"),
                                _ => out.push(ch),
                            }
                        }
                    } else {
                        out.push_str(k);
                    }
                }
                PointerSeg::Index(idx) => {
                    let _ = std::fmt::Write::write_fmt(&mut out, format_args!("{idx}"));
                }
            }
        }
        out
    }

    fn is_empty(self) -> bool {
        matches!(self, Self::Root(""))
    }
}

/// Validate `raw` against a Draft 2020-12 JSON Schema, reporting RFC-6901 JSON-pointer errors,
/// and deserialize into `T` while rejecting undeclared fields on closed parameter structs.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] and `details: { "pointer": "..." }`
/// if validation or deserialization fails.
pub fn parse_params<T: DeserializeOwned>(schema: &Value, raw: Value) -> Result<T, EngineError> {
    let root_ptr = PointerPath::Root("");
    validate_value(schema, schema, &raw, root_ptr, 0)?;
    let de = StrictValueDeserializer { value: &raw, pointer: root_ptr, field_name: None, allow_ignored_fields: is_open_catchall_schema(schema) };
    T::deserialize(de).map_err(StrictDeError::into_engine_error)
}

/// Strictly deserialize a JSON [`Value`] into `T`, rejecting unknown struct fields at any nesting depth.
pub(super) fn deserialize_strict<T: DeserializeOwned>(value: &Value, pointer: &str) -> Result<T, EngineError> {
    let de = StrictValueDeserializer { value, pointer: PointerPath::Root(pointer), field_name: None, allow_ignored_fields: false };
    T::deserialize(de).map_err(StrictDeError::into_engine_error)
}

fn is_open_catchall_schema(schema: &Value) -> bool {
    let Some(obj) = schema.as_object() else {
        return false;
    };
    let props_empty = obj.get("properties").and_then(Value::as_object).is_some_and(Map::is_empty);
    let additional_true = obj.get("additionalProperties") == Some(&Value::Bool(true));
    props_empty && additional_true
}

#[derive(Debug)]
struct StrictDeError {
    pointer: String,
    message: String,
    is_unknown_field: bool,
}

impl StrictDeError {
    fn from_serde(pointer: PointerPath<'_>, err: impl std::fmt::Display) -> Self {
        Self { pointer: pointer.format_rfc6901(), message: err.to_string(), is_unknown_field: false }
    }

    fn unknown_field(pointer: PointerPath<'_>, field_name: Option<&str>) -> Self {
        let message = match field_name {
            Some(name) => format!("unknown field `{name}`"),
            None => String::from("unexpected extra parameter"),
        };
        Self { pointer: pointer.format_rfc6901(), message, is_unknown_field: true }
    }

    fn with_fallback_pointer(mut self, fallback: PointerPath<'_>) -> Self {
        if self.pointer.is_empty() && !fallback.is_empty() {
            self.pointer = fallback.format_rfc6901();
        }
        self
    }

    fn into_engine_error(self) -> EngineError {
        if self.is_unknown_field {
            pointer_error(&self.pointer, self.message)
        } else {
            pointer_error(&self.pointer, format!("invalid command parameters: {}", self.message))
        }
    }
}

impl std::fmt::Display for StrictDeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for StrictDeError {}

impl serde::de::Error for StrictDeError {
    fn custom<T: std::fmt::Display>(msg: T) -> Self {
        Self { pointer: String::new(), message: msg.to_string(), is_unknown_field: false }
    }
}

macro_rules! forward_strict_scalar {
    ($($method:ident),* $(,)?) => {
        $(
            fn $method<V>(self, visitor: V) -> Result<V::Value, Self::Error>
            where
                V: serde::de::Visitor<'de>,
            {
                let ptr = self.pointer;
                serde::Deserializer::$method(self.value, visitor).map_err(|err| StrictDeError::from_serde(ptr, err))
            }
        )*
    };
}

struct StrictValueDeserializer<'de, 'p> {
    value: &'de Value,
    pointer: PointerPath<'p>,
    field_name: Option<&'de str>,
    allow_ignored_fields: bool,
}

impl<'de> StrictValueDeserializer<'de, '_> {
    fn visit_array<V>(self, arr: &'de [Value], visitor: V) -> Result<V::Value, StrictDeError>
    where
        V: serde::de::Visitor<'de>,
    {
        let ptr = self.pointer;
        let seq = StrictSeqAccess { iter: arr.iter().enumerate(), base_pointer: ptr, allow_ignored_fields: self.allow_ignored_fields };
        visitor.visit_seq(seq).map_err(|err| err.with_fallback_pointer(ptr))
    }

    fn visit_object<V>(self, map: &'de Map<String, Value>, visitor: V) -> Result<V::Value, StrictDeError>
    where
        V: serde::de::Visitor<'de>,
    {
        let ptr = self.pointer;
        let access = StrictMapAccess { iter: map.iter(), pending: None, base_pointer: ptr, allow_ignored_fields: self.allow_ignored_fields };
        visitor.visit_map(access).map_err(|err| err.with_fallback_pointer(ptr))
    }
}

impl<'de> serde::Deserializer<'de> for StrictValueDeserializer<'de, '_> {
    type Error = StrictDeError;

    fn deserialize_any<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: serde::de::Visitor<'de>,
    {
        match self.value {
            Value::Array(arr) => self.visit_array(arr, visitor),
            Value::Object(map) => self.visit_object(map, visitor),
            _ => {
                let ptr = self.pointer;
                serde::Deserializer::deserialize_any(self.value, visitor).map_err(|err| StrictDeError::from_serde(ptr, err))
            }
        }
    }

    forward_strict_scalar!(
        deserialize_bool,
        deserialize_i8,
        deserialize_i16,
        deserialize_i32,
        deserialize_i64,
        deserialize_i128,
        deserialize_u8,
        deserialize_u16,
        deserialize_u32,
        deserialize_u64,
        deserialize_u128,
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

    fn deserialize_unit_struct<V>(self, name: &'static str, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: serde::de::Visitor<'de>,
    {
        let ptr = self.pointer;
        serde::Deserializer::deserialize_unit_struct(self.value, name, visitor).map_err(|err| StrictDeError::from_serde(ptr, err))
    }

    fn deserialize_option<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: serde::de::Visitor<'de>,
    {
        let ptr = self.pointer;
        if self.value.is_null() {
            visitor.visit_none().map_err(|err: StrictDeError| err.with_fallback_pointer(ptr))
        } else {
            visitor.visit_some(self).map_err(|err| err.with_fallback_pointer(ptr))
        }
    }

    fn deserialize_newtype_struct<V>(self, _name: &'static str, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: serde::de::Visitor<'de>,
    {
        let ptr = self.pointer;
        visitor.visit_newtype_struct(self).map_err(|err| err.with_fallback_pointer(ptr))
    }

    fn deserialize_seq<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: serde::de::Visitor<'de>,
    {
        match self.value {
            Value::Array(arr) => self.visit_array(arr, visitor),
            _ => {
                let ptr = self.pointer;
                serde::Deserializer::deserialize_seq(self.value, visitor).map_err(|err| StrictDeError::from_serde(ptr, err))
            }
        }
    }

    fn deserialize_tuple<V>(self, len: usize, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: serde::de::Visitor<'de>,
    {
        match self.value {
            Value::Array(arr) => self.visit_array(arr, visitor),
            _ => {
                let ptr = self.pointer;
                serde::Deserializer::deserialize_tuple(self.value, len, visitor).map_err(|err| StrictDeError::from_serde(ptr, err))
            }
        }
    }

    fn deserialize_tuple_struct<V>(self, name: &'static str, len: usize, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: serde::de::Visitor<'de>,
    {
        match self.value {
            Value::Array(arr) => self.visit_array(arr, visitor),
            _ => {
                let ptr = self.pointer;
                serde::Deserializer::deserialize_tuple_struct(self.value, name, len, visitor).map_err(|err| StrictDeError::from_serde(ptr, err))
            }
        }
    }

    fn deserialize_map<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: serde::de::Visitor<'de>,
    {
        match self.value {
            Value::Object(map) => self.visit_object(map, visitor),
            _ => {
                let ptr = self.pointer;
                serde::Deserializer::deserialize_map(self.value, visitor).map_err(|err| StrictDeError::from_serde(ptr, err))
            }
        }
    }

    fn deserialize_struct<V>(self, name: &'static str, fields: &'static [&'static str], visitor: V) -> Result<V::Value, Self::Error>
    where
        V: serde::de::Visitor<'de>,
    {
        match self.value {
            Value::Array(arr) => self.visit_array(arr, visitor),
            Value::Object(map) => self.visit_object(map, visitor),
            _ => {
                let ptr = self.pointer;
                serde::Deserializer::deserialize_struct(self.value, name, fields, visitor).map_err(|err| StrictDeError::from_serde(ptr, err))
            }
        }
    }

    fn deserialize_enum<V>(self, name: &'static str, variants: &'static [&'static str], visitor: V) -> Result<V::Value, Self::Error>
    where
        V: serde::de::Visitor<'de>,
    {
        let ptr = self.pointer;
        match self.value {
            Value::String(variant) => visitor
                .visit_enum(serde::de::value::BorrowedStrDeserializer::<StrictDeError>::new(variant.as_str()))
                .map_err(|err| err.with_fallback_pointer(ptr)),
            Value::Object(map) if map.len() == 1 => {
                if let Some((variant, payload)) = map.iter().next() {
                    let variant_ptr = PointerPath::Child { parent: &ptr, seg: PointerSeg::Key(variant.as_str()) };
                    return visitor
                        .visit_enum(StrictEnumAccess {
                            variant: variant.as_str(),
                            payload,
                            pointer: variant_ptr,
                            allow_ignored_fields: self.allow_ignored_fields,
                        })
                        .map_err(|err| err.with_fallback_pointer(ptr));
                }
                serde::Deserializer::deserialize_enum(self.value, name, variants, visitor).map_err(|err| StrictDeError::from_serde(ptr, err))
            }
            _ => serde::Deserializer::deserialize_enum(self.value, name, variants, visitor).map_err(|err| StrictDeError::from_serde(ptr, err)),
        }
    }

    fn deserialize_ignored_any<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: serde::de::Visitor<'de>,
    {
        if self.allow_ignored_fields {
            let ptr = self.pointer;
            serde::Deserializer::deserialize_ignored_any(self.value, visitor).map_err(|err| StrictDeError::from_serde(ptr, err))
        } else {
            Err(StrictDeError::unknown_field(self.pointer, self.field_name))
        }
    }
}

struct StrictSeqAccess<'p, I> {
    iter: I,
    base_pointer: PointerPath<'p>,
    allow_ignored_fields: bool,
}

impl<'de, I> serde::de::SeqAccess<'de> for StrictSeqAccess<'_, I>
where
    I: Iterator<Item = (usize, &'de Value)>,
{
    type Error = StrictDeError;

    fn next_element_seed<T>(&mut self, seed: T) -> Result<Option<T::Value>, Self::Error>
    where
        T: serde::de::DeserializeSeed<'de>,
    {
        let Some((idx, item)) = self.iter.next() else {
            return Ok(None);
        };
        let child_ptr = PointerPath::Child { parent: &self.base_pointer, seg: PointerSeg::Index(idx) };
        let de = StrictValueDeserializer { value: item, pointer: child_ptr, field_name: None, allow_ignored_fields: self.allow_ignored_fields };
        seed.deserialize(de).map(Some).map_err(|err| err.with_fallback_pointer(child_ptr))
    }
}

struct StrictMapAccess<'de, 'p, I> {
    iter: I,
    pending: Option<(&'de String, &'de Value)>,
    base_pointer: PointerPath<'p>,
    allow_ignored_fields: bool,
}

impl<'de, I> serde::de::MapAccess<'de> for StrictMapAccess<'de, '_, I>
where
    I: Iterator<Item = (&'de String, &'de Value)>,
{
    type Error = StrictDeError;

    fn next_key_seed<K>(&mut self, seed: K) -> Result<Option<K::Value>, Self::Error>
    where
        K: serde::de::DeserializeSeed<'de>,
    {
        let Some((key, val)) = self.iter.next() else {
            return Ok(None);
        };
        self.pending = Some((key, val));
        let key_ptr = PointerPath::Child { parent: &self.base_pointer, seg: PointerSeg::Key(key.as_str()) };
        let key_de = StrictMapKeyDeserializer { key: key.as_str(), pointer: key_ptr };
        seed.deserialize(key_de).map(Some).map_err(|err| err.with_fallback_pointer(key_ptr))
    }

    fn next_value_seed<V>(&mut self, seed: V) -> Result<V::Value, Self::Error>
    where
        V: serde::de::DeserializeSeed<'de>,
    {
        let Some((key, val)) = self.pending.take() else {
            return Err(StrictDeError::from_serde(self.base_pointer, "map value requested before key"));
        };
        let child_ptr = PointerPath::Child { parent: &self.base_pointer, seg: PointerSeg::Key(key.as_str()) };
        let de = StrictValueDeserializer {
            value: val,
            pointer: child_ptr,
            field_name: Some(key.as_str()),
            allow_ignored_fields: self.allow_ignored_fields,
        };
        seed.deserialize(de).map_err(|err| err.with_fallback_pointer(child_ptr))
    }
}

#[derive(Clone, Copy)]
struct StrictMapKeyDeserializer<'de, 'p> {
    key: &'de str,
    pointer: PointerPath<'p>,
}

impl<'de> serde::Deserializer<'de> for StrictMapKeyDeserializer<'de, '_> {
    type Error = StrictDeError;

    fn deserialize_any<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: serde::de::Visitor<'de>,
    {
        visitor.visit_borrowed_str(self.key).map_err(|err: StrictDeError| err.with_fallback_pointer(self.pointer))
    }

    fn deserialize_option<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: serde::de::Visitor<'de>,
    {
        visitor.visit_some(self).map_err(|err| err.with_fallback_pointer(self.pointer))
    }

    fn deserialize_newtype_struct<V>(self, _name: &'static str, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: serde::de::Visitor<'de>,
    {
        visitor.visit_newtype_struct(self).map_err(|err| err.with_fallback_pointer(self.pointer))
    }

    fn deserialize_enum<V>(self, _name: &'static str, _variants: &'static [&'static str], visitor: V) -> Result<V::Value, Self::Error>
    where
        V: serde::de::Visitor<'de>,
    {
        visitor
            .visit_enum(serde::de::value::BorrowedStrDeserializer::<StrictDeError>::new(self.key))
            .map_err(|err| err.with_fallback_pointer(self.pointer))
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf unit unit_struct seq tuple tuple_struct map struct
        identifier ignored_any
    }
}

struct StrictEnumAccess<'de, 'p> {
    variant: &'de str,
    payload: &'de Value,
    pointer: PointerPath<'p>,
    allow_ignored_fields: bool,
}

impl<'de, 'p> StrictEnumAccess<'de, 'p> {
    fn into_deserializer(self) -> StrictValueDeserializer<'de, 'p> {
        StrictValueDeserializer { value: self.payload, pointer: self.pointer, field_name: None, allow_ignored_fields: self.allow_ignored_fields }
    }
}

impl<'de> serde::de::EnumAccess<'de> for StrictEnumAccess<'de, '_> {
    type Error = StrictDeError;
    type Variant = Self;

    fn variant_seed<V>(self, seed: V) -> Result<(V::Value, Self::Variant), Self::Error>
    where
        V: serde::de::DeserializeSeed<'de>,
    {
        let variant_de = serde::de::value::BorrowedStrDeserializer::<StrictDeError>::new(self.variant);
        let val = seed.deserialize(variant_de).map_err(|err| err.with_fallback_pointer(self.pointer))?;
        Ok((val, self))
    }
}

impl<'de> serde::de::VariantAccess<'de> for StrictEnumAccess<'de, '_> {
    type Error = StrictDeError;

    fn unit_variant(self) -> Result<(), Self::Error> {
        if self.payload.is_null() {
            Ok(())
        } else {
            let ptr = self.pointer;
            serde::Deserialize::deserialize(self.payload).map_err(|err| StrictDeError::from_serde(ptr, err))
        }
    }

    fn newtype_variant_seed<T>(self, seed: T) -> Result<T::Value, Self::Error>
    where
        T: serde::de::DeserializeSeed<'de>,
    {
        let ptr = self.pointer;
        seed.deserialize(self.into_deserializer()).map_err(|err| err.with_fallback_pointer(ptr))
    }

    fn tuple_variant<V>(self, len: usize, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: serde::de::Visitor<'de>,
    {
        serde::Deserializer::deserialize_tuple(self.into_deserializer(), len, visitor)
    }

    fn struct_variant<V>(self, fields: &'static [&'static str], visitor: V) -> Result<V::Value, Self::Error>
    where
        V: serde::de::Visitor<'de>,
    {
        serde::Deserializer::deserialize_struct(self.into_deserializer(), "", fields, visitor)
    }
}

fn pointer_error(pointer: &str, message: impl Into<String>) -> EngineError {
    EngineError::with_code(ErrorCode::BadInput, message).with_details(json!({ "pointer": pointer }))
}

fn path_error(pointer: PointerPath<'_>, message: impl Into<String>) -> EngineError {
    let formatted = pointer.format_rfc6901();
    pointer_error(&formatted, message)
}

fn json_type_name(val: &Value) -> &'static str {
    match val {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn value_matches_type(val: &Value, expected: &str) -> bool {
    match expected {
        "null" => val.is_null(),
        "boolean" => val.is_boolean(),
        "string" => val.is_string(),
        "array" => val.is_array(),
        "object" => val.is_object(),
        "number" => val.is_number(),
        "integer" => match val {
            Value::Number(n) => n.is_i64() || n.is_u64() || n.as_f64().is_some_and(|f| f.is_finite() && f.fract() == 0.0),
            _ => false,
        },
        _ => true,
    }
}

fn resolve_ref<'a>(root: &'a Value, ref_str: &str, pointer: PointerPath<'_>) -> Result<&'a Value, EngineError> {
    if ref_str == "#" {
        return Ok(root);
    }
    let Some(frag) = ref_str.strip_prefix("#/") else {
        return Err(path_error(pointer, format!("unsupported JSON schema $ref `{ref_str}`")));
    };
    let mut cur = root;
    for raw_seg in frag.split('/') {
        let seg = raw_seg.replace("~1", "/").replace("~0", "~");
        cur = match cur {
            Value::Object(map) => map.get(&seg),
            Value::Array(arr) => seg.parse::<usize>().ok().and_then(|idx| arr.get(idx)),
            _ => None,
        }
        .ok_or_else(|| path_error(pointer, format!("unresolved JSON schema $ref `{ref_str}`")))?;
    }
    Ok(cur)
}

fn validate_value(root: &Value, schema: &Value, val: &Value, pointer: PointerPath<'_>, depth: usize) -> Result<(), EngineError> {
    if depth > MAX_SCHEMA_DEPTH {
        return Err(path_error(pointer, "parameter validation exceeded schema depth limit"));
    }
    match schema {
        Value::Bool(true) => Ok(()),
        Value::Bool(false) => Err(path_error(pointer, "parameter rejected by schema")),
        Value::Object(schema_obj) => validate_schema_object(root, schema_obj, val, pointer, depth),
        _ => Ok(()),
    }
}

fn validate_schema_object(
    root: &Value,
    schema_obj: &Map<String, Value>,
    val: &Value,
    pointer: PointerPath<'_>,
    depth: usize,
) -> Result<(), EngineError> {
    if let Some(Value::String(ref_str)) = schema_obj.get("$ref") {
        let target = resolve_ref(root, ref_str, pointer)?;
        validate_value(root, target, val, pointer, depth.saturating_add(1))?;
    }
    if let Some(Value::Array(all_of)) = schema_obj.get("allOf") {
        for sub in all_of {
            validate_value(root, sub, val, pointer, depth.saturating_add(1))?;
        }
    }
    if let Some(Value::Array(any_of)) = schema_obj.get("anyOf") {
        validate_any_of(root, any_of, val, pointer, depth)?;
    }
    if let Some(Value::Array(one_of)) = schema_obj.get("oneOf") {
        validate_one_of(root, one_of, val, pointer, depth)?;
    }
    if let Some(expected_type) = schema_obj.get("type") {
        validate_type_constraint(expected_type, val, pointer)?;
    }
    validate_enum_and_const(schema_obj, val, pointer)?;
    validate_typed_keywords(root, schema_obj, val, pointer, depth)
}

fn validate_any_of(root: &Value, variants: &[Value], val: &Value, pointer: PointerPath<'_>, depth: usize) -> Result<(), EngineError> {
    let mut deepest: Option<(usize, EngineError)> = None;
    for sub in variants {
        match validate_value(root, sub, val, pointer, depth.saturating_add(1)) {
            Ok(()) => return Ok(()),
            Err(err) => {
                let err_depth = pointer_depth(&err);
                if deepest.as_ref().is_none_or(|(best, _)| err_depth > *best) {
                    deepest = Some((err_depth, err));
                }
            }
        }
    }
    Err(deepest.map_or_else(|| path_error(pointer, "value did not match anyOf schema variants"), |(_, err)| err))
}

fn validate_one_of(root: &Value, variants: &[Value], val: &Value, pointer: PointerPath<'_>, depth: usize) -> Result<(), EngineError> {
    let mut match_count = 0usize;
    let mut deepest: Option<(usize, EngineError)> = None;
    for sub in variants {
        match validate_value(root, sub, val, pointer, depth.saturating_add(1)) {
            Ok(()) => {
                match_count = match_count.saturating_add(1);
            }
            Err(err) => {
                let err_depth = pointer_depth(&err);
                if deepest.as_ref().is_none_or(|(best, _)| err_depth > *best) {
                    deepest = Some((err_depth, err));
                }
            }
        }
    }
    if match_count == 1 {
        return Ok(());
    }
    if match_count > 1 {
        return Err(path_error(pointer, "value matched multiple oneOf schema variants"));
    }
    Err(deepest.map_or_else(|| path_error(pointer, "value did not match any oneOf schema variant"), |(_, err)| err))
}

fn pointer_depth(err: &EngineError) -> usize {
    err.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str).map_or(0, str::len)
}

fn validate_type_constraint(expected: &Value, val: &Value, pointer: PointerPath<'_>) -> Result<(), EngineError> {
    match expected {
        Value::String(kind) => {
            if !value_matches_type(val, kind) {
                return Err(path_error(pointer, format!("expected {kind}, got {}", json_type_name(val))));
            }
        }
        Value::Array(kinds) => {
            let names: Vec<&str> = kinds.iter().filter_map(Value::as_str).collect();
            if !names.is_empty() && !names.iter().any(|k| value_matches_type(val, k)) {
                return Err(path_error(pointer, format!("expected one of [{}], got {}", names.join(", "), json_type_name(val))));
            }
        }
        _ => {}
    }
    Ok(())
}

fn validate_enum_and_const(schema_obj: &Map<String, Value>, val: &Value, pointer: PointerPath<'_>) -> Result<(), EngineError> {
    if let Some(expected_const) = schema_obj.get("const")
        && val != expected_const
    {
        return Err(path_error(pointer, format!("value must equal {expected_const}")));
    }
    if let Some(Value::Array(allowed)) = schema_obj.get("enum")
        && !allowed.iter().any(|item| item == val)
    {
        return Err(path_error(pointer, format!("value {val} is not one of allowed enum values")));
    }
    Ok(())
}

fn validate_typed_keywords(
    root: &Value,
    schema_obj: &Map<String, Value>,
    val: &Value,
    pointer: PointerPath<'_>,
    depth: usize,
) -> Result<(), EngineError> {
    match val {
        Value::String(text) => validate_string_keywords(schema_obj, text, pointer),
        Value::Number(num) => validate_number_keywords(schema_obj, num, pointer),
        Value::Array(arr) => validate_array_keywords(root, schema_obj, arr, pointer, depth),
        Value::Object(obj) => validate_object_keywords(root, schema_obj, obj, pointer, depth),
        Value::Null | Value::Bool(_) => Ok(()),
    }
}

fn validate_string_keywords(schema_obj: &Map<String, Value>, text: &str, pointer: PointerPath<'_>) -> Result<(), EngineError> {
    let char_len = text.chars().count();
    if let Some(min_len) = schema_obj.get("minLength").and_then(Value::as_u64)
        && (char_len as u64) < min_len
    {
        return Err(path_error(pointer, format!("string length {char_len} is shorter than minLength {min_len}")));
    }
    if let Some(max_len) = schema_obj.get("maxLength").and_then(Value::as_u64)
        && (char_len as u64) > max_len
    {
        return Err(path_error(pointer, format!("string length {char_len} exceeds maxLength {max_len}")));
    }
    Ok(())
}

fn validate_number_keywords(schema_obj: &Map<String, Value>, num: &serde_json::Number, pointer: PointerPath<'_>) -> Result<(), EngineError> {
    let Some(v) = num.as_f64() else {
        return Err(path_error(pointer, "non-finite numeric parameter"));
    };
    if let Some(min) = schema_obj.get("minimum").and_then(Value::as_f64)
        && v < min
    {
        return Err(path_error(pointer, format!("value {v} is below minimum {min}")));
    }
    if let Some(ex_min) = schema_obj.get("exclusiveMinimum").and_then(Value::as_f64)
        && v <= ex_min
    {
        return Err(path_error(pointer, format!("value {v} must be > {ex_min}")));
    }
    if let Some(max) = schema_obj.get("maximum").and_then(Value::as_f64)
        && v > max
    {
        return Err(path_error(pointer, format!("value {v} exceeds maximum {max}")));
    }
    if let Some(ex_max) = schema_obj.get("exclusiveMaximum").and_then(Value::as_f64)
        && v >= ex_max
    {
        return Err(path_error(pointer, format!("value {v} must be < {ex_max}")));
    }
    Ok(())
}

fn validate_array_keywords(
    root: &Value,
    schema_obj: &Map<String, Value>,
    arr: &[Value],
    pointer: PointerPath<'_>,
    depth: usize,
) -> Result<(), EngineError> {
    if let Some(min_items) = schema_obj.get("minItems").and_then(Value::as_u64)
        && (arr.len() as u64) < min_items
    {
        return Err(path_error(pointer, format!("array length {} is less than minItems {min_items}", arr.len())));
    }
    if let Some(max_items) = schema_obj.get("maxItems").and_then(Value::as_u64)
        && (arr.len() as u64) > max_items
    {
        return Err(path_error(pointer, format!("array length {} exceeds maxItems {max_items}", arr.len())));
    }
    let prefix = schema_obj.get("prefixItems").and_then(Value::as_array);
    let items_schema = schema_obj.get("items");
    for (idx, item) in arr.iter().enumerate() {
        let item_ptr = PointerPath::Child { parent: &pointer, seg: PointerSeg::Index(idx) };
        if let Some(prefix_arr) = prefix
            && let Some(prefix_schema) = prefix_arr.get(idx)
        {
            validate_value(root, prefix_schema, item, item_ptr, depth.saturating_add(1))?;
            continue;
        }
        if let Some(item_schema) = items_schema {
            validate_value(root, item_schema, item, item_ptr, depth.saturating_add(1))?;
        }
    }
    Ok(())
}

fn validate_object_keywords(
    root: &Value,
    schema_obj: &Map<String, Value>,
    obj: &Map<String, Value>,
    pointer: PointerPath<'_>,
    depth: usize,
) -> Result<(), EngineError> {
    if let Some(Value::Array(required)) = schema_obj.get("required") {
        for req_key in required.iter().filter_map(Value::as_str) {
            if !obj.contains_key(req_key) {
                let req_ptr = PointerPath::Child { parent: &pointer, seg: PointerSeg::Key(req_key) };
                return Err(path_error(req_ptr, format!("missing required field `{req_key}`")));
            }
        }
    }
    let props = schema_obj.get("properties").and_then(Value::as_object);
    let additional = schema_obj.get("additionalProperties");
    for (key, child_val) in obj {
        let child_ptr = PointerPath::Child { parent: &pointer, seg: PointerSeg::Key(key.as_str()) };
        if let Some(prop_schema) = props.and_then(|p| p.get(key)) {
            validate_value(root, prop_schema, child_val, child_ptr, depth.saturating_add(1))?;
        } else if let Some(extra_rule) = additional {
            match extra_rule {
                Value::Bool(false) => {
                    return Err(path_error(child_ptr, format!("unknown field `{key}`")));
                }
                Value::Bool(true) => {}
                extra_schema => {
                    validate_value(root, extra_schema, child_val, child_ptr, depth.saturating_add(1))?;
                }
            }
        }
    }
    Ok(())
}

/// Extract a finite `f64` from a JSON [`Value`], rejecting non-numbers and non-finite floats.
#[must_use]
pub fn json_finite_f64(val: &Value) -> Option<f64> {
    val.as_f64().filter(|v| v.is_finite())
}

/// Parse a required JSON value as a finite `f64`, returning [`ErrorCode::BadInput`] otherwise.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] if `val` is not numeric or not finite.
pub fn parse_finite_f64(val: &Value, label: &str) -> Result<f64, EngineError> {
    let f = val.as_f64().ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, format!("{label} must be numeric")))?;
    if !f.is_finite() {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("{label} must be finite")));
    }
    Ok(f)
}

/// Parse a JSON value that may be `null` or a finite `f64`.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] if `val` is neither `null` nor a finite number.
pub fn parse_nullable_finite_f64(val: &Value, key: &str) -> Result<Option<f64>, EngineError> {
    if val.is_null() {
        return Ok(None);
    }
    json_finite_f64(val).map(Some).ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, format!("`{key}` must be finite number or null")))
}

/// Parse an optional finite `f64` field from a JSON object, falling back to `default` when absent or `null`.
///
/// # Errors
/// Returns [`EngineError`] with an RFC-6901 pointer if the field is present, non-null, and not a finite number.
pub fn opt_finite_f64_or(obj: &Map<String, Value>, key: &str, default: f64) -> Result<f64, EngineError> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => json_finite_f64(v).ok_or_else(|| pointer_error(&format!("/{key}"), format!("`{key}` must be a finite number"))),
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use serde_json::json;

    use super::*;

    #[derive(Debug, Deserialize, PartialEq)]
    struct CellUpdate {
        row: usize,
        col: usize,
        value: String,
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct SetCellsParams {
        sheet_id: String,
        cells: Vec<CellUpdate>,
    }

    fn set_cells_schema() -> Value {
        let cell_schema = obj_schema(
            vec![
                ("row", int_schema("Zero-based row index", Some(0), None)),
                ("col", int_schema("Zero-based column index", Some(0), None)),
                ("value", str_schema("Cell text or numeric string")),
            ],
            &["row", "col", "value"],
            false,
        );
        obj_schema(
            vec![("sheet_id", non_empty_str_schema("Target sheet id")), ("cells", array_schema("Cells to update", cell_schema, Some(1), None))],
            &["sheet_id", "cells"],
            false,
        )
    }

    #[test]
    fn reports_exact_json_pointer_for_missing_required_and_nested_array_errors() {
        let schema = set_cells_schema();

        let missing_sheet = parse_params::<SetCellsParams>(&schema, json!({ "cells": [] })).expect_err("missing sheet_id should fail");
        assert_eq!(missing_sheet.code, ErrorCode::BadInput);
        assert_eq!(missing_sheet.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str), Some("/sheet_id"));

        let bad_nested = parse_params::<SetCellsParams>(
            &schema,
            json!({
                "sheet_id": "data_1",
                "cells": [
                    { "row": "bad", "col": 0, "value": "1.2" }
                ]
            }),
        )
        .expect_err("bad nested integer should fail");
        assert_eq!(bad_nested.code, ErrorCode::BadInput);
        assert_eq!(bad_nested.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str), Some("/cells/0/row"));
    }

    #[test]
    fn canonical_params_decode_and_retired_aliases_are_rejected() {
        let schema = set_cells_schema();
        assert!(schema.get("x-aliases").is_none(), "retired x-aliases key must not be emitted");
        assert!(schema.get("x-deprecated-aliases").is_none(), "retired x-deprecated-aliases key must not be emitted");

        let canonical_parsed = parse_params::<SetCellsParams>(
            &schema,
            json!({
                "sheet_id": "data_1",
                "cells": [{ "row": 0, "col": 1, "value": "42" }]
            }),
        )
        .expect("canonical input should decode cleanly");
        assert_eq!(
            canonical_parsed,
            SetCellsParams { sheet_id: String::from("data_1"), cells: vec![CellUpdate { row: 0, col: 1, value: String::from("42") }] }
        );

        let retired = parse_params::<SetCellsParams>(
            &schema,
            json!({
                "sheetId": "data_1",
                "cells": [{ "row": 0, "col": 1, "value": "42" }]
            }),
        )
        .expect_err("retired alias must be rejected");
        assert_eq!(retired.code, ErrorCode::BadInput);
    }

    #[test]
    fn escapes_rfc6901_special_characters_and_handles_refs() {
        let schema = json!({
            "$defs": {
                "positiveInt": { "type": "integer", "minimum": 1 }
            },
            "type": "object",
            "properties": {
                "a/b~c": { "$ref": "#/$defs/positiveInt" }
            },
            "required": ["a/b~c"]
        });
        let err = parse_params::<serde_json::Value>(&schema, json!({ "a/b~c": 0 })).expect_err("zero violates minimum 1");
        assert_eq!(err.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str), Some("/a~1b~0c"));
    }

    #[test]
    fn rejects_unknown_fields_on_closed_structs_even_if_schema_was_permissive() {
        #[derive(Debug, Deserialize, PartialEq)]
        struct LooseSchemaClosedStruct {
            #[serde(alias = "label")]
            title: Option<String>,
            nested: Option<CellUpdate>,
        }

        #[derive(Debug, Deserialize, PartialEq)]
        struct OpenPatchStruct {
            sheet_id: String,
            #[serde(flatten)]
            extra: Map<String, Value>,
        }

        #[derive(Debug, Deserialize, PartialEq)]
        struct EmptyCatchAllStruct {}

        let permissive_schema =
            obj_schema(vec![("title", nullable_schema(str_schema("Title"))), ("nested", nullable_schema(json!({ "type": "object" })))], &[], true);

        // Declared serde alias still works cleanly.
        let ok = parse_params::<LooseSchemaClosedStruct>(&permissive_schema, json!({ "label": "Dose" })).expect("serde alias accepted");
        assert_eq!(ok.title.as_deref(), Some("Dose"));

        // Unknown top-level field is rejected with exact RFC-6901 pointer.
        let top_err = parse_params::<LooseSchemaClosedStruct>(&permissive_schema, json!({ "title": "Dose", "titel": "Typo" }))
            .expect_err("unknown top-level field must fail");
        assert_eq!(top_err.code, ErrorCode::BadInput);
        assert!(top_err.message.contains("unknown field `titel`"), "got: {}", top_err.message);
        assert_eq!(top_err.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str), Some("/titel"));

        // Unknown nested struct field is rejected with exact nested RFC-6901 pointer.
        let nested_err =
            parse_params::<LooseSchemaClosedStruct>(&permissive_schema, json!({ "nested": { "row": 0, "col": 1, "value": "5", "bogus": true } }))
                .expect_err("unknown nested field must fail");
        assert_eq!(nested_err.code, ErrorCode::BadInput);
        assert_eq!(nested_err.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str), Some("/nested/bogus"));

        // Explicit `#[serde(flatten)] Map<String, Value>` patch structs continue to collect extra keys.
        let patch_schema = obj_schema(vec![("sheet_id", non_empty_str_schema("Sheet"))], &["sheet_id"], true);
        let patch = parse_params::<OpenPatchStruct>(&patch_schema, json!({ "sheet_id": "g-1", "min": 0.0 })).expect("patch struct collects extra");
        assert_eq!(patch.extra.get("min"), Some(&json!(0.0)));

        // Explicit empty-properties catch-all schema (`{"properties": {}, "additionalProperties": true}`) stays permissive.
        let catchall_schema = json!({ "type": "object", "properties": {}, "additionalProperties": true });
        parse_params::<EmptyCatchAllStruct>(&catchall_schema, json!({ "sheet_id": "res-1" })).expect("catch-all schema allowed");
    }

    #[test]
    fn command_schema_inlines_defs_and_enforces_closed_objects() {
        #[derive(Debug, Deserialize, JsonSchema, PartialEq)]
        #[serde(rename_all = "snake_case")]
        enum Kind {
            Xy,
            Column,
        }

        #[derive(Debug, Deserialize, JsonSchema, PartialEq)]
        struct NestedCrop {
            #[schemars(range(min = 0.0))]
            left_pt: Option<f64>,
        }

        #[derive(Debug, Deserialize, JsonSchema, PartialEq)]
        #[serde(deny_unknown_fields)]
        struct SampleCmd {
            #[schemars(length(min = 1))]
            sheet_id: String,
            kind: Option<Kind>,
            #[schemars(range(min = 0))]
            row: Option<i64>,
            crop: Option<NestedCrop>,
        }

        #[derive(Debug, Deserialize, JsonSchema, PartialEq)]
        struct FlatTail {
            title: Option<String>,
        }

        #[derive(Debug, Deserialize, JsonSchema, PartialEq)]
        struct FlattenedCmd {
            #[schemars(length(min = 1))]
            sheet_id: String,
            #[serde(flatten)]
            tail: FlatTail,
        }

        #[derive(Debug, Deserialize, JsonSchema, PartialEq)]
        #[serde(deny_unknown_fields)]
        struct EmptyCmd {}

        let schema = command_schema::<SampleCmd>();
        assert!(schema.get("$defs").is_none(), "inlined schema must remove $defs: {schema}");
        assert_eq!(schema.get("additionalProperties"), Some(&json!(false)));
        assert!(schema.pointer("/properties/crop/anyOf/0/properties/left_pt").is_some(), "nested $ref must be inlined: {schema}");
        assert_eq!(schema.pointer("/properties/crop/anyOf/0/additionalProperties"), Some(&json!(false)));

        let ok = parse_params::<SampleCmd>(&schema, json!({ "sheet_id": "d1", "kind": null, "row": null, "crop": { "left_pt": 2.0 } }))
            .expect("valid canonical input and nulls");
        assert_eq!(ok.sheet_id, "d1");
        assert_eq!(ok.kind, None);
        assert_eq!(ok.row, None);

        let neg_row = parse_params::<SampleCmd>(&schema, json!({ "sheet_id": "d1", "row": -1 })).expect_err("negative row rejected");
        assert_eq!(neg_row.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str), Some("/row"));

        let flat_schema = command_schema::<FlattenedCmd>();
        assert_eq!(flat_schema.get("additionalProperties"), Some(&json!(false)), "flattened fixed schema must be closed: {flat_schema}");
        assert!(flat_schema.pointer("/properties/title").is_some(), "flattened field missing: {flat_schema}");

        #[derive(Debug, Deserialize, JsonSchema, PartialEq)]
        struct LocalOpenPatch {
            #[schemars(length(min = 1))]
            sheet_id: String,
            #[serde(flatten)]
            extra: Map<String, Value>,
        }

        let open_schema = command_schema::<LocalOpenPatch>();
        assert_ne!(open_schema.get("additionalProperties"), Some(&json!(false)), "open flattened Map schema must stay open: {open_schema}");

        let empty_schema = command_schema::<EmptyCmd>();
        assert_eq!(empty_schema.get("additionalProperties"), Some(&json!(false)));
        assert_eq!(empty_schema.get("properties"), Some(&json!({})));
    }
}

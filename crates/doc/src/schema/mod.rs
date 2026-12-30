//! Pure-Rust JSON Schema (Draft 2020-12) model and helper constructors (`C2`).
//!
//! `crates/doc` is an L1 model crate without a direct `serde_json` runtime dependency, so schemas
//! are constructed as strongly typed, deterministically ordered [`SchemaNode`] values that derive
//! `serde::Serialize` / `serde::Deserialize` and convert trivially via `serde_json::to_value` in
//! downstream crates (`curvebook-format`, `curvebook-engine`).

mod document;

use std::collections::BTreeMap;

pub(crate) use document::title_string_schema;
pub use document::{PROJECT_DOCUMENT_SCHEMA_ID, project_document_schema};

/// Canonical JSON Schema Draft 2020-12 dialect URI.
pub const DRAFT_2020_12_SCHEMA_URI: &str = "https://json-schema.org/draft/2020-12/schema";

/// JSON Schema primitive type discriminator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SchemaType {
    /// JSON `"string"` primitive type.
    String,
    /// JSON `"boolean"` primitive type.
    Boolean,
    /// JSON `"number"` floating-point or numeric primitive type.
    Number,
    /// JSON `"integer"` integral number primitive type.
    Integer,
    /// JSON `"array"` ordered sequence type.
    Array,
    /// JSON `"object"` key-value map type.
    Object,
    /// JSON `"null"` singleton type.
    Null,
}

/// JSON Schema `type` keyword supporting either a single primitive type or a union array (e.g. `["string", "null"]`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum SchemaTypeSpec {
    /// Single primitive JSON Schema `"type"` string (for example `"string"`).
    Single(SchemaType),
    /// Union array of primitive JSON Schema `"type"` strings (for example `["string", "null"]`).
    Multiple(Vec<SchemaType>),
}

/// Literal JSON scalar used in `enum`, `const`, `default`, `minimum`, and `maximum` schema constraints.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum SchemaLiteral {
    /// JSON `null` literal.
    Null,
    /// JSON `true` or `false` boolean literal.
    Bool(bool),
    /// Signed 64-bit integer literal.
    Integer(i64),
    /// IEEE-754 floating-point literal.
    Number(f64),
    /// UTF-8 string literal.
    String(String),
}

fn deserialize_present_literal<'de, D>(deserializer: D) -> Result<Option<SchemaLiteral>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    <SchemaLiteral as serde::Deserialize>::deserialize(deserializer).map(Some)
}

/// JSON Schema `additionalProperties` constraint: either a boolean or a value sub-schema.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum AdditionalProperties {
    /// Boolean flag (`false` forbids undeclared object keys; `true` allows arbitrary extra keys).
    Allowed(bool),
    /// Value schema applied to every undeclared/dynamic property key in a map object.
    Schema(Box<SchemaNode>),
}

/// Pure-Rust representation of a JSON Schema Draft 2020-12 node.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct SchemaNode {
    /// Optional `$schema` dialect URI (for example [`DRAFT_2020_12_SCHEMA_URI`]); `None` on nested sub-schemas.
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    /// Optional canonical `$id` resource URI; `None` on local sub-schemas.
    #[serde(rename = "$id", default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Optional `$ref` JSON Pointer or URI reference (for example `"#/$defs/SheetId"`); `None` when defined inline.
    #[serde(rename = "$ref", default, skip_serializing_if = "Option::is_none")]
    pub schema_ref: Option<String>,
    /// Named reusable sub-schema definitions serialized under `$defs` (omitted when empty).
    #[serde(rename = "$defs", default, skip_serializing_if = "BTreeMap::is_empty")]
    pub defs: BTreeMap<String, SchemaNode>,
    /// Optional short human-readable schema `title`; `None` when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Optional human-readable `description` prose; `None` when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Optional JSON `type` constraint (`Single` or `Multiple`); `None` on `$ref`, `oneOf`, `anyOf`, or unconstrained nodes.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub schema_type: Option<SchemaTypeSpec>,
    /// Optional exact `const` scalar value constraint; `None` when unconstrained.
    #[serde(rename = "const", default, skip_serializing_if = "Option::is_none")]
    pub const_value: Option<SchemaLiteral>,
    /// Optional JSON Schema `default` scalar value annotation; `None` when omitted.
    #[serde(rename = "default", default, deserialize_with = "deserialize_present_literal", skip_serializing_if = "Option::is_none")]
    pub default_value: Option<SchemaLiteral>,
    /// Closed set of allowed `enum` scalar values (omitted when empty).
    #[serde(rename = "enum", default, skip_serializing_if = "Vec::is_empty")]
    pub enum_values: Vec<SchemaLiteral>,
    /// Deterministically sorted object property schemas keyed by JSON property name (omitted when empty).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, SchemaNode>,
    /// Property names that must be present on matching JSON objects (omitted when empty).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required: Vec<String>,
    /// Policy or value schema governing object keys absent from `properties`; `None` leaves `additionalProperties` unspecified.
    #[serde(rename = "additionalProperties", default, skip_serializing_if = "Option::is_none")]
    pub additional_properties: Option<AdditionalProperties>,
    /// Element schema for homogeneous `"array"` instances; `None` for non-array schemas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<Box<SchemaNode>>,
    /// Inclusive minimum element count (`minItems`) for arrays; `None` when unbounded below.
    #[serde(rename = "minItems", default, skip_serializing_if = "Option::is_none")]
    pub min_items: Option<u64>,
    /// Inclusive maximum element count (`maxItems`) for arrays; `None` when unbounded above.
    #[serde(rename = "maxItems", default, skip_serializing_if = "Option::is_none")]
    pub max_items: Option<u64>,
    /// Inclusive numeric lower bound (`minimum`); `None` when unbounded below.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum: Option<SchemaLiteral>,
    /// Inclusive numeric upper bound (`maximum`); `None` when unbounded above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum: Option<SchemaLiteral>,
    /// Inclusive minimum UTF-8 character length (`minLength`) for strings; `None` when unbounded.
    #[serde(rename = "minLength", default, skip_serializing_if = "Option::is_none")]
    pub min_length: Option<u64>,
    /// Inclusive maximum length (`maxLength`) for strings; `None` when unbounded.
    #[serde(rename = "maxLength", default, skip_serializing_if = "Option::is_none")]
    pub max_length: Option<u64>,
    /// Optional ECMA-262 regular expression `pattern` constraint for strings; `None` when unconstrained.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// Optional semantic `format` annotation (for example `"date-time"` or `"uri"`); `None` when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// Exclusive union (`oneOf`) requiring instances to match exactly one sub-schema (omitted when empty).
    #[serde(rename = "oneOf", default, skip_serializing_if = "Vec::is_empty")]
    pub one_of: Vec<SchemaNode>,
    /// Inclusive union (`anyOf`) requiring instances to match at least one sub-schema (omitted when empty).
    #[serde(rename = "anyOf", default, skip_serializing_if = "Vec::is_empty")]
    pub any_of: Vec<SchemaNode>,
}

/// Alias emphasizing object-level JSON Schema nodes.
pub type SchemaObject = SchemaNode;

impl SchemaNode {
    /// Attach `$schema` dialect URI to this schema node.
    #[must_use]
    pub fn with_schema_uri(mut self, uri: impl Into<String>) -> Self {
        self.schema = Some(uri.into());
        self
    }

    /// Attach `$id` URI to this schema node.
    #[must_use]
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Attach human-readable `title` metadata to this schema node.
    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Attach human-readable `description` metadata to this schema node.
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Insert a named definition under `$defs`.
    #[must_use]
    pub fn with_def(mut self, name: impl Into<String>, schema: SchemaNode) -> Self {
        self.defs.insert(name.into(), schema);
        self
    }

    /// Set a boolean JSON Schema `default` annotation.
    #[must_use]
    pub fn with_default_bool(mut self, value: bool) -> Self {
        self.default_value = Some(SchemaLiteral::Bool(value));
        self
    }

    /// Set an integer JSON Schema `default` annotation.
    #[must_use]
    pub fn with_default_i64(mut self, value: i64) -> Self {
        self.default_value = Some(SchemaLiteral::Integer(value));
        self
    }

    /// Set a floating-point JSON Schema `default` annotation.
    #[must_use]
    pub fn with_default_f64(mut self, value: f64) -> Self {
        self.default_value = Some(SchemaLiteral::Number(value));
        self
    }

    /// Set a string JSON Schema `default` annotation.
    #[must_use]
    pub fn with_default_str(mut self, value: impl Into<String>) -> Self {
        self.default_value = Some(SchemaLiteral::String(value.into()));
        self
    }

    /// Set a `null` JSON Schema `default` annotation.
    #[must_use]
    pub fn with_default_null(mut self) -> Self {
        self.default_value = Some(SchemaLiteral::Null);
        self
    }

    /// Set inclusive integer lower bound `minimum`.
    #[must_use]
    pub fn with_minimum_i64(mut self, min: i64) -> Self {
        self.minimum = Some(SchemaLiteral::Integer(min));
        self
    }

    /// Set inclusive numeric lower bound `minimum`.
    #[must_use]
    pub fn with_minimum_f64(mut self, min: f64) -> Self {
        self.minimum = Some(SchemaLiteral::Number(min));
        self
    }

    /// Set inclusive integer upper bound `maximum`.
    #[must_use]
    pub fn with_maximum_i64(mut self, max: i64) -> Self {
        self.maximum = Some(SchemaLiteral::Integer(max));
        self
    }

    /// Set inclusive numeric upper bound `maximum`.
    #[must_use]
    pub fn with_maximum_f64(mut self, max: f64) -> Self {
        self.maximum = Some(SchemaLiteral::Number(max));
        self
    }

    /// Set `minLength` on string schemas.
    #[must_use]
    pub fn with_min_length(mut self, min_length: u64) -> Self {
        self.min_length = Some(min_length);
        self
    }

    /// Set `maxLength` on string schemas.
    #[must_use]
    pub fn with_max_length(mut self, max_length: u64) -> Self {
        self.max_length = Some(max_length);
        self
    }

    /// Set string regex `pattern` constraint.
    #[must_use]
    pub fn with_pattern(mut self, pattern: impl Into<String>) -> Self {
        self.pattern = Some(pattern.into());
        self
    }

    /// Set string `format` annotation (e.g. `"date-time"` or `"uri"`).
    #[must_use]
    pub fn with_format(mut self, format: impl Into<String>) -> Self {
        self.format = Some(format.into());
        self
    }
}

/// Types able to describe their serialized JSON structure via Draft 2020-12 [`SchemaNode`].
pub trait JsonSchema {
    /// Canonical schema definition key suitable for `#/$defs/<name>`.
    fn schema_name() -> &'static str;

    /// Construct the Draft 2020-12 [`SchemaNode`] describing `Self`.
    fn json_schema() -> SchemaNode;
}

/// Build a `"type": "string"` schema.
#[must_use]
pub fn string_schema() -> SchemaNode {
    SchemaNode { schema_type: Some(SchemaTypeSpec::Single(SchemaType::String)), ..SchemaNode::default() }
}

/// Build a `"type": "boolean"` schema.
#[must_use]
pub fn bool_schema() -> SchemaNode {
    SchemaNode { schema_type: Some(SchemaTypeSpec::Single(SchemaType::Boolean)), ..SchemaNode::default() }
}

/// Build a `"type": "number"` schema.
#[must_use]
pub fn number_schema() -> SchemaNode {
    SchemaNode { schema_type: Some(SchemaTypeSpec::Single(SchemaType::Number)), ..SchemaNode::default() }
}

/// Build a `"type": "integer"` schema.
#[must_use]
pub fn integer_schema() -> SchemaNode {
    SchemaNode { schema_type: Some(SchemaTypeSpec::Single(SchemaType::Integer)), ..SchemaNode::default() }
}

/// Build a `"type": "null"` schema.
#[must_use]
pub fn null_schema() -> SchemaNode {
    SchemaNode { schema_type: Some(SchemaTypeSpec::Single(SchemaType::Null)), ..SchemaNode::default() }
}

/// Build a `"type": "array"` schema with element `items`.
#[must_use]
pub fn array_schema(items: SchemaNode) -> SchemaNode {
    SchemaNode { schema_type: Some(SchemaTypeSpec::Single(SchemaType::Array)), items: Some(Box::new(items)), ..SchemaNode::default() }
}

/// Build a `"type": "string"` schema constrained to a fixed set of `enum` string literals.
#[must_use]
pub fn enum_schema(variants: &[&str]) -> SchemaNode {
    SchemaNode {
        schema_type: Some(SchemaTypeSpec::Single(SchemaType::String)),
        enum_values: variants.iter().map(|v| SchemaLiteral::String((*v).to_owned())).collect(),
        ..SchemaNode::default()
    }
}

/// Build a schema matching an exact constant string literal (`type: "string"`, `const: value`).
#[must_use]
pub fn const_string_schema(value: &str) -> SchemaNode {
    SchemaNode {
        schema_type: Some(SchemaTypeSpec::Single(SchemaType::String)),
        const_value: Some(SchemaLiteral::String(value.to_owned())),
        ..SchemaNode::default()
    }
}

/// Build a schema matching an exact constant integer literal (`type: "integer"`, `const: value`).
#[must_use]
pub fn const_integer_schema(value: i64) -> SchemaNode {
    SchemaNode {
        schema_type: Some(SchemaTypeSpec::Single(SchemaType::Integer)),
        const_value: Some(SchemaLiteral::Integer(value)),
        ..SchemaNode::default()
    }
}

/// Build an internal JSON Pointer reference (`$ref: "#/$defs/<def_name>"`).
#[must_use]
pub fn ref_schema(def_name: &str) -> SchemaNode {
    SchemaNode { schema_ref: Some(format!("#/$defs/{def_name}")), ..SchemaNode::default() }
}

/// Build a `type: "object"` schema with explicit properties, required field list, and `additionalProperties` policy.
#[must_use]
pub fn object_schema(properties: Vec<(&str, SchemaNode)>, required: &[&str], additional_properties: bool) -> SchemaNode {
    let mut prop_map = BTreeMap::new();
    for (name, schema) in properties {
        prop_map.insert(name.to_owned(), schema);
    }
    SchemaNode {
        schema_type: Some(SchemaTypeSpec::Single(SchemaType::Object)),
        properties: prop_map,
        required: required.iter().map(|r| (*r).to_owned()).collect(),
        additional_properties: Some(AdditionalProperties::Allowed(additional_properties)),
        ..SchemaNode::default()
    }
}

/// Build an unconstrained-keys JSON dictionary schema (`type: "object"` with typed `additionalProperties`).
#[must_use]
pub fn map_schema(value_schema: SchemaNode) -> SchemaNode {
    SchemaNode {
        schema_type: Some(SchemaTypeSpec::Single(SchemaType::Object)),
        additional_properties: Some(AdditionalProperties::Schema(Box::new(value_schema))),
        ..SchemaNode::default()
    }
}

/// Wrap `inner` to allow `null` (using `[type, "null"]` for plain primitives or `anyOf` for `$ref`/enums/unions).
#[must_use]
pub fn nullable_schema(mut inner: SchemaNode) -> SchemaNode {
    let can_widen_type = inner.schema_ref.is_none()
        && inner.one_of.is_empty()
        && inner.any_of.is_empty()
        && inner.enum_values.is_empty()
        && inner.const_value.is_none();
    if can_widen_type {
        match inner.schema_type.take() {
            Some(SchemaTypeSpec::Single(SchemaType::Null)) => {
                inner.schema_type = Some(SchemaTypeSpec::Single(SchemaType::Null));
                return inner;
            }
            Some(SchemaTypeSpec::Single(kind)) => {
                inner.schema_type = Some(SchemaTypeSpec::Multiple(vec![kind, SchemaType::Null]));
                return inner;
            }
            Some(SchemaTypeSpec::Multiple(mut kinds)) => {
                if !kinds.contains(&SchemaType::Null) {
                    kinds.push(SchemaType::Null);
                }
                inner.schema_type = Some(SchemaTypeSpec::Multiple(kinds));
                return inner;
            }
            None => {}
        }
    }
    any_of_schema(vec![inner, null_schema()])
}

/// Combine mutually exclusive sub-schemas with `oneOf`.
#[must_use]
pub fn one_of_schema(variants: Vec<SchemaNode>) -> SchemaNode {
    SchemaNode { one_of: variants, ..SchemaNode::default() }
}

/// Combine sub-schemas with `anyOf`.
#[must_use]
pub fn any_of_schema(variants: Vec<SchemaNode>) -> SchemaNode {
    SchemaNode { any_of: variants, ..SchemaNode::default() }
}

impl JsonSchema for String {
    fn schema_name() -> &'static str {
        "string"
    }

    fn json_schema() -> SchemaNode {
        string_schema()
    }
}

impl JsonSchema for bool {
    fn schema_name() -> &'static str {
        "boolean"
    }

    fn json_schema() -> SchemaNode {
        bool_schema()
    }
}

impl JsonSchema for f64 {
    fn schema_name() -> &'static str {
        "number"
    }

    fn json_schema() -> SchemaNode {
        number_schema()
    }
}

impl JsonSchema for f32 {
    fn schema_name() -> &'static str {
        "number"
    }

    fn json_schema() -> SchemaNode {
        number_schema()
    }
}

impl JsonSchema for u32 {
    fn schema_name() -> &'static str {
        "u32"
    }

    fn json_schema() -> SchemaNode {
        integer_schema().with_minimum_i64(0).with_maximum_i64(i64::from(u32::MAX))
    }
}

impl JsonSchema for u64 {
    fn schema_name() -> &'static str {
        "u64"
    }

    fn json_schema() -> SchemaNode {
        integer_schema().with_minimum_i64(0)
    }
}

impl JsonSchema for usize {
    fn schema_name() -> &'static str {
        "usize"
    }

    fn json_schema() -> SchemaNode {
        integer_schema().with_minimum_i64(0)
    }
}

impl JsonSchema for i64 {
    fn schema_name() -> &'static str {
        "i64"
    }

    fn json_schema() -> SchemaNode {
        integer_schema()
    }
}

impl<T: JsonSchema> JsonSchema for Vec<T> {
    fn schema_name() -> &'static str {
        "array"
    }

    fn json_schema() -> SchemaNode {
        array_schema(T::json_schema())
    }
}

impl<T: JsonSchema> JsonSchema for Option<T> {
    fn schema_name() -> &'static str {
        T::schema_name()
    }

    fn json_schema() -> SchemaNode {
        nullable_schema(T::json_schema())
    }
}

impl<T: JsonSchema> JsonSchema for BTreeMap<String, T> {
    fn schema_name() -> &'static str {
        "map"
    }

    fn json_schema() -> SchemaNode {
        map_schema(T::json_schema())
    }
}

#[cfg(test)]
mod tests {
    use super::{SchemaLiteral, SchemaNode, bool_schema, integer_schema, nullable_schema, number_schema, string_schema};

    #[test]
    fn schema_node_default_builders_serialize_and_round_trip_all_literals() {
        let bare = string_schema();
        let bare_json = serde_json::to_value(&bare).expect("serialize bare string schema");
        assert!(bare_json.get("default").is_none(), "omitted default must not serialize");
        assert_eq!(serde_json::from_value::<SchemaNode>(bare_json).expect("deserialize bare"), bare);

        let cases = [
            (bool_schema().with_default_bool(false), serde_json::json!(false), SchemaLiteral::Bool(false)),
            (integer_schema().with_default_i64(300), serde_json::json!(300), SchemaLiteral::Integer(300)),
            (number_schema().with_default_f64(1.5), serde_json::json!(1.5), SchemaLiteral::Number(1.5)),
            (string_schema().with_default_str("en"), serde_json::json!("en"), SchemaLiteral::String(String::from("en"))),
            (nullable_schema(string_schema()).with_default_null(), serde_json::Value::Null, SchemaLiteral::Null),
        ];
        for (node, expected_json, expected_lit) in cases {
            assert_eq!(node.default_value, Some(expected_lit));
            let val = serde_json::to_value(&node).expect("serialize SchemaNode with default");
            assert_eq!(val.get("default"), Some(&expected_json));
            let decoded: SchemaNode = serde_json::from_value(val).expect("round-trip SchemaNode with default");
            assert_eq!(decoded, node);
        }
    }
}

//! The shape of a JSON value: what a contract promises about it, in the words
//! of JSON Schema (`type`, `properties`, `required`, `items`, `enum` and the
//! keywords that limit a value).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use super::samples::is_free;

/// Keywords that tell a reader something and refuse no value.
const NOTES: [&str; 6] = [
    "description",
    "title",
    "default",
    "examples",
    "deprecated",
    "$comment",
];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shape {
    /// The JSON types the value has.
    pub types: BTreeSet<String>,
    /// The strings it is one of; `None` for any string.
    pub words: Option<BTreeSet<String>>,
    pub properties: BTreeMap<String, Shape>,
    /// The properties that are always there.
    pub required: BTreeSet<String>,
    pub items: Option<Box<Shape>>,
    /// Every other keyword, each of which refuses some value.
    pub limits: BTreeMap<String, Value>,
}

/// The JSON type of `value`.
fn type_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(number) if number.is_f64() => "number",
        Value::Number(_) => "integer",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

impl Shape {
    pub fn has(&self, kind: &str) -> bool {
        self.types.contains(kind)
    }

    /// The shape of the values a writer wrote.
    pub fn written<'a>(values: impl IntoIterator<Item = &'a Value>) -> Self {
        values
            .into_iter()
            .map(Self::of_one)
            .reduce(Self::or)
            .unwrap_or_default()
    }

    fn of_one(value: &Value) -> Self {
        let mut shape = Self {
            types: BTreeSet::from([type_of(value).to_string()]),
            ..Self::default()
        };
        match value {
            Value::String(text) if !is_free(text) => {
                shape.words = Some(BTreeSet::from([text.clone()]));
            }
            Value::Array(items) if !items.is_empty() => {
                shape.items = Some(Box::new(Self::written(items)));
            }
            Value::Object(fields) => {
                shape.required = fields.keys().cloned().collect();
                shape.properties = fields
                    .iter()
                    .map(|(name, value)| (name.clone(), Self::of_one(value)))
                    .collect();
            }
            _ => {}
        }
        shape
    }

    /// The shape of a value that has this shape or `other`.
    fn or(mut self, other: Self) -> Self {
        let objects = (self.has("object"), other.has("object"));
        let strings = (self.has("string"), other.has("string"));
        self.required = match objects {
            (true, true) => self
                .required
                .intersection(&other.required)
                .cloned()
                .collect(),
            (true, false) => self.required,
            (false, _) => other.required,
        };
        self.words = match strings {
            (true, true) => self.words.zip(other.words).map(|(mut words, more)| {
                words.extend(more);
                words
            }),
            (true, false) => self.words,
            (false, _) => other.words,
        };
        self.types.extend(other.types);
        if self.has("object") && self.has("string") {
            // An enum: the object's one field is the variant it is now.
            self.required.clear();
        }
        for (name, theirs) in other.properties {
            let merged = match self.properties.remove(&name) {
                Some(ours) => ours.or(theirs),
                None => theirs,
            };
            self.properties.insert(name, merged);
        }
        self.items = match (self.items, other.items) {
            (Some(ours), Some(theirs)) => Some(Box::new(ours.or(*theirs))),
            (ours, theirs) => ours.or(theirs),
        };
        self
    }

    /// The shape a reader takes, found by handing it `samples` with one thing
    /// changed at a time: a field left out, a `null`, a number out of range.
    /// Panics when the reader refuses a sample as it is.
    pub fn read(samples: &[Value], accepts: &dyn Fn(&Value) -> bool) -> Self {
        for sample in samples {
            assert!(accepts(sample), "the reader refuses the sample {sample}");
        }
        let mut shape = Self::written(samples);
        shape.probe("", samples, accepts);
        shape
    }

    fn probe(&mut self, pointer: &str, samples: &[Value], accepts: &dyn Fn(&Value) -> bool) {
        // Whether the reader takes a sample that has `changed` where it had a
        // value of type `kind`.
        let takes = |kind: Option<&str>, changed: Value| {
            samples.iter().any(|sample| {
                let mut sample = sample.clone();
                match sample.pointer_mut(pointer) {
                    Some(value) if kind.is_none_or(|kind| type_of(value) == kind) => {
                        *value = changed.clone();
                        accepts(&sample)
                    }
                    _ => false,
                }
            })
        };
        if takes(None, Value::Null) {
            self.types.insert("null".to_string());
        }
        if self.has("integer") {
            if takes(Some("integer"), json!(1.5)) {
                self.types.insert("number".to_string());
            }
            if !takes(Some("integer"), json!(u64::MAX)) {
                let highest = [
                    i64::MAX as u64,
                    u32::MAX.into(),
                    i32::MAX as u64,
                    u16::MAX.into(),
                    i16::MAX as u64,
                    u8::MAX.into(),
                    i8::MAX as u64,
                ]
                .into_iter()
                .find(|bound| takes(Some("integer"), json!(bound)));
                self.limits.insert("maximum".to_string(), json!(highest));
            }
            if !takes(Some("integer"), json!(i64::MIN)) {
                let lowest = [i32::MIN.into(), i16::MIN.into(), i8::MIN.into(), 0_i64]
                    .into_iter()
                    .find(|bound| takes(Some("integer"), json!(bound)));
                self.limits.insert("minimum".to_string(), json!(lowest));
            }
        }
        self.required.retain(|name| {
            !samples.iter().any(|sample| {
                let mut sample = sample.clone();
                let removed = sample
                    .pointer_mut(pointer)
                    .and_then(Value::as_object_mut)
                    .and_then(|fields| fields.remove(name));
                removed.is_some() && accepts(&sample)
            })
        });
        for (name, property) in &mut self.properties {
            let name = name.replace('~', "~0").replace('/', "~1");
            property.probe(&format!("{pointer}/{name}"), samples, accepts);
        }
        if let Some(items) = &mut self.items {
            items.probe(&format!("{pointer}/0"), samples, accepts);
        }
    }

    /// Takes over each limit of `other` on a place this shape leaves open.
    pub fn limit_as(&mut self, other: &Self) {
        for (keyword, limit) in &other.limits {
            self.limits
                .entry(keyword.clone())
                .or_insert_with(|| limit.clone());
        }
        for (name, property) in &mut self.properties {
            if let Some(other) = other.properties.get(name) {
                property.limit_as(other);
            }
        }
        if let (Some(items), Some(other)) = (&mut self.items, &other.items) {
            items.limit_as(other);
        }
    }

    /// The places under `at` that held no value in any sample, so that a change
    /// there would not be seen.
    pub fn unknown_places(&self, at: &str) -> Vec<String> {
        let mut places = Vec::new();
        if self.types.iter().all(|kind| kind == "null")
            || (self.has("array") && self.items.is_none())
        {
            places.push(at.to_string());
        }
        for (name, property) in &self.properties {
            places.extend(property.unknown_places(&format!("{at}.{name}")));
        }
        if let Some(items) = &self.items {
            places.extend(items.unknown_places(&format!("{at}[]")));
        }
        places
    }

    /// The shape a JSON schema describes. Panics on a schema that is not made
    /// of the keywords' own types.
    pub fn from_schema(schema: &Value) -> Self {
        let texts = |value: &Value| -> BTreeSet<String> {
            match value {
                Value::Array(values) => values
                    .iter()
                    .map(|value| {
                        value
                            .as_str()
                            .map_or_else(|| value.to_string(), str::to_string)
                    })
                    .collect(),
                Value::String(text) => BTreeSet::from([text.clone()]),
                other => panic!("expected a name or a list of names, got {other}"),
            }
        };
        let mut shape = Self::default();
        let keywords = schema
            .as_object()
            .unwrap_or_else(|| panic!("a schema is an object, got {schema}"));
        for (keyword, value) in keywords {
            match keyword.as_str() {
                "type" => shape.types = texts(value),
                "enum" => shape.words = Some(texts(value)),
                "required" => shape.required = texts(value),
                "items" => shape.items = Some(Box::new(Self::from_schema(value))),
                "properties" => {
                    shape.properties = value
                        .as_object()
                        .unwrap_or_else(|| panic!("properties is an object, got {value}"))
                        .iter()
                        .map(|(name, property)| (name.clone(), Self::from_schema(property)))
                        .collect();
                }
                "additionalProperties" if value == &Value::Bool(true) => {}
                note if NOTES.contains(&note) => {}
                _ => {
                    shape.limits.insert(keyword.clone(), value.clone());
                }
            }
        }
        shape
    }

    /// The JSON schema [`Shape::from_schema`] reads this shape from.
    pub fn to_schema(&self) -> Value {
        let mut schema: Map<String, Value> = self.limits.clone().into_iter().collect();
        let types: Vec<&String> = self.types.iter().collect();
        match types.as_slice() {
            [] => {}
            [only] => {
                schema.insert("type".to_string(), json!(only));
            }
            several => {
                schema.insert("type".to_string(), json!(several));
            }
        }
        if let Some(words) = &self.words {
            schema.insert("enum".to_string(), json!(words));
        }
        if !self.properties.is_empty() {
            let properties: Map<String, Value> = self
                .properties
                .iter()
                .map(|(name, property)| (name.clone(), property.to_schema()))
                .collect();
            schema.insert("properties".to_string(), Value::Object(properties));
        }
        if !self.required.is_empty() {
            schema.insert("required".to_string(), json!(self.required));
        }
        if let Some(items) = &self.items {
            schema.insert("items".to_string(), items.to_schema());
        }
        Value::Object(schema)
    }
}

mod tests {
    use std::collections::BTreeMap;

    use serde::{Deserialize, Serialize};
    use serde_json::json;

    use super::super::samples::samples;
    use super::Shape;

    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Mode {
        Fast,
        Slow { by: u8 },
    }

    #[derive(Serialize, Deserialize)]
    struct Probe {
        id: u32,
        code: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        #[serde(default)]
        tags: Vec<String>,
        modes: Vec<Mode>,
        by_name: BTreeMap<String, bool>,
    }

    /// What is measured of a type is what serde makes of it: the fields that
    /// may be left out, the ones that may be null, the ranges and the variants.
    #[test]
    fn the_shape_of_a_type_is_what_its_reader_takes_and_its_writer_writes() {
        let values: Vec<_> = samples(|sampler| sampler.make::<Probe>())
            .iter()
            .map(|probe| serde_json::to_value(probe).unwrap())
            .collect();
        let read = Shape::read(&values, &|value| {
            serde_json::from_value::<Probe>(value.clone()).is_ok()
        });
        let mode = json!({
            "type": ["object", "string"],
            "enum": ["fast"],
            "properties": { "slow": {
                "type": "object",
                "properties": { "by": { "type": "integer", "minimum": 0, "maximum": 255 } },
                "required": ["by"],
            } },
        });
        let mut expected = json!({
            "type": "object",
            "properties": {
                "id": { "type": "integer", "minimum": 0, "maximum": u32::MAX },
                "code": { "type": ["integer", "null"], "minimum": i32::MIN, "maximum": i32::MAX },
                "note": { "type": ["null", "string"] },
                "tags": { "type": "array", "items": { "type": "string" } },
                "modes": { "type": "array", "items": mode },
                "by_name": { "type": "object", "properties": { "sample": { "type": "boolean" } } },
            },
            "required": ["by_name", "id", "modes"],
        });
        assert_eq!(read.to_schema(), expected);
        assert_eq!(Shape::from_schema(&expected), read);

        // The writer leaves only `note` out, and never writes it as null.
        let mut written = Shape::written(&values);
        written.limit_as(&read);
        expected["properties"]["note"] = json!({ "type": "string" });
        expected["required"] = json!(["by_name", "code", "id", "modes", "tags"]);
        assert_eq!(written.to_schema(), expected);
        assert_eq!(written.unknown_places("probe"), Vec::<String>::new());
    }

    #[test]
    fn a_place_no_sample_holds_a_value_at_is_named() {
        let shape = Shape::written([&json!({ "a": null, "b": [{ "c": [] }] })]);
        assert_eq!(shape.unknown_places("x"), ["x.a", "x.b[].c"]);
    }
}

//! The shape of a JSON value: what a contract promises about it, in the words
//! of JSON Schema (`type`, `properties`, `required`, `items`, `enum` and the
//! keywords that limit a value).

use std::collections::{BTreeMap, BTreeSet};

use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::samples::{is_free, is_like};

/// Keywords that tell a reader something and refuse no value.
const NOTES: [&str; 6] = [
    "description",
    "title",
    "default",
    "examples",
    "deprecated",
    "$comment",
];

/// A field no type has.
const UNKNOWN: &str = "not_a_field";

/// The limit of a string that is not any string and not one of a fixed list:
/// one text the reader takes where it refuses [`super::samples::FREE`].
pub const TEXT_LIKE: &str = "textLike";

/// Reads a value, or says why it cannot.
pub type Reader<'a> = dyn Fn(&Value) -> Result<(), String> + 'a;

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

/// The [`Reader`] that reads a value as `T`.
pub fn read_as<T: DeserializeOwned>(value: &Value) -> Result<(), String> {
    serde_json::from_value::<T>(value.clone())
        .map(drop)
        .map_err(|err| err.to_string())
}

/// The pointer of every field and element in `value`, in the order they are
/// read in: a frame's `type` says what the rest is read as, so it is first.
fn places_in(value: &Value) -> Vec<String> {
    let mut parts: Vec<(String, &Value)> = match value {
        Value::Object(fields) => fields
            .iter()
            .map(|(name, value)| (name.replace('~', "~0").replace('/', "~1"), value))
            .collect(),
        Value::Array(items) => (0..).map(|at: usize| at.to_string()).zip(items).collect(),
        _ => Vec::new(),
    };
    parts.sort_by_key(|(step, _)| step != "type");
    let mut places = Vec::new();
    for (step, part) in parts {
        places.push(format!("/{step}"));
        let inner = places_in(part);
        places.extend(inner.iter().map(|place| format!("/{step}{place}")));
    }
    places
}

/// `value` without the field or element at `place`.
fn without(value: &Value, place: &str) -> Value {
    let mut value = value.clone();
    let (parent, step) = place.rsplit_once('/').unwrap();
    match value.pointer_mut(parent) {
        Some(Value::Object(fields)) => {
            fields.remove(&step.replace("~1", "/").replace("~0", "~"));
        }
        Some(Value::Array(items)) => {
            items.remove(step.parse().unwrap());
        }
        _ => {}
    }
    value
}

/// Whether the place `inner` is `place` or inside it.
pub fn is_within(inner: &str, place: &str) -> bool {
    inner
        .strip_prefix(place)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?']))
}

/// What `reader` takes of `sample`: all of it, or what is left without each
/// place it refuses and what cannot be without that place; `None` when that is
/// all of it. Also says each place refused, and why.
fn what_is_taken(sample: &Value, reader: &Reader) -> (Option<Value>, Vec<String>) {
    let mut sample = sample.clone();
    let mut refusals = Vec::new();
    // The place last taken out.
    let mut out: Option<String> = None;
    loop {
        let Err(why) = reader(&sample) else {
            return (Some(sample), refusals);
        };
        let is_missed = why.starts_with("missing field");
        let place = match &out {
            Some(out) if is_missed => out.rsplit_once('/').map(|(parent, _)| parent.to_string()),
            // A reader stops at the first place it refuses, so taking out a
            // later one changes nothing. An earlier one may be missed.
            _ => places_in(&sample)
                .into_iter()
                .rfind(|place| reader(&without(&sample, place)).as_ref() != Err(&why)),
        };
        let Some(place) = place.filter(|place| !place.is_empty()) else {
            if out.is_none() || !is_missed {
                refusals.push(format!("{why}, in {sample}"));
            }
            return (None, refusals);
        };
        if !out.is_some_and(|out| is_within(&out, &place)) {
            let refused = sample.pointer(&place).unwrap_or_default();
            refusals.push(format!("{place} refuses {refused}: {why}"));
        }
        sample = without(&sample, &place);
        out = Some(place);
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
            Value::String(text) if is_like(text) => {
                shape.limits.insert(TEXT_LIKE.to_string(), json!(text));
            }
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
        // The one limit of a written value is the text its string is like.
        self.limits = match strings {
            (true, true) => {
                let same = |keyword: &String, limit: &mut Value| {
                    other.limits.get(keyword) == Some(&*limit)
                };
                self.limits.retain(same);
                self.limits
            }
            (true, false) => self.limits,
            (false, _) => other.limits,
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

    /// The shape `reader` takes, found by handing it `samples` with one thing
    /// changed at a time: a field left out or not known, a `null`, a number out
    /// of range, a longer or shorter list.
    /// Also says what it refuses of the samples and why; the shape is then
    /// without it. `None` when nothing it takes is left.
    pub fn read(samples: &[Value], reader: &Reader) -> (Option<Self>, Vec<String>) {
        let mut taken = Vec::new();
        let mut refusals = BTreeSet::new();
        for sample in samples {
            let (rest, refused) = what_is_taken(sample, reader);
            taken.extend(rest);
            refusals.extend(refused);
        }
        let shape = (!taken.is_empty()).then(|| {
            let mut shape = Self::written(&taken);
            shape.probe("", &taken, reader);
            shape
        });
        (shape, refusals.into_iter().collect())
    }

    fn probe(&mut self, pointer: &str, samples: &[Value], reader: &Reader) {
        let accepts = |value: &Value| reader(value).is_ok();
        // What the reader says of each sample `change` can be made to at this
        // place.
        let changed = |change: &dyn Fn(&mut Value) -> bool| -> Vec<Result<(), String>> {
            let changed = samples.iter().cloned().filter_map(|mut sample| {
                let is_changed = sample.pointer_mut(pointer).is_some_and(change);
                is_changed.then_some(sample)
            });
            changed.map(|sample| reader(&sample)).collect()
        };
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
                let lowest = [i32::MIN.into(), i16::MIN.into(), i8::MIN.into(), 0_i64, 1]
                    .into_iter()
                    .find(|bound| takes(Some("integer"), json!(bound)));
                self.limits.insert("minimum".to_string(), json!(lowest));
            }
        }
        if self.has("object") {
            let answers = changed(&|value| {
                let fields = value.as_object_mut();
                fields.is_some_and(|fields| fields.insert(UNKNOWN.to_string(), json!(1)).is_none())
            });
            // An enum's object refuses a second field too, for being one of
            // its variants. Saying so on every enum would tell a reader of the
            // baseline nothing, so only a type that refuses the name counts.
            let refusal = format!("unknown field `{UNKNOWN}`");
            let is_refusal = |answer: &Result<(), String>| {
                answer.as_ref().is_err_and(|why| why.contains(&refusal))
            };
            if answers.iter().any(is_refusal) {
                self.limits
                    .insert("additionalProperties".to_string(), json!(false));
            }
        }
        if self.has("array") {
            let longest = samples
                .iter()
                .filter_map(|sample| sample.pointer(pointer)?.as_array())
                .map(Vec::len)
                .max()
                .unwrap_or_default();
            let of_longest = |change: fn(&mut Vec<Value>)| {
                changed(&|value| {
                    let items = value.as_array_mut();
                    items
                        .filter(|items| items.len() == longest && longest > 0)
                        .map(change)
                        .is_some()
                })
            };
            let longer = of_longest(|items| items.extend(items.last().cloned()));
            let shorter = of_longest(|items| drop(items.pop()));
            for (keyword, answers) in [("maxItems", longer), ("minItems", shorter)] {
                if !answers.is_empty() && answers.iter().all(Result::is_err) {
                    self.limits.insert(keyword.to_string(), json!(longest));
                }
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
            property.probe(&format!("{pointer}/{name}"), samples, reader);
        }
        if let Some(items) = &mut self.items {
            items.probe(&format!("{pointer}/0"), samples, reader);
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

    /// Adds null to each field this shape does not require and `reads` takes a
    /// null for.
    pub fn null_as(&mut self, reads: &Self) {
        for (name, property) in &mut self.properties {
            let Some(reads) = reads.properties.get(name) else {
                continue;
            };
            if reads.has("null") && !self.required.contains(name) {
                property.types.insert("null".to_string());
            }
            property.null_as(reads);
        }
        if let (Some(items), Some(reads)) = (&mut self.items, &reads.items) {
            items.null_as(reads);
        }
    }

    /// This shape without the limits of any place in it.
    pub fn without_limits(&self) -> Self {
        let mut shape = self.clone();
        shape.limits.clear();
        for property in shape.properties.values_mut() {
            *property = property.without_limits();
        }
        shape.items = shape.items.map(|items| Box::new(items.without_limits()));
        shape
    }

    /// The JSON pointer of every string in a value of this shape; an element
    /// of a list is its first.
    pub fn string_places(&self) -> Vec<String> {
        let mut places = Vec::new();
        if self.has("string") {
            places.push(String::new());
        }
        let properties = self
            .properties
            .iter()
            .map(|(name, property)| (name.as_str(), property));
        let items = self.items.iter().map(|items| ("0", &**items));
        for (step, shape) in properties.chain(items) {
            for place in shape.string_places() {
                places.push(format!("/{step}{place}"));
            }
        }
        places
    }

    /// The shape at the place a pointer of [`Shape::string_places`] names.
    pub fn at(&self, pointer: &str) -> Option<&Self> {
        pointer
            .split('/')
            .skip(1)
            .try_fold(self, |shape, step| match &shape.items {
                Some(items) if step == "0" => Some(&**items),
                _ => shape.properties.get(step),
            })
    }

    /// As [`Shape::at`], to change it.
    pub fn at_mut(&mut self, pointer: &str) -> Option<&mut Self> {
        pointer
            .split('/')
            .skip(1)
            .try_fold(self, |shape, step| match &mut shape.items {
                Some(items) if step == "0" => Some(&mut **items),
                _ => shape.properties.get_mut(step),
            })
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
    use serde_json::{Value, json};

    use super::super::samples::samples;
    use super::{Shape, is_within, read_as};

    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Mode {
        Fast,
        Slow { by: u8 },
    }

    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Pixel {
        rgb: [u8; 3],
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
        pixel: Pixel,
    }

    /// What is measured of a type is what serde makes of it: the fields that
    /// may be left out, the ones that may be null, the ranges, the variants, a list
    /// of one length and an object that takes no other field.
    #[test]
    fn the_shape_of_a_type_is_what_its_reader_takes_and_its_writer_writes() {
        let values: Vec<_> = samples(|sampler| sampler.make::<Probe>("probe"))
            .values
            .iter()
            .map(|probe| serde_json::to_value(probe).unwrap())
            .collect();
        let (read, refusals) = Shape::read(&values, &read_as::<Probe>);
        assert_eq!(refusals, [""; 0]);
        let read = read.unwrap();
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
                "pixel": {
                    "type": "object",
                    "properties": { "rgb": {
                        "type": "array",
                        "minItems": 3,
                        "maxItems": 3,
                        "items": { "type": "integer", "minimum": 0, "maximum": 255 },
                    } },
                    "required": ["rgb"],
                    "additionalProperties": false,
                },
            },
            "required": ["by_name", "id", "modes", "pixel"],
        });
        assert_eq!(read.to_schema(), expected);
        assert_eq!(Shape::from_schema(&expected), read);

        // The writer leaves only `note` out, and never writes it as null.
        let mut written = Shape::written(&values);
        written.limit_as(&read);
        expected["properties"]["note"] = json!({ "type": "string" });
        expected["required"] = json!(["by_name", "code", "id", "modes", "pixel", "tags"]);
        assert_eq!(written.to_schema(), expected);
        assert_eq!(written.unknown_places("probe"), Vec::<String>::new());
    }

    /// An argument that may be left out may be null as its type reads it; the
    /// schema of one that must be there says nothing of it.
    #[test]
    fn a_null_is_taken_over_only_for_what_may_be_left_out() {
        let text = json!({ "type": "string" });
        let or_null = json!({ "type": ["null", "string"] });
        let list = |of: &Value, more: &Value, required: Value| {
            Shape::from_schema(&json!({ "type": "array", "items": {
                "type": "object", "properties": { "a": of, "b": more, "c": text },
                "required": required,
            } }))
        };
        let mut says = list(&text, &text, json!(["b"]));
        says.null_as(&list(&or_null, &or_null, json!([])));
        assert_eq!(says, list(&or_null, &text, json!(["b"])));
    }

    /// What a reader refuses of a sample is said, place by place, and costs the
    /// shape nothing but itself.
    #[test]
    fn a_refused_place_is_said_and_the_rest_is_measured() {
        #[derive(Deserialize)]
        struct Reads {
            #[serde(rename = "a")]
            _a: Option<u8>,
            #[serde(rename = "b")]
            _b: Option<Vec<Mode>>,
            #[serde(rename = "c")]
            _c: Option<u8>,
            #[serde(rename = "d")]
            _d: String,
        }
        let read = |sample| Shape::read(&[sample], &read_as::<Reads>);

        // `by` is needed in its variant, which goes with it.
        let (shape, refusals) = read(json!({
            "a": "sample", "b": [{ "slow": { "by": 300 } }, "fast"], "c": 1, "d": "sample",
        }));
        assert_eq!(
            refusals,
            [
                "/a refuses \"sample\": invalid type: string \"sample\", expected u8",
                "/b/0/slow/by refuses 300: invalid value: integer `300`, expected u8",
            ]
        );
        assert_eq!(
            shape,
            read(json!({ "b": ["fast"], "c": 1, "d": "sample" })).0
        );
        assert!(shape.is_some());

        // What is read before the refused place, and needed, is not blamed.
        let (shape, refusals) = read(json!({
            "b": [{ "slow": { "by": 1 } }], "c": "sample", "d": "sample",
        }));
        assert_eq!(
            refusals,
            ["/c refuses \"sample\": invalid type: string \"sample\", expected u8"]
        );
        let rest = json!({ "b": [{ "slow": { "by": 1 } }], "d": "sample" });
        assert_eq!(shape, read(rest).0);

        let (shape, refusals) = read(json!({ "d": 1 }));
        assert_eq!(shape, None);
        assert_eq!(
            refusals,
            ["/d refuses 1: invalid type: integer `1`, expected a string"]
        );
    }

    #[test]
    fn a_refused_field_of_a_tagged_frame_is_said_and_not_its_type() {
        #[derive(Deserialize)]
        #[serde(tag = "type")]
        enum Frame {
            #[serde(rename = "hello")]
            Hello {
                #[serde(rename = "a")]
                _a: Option<u8>,
                #[serde(rename = "b")]
                _b: String,
            },
        }
        let sample = json!({ "type": "hello", "a": "sample", "b": "sample" });
        let (shape, refusals) = Shape::read(&[sample], &read_as::<Frame>);
        assert!(shape.is_some_and(|shape| shape.required.contains("b")));
        assert_eq!(
            refusals,
            ["/a refuses \"sample\": invalid type: string \"sample\", expected u8"]
        );
    }

    #[test]
    fn a_place_is_within_itself_and_what_holds_it() {
        assert!(is_within("/a/b", "/a") && is_within("/a?/b", "/a") && is_within("/a", "/a"));
        assert!(!is_within("/ab", "/a") && !is_within("/a", "/a/b"));
    }

    #[test]
    fn every_string_is_a_place_at_any_depth() {
        let mut shape = Shape::written([&json!({
            "a": "sample", "b": [{ "c": "word", "d": 1 }], "e": ["sample"],
        })]);
        let places = shape.string_places();
        assert_eq!(places, ["/a", "/b/0/c", "/e/0"]);
        for place in &places {
            let at = shape.at(place).cloned();
            assert!(at.as_ref().is_some_and(|at| at.has("string")), "{place}");
            assert_eq!(shape.at_mut(place).cloned(), at);
        }
        assert_eq!(shape.at("/b/0/x"), None);
    }

    #[test]
    fn a_place_no_sample_holds_a_value_at_is_named() {
        let shape = Shape::written([&json!({ "a": null, "b": [{ "c": [] }] })]);
        assert_eq!(shape.unknown_places("x"), ["x.a", "x.b[].c"]);
    }
}

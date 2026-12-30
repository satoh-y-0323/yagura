//! Sample values of any type that derives `Deserialize`, made by reading the
//! type from a deserializer that answers every question itself. A field or a
//! variant added to a type is therefore in its samples without naming it here.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use serde::de::value::Error;
use serde::de::{
    DeserializeOwned, DeserializeSeed, Deserializer, EnumAccess, Error as _, IntoDeserializer,
    MapAccess, SeqAccess, VariantAccess, Visitor,
};
use serde_json::{Map, Value, json};

/// The text of a string that may be any string, and the key of a map that may
/// have any key. Every other string in a sample is one of a fixed list.
pub const FREE: &str = "sample";

/// The same for a single character.
const FREE_CHAR: char = '*';

/// Whether `text` stands for any string.
pub fn is_free(text: &str) -> bool {
    text == FREE || text.chars().eq([FREE_CHAR])
}

/// Makes the values of one sample.
///
/// Every place with a choice -- an option, a list, a flag, an enum -- takes
/// its choices in turn, one a sample.
#[derive(Default)]
pub struct Sampler {
    made: Cell<usize>,
    /// For each place with a choice: the turns taken, and how many there are.
    turns: RefCell<BTreeMap<String, (usize, usize)>>,
}

/// Values of `build` that together hold, at every place, every variant of an
/// enum, a present and an absent option, a filled and an empty list, and a
/// flag set and not set.
pub fn samples<T>(build: impl Fn(&Sampler) -> T) -> Vec<T> {
    let sampler = Sampler::default();
    let mut all = Vec::new();
    loop {
        sampler.made.set(0);
        all.push(build(&sampler));
        let turns = sampler.turns.borrow();
        if turns.values().all(|(taken, choices)| taken >= choices) {
            return all;
        }
    }
}

impl Sampler {
    /// A value of `T`. Panics for a type whose `Deserialize` cannot be led by
    /// its questions alone (one tagged inside its own object, or flattened):
    /// the caller writes such a value out and makes its fields.
    pub fn make<T: DeserializeOwned>(&self) -> T {
        self.make_with_json().0
    }

    /// A value of `T` and the JSON it was read from.
    pub fn make_with_json<T: DeserializeOwned>(&self) -> (T, Value) {
        let nth = self.made.replace(self.made.get() + 1);
        let mut json = Value::Null;
        let node = Node {
            sampler: self,
            at: nth.to_string(),
            json: &mut json,
        };
        let made = T::deserialize(node).unwrap_or_else(|err| {
            panic!(
                "cannot make a sample of {}, write one out: {err}",
                std::any::type_name::<T>()
            )
        });
        (made, json)
    }

    /// Which of the `choices` at the place `at` has its turn.
    fn turn(&self, at: &str, choices: usize) -> usize {
        let mut turns = self.turns.borrow_mut();
        let (taken, _) = turns.entry(at.to_string()).or_insert((0, choices));
        let turn = *taken % choices.max(1);
        *taken += 1;
        turn
    }
}

/// The deserializer of one place in a sample.
struct Node<'a> {
    sampler: &'a Sampler,
    at: String,
    json: &'a mut Value,
}

impl<'a> Node<'a> {
    fn child<'b>(&self, name: &str, json: &'b mut Value) -> Node<'b>
    where
        'a: 'b,
    {
        Node {
            sampler: self.sampler,
            at: format!("{}/{name}", self.at),
            json,
        }
    }

    /// Whether the option or list here holds something, or the flag is set.
    fn is_filled(&self) -> bool {
        self.sampler.turn(&self.at, 2) == 0
    }
}

macro_rules! one_of_each_number {
    ($($read:ident $visit:ident $value:expr;)*) => {$(
        fn $read<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            *self.json = json!($value);
            visitor.$visit($value)
        }
    )*};
}

impl<'de> Deserializer<'de> for Node<'_> {
    type Error = Error;

    one_of_each_number! {
        deserialize_i8 visit_i8 1;
        deserialize_i16 visit_i16 1;
        deserialize_i32 visit_i32 1;
        deserialize_i64 visit_i64 1;
        deserialize_u8 visit_u8 1;
        deserialize_u16 visit_u16 1;
        deserialize_u32 visit_u32 1;
        deserialize_u64 visit_u64 1;
        deserialize_f32 visit_f32 1.5;
        deserialize_f64 visit_f64 1.5;
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let flag = self.is_filled();
        *self.json = Value::Bool(flag);
        visitor.visit_bool(flag)
    }

    fn deserialize_char<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        *self.json = json!(FREE_CHAR);
        visitor.visit_char(FREE_CHAR)
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        *self.json = json!(FREE);
        visitor.visit_str(FREE)
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_str(visitor)
    }

    /// A string: what a field that takes any JSON value is given.
    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_str(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(mut self, visitor: V) -> Result<V::Value, Error> {
        if !self.is_filled() {
            *self.json = Value::Null;
            return visitor.visit_none();
        }
        // What the option holds is a place of its own, with its own turns.
        self.at.push('?');
        visitor.visit_some(self)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let len = usize::from(self.is_filled());
        self.deserialize_tuple(len, visitor)
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Error> {
        let mut elements = Vec::new();
        let made = visitor.visit_seq(Elements {
            node: &self,
            left: len,
            json: &mut elements,
        })?;
        *self.json = Value::Array(elements);
        Ok(made)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let names: &[&str] = if self.is_filled() { &[FREE] } else { &[] };
        self.object(names, visitor)
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.object(fields, visitor)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        let turn = self.sampler.turn(&self.at, variants.len());
        let variant = variants
            .get(turn)
            .ok_or_else(|| Error::custom("an enum without variants"))?;
        visitor.visit_enum(Variant {
            node: self,
            variant,
        })
    }

    serde::forward_to_deserialize_any! {
        bytes byte_buf unit unit_struct tuple_struct identifier ignored_any
    }
}

impl Node<'_> {
    fn object<'de, V: Visitor<'de>>(self, names: &[&str], visitor: V) -> Result<V::Value, Error> {
        let mut fields = Map::new();
        let made = visitor.visit_map(Fields {
            node: &self,
            names: names.iter(),
            current: "",
            json: &mut fields,
        })?;
        *self.json = Value::Object(fields);
        Ok(made)
    }
}

struct Elements<'a, 'n> {
    node: &'a Node<'n>,
    left: usize,
    json: &'a mut Vec<Value>,
}

impl<'de> SeqAccess<'de> for Elements<'_, '_> {
    type Error = Error;

    fn next_element_seed<S: DeserializeSeed<'de>>(
        &mut self,
        seed: S,
    ) -> Result<Option<S::Value>, Error> {
        if self.left == 0 {
            return Ok(None);
        }
        self.left -= 1;
        let mut json = Value::Null;
        let made = seed.deserialize(self.node.child("[]", &mut json))?;
        self.json.push(json);
        Ok(Some(made))
    }
}

struct Fields<'a, 'n> {
    node: &'a Node<'n>,
    names: std::slice::Iter<'a, &'a str>,
    current: &'a str,
    json: &'a mut Map<String, Value>,
}

impl<'de> MapAccess<'de> for Fields<'_, '_> {
    type Error = Error;

    fn next_key_seed<S: DeserializeSeed<'de>>(
        &mut self,
        seed: S,
    ) -> Result<Option<S::Value>, Error> {
        let Some(name) = self.names.next() else {
            return Ok(None);
        };
        self.current = name;
        seed.deserialize((*name).into_deserializer()).map(Some)
    }

    fn next_value_seed<S: DeserializeSeed<'de>>(&mut self, seed: S) -> Result<S::Value, Error> {
        let mut json = Value::Null;
        let made = seed.deserialize(self.node.child(self.current, &mut json))?;
        self.json.insert(self.current.to_string(), json);
        Ok(made)
    }
}

struct Variant<'a> {
    node: Node<'a>,
    variant: &'static str,
}

impl<'de> EnumAccess<'de> for Variant<'_> {
    type Error = Error;
    type Variant = Self;

    fn variant_seed<S: DeserializeSeed<'de>>(self, seed: S) -> Result<(S::Value, Self), Error> {
        let variant = seed.deserialize(self.variant.into_deserializer())?;
        Ok((variant, self))
    }
}

impl Variant<'_> {
    /// Reads what the variant holds and writes it under the variant's name.
    fn held<T>(self, read: impl FnOnce(Node<'_>) -> Result<T, Error>) -> Result<T, Error> {
        let mut json = Value::Null;
        let made = read(self.node.child(self.variant, &mut json))?;
        *self.node.json = json!({ self.variant: json });
        Ok(made)
    }
}

impl<'de> VariantAccess<'de> for Variant<'_> {
    type Error = Error;

    fn unit_variant(self) -> Result<(), Error> {
        *self.node.json = json!(self.variant);
        Ok(())
    }

    fn newtype_variant_seed<S: DeserializeSeed<'de>>(self, seed: S) -> Result<S::Value, Error> {
        self.held(|node| seed.deserialize(node))
    }

    fn tuple_variant<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Error> {
        self.held(|node| node.deserialize_tuple(len, visitor))
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.held(|node| node.object(fields, visitor))
    }
}

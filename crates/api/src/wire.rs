//! How answers are read and edits are written.
//!
//! A server may omit a field, send null, or send a number as text, and none of that may cost the
//! user a screen. An edit has to go back whole, because these applications replace the resource
//! with what a PUT contains. So every record remembers the fields this app does not know and
//! which known ones were null or missing, and writes them back the way they came.

use std::collections::BTreeMap;
use std::fmt;
use std::marker::PhantomData;

use serde::de::value::{MapAccessDeserializer, SeqAccessDeserializer};
use serde::de::{DeserializeSeed, Deserializer, Error as _, MapAccess, SeqAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value};

/// What was found where a value was expected.
pub enum Found<T> {
    Value(T),
    Null,
    /// Something of another type, kept so that an edit returns it untouched.
    Odd(Value),
}

/// A type a record's field can have. Reading fails only on broken JSON.
pub trait Field: Sized + Default {
    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<Found<Self>, D::Error>;
    fn is_default(&self) -> bool;
}

struct Seed<T>(PhantomData<T>);

impl<'de, T: Field> DeserializeSeed<'de> for Seed<T> {
    type Value = Found<T>;

    fn deserialize<D: Deserializer<'de>>(self, from: D) -> Result<Found<T>, D::Error> {
        T::read(from)
    }
}

/// The next value of an object, for the code the `record!` macro writes.
pub fn next<'de, T: Field, A: MapAccess<'de>>(map: &mut A) -> Result<Found<T>, A::Error> {
    map.next_value_seed(Seed(PhantomData))
}

/// The visitor methods of every scalar: anything else is `Odd`.
macro_rules! odd_or_null {
    ($($rest:ident)*) => {
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a value")
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(Found::Null)
        }
        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(Found::Null)
        }
        fn visit_some<D: Deserializer<'de>>(self, from: D) -> Result<Self::Value, D::Error> {
            from.deserialize_any(self)
        }
        $(odd_or_null!(@ $rest);)*
    };
    (@ map) => {
        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
            Value::deserialize(MapAccessDeserializer::new(map)).map(Found::Odd)
        }
    };
    (@ seq) => {
        fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
            Value::deserialize(SeqAccessDeserializer::new(seq)).map(Found::Odd)
        }
    };
    (@ bool) => {
        fn visit_bool<E>(self, value: bool) -> Result<Self::Value, E> {
            Ok(Found::Odd(value.into()))
        }
    };
    (@ number) => {
        fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E> {
            Ok(Found::Odd(value.into()))
        }
        fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E> {
            Ok(Found::Odd(value.into()))
        }
        fn visit_f64<E>(self, value: f64) -> Result<Self::Value, E> {
            Ok(Found::Odd(value.into()))
        }
    };
    (@ str) => {
        fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
            Ok(Found::Odd(value.into()))
        }
    };
}

impl Field for i64 {
    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<Found<Self>, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Found<i64>;
            odd_or_null!(map seq);
            fn visit_bool<E>(self, value: bool) -> Result<Self::Value, E> {
                Ok(Found::Value(value.into()))
            }
            fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E> {
                Ok(Found::Value(value))
            }
            fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E> {
                Ok(Found::Value(i64::try_from(value).unwrap_or(i64::MAX)))
            }
            fn visit_f64<E>(self, value: f64) -> Result<Self::Value, E> {
                Ok(Found::Value(value as i64))
            }
            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
                Ok(match value.trim().parse() {
                    Ok(number) => Found::Value(number),
                    Err(_) => Found::Odd(value.into()),
                })
            }
        }
        from.deserialize_any(V)
    }

    fn is_default(&self) -> bool {
        *self == 0
    }
}

impl Field for f64 {
    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<Found<Self>, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Found<f64>;
            odd_or_null!(map seq bool);
            fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E> {
                Ok(Found::Value(value as f64))
            }
            fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E> {
                Ok(Found::Value(value as f64))
            }
            fn visit_f64<E>(self, value: f64) -> Result<Self::Value, E> {
                Ok(Found::Value(value))
            }
            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
                Ok(match value.trim().trim_end_matches('%').trim().parse() {
                    Ok(number) if f64::is_finite(number) => Found::Value(number),
                    _ => Found::Odd(value.into()),
                })
            }
        }
        from.deserialize_any(V)
    }

    fn is_default(&self) -> bool {
        *self == 0.0
    }
}

impl Field for bool {
    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<Found<Self>, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Found<bool>;
            odd_or_null!(map seq);
            fn visit_bool<E>(self, value: bool) -> Result<Self::Value, E> {
                Ok(Found::Value(value))
            }
            fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E> {
                Ok(Found::Value(value != 0))
            }
            fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E> {
                Ok(Found::Value(value != 0))
            }
            fn visit_f64<E>(self, value: f64) -> Result<Self::Value, E> {
                Ok(Found::Value(value != 0.0))
            }
            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
                Ok(match value.trim() {
                    text if text.eq_ignore_ascii_case("true") => Found::Value(true),
                    text if text.eq_ignore_ascii_case("false") => Found::Value(false),
                    _ => Found::Odd(value.into()),
                })
            }
        }
        from.deserialize_any(V)
    }

    fn is_default(&self) -> bool {
        !self
    }
}

impl Field for String {
    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<Found<Self>, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Found<String>;
            odd_or_null!(map seq);
            fn visit_bool<E>(self, value: bool) -> Result<Self::Value, E> {
                Ok(Found::Value(value.to_string()))
            }
            fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E> {
                Ok(Found::Value(value.to_string()))
            }
            fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E> {
                Ok(Found::Value(value.to_string()))
            }
            fn visit_f64<E>(self, value: f64) -> Result<Self::Value, E> {
                Ok(Found::Value(value.to_string()))
            }
            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
                Ok(Found::Value(value.to_owned()))
            }
            fn visit_string<E>(self, value: String) -> Result<Self::Value, E> {
                Ok(Found::Value(value))
            }
        }
        from.deserialize_any(V)
    }

    fn is_default(&self) -> bool {
        self.is_empty()
    }
}

impl Field for Value {
    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<Found<Self>, D::Error> {
        Ok(match Value::deserialize(from)? {
            Value::Null => Found::Null,
            value => Found::Value(value),
        })
    }

    fn is_default(&self) -> bool {
        self.is_null()
    }
}

impl<T: Field> Field for Option<T> {
    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<Found<Self>, D::Error> {
        Ok(match T::read(from)? {
            Found::Value(value) => Found::Value(Some(value)),
            Found::Null => Found::Null,
            Found::Odd(value) => Found::Odd(value),
        })
    }

    fn is_default(&self) -> bool {
        self.is_none()
    }
}

impl<T: Field> Field for Box<T> {
    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<Found<Self>, D::Error> {
        Ok(match T::read(from)? {
            Found::Value(value) => Found::Value(Box::new(value)),
            Found::Null => Found::Null,
            Found::Odd(value) => Found::Odd(value),
        })
    }

    fn is_default(&self) -> bool {
        (**self).is_default()
    }
}

/// Reads the rest of a list and counts what was not a `T`.
fn elements<'de, T: Field, A: SeqAccess<'de>>(mut seq: A) -> Result<(Vec<T>, usize), A::Error> {
    let mut items = Vec::with_capacity(seq.size_hint().unwrap_or(0).min(4096));
    let mut skipped = 0;
    while let Some(found) = seq.next_element_seed(Seed::<T>(PhantomData))? {
        match found {
            Found::Value(item) => items.push(item),
            Found::Null | Found::Odd(_) => skipped += 1,
        }
    }
    Ok((items, skipped))
}

impl<T: Field> Field for Vec<T> {
    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<Found<Self>, D::Error> {
        struct V<T>(PhantomData<T>);
        impl<'de, T: Field> Visitor<'de> for V<T> {
            type Value = Found<Vec<T>>;
            odd_or_null!(map bool number str);
            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
                elements(seq).map(|(items, _)| Found::Value(items))
            }
        }
        from.deserialize_any(V(PhantomData))
    }

    fn is_default(&self) -> bool {
        self.is_empty()
    }
}

impl<T: Field> Field for BTreeMap<String, T> {
    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<Found<Self>, D::Error> {
        struct V<T>(PhantomData<T>);
        impl<'de, T: Field> Visitor<'de> for V<T> {
            type Value = Found<BTreeMap<String, T>>;
            odd_or_null!(seq bool number str);
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut read = BTreeMap::new();
                while let Some(key) = map.next_key::<String>()? {
                    if let Found::Value(value) = next(&mut map)? {
                        read.insert(key, value);
                    }
                }
                Ok(Found::Value(read))
            }
        }
        from.deserialize_any(V(PhantomData))
    }

    fn is_default(&self) -> bool {
        self.is_empty()
    }
}

/// An object, for the `Field` of a record.
pub fn object<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    from: D,
) -> Result<Found<T>, D::Error> {
    struct V<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for V<T> {
        type Value = Found<T>;
        odd_or_null!(seq bool number str);
        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
            T::deserialize(MapAccessDeserializer::new(map)).map(Found::Value)
        }
    }
    from.deserialize_any(V(PhantomData))
}

/// What a record received besides the values of its known fields.
#[derive(Clone, Default, PartialEq)]
pub struct Rest {
    /// Fields this app does not know, and known ones with a value of an unexpected type.
    unknown: Map<String, Value>,
    /// One bit for each known field that was sent.
    seen: u128,
    null: u128,
}

impl Rest {
    pub fn put<T>(&mut self, index: usize, name: &str, field: &mut T, found: Found<T>) {
        self.seen |= 1 << index;
        match found {
            Found::Value(value) => *field = value,
            Found::Null => self.null |= 1 << index,
            Found::Odd(value) => {
                self.null |= 1 << index;
                self.unknown.insert(name.to_owned(), value);
            }
        }
    }

    pub fn keep(&mut self, name: String, value: Value) {
        self.unknown.insert(name, value);
    }

    /// A field the application sent and this app has no name for.
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.unknown.get(name)
    }

    pub fn write<T: Field + Serialize, M: SerializeMap>(
        &self,
        index: usize,
        name: &'static str,
        field: &T,
        map: &mut M,
    ) -> Result<(), M::Error> {
        let bit = 1 << index;
        if !field.is_default() || (self.seen & bit != 0 && self.null & bit == 0) {
            return map.serialize_entry(name, field);
        }
        if self.null & bit == 0 {
            return Ok(());
        }
        map.serialize_entry(name, self.unknown.get(name).unwrap_or(&Value::Null))
    }

    pub fn write_unknown<M: SerializeMap>(
        &self,
        known: &[&str],
        map: &mut M,
    ) -> Result<(), M::Error> {
        for (name, value) in &self.unknown {
            if !known.contains(&name.as_str()) {
                map.serialize_entry(name, value)?;
            }
        }
        Ok(())
    }
}

/// Unknown fields may hold secrets of a newer server version, so only their count is shown.
impl fmt::Debug for Rest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Rest({} unknown)", self.unknown.len())
    }
}

/// Where `name` is in `known`. Servers send fields in a stable order, so the search starts after
/// the last hit.
pub fn position(known: &[&str], name: &str, after: usize) -> Option<usize> {
    let (before, rest) = known.split_at(after.min(known.len()));
    let found = rest.iter().position(|known| *known == name);
    found
        .map(|index| index + before.len())
        .or_else(|| before.iter().position(|known| *known == name))
}

pub const fn camel_len(name: &str) -> usize {
    let bytes = name.as_bytes();
    let (mut index, mut length) = (0, 0);
    while index < bytes.len() {
        if bytes[index] != b'_' {
            length += 1;
        }
        index += 1;
    }
    length
}

pub const fn camel<const N: usize>(name: &str) -> [u8; N] {
    let bytes = name.as_bytes();
    let mut out = [0; N];
    let (mut index, mut length, mut upper) = (0, 0, false);
    while index < bytes.len() {
        if bytes[index] == b'_' {
            upper = true;
        } else {
            out[length] = if upper {
                bytes[index].to_ascii_uppercase()
            } else {
                bytes[index]
            };
            length += 1;
            upper = false;
        }
        index += 1;
    }
    out
}

/// A field's name in JSON: camel case, unless the record gives another.
macro_rules! wire_name {
    ($field:ident) => {{
        const NAME: &str = stringify!($field);
        const BYTES: [u8; $crate::wire::camel_len(NAME)] = $crate::wire::camel(NAME);
        const WIRE: &str = match core::str::from_utf8(&BYTES) {
            Ok(name) => name,
            Err(_) => NAME,
        };
        WIRE
    }};
    ($field:ident $wire:literal) => {
        $wire
    };
}

/// Declares records. A field is `name: Type` or, when JSON names it differently,
/// `name("wire"): Type`.
macro_rules! record {
    ($($(#[$meta:meta])* $name:ident { $($(#[$doc:meta])* $field:ident $(($wire:literal))? : $type:ty),* $(,)? })*) => {$(
        $(#[$meta])*
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct $name {
            $($(#[$doc])* pub $field: $type,)*
            /// What the server sent beyond these fields. An edit returns it unchanged.
            pub rest: $crate::wire::Rest,
        }

        impl $name {
            const FIELDS: &'static [&'static str] = &[$(wire_name!($field $($wire)?)),*];
        }

        const _: () = assert!($name::FIELDS.len() <= 128);

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
                struct V;
                impl<'de> serde::de::Visitor<'de> for V {
                    type Value = $name;
                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str("an object")
                    }
                    #[allow(unused_assignments)]
                    fn visit_map<A: serde::de::MapAccess<'de>>(
                        self,
                        mut map: A,
                    ) -> Result<$name, A::Error> {
                        let mut read = $name::default();
                        let mut after = 0;
                        while let Some(key) = map.next_key::<$crate::wire::Key<'de>>()? {
                            let Some(index) = $crate::wire::position($name::FIELDS, &key.0, after)
                            else {
                                let value = map.next_value()?;
                                read.rest.keep(key.0.into_owned(), value);
                                continue;
                            };
                            after = index + 1;
                            let mut at = 0;
                            $(
                                if at == index {
                                    let found = $crate::wire::next(&mut map)?;
                                    read.rest.put(index, &key.0, &mut read.$field, found);
                                    continue;
                                }
                                at += 1;
                            )*
                        }
                        Ok(read)
                    }
                }
                from.deserialize_map(V)
            }
        }

        impl serde::Serialize for $name {
            #[allow(unused_assignments)]
            fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
                use serde::ser::SerializeMap;
                let mut map = to.serialize_map(None)?;
                let mut index = 0;
                $(
                    self.rest.write(index, Self::FIELDS[index], &self.$field, &mut map)?;
                    index += 1;
                )*
                self.rest.write_unknown(Self::FIELDS, &mut map)?;
                map.end()
            }
        }

        impl $crate::wire::Field for $name {
            fn read<'de, D: serde::Deserializer<'de>>(
                from: D,
            ) -> Result<$crate::wire::Found<Self>, D::Error> {
                $crate::wire::object(from)
            }
            fn is_default(&self) -> bool {
                *self == Self::default()
            }
        }
    )*};
}

/// Declares enumerations that servers send as text. A value this app does not know is kept as
/// `Unlisted`, and none at all is `Unlisted` with an empty text.
macro_rules! names {
    ($($(#[$meta:meta])* $name:ident { $($(#[$doc:meta])* $variant:ident = $wire:literal),* $(,)? })*) => {$(
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Eq, Hash)]
        pub enum $name {
            $($(#[$doc])* $variant,)*
            Unlisted(Box<str>),
        }

        impl $name {
            /// The known values, in the application's own order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];

            pub fn as_str(&self) -> &str {
                match self {
                    $(Self::$variant => $wire,)*
                    Self::Unlisted(text) => text,
                }
            }

            /// Whether the server sent no value.
            pub fn is_unset(&self) -> bool {
                matches!(self, Self::Unlisted(text) if text.is_empty())
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::Unlisted(Box::from(""))
            }
        }

        impl From<&str> for $name {
            fn from(text: &str) -> Self {
                // Two applications may spell one name differently, so an exact match comes first.
                $(if text == $wire {
                    return Self::$variant;
                })*
                $(if text.eq_ignore_ascii_case($wire) {
                    return Self::$variant;
                })*
                Self::Unlisted(text.into())
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
                to.serialize_str(self.as_str())
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
                Ok(match <Self as $crate::wire::Field>::read(from)? {
                    $crate::wire::Found::Value(value) => value,
                    _ => Self::default(),
                })
            }
        }

        impl $crate::wire::Field for $name {
            fn read<'de, D: serde::Deserializer<'de>>(
                from: D,
            ) -> Result<$crate::wire::Found<Self>, D::Error> {
                use $crate::wire::Found;
                Ok(match <String as $crate::wire::Field>::read(from)? {
                    Found::Value(text) => Found::Value(Self::from(text.as_str())),
                    Found::Null => Found::Null,
                    Found::Odd(value) => Found::Odd(value),
                })
            }
            fn is_default(&self) -> bool {
                self.is_unset()
            }
        }
    )*};
}

pub(crate) use {names, record, wire_name};

/// An object's key, borrowed from the answer when it holds no escapes.
pub struct Key<'a>(pub std::borrow::Cow<'a, str>);

impl<'de> Deserialize<'de> for Key<'de> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Key<'de>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a key")
            }
            fn visit_borrowed_str<E>(self, key: &'de str) -> Result<Key<'de>, E> {
                Ok(Key(key.into()))
            }
            fn visit_str<E>(self, key: &str) -> Result<Key<'de>, E> {
                Ok(Key(key.to_owned().into()))
            }
            fn visit_string<E>(self, key: String) -> Result<Key<'de>, E> {
                Ok(Key(key.into()))
            }
        }
        from.deserialize_str(V)
    }
}

/// A whole answer that is a list. It reads a bare array as well as an object that holds the
/// array, because Bazarr uses both. Records of another type are skipped and counted.
#[derive(Clone, Debug, PartialEq)]
pub struct List<T> {
    pub items: Vec<T>,
    pub skipped: usize,
}

impl<T> Default for List<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            skipped: 0,
        }
    }
}

impl<T> std::ops::Deref for List<T> {
    type Target = Vec<T>;

    fn deref(&self) -> &Vec<T> {
        &self.items
    }
}

impl<T> std::ops::DerefMut for List<T> {
    fn deref_mut(&mut self) -> &mut Vec<T> {
        &mut self.items
    }
}

impl<T> IntoIterator for List<T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;

    fn into_iter(self) -> Self::IntoIter {
        self.items.into_iter()
    }
}

impl<'a, T> IntoIterator for &'a List<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.items.iter()
    }
}

impl<'de, T: Field> Deserialize<'de> for List<T> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct V<T>(PhantomData<T>);
        impl<'de, T: Field> Visitor<'de> for V<T> {
            type Value = List<T>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a list")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<List<T>, A::Error> {
                let (items, skipped) = elements(seq)?;
                if items.is_empty() && skipped > 0 {
                    return Err(A::Error::custom("no usable record in the list"));
                }
                Ok(List { items, skipped })
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<List<T>, A::Error> {
                let mut read = None;
                while let Some(key) = map.next_key::<Key<'de>>()? {
                    if matches!(&*key.0, "data" | "records") {
                        read = Some(map.next_value::<List<T>>()?);
                    } else {
                        map.next_value::<serde::de::IgnoredAny>()?;
                    }
                }
                read.ok_or_else(|| A::Error::custom("the answer holds no list"))
            }
        }
        from.deserialize_any(V(PhantomData))
    }
}

/// One page of a longer list.
#[derive(Clone, Debug, PartialEq)]
pub struct Page<T> {
    pub page: i64,
    pub page_size: i64,
    pub total: i64,
    pub records: Vec<T>,
    pub skipped: usize,
}

impl<T> Default for Page<T> {
    fn default() -> Self {
        Self {
            page: 1,
            page_size: 0,
            total: 0,
            records: Vec::new(),
            skipped: 0,
        }
    }
}

impl<T> Page<T> {
    /// Whether another page follows. Bazarr sends no page number: compare with `total` there. Counts skipped records, so that a malformed one does not end
    /// the list early.
    pub fn has_more(&self) -> bool {
        let sent = self.records.len() + self.skipped;
        sent > 0 && (self.page.max(1) - 1) * self.page_size + (sent as i64) < self.total
    }
}

impl<'de, T: Field> Deserialize<'de> for Page<T> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct V<T>(PhantomData<T>);
        impl<'de, T: Field> Visitor<'de> for V<T> {
            type Value = Page<T>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a page")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Page<T>, A::Error> {
                let mut read = Page::default();
                let mut found = false;
                while let Some(key) = map.next_key::<Key<'de>>()? {
                    let number = match &*key.0 {
                        "page" => &mut read.page,
                        "pageSize" => &mut read.page_size,
                        "totalRecords" | "total" => &mut read.total,
                        "records" | "data" => {
                            let list = map.next_value::<List<T>>()?;
                            (read.records, read.skipped) = (list.items, list.skipped);
                            found = true;
                            continue;
                        }
                        _ => {
                            map.next_value::<serde::de::IgnoredAny>()?;
                            continue;
                        }
                    };
                    if let Found::Value(value) = next(&mut map)? {
                        *number = value;
                    }
                }
                if !found {
                    return Err(A::Error::custom("the answer holds no records"));
                }
                read.total = read.total.max((read.records.len() + read.skipped) as i64);
                Ok(read)
            }
        }
        from.deserialize_map(V(PhantomData))
    }
}

/// A date as the server wrote it. The text goes back unchanged in an edit.
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct When(pub String);

impl When {
    /// Seconds since 1970. A text without an offset counts as UTC.
    pub fn seconds(&self) -> Option<i64> {
        parse_time(&self.0)
    }

    /// Whether the text names a day without a time.
    pub fn is_day(&self) -> bool {
        self.0.len() == 10 && self.seconds().is_some()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for When {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl From<&str> for When {
    fn from(text: &str) -> Self {
        Self(text.to_owned())
    }
}

impl Serialize for When {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&self.0)
    }
}

impl Field for When {
    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<Found<Self>, D::Error> {
        Ok(match String::read(from)? {
            Found::Value(text) => Found::Value(Self(text)),
            Found::Null => Found::Null,
            Found::Odd(value) => Found::Odd(value),
        })
    }

    fn is_default(&self) -> bool {
        self.0.is_empty()
    }
}

/// `2026-12-25`, `2026-12-25T10:00:00.123+01:00`, `2026-12-25 10:00:00`, Bazarr's
/// `12/25/26 10:00:00`, or seconds since 1970.
pub fn parse_time(text: &str) -> Option<i64> {
    let text = text.trim();
    let number = |part: &str| -> Option<i64> {
        (!part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| part.parse().ok())
            .flatten()
    };
    if let Some(seconds) = text.split('.').next().and_then(number) {
        return (text.len() >= 9).then_some(seconds);
    }
    let (day, clock) = match text.find(['T', ' ']) {
        Some(at) => (text.get(..at)?, text.get(at + 1..)?),
        None => (text, ""),
    };
    let (year, month, date) = if let Some((month, rest)) = day.split_once('/') {
        let (date, year) = rest.split_once('/')?;
        let year = number(year)?;
        let century = if year < 100 { 2000 } else { 0 };
        (year + century, number(month)?, number(date)?)
    } else {
        let mut parts = day.split('-');
        let read = (
            number(parts.next()?)?,
            number(parts.next()?)?,
            number(parts.next()?)?,
        );
        if parts.next().is_some() {
            return None;
        }
        read
    };
    if !(1..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&date) {
        return None;
    }
    let days = days_from_civil(year, month, date);
    if clock.is_empty() {
        return Some(days * 86400);
    }
    let (clock, offset) = match clock.find(['Z', 'z', '+', '-']) {
        Some(at) => (clock.get(..at)?, clock.get(at..)?),
        None => (clock, ""),
    };
    let mut parts = clock.split(':');
    let hour = number(parts.next()?.trim())?;
    let minute = number(parts.next()?.trim())?;
    let second = match parts.next() {
        Some(second) => number(second.split('.').next()?.trim())?,
        None => 0,
    };
    if hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let shift = match offset.as_bytes().first() {
        Some(sign @ (b'+' | b'-')) => {
            let digits = offset.get(1..)?.replace(':', "");
            let hours = number(digits.get(..2)?)?;
            let minutes = digits.get(2..4).and_then(number).unwrap_or(0);
            (hours * 3600 + minutes * 60) * if *sign == b'-' { -1 } else { 1 }
        }
        _ => 0,
    };
    Some(days * 86400 + hour * 3600 + minute * 60 + second - shift)
}

/// Days since 1970 of a date in the Gregorian calendar.
pub fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// The year, month and day of a number of days since 1970.
pub fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let of_era = days.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    (year + era * 400 + i64::from(month <= 2), month, day)
}

/// Seconds since 1970 as `2026-12-25T10:00:00Z`, the form every calendar and history query takes.
pub fn iso(seconds: i64) -> String {
    let (year, month, day) = civil_from_days(seconds.div_euclid(86400));
    let clock = seconds.rem_euclid(86400);
    let (hour, minute, second) = (clock / 3600, clock / 60 % 60, clock % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

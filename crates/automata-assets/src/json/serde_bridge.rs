//! Any serde type to and from [`Json`]: what tools see of the engine's own
//! types (Oberon's editor link sends scene entities this way).
//!
//! The mapping is serde's usual JSON one: structs and maps are objects,
//! sequences and tuples arrays, `None` and unit `null`, a unit enum variant
//! its name as a string, and any other variant an object with one key, the
//! variant's name (`{"Sphere": {"size": 0.5}}`). `f32` values are written
//! as their shortest decimal form, so `0.3` stays `0.3`. Reading is a
//! little forgiving: a whole number written as `3.0` fills an integer
//! field, and numeric map keys may come as strings (JSON keys always are).
//!
//! Errors name where they happened: `transform.position[1]: invalid type:
//! string "up", expected f32`.

use std::fmt;

use serde::de::{self, DeserializeOwned};
use serde::ser::{self, Serialize};

use super::Json;

/// A string as a unit enum variant's name (or a variant's key).
type StrDe<'a> = de::value::StrDeserializer<'a, JsonError>;

/// What went wrong converting, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonError {
    path: Vec<String>,
    message: String,
}

impl JsonError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            path: Vec::new(),
            message: message.into(),
        }
    }

    /// Puts `segment` (a field name, or `[3]`) in front of the path.
    fn inside(mut self, segment: String) -> Self {
        self.path.insert(0, segment);
        self
    }
}

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut path = String::new();
        for segment in &self.path {
            if !segment.starts_with('[') && !path.is_empty() {
                path.push('.');
            }
            path.push_str(segment);
        }
        if path.is_empty() {
            f.write_str(&self.message)
        } else {
            write!(f, "{path}: {}", self.message)
        }
    }
}

impl std::error::Error for JsonError {}

impl ser::Error for JsonError {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self::new(msg.to_string())
    }
}

impl de::Error for JsonError {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self::new(msg.to_string())
    }
}

/// `value` as JSON.
///
/// # Errors
///
/// A map key that isn't a string, number, bool or char, or the type's own
/// serialization error.
pub fn to_json<T: Serialize + ?Sized>(value: &T) -> Result<Json, JsonError> {
    value.serialize(Ser)
}

/// A `T` read from JSON.
///
/// # Errors
///
/// What doesn't fit `T`, with where it is.
pub fn from_json<T: DeserializeOwned>(value: &Json) -> Result<T, JsonError> {
    T::deserialize(De(value))
}

// --- serializing ------------------------------------------------------------

/// An `f32` as the `f64` its shortest decimal form reads as, so `0.3_f32`
/// isn't written `0.30000001192092896`.
fn short_f32(v: f32) -> f64 {
    if v.is_finite() {
        v.to_string().parse().unwrap_or(f64::from(v))
    } else {
        f64::from(v)
    }
}

fn int_u128(v: u128) -> Json {
    i64::try_from(v).map_or_else(
        |_| {
            #[allow(clippy::cast_precision_loss)] // past i64: approximate
            let f = v as f64;
            Json::Float(f)
        },
        Json::Int,
    )
}

fn int_i128(v: i128) -> Json {
    i64::try_from(v).map_or_else(
        |_| {
            #[allow(clippy::cast_precision_loss)] // past i64: approximate
            let f = v as f64;
            Json::Float(f)
        },
        Json::Int,
    )
}

struct Ser;

impl ser::Serializer for Ser {
    type Ok = Json;
    type Error = JsonError;
    type SerializeSeq = SeqSer;
    type SerializeTuple = SeqSer;
    type SerializeTupleStruct = SeqSer;
    type SerializeTupleVariant = VariantSeqSer;
    type SerializeMap = MapSer;
    type SerializeStruct = MapSer;
    type SerializeStructVariant = VariantMapSer;

    fn serialize_bool(self, v: bool) -> Result<Json, JsonError> {
        Ok(Json::Bool(v))
    }
    fn serialize_i8(self, v: i8) -> Result<Json, JsonError> {
        Ok(Json::Int(v.into()))
    }
    fn serialize_i16(self, v: i16) -> Result<Json, JsonError> {
        Ok(Json::Int(v.into()))
    }
    fn serialize_i32(self, v: i32) -> Result<Json, JsonError> {
        Ok(Json::Int(v.into()))
    }
    fn serialize_i64(self, v: i64) -> Result<Json, JsonError> {
        Ok(Json::Int(v))
    }
    fn serialize_i128(self, v: i128) -> Result<Json, JsonError> {
        Ok(int_i128(v))
    }
    fn serialize_u8(self, v: u8) -> Result<Json, JsonError> {
        Ok(Json::Int(v.into()))
    }
    fn serialize_u16(self, v: u16) -> Result<Json, JsonError> {
        Ok(Json::Int(v.into()))
    }
    fn serialize_u32(self, v: u32) -> Result<Json, JsonError> {
        Ok(Json::Int(v.into()))
    }
    fn serialize_u64(self, v: u64) -> Result<Json, JsonError> {
        Ok(int_u128(v.into()))
    }
    fn serialize_u128(self, v: u128) -> Result<Json, JsonError> {
        Ok(int_u128(v))
    }
    fn serialize_f32(self, v: f32) -> Result<Json, JsonError> {
        Ok(Json::Float(short_f32(v)))
    }
    fn serialize_f64(self, v: f64) -> Result<Json, JsonError> {
        Ok(Json::Float(v))
    }
    fn serialize_char(self, v: char) -> Result<Json, JsonError> {
        Ok(Json::Str(v.to_string()))
    }
    fn serialize_str(self, v: &str) -> Result<Json, JsonError> {
        Ok(Json::Str(v.to_string()))
    }
    fn serialize_bytes(self, v: &[u8]) -> Result<Json, JsonError> {
        Ok(Json::Arr(
            v.iter().map(|b| Json::Int((*b).into())).collect(),
        ))
    }
    fn serialize_none(self) -> Result<Json, JsonError> {
        Ok(Json::Null)
    }
    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<Json, JsonError> {
        value.serialize(self)
    }
    fn serialize_unit(self) -> Result<Json, JsonError> {
        Ok(Json::Null)
    }
    fn serialize_unit_struct(self, _name: &'static str) -> Result<Json, JsonError> {
        Ok(Json::Null)
    }
    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
    ) -> Result<Json, JsonError> {
        Ok(Json::Str(variant.to_string()))
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<Json, JsonError> {
        value.serialize(self)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<Json, JsonError> {
        let inner = value.serialize(Ser).map_err(|e| e.inside(variant.into()))?;
        Ok(Json::Obj(vec![(variant.to_string(), inner)]))
    }
    fn serialize_seq(self, len: Option<usize>) -> Result<SeqSer, JsonError> {
        Ok(SeqSer(Vec::with_capacity(len.unwrap_or(0))))
    }
    fn serialize_tuple(self, len: usize) -> Result<SeqSer, JsonError> {
        Ok(SeqSer(Vec::with_capacity(len)))
    }
    fn serialize_tuple_struct(self, _name: &'static str, len: usize) -> Result<SeqSer, JsonError> {
        Ok(SeqSer(Vec::with_capacity(len)))
    }
    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<VariantSeqSer, JsonError> {
        Ok(VariantSeqSer(variant, SeqSer(Vec::with_capacity(len))))
    }
    fn serialize_map(self, _len: Option<usize>) -> Result<MapSer, JsonError> {
        Ok(MapSer::default())
    }
    fn serialize_struct(self, _name: &'static str, _len: usize) -> Result<MapSer, JsonError> {
        Ok(MapSer::default())
    }
    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        _len: usize,
    ) -> Result<VariantMapSer, JsonError> {
        Ok(VariantMapSer(variant, MapSer::default()))
    }
}

struct SeqSer(Vec<Json>);

impl SeqSer {
    fn push<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), JsonError> {
        let i = self.0.len();
        self.0.push(
            value
                .serialize(Ser)
                .map_err(|e| e.inside(format!("[{i}]")))?,
        );
        Ok(())
    }
}

impl ser::SerializeSeq for SeqSer {
    type Ok = Json;
    type Error = JsonError;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), JsonError> {
        self.push(value)
    }
    fn end(self) -> Result<Json, JsonError> {
        Ok(Json::Arr(self.0))
    }
}

impl ser::SerializeTuple for SeqSer {
    type Ok = Json;
    type Error = JsonError;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), JsonError> {
        self.push(value)
    }
    fn end(self) -> Result<Json, JsonError> {
        Ok(Json::Arr(self.0))
    }
}

impl ser::SerializeTupleStruct for SeqSer {
    type Ok = Json;
    type Error = JsonError;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), JsonError> {
        self.push(value)
    }
    fn end(self) -> Result<Json, JsonError> {
        Ok(Json::Arr(self.0))
    }
}

struct VariantSeqSer(&'static str, SeqSer);

impl ser::SerializeTupleVariant for VariantSeqSer {
    type Ok = Json;
    type Error = JsonError;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), JsonError> {
        self.1.push(value).map_err(|e| e.inside(self.0.into()))
    }
    fn end(self) -> Result<Json, JsonError> {
        Ok(Json::Obj(vec![(self.0.to_string(), Json::Arr(self.1 .0))]))
    }
}

#[derive(Default)]
struct MapSer {
    pairs: Vec<(String, Json)>,
    key: Option<String>,
}

impl ser::SerializeMap for MapSer {
    type Ok = Json;
    type Error = JsonError;
    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), JsonError> {
        self.key = Some(match key.serialize(Ser)? {
            Json::Str(s) => s,
            Json::Int(i) => i.to_string(),
            Json::Float(f) => f.to_string(),
            Json::Bool(b) => b.to_string(),
            other => {
                return Err(JsonError::new(format!(
                    "a map key must be a string or a number, not {}",
                    other.dump()
                )))
            }
        });
        Ok(())
    }
    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), JsonError> {
        let key = self.key.take().unwrap_or_default();
        let value = value.serialize(Ser).map_err(|e| e.inside(key.clone()))?;
        self.pairs.push((key, value));
        Ok(())
    }
    fn end(self) -> Result<Json, JsonError> {
        Ok(Json::Obj(self.pairs))
    }
}

impl ser::SerializeStruct for MapSer {
    type Ok = Json;
    type Error = JsonError;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), JsonError> {
        let value = value.serialize(Ser).map_err(|e| e.inside(key.into()))?;
        self.pairs.push((key.to_string(), value));
        Ok(())
    }
    fn end(self) -> Result<Json, JsonError> {
        Ok(Json::Obj(self.pairs))
    }
}

struct VariantMapSer(&'static str, MapSer);

impl ser::SerializeStructVariant for VariantMapSer {
    type Ok = Json;
    type Error = JsonError;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), JsonError> {
        ser::SerializeStruct::serialize_field(&mut self.1, key, value)
            .map_err(|e| e.inside(self.0.into()))
    }
    fn end(self) -> Result<Json, JsonError> {
        Ok(Json::Obj(vec![(
            self.0.to_string(),
            Json::Obj(self.1.pairs),
        )]))
    }
}

// --- deserializing ----------------------------------------------------------

struct De<'a>(&'a Json);

/// A whole number written as a float (`3.0`), for integer fields.
fn whole(f: f64) -> Option<i64> {
    #[allow(clippy::cast_possible_truncation)] // checked to be whole and in range
    let i = f as i64;
    #[allow(clippy::cast_precision_loss, clippy::float_cmp)] // exact check
    (f.fract() == 0.0 && f.abs() < 9.0e15 && i as f64 == f).then_some(i)
}

impl De<'_> {
    fn integer<'de, V: de::Visitor<'de>>(self, visitor: V) -> Result<V::Value, JsonError> {
        match self.0 {
            Json::Float(f) => match whole(*f) {
                Some(i) => visitor.visit_i64(i),
                None => de::Deserializer::deserialize_any(self, visitor),
            },
            _ => de::Deserializer::deserialize_any(self, visitor),
        }
    }
}

macro_rules! integers {
    ($($name:ident)*) => {
        $(fn $name<V: de::Visitor<'de>>(self, visitor: V) -> Result<V::Value, JsonError> {
            self.integer(visitor)
        })*
    };
}

impl<'de> de::Deserializer<'de> for De<'_> {
    type Error = JsonError;

    fn deserialize_any<V: de::Visitor<'de>>(self, visitor: V) -> Result<V::Value, JsonError> {
        match self.0 {
            Json::Null => visitor.visit_unit(),
            Json::Bool(b) => visitor.visit_bool(*b),
            Json::Int(i) => visitor.visit_i64(*i),
            Json::Float(f) => visitor.visit_f64(*f),
            Json::Str(s) => visitor.visit_str(s),
            Json::Arr(items) => visitor.visit_seq(SeqDe {
                items: items.iter(),
                at: 0,
            }),
            Json::Obj(pairs) => visitor.visit_map(MapDe {
                pairs: pairs.iter(),
                value: None,
            }),
        }
    }

    integers!(deserialize_i8 deserialize_i16 deserialize_i32 deserialize_i64 deserialize_i128
              deserialize_u8 deserialize_u16 deserialize_u32 deserialize_u64 deserialize_u128);

    fn deserialize_option<V: de::Visitor<'de>>(self, visitor: V) -> Result<V::Value, JsonError> {
        match self.0 {
            Json::Null => visitor.visit_none(),
            _ => visitor.visit_some(self),
        }
    }

    fn deserialize_newtype_struct<V: de::Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, JsonError> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: de::Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, JsonError> {
        match self.0 {
            Json::Str(s) => visitor.visit_enum(StrDe::new(s)),
            Json::Obj(pairs) if pairs.len() == 1 => {
                let (variant, value) = &pairs[0];
                visitor
                    .visit_enum(EnumDe { variant, value })
                    .map_err(|e| e.inside(variant.clone()))
            }
            other => Err(JsonError::new(format!(
                "expected a {name} (a string, or an object with one key: one of {}), got {}",
                variants.join(", "),
                short(other)
            ))),
        }
    }

    fn deserialize_ignored_any<V: de::Visitor<'de>>(
        self,
        visitor: V,
    ) -> Result<V::Value, JsonError> {
        visitor.visit_unit()
    }

    serde::forward_to_deserialize_any! {
        bool f32 f64 char str string bytes byte_buf unit unit_struct seq tuple
        tuple_struct map struct identifier
    }
}

/// A value for an error message, cut short.
fn short(value: &Json) -> String {
    let text = value.dump();
    if text.chars().count() > 60 {
        format!("{}…", text.chars().take(60).collect::<String>())
    } else {
        text
    }
}

struct SeqDe<'a> {
    items: std::slice::Iter<'a, Json>,
    at: usize,
}

impl<'de> de::SeqAccess<'de> for SeqDe<'_> {
    type Error = JsonError;
    fn next_element_seed<T: de::DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, JsonError> {
        match self.items.next() {
            None => Ok(None),
            Some(item) => {
                let at = self.at;
                self.at += 1;
                seed.deserialize(De(item))
                    .map(Some)
                    .map_err(|e| e.inside(format!("[{at}]")))
            }
        }
    }
    fn size_hint(&self) -> Option<usize> {
        Some(self.items.len())
    }
}

struct MapDe<'a> {
    pairs: std::slice::Iter<'a, (String, Json)>,
    value: Option<(&'a str, &'a Json)>,
}

impl<'de> de::MapAccess<'de> for MapDe<'_> {
    type Error = JsonError;
    fn next_key_seed<K: de::DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, JsonError> {
        match self.pairs.next() {
            None => Ok(None),
            Some((k, v)) => {
                self.value = Some((k, v));
                seed.deserialize(KeyDe(k)).map(Some)
            }
        }
    }
    fn next_value_seed<V: de::DeserializeSeed<'de>>(
        &mut self,
        seed: V,
    ) -> Result<V::Value, JsonError> {
        let (key, value) = self
            .value
            .take()
            .ok_or_else(|| JsonError::new("a value without a key"))?;
        seed.deserialize(De(value))
            .map_err(|e| e.inside(key.to_string()))
    }
    fn size_hint(&self) -> Option<usize> {
        Some(self.pairs.len())
    }
}

/// An object's key: a string, or the number it spells for numeric keys.
struct KeyDe<'a>(&'a str);

macro_rules! key_numbers {
    ($($name:ident $visit:ident $ty:ty)*) => {
        $(fn $name<V: de::Visitor<'de>>(self, visitor: V) -> Result<V::Value, JsonError> {
            match self.0.parse::<$ty>() {
                Ok(n) => visitor.$visit(n),
                Err(_) => visitor.visit_str(self.0),
            }
        })*
    };
}

impl<'de> de::Deserializer<'de> for KeyDe<'_> {
    type Error = JsonError;

    fn deserialize_any<V: de::Visitor<'de>>(self, visitor: V) -> Result<V::Value, JsonError> {
        visitor.visit_str(self.0)
    }

    key_numbers!(deserialize_i8 visit_i64 i64 deserialize_i16 visit_i64 i64
                 deserialize_i32 visit_i64 i64 deserialize_i64 visit_i64 i64
                 deserialize_u8 visit_u64 u64 deserialize_u16 visit_u64 u64
                 deserialize_u32 visit_u64 u64 deserialize_u64 visit_u64 u64
                 deserialize_f32 visit_f64 f64 deserialize_f64 visit_f64 f64
                 deserialize_bool visit_bool bool);

    fn deserialize_enum<V: de::Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, JsonError> {
        visitor.visit_enum(StrDe::new(self.0))
    }

    fn deserialize_newtype_struct<V: de::Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, JsonError> {
        visitor.visit_newtype_struct(self)
    }

    serde::forward_to_deserialize_any! {
        i128 u128 char str string bytes byte_buf option unit unit_struct seq tuple
        tuple_struct map struct identifier ignored_any
    }
}

struct EnumDe<'a> {
    variant: &'a str,
    value: &'a Json,
}

impl<'de, 'a> de::EnumAccess<'de> for EnumDe<'a> {
    type Error = JsonError;
    type Variant = De<'a>;
    fn variant_seed<V: de::DeserializeSeed<'de>>(
        self,
        seed: V,
    ) -> Result<(V::Value, De<'a>), JsonError> {
        let variant = seed.deserialize(StrDe::new(self.variant))?;
        Ok((variant, De(self.value)))
    }
}

impl<'de> de::VariantAccess<'de> for De<'_> {
    type Error = JsonError;
    fn unit_variant(self) -> Result<(), JsonError> {
        match self.0 {
            Json::Null => Ok(()),
            other => Err(JsonError::new(format!(
                "this variant carries nothing, got {}",
                short(other)
            ))),
        }
    }
    fn newtype_variant_seed<T: de::DeserializeSeed<'de>>(
        self,
        seed: T,
    ) -> Result<T::Value, JsonError> {
        seed.deserialize(self)
    }
    fn tuple_variant<V: de::Visitor<'de>>(
        self,
        _len: usize,
        visitor: V,
    ) -> Result<V::Value, JsonError> {
        de::Deserializer::deserialize_any(self, visitor)
    }
    fn struct_variant<V: de::Visitor<'de>>(
        self,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, JsonError> {
        de::Deserializer::deserialize_any(self, visitor)
    }
}

/// A [`Json`] value inside any serde format, so a type can carry data it
/// doesn't understand and write it back unchanged: a UI document's
/// `extensions` hold other tools' fields this way, in `.ui.json` and
/// `.ui.ron` alike. `null` is written as the format's "none".
impl Serialize for Json {
    fn serialize<S: ser::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use ser::{SerializeMap, SerializeSeq};
        match self {
            Self::Null => s.serialize_none(),
            Self::Bool(b) => s.serialize_bool(*b),
            Self::Int(i) => s.serialize_i64(*i),
            Self::Float(f) => s.serialize_f64(*f),
            Self::Str(v) => s.serialize_str(v),
            Self::Arr(items) => {
                let mut seq = s.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(item)?;
                }
                seq.end()
            }
            Self::Obj(pairs) => {
                let mut map = s.serialize_map(Some(pairs.len()))?;
                for (k, v) in pairs {
                    map.serialize_entry(k, v)?;
                }
                map.end()
            }
        }
    }
}

impl<'de> de::Deserialize<'de> for Json {
    fn deserialize<D: de::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> de::Visitor<'de> for V {
            type Value = Json;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("any value")
            }
            fn visit_bool<E>(self, v: bool) -> Result<Json, E> {
                Ok(Json::Bool(v))
            }
            fn visit_i64<E>(self, v: i64) -> Result<Json, E> {
                Ok(Json::Int(v))
            }
            fn visit_u64<E>(self, v: u64) -> Result<Json, E> {
                #[allow(clippy::cast_precision_loss)]
                Ok(i64::try_from(v).map_or(Json::Float(v as f64), Json::Int))
            }
            fn visit_f64<E>(self, v: f64) -> Result<Json, E> {
                Ok(Json::Float(v))
            }
            fn visit_char<E>(self, v: char) -> Result<Json, E> {
                Ok(Json::Str(v.to_string()))
            }
            fn visit_str<E>(self, v: &str) -> Result<Json, E> {
                Ok(Json::Str(v.to_string()))
            }
            fn visit_string<E>(self, v: String) -> Result<Json, E> {
                Ok(Json::Str(v))
            }
            fn visit_none<E>(self) -> Result<Json, E> {
                Ok(Json::Null)
            }
            fn visit_unit<E>(self) -> Result<Json, E> {
                Ok(Json::Null)
            }
            fn visit_some<D: de::Deserializer<'de>>(self, d: D) -> Result<Json, D::Error> {
                de::Deserialize::deserialize(d)
            }
            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Json, A::Error> {
                let mut items = Vec::new();
                while let Some(item) = seq.next_element()? {
                    items.push(item);
                }
                Ok(Json::Arr(items))
            }
            fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> Result<Json, A::Error> {
                let mut pairs = Vec::new();
                while let Some((k, v)) = map.next_entry::<String, Json>()? {
                    pairs.push((k, v));
                }
                Ok(Json::Obj(pairs))
            }
        }
        d.deserialize_any(V)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashMap};

    use serde::{Deserialize, Serialize};

    use super::*;

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    enum Shape {
        Point,
        Sphere { size: f32 },
        Pair(u8, String),
        Wrapped(f64),
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
    #[serde(default)]
    struct Thing {
        name: Option<String>,
        position: [f32; 3],
        count: u32,
        shapes: Vec<Shape>,
        cells: HashMap<i32, String>,
        tags: BTreeMap<String, bool>,
        unit: (),
        big: u64,
    }

    fn thing() -> Thing {
        Thing {
            name: Some("Crate".into()),
            position: [0.3, -1.0, 2.5],
            count: 7,
            shapes: vec![
                Shape::Point,
                Shape::Sphere { size: 0.5 },
                Shape::Pair(3, "x".into()),
                Shape::Wrapped(1.25),
            ],
            cells: HashMap::from([(-4, "a".into())]),
            tags: BTreeMap::from([("solid".into(), true)]),
            unit: (),
            big: u64::from(u32::MAX) * 4,
        }
    }

    #[test]
    fn json_values_ride_inside_other_types() {
        #[derive(Debug, PartialEq, Serialize, serde::Deserialize)]
        struct Holder {
            extra: Json,
        }
        let extra = Json::parse(
            r#"{"x-tool": {"pinned": true, "tags": ["a", "b"], "n": 3, "k": 0.5, "none": null}}"#,
        )
        .unwrap();
        let h = Holder { extra };
        let json = to_json(&h).unwrap();
        assert_eq!(json.get("extra"), Some(&h.extra));
        let back: Holder = from_json(&json).unwrap();
        assert_eq!(back, h);
        let pretty = json.pretty();
        assert!(pretty.contains("\"tags\": [\"a\", \"b\"]"), "{pretty}");
        assert_eq!(Json::parse(&pretty).unwrap(), json);
    }

    #[test]
    fn values_go_to_json_and_back_unchanged() {
        let t = thing();
        let json = to_json(&t).unwrap();
        let text = json.dump();
        assert!(text.contains(r#""position":[0.3,-1.0,2.5]"#), "{text}");
        assert!(
            text.contains(
                r#""shapes":["Point",{"Sphere":{"size":0.5}},{"Pair":[3,"x"]},{"Wrapped":1.25}]"#
            ),
            "{text}"
        );
        assert!(text.contains(r#""cells":{"-4":"a"}"#), "{text}");
        let back: Thing = from_json(&Json::parse(&text).unwrap()).unwrap();
        assert_eq!(back, t);
    }

    #[test]
    fn reading_is_forgiving_where_it_is_safe() {
        let json = Json::parse(r#"{"count": 3.0, "position": [1, 2, 3], "name": null}"#).unwrap();
        let t: Thing = from_json(&json).unwrap();
        assert_eq!(t.count, 3);
        assert_eq!(t.position, [1.0, 2.0, 3.0]);
        assert_eq!(t.name, None);
    }

    #[test]
    fn errors_say_where() {
        let bad = |text: &str| {
            from_json::<Thing>(&Json::parse(text).unwrap())
                .unwrap_err()
                .to_string()
        };
        let e = bad(r#"{"position": [1, "up", 3]}"#);
        assert!(
            e.starts_with("position[1]: invalid type: string \"up\""),
            "{e}"
        );
        let e = bad(r#"{"shapes": [{"Sphere": {"size": "big"}}]}"#);
        assert!(e.starts_with("shapes[0].Sphere.size: invalid type"), "{e}");
        let e = bad(r#"{"shapes": ["Cube"]}"#);
        assert!(e.contains("unknown variant `Cube`"), "{e}");
        let e = bad(r#"{"shapes": [[1, 2]]}"#);
        assert!(e.contains("expected a Shape"), "{e}");
        let e = bad(r#"{"count": 2.5}"#);
        assert!(e.starts_with("count: invalid type: floating point"), "{e}");
    }
}

//! `automata-cli schema`: every scene component and field, with types,
//! defaults, ranges and descriptions, as JSON Schema (draft 2020-12).
//!
//! Nothing here is written by hand, so it can't drift from the engine:
//!
//! - **Shapes** come from the types' own `Deserialize` impls, traced by a
//!   deserializer that records what it's asked for (struct and field
//!   names, numbers, strings, lists, enums and every variant) instead of
//!   reading a file.
//! - **Defaults** are what a component loads as when a scene names it
//!   without any fields (`point_light: Some(())`).
//! - **Descriptions** are the doc comments of the types, fields and
//!   variants (collected from the sources at build time).
//! - **Ranges** are the integer types' limits, and `a..b` ranges stated in
//!   a field's description ("Ambient light fraction, 0.0..=1.0").
//!
//! Scene files are RON; this describes the same data as JSON: structs are
//! objects, `Option`s are the value or `null`, fixed-size arrays and tuples
//! are arrays, and enums are `"Variant"` or `{"Variant": content}`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::de::{self, DeserializeSeed, IntoDeserializer, Visitor};

mod docs {
    include!(concat!(env!("OUT_DIR"), "/docs.rs"));
}

/// The version of the shape of `schema`'s output (and of every `--json`
/// output): bumped when a field changes meaning or goes away.
pub const TOOL_PROTOCOL: u32 = 1;

// ---------------------------------------------------------------------------
// Shapes, traced from Deserialize impls

/// The shape of a value.
#[derive(Debug, Clone, PartialEq)]
enum Shape {
    Bool,
    /// An integer and its type's limits.
    Int(i128, i128),
    Float,
    Str,
    Char,
    Unit,
    Bytes,
    Option(Box<Shape>),
    Seq(Box<Shape>),
    Tuple(Vec<Shape>),
    Map(Box<Shape>, Box<Shape>),
    /// A struct or enum in [`Registry::types`].
    Named(String),
    /// Unknown (untagged data, or tracing failed here).
    Any,
}

/// A named type.
#[derive(Debug, Clone, PartialEq)]
enum TypeDef {
    Struct(Vec<(String, Shape)>),
    Enum(Vec<(String, Variant)>),
    Newtype(Shape),
    TupleStruct(Vec<Shape>),
    Unit,
}

/// One enum variant's content.
#[derive(Debug, Clone, PartialEq)]
enum Variant {
    /// Not reached yet (or its content couldn't be traced).
    Untraced,
    Unit,
    Newtype(Shape),
    Tuple(Vec<Shape>),
    Struct(Vec<(String, Shape)>),
}

#[derive(Default)]
struct Registry {
    types: BTreeMap<String, TypeDef>,
    /// Structs being traced (recursion guard).
    stack: Vec<String>,
    /// Enum variants already chosen once, per enum.
    tried: BTreeMap<String, BTreeSet<usize>>,
    /// Filling rather than tracing: structs get only their
    /// [`required`](Self::required) fields, to learn which they are.
    fill: bool,
    /// The fields a struct can't load without (no serde default).
    required: BTreeMap<String, BTreeSet<String>>,
}

impl Registry {
    /// The variant to trace next: the first not tried yet, else the first.
    fn pick(&mut self, name: &str, count: usize) -> usize {
        let tried = self.tried.entry(name.to_string()).or_default();
        let pick = (0..count).find(|i| !tried.contains(i)).unwrap_or(0);
        tried.insert(pick);
        pick
    }

    /// Whether some enum has variants never tried.
    fn untried(&self) -> usize {
        self.types
            .iter()
            .filter_map(|(name, def)| match def {
                TypeDef::Enum(v) => Some(v.len() - self.tried.get(name).map_or(0, BTreeSet::len)),
                _ => None,
            })
            .sum()
    }

    fn set_field(&mut self, ty: &str, index: usize, shape: Shape) {
        if let Some(TypeDef::Struct(fields)) = self.types.get_mut(ty) {
            if let Some(f) = fields.get_mut(index) {
                if f.1 == Shape::Any || shape != Shape::Any {
                    f.1 = shape;
                }
            }
        }
    }

    fn set_variant(&mut self, ty: &str, index: usize, variant: Variant) {
        if let Some(TypeDef::Enum(vs)) = self.types.get_mut(ty) {
            if let Some(v) = vs.get_mut(index) {
                v.1 = variant;
            }
        }
    }
}

/// Tracing failed (a recursive type, or a type that refused the sample).
#[derive(Debug)]
struct TraceError {
    message: String,
    /// A missing field already put down as required.
    noted: bool,
}

impl std::fmt::Display for TraceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for TraceError {}
impl de::Error for TraceError {
    fn custom<T: std::fmt::Display>(msg: T) -> Self {
        Self {
            message: msg.to_string(),
            noted: false,
        }
    }
    fn missing_field(field: &'static str) -> Self {
        Self {
            message: format!("missing field `{field}`"),
            noted: false,
        }
    }
}

impl TraceError {
    /// The field a struct said it was missing (not yet noted).
    fn missing(&self) -> Option<&str> {
        if self.noted {
            return None;
        }
        self.message
            .strip_prefix("missing field `")?
            .strip_suffix('`')
    }
}

/// A deserializer that hands out sample values and records `shape`.
struct Tracer<'a> {
    reg: &'a mut Registry,
    shape: &'a mut Shape,
}

macro_rules! trace_int {
    ($($method:ident $visit:ident $t:ty),* $(,)?) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TraceError> {
            *self.shape = Shape::Int(i128::from(<$t>::MIN), i128::from(<$t>::MAX));
            visitor.$visit(0)
        }
    )*};
}

impl<'de> de::Deserializer<'de> for Tracer<'_> {
    type Error = TraceError;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TraceError> {
        // Untagged data: an empty list satisfies most of it.
        *self.shape = Shape::Any;
        visitor.visit_seq(FixedSeq {
            reg: self.reg,
            shapes: &mut Vec::new(),
            left: 0,
        })
    }
    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TraceError> {
        *self.shape = Shape::Bool;
        visitor.visit_bool(false)
    }
    trace_int!(
        deserialize_i8 visit_i8 i8, deserialize_i16 visit_i16 i16,
        deserialize_i32 visit_i32 i32, deserialize_i64 visit_i64 i64,
        deserialize_u8 visit_u8 u8, deserialize_u16 visit_u16 u16,
        deserialize_u32 visit_u32 u32, deserialize_u64 visit_u64 u64,
    );
    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TraceError> {
        *self.shape = Shape::Float;
        visitor.visit_f32(0.0)
    }
    fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TraceError> {
        *self.shape = Shape::Float;
        visitor.visit_f64(0.0)
    }
    fn deserialize_char<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TraceError> {
        *self.shape = Shape::Char;
        visitor.visit_char('a')
    }
    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TraceError> {
        *self.shape = Shape::Str;
        visitor.visit_str("")
    }
    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TraceError> {
        self.deserialize_str(visitor)
    }
    fn deserialize_bytes<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TraceError> {
        *self.shape = Shape::Bytes;
        visitor.visit_bytes(&[])
    }
    fn deserialize_byte_buf<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TraceError> {
        self.deserialize_bytes(visitor)
    }
    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TraceError> {
        let mut inner = Shape::Any;
        let result = visitor.visit_some(Tracer {
            reg: self.reg,
            shape: &mut inner,
        });
        *self.shape = Shape::Option(Box::new(inner));
        result
    }
    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TraceError> {
        *self.shape = Shape::Unit;
        visitor.visit_unit()
    }
    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        visitor: V,
    ) -> Result<V::Value, TraceError> {
        self.reg.types.entry(name.into()).or_insert(TypeDef::Unit);
        *self.shape = Shape::Named(name.into());
        visitor.visit_unit()
    }
    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        visitor: V,
    ) -> Result<V::Value, TraceError> {
        let mut inner = Shape::Any;
        let result = visitor.visit_newtype_struct(Tracer {
            reg: self.reg,
            shape: &mut inner,
        });
        self.reg.types.insert(name.into(), TypeDef::Newtype(inner));
        *self.shape = Shape::Named(name.into());
        result
    }
    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TraceError> {
        let mut shapes = Vec::new();
        let result = visitor.visit_seq(FixedSeq {
            reg: self.reg,
            shapes: &mut shapes,
            left: 1,
        });
        *self.shape = Shape::Seq(Box::new(shapes.pop().unwrap_or(Shape::Any)));
        result
    }
    fn deserialize_tuple<V: Visitor<'de>>(
        self,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, TraceError> {
        let mut shapes = Vec::new();
        let result = visitor.visit_seq(FixedSeq {
            reg: self.reg,
            shapes: &mut shapes,
            left: len,
        });
        *self.shape = Shape::Tuple(shapes);
        result
    }
    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, TraceError> {
        let mut shapes = Vec::new();
        let result = visitor.visit_seq(FixedSeq {
            reg: self.reg,
            shapes: &mut shapes,
            left: len,
        });
        self.reg
            .types
            .insert(name.into(), TypeDef::TupleStruct(shapes));
        *self.shape = Shape::Named(name.into());
        result
    }
    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TraceError> {
        let (mut key, mut value) = (Shape::Any, Shape::Any);
        let result = visitor.visit_map(OneEntry {
            reg: self.reg,
            key: &mut key,
            value: &mut value,
            state: 0,
        });
        *self.shape = Shape::Map(Box::new(key), Box::new(value));
        result
    }
    fn deserialize_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, TraceError> {
        *self.shape = Shape::Named(name.into());
        if self.reg.stack.iter().any(|s| s == name) {
            return Err(de::Error::custom(format!("{name} contains itself")));
        }
        self.reg.types.entry(name.into()).or_insert_with(|| {
            TypeDef::Struct(
                fields
                    .iter()
                    .map(|f| ((*f).to_string(), Shape::Any))
                    .collect(),
            )
        });
        self.reg.stack.push(name.into());
        let fields = chosen_fields(self.reg, name, fields);
        let result = visitor.visit_map(StructFields {
            reg: self.reg,
            ty: name.to_string(),
            fields,
            next: 0,
        });
        self.reg.stack.pop();
        note_missing(self.reg, name, result)
    }
    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, TraceError> {
        *self.shape = Shape::Named(name.into());
        self.reg.types.entry(name.into()).or_insert_with(|| {
            TypeDef::Enum(
                variants
                    .iter()
                    .map(|v| ((*v).to_string(), Variant::Untraced))
                    .collect(),
            )
        });
        let index = self.reg.pick(name, variants.len());
        visitor.visit_enum(EnumTrace {
            reg: self.reg,
            ty: name,
            index,
            variant: variants.get(index).copied().unwrap_or(""),
        })
    }
    fn deserialize_identifier<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TraceError> {
        self.deserialize_str(visitor)
    }
    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TraceError> {
        visitor.visit_unit()
    }
    fn deserialize_i128<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TraceError> {
        *self.shape = Shape::Int(i128::MIN, i128::MAX);
        visitor.visit_i128(0)
    }
    fn deserialize_u128<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TraceError> {
        *self.shape = Shape::Int(0, i128::MAX);
        visitor.visit_u128(0)
    }
}

/// `left` traced elements.
struct FixedSeq<'a> {
    reg: &'a mut Registry,
    shapes: &'a mut Vec<Shape>,
    left: usize,
}

impl<'de> de::SeqAccess<'de> for FixedSeq<'_> {
    type Error = TraceError;
    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, TraceError> {
        if self.left == 0 {
            return Ok(None);
        }
        self.left -= 1;
        let mut shape = Shape::Any;
        let value = seed.deserialize(Tracer {
            reg: self.reg,
            shape: &mut shape,
        });
        self.shapes.push(shape);
        value.map(Some)
    }
    fn size_hint(&self) -> Option<usize> {
        Some(self.left)
    }
}

/// One map entry.
struct OneEntry<'a> {
    reg: &'a mut Registry,
    key: &'a mut Shape,
    value: &'a mut Shape,
    state: u8,
}

impl<'de> de::MapAccess<'de> for OneEntry<'_> {
    type Error = TraceError;
    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, TraceError> {
        if self.state > 0 {
            return Ok(None);
        }
        self.state = 1;
        seed.deserialize(Tracer {
            reg: self.reg,
            shape: self.key,
        })
        .map(Some)
    }
    fn next_value_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<T::Value, TraceError> {
        seed.deserialize(Tracer {
            reg: self.reg,
            shape: self.value,
        })
    }
}

/// Filling: the struct `ty` can't do without the field it says is
/// missing, so next time it gets it.
fn note_missing<T>(
    reg: &mut Registry,
    ty: &str,
    result: Result<T, TraceError>,
) -> Result<T, TraceError> {
    result.map_err(|mut e| {
        if let Some(field) = e.missing().map(str::to_string) {
            reg.required.entry(ty.into()).or_default().insert(field);
            e.noted = true;
        }
        e
    })
}

/// The fields to hand a struct: all of them when tracing, only the
/// required ones when filling (with their index among all).
fn chosen_fields(
    reg: &Registry,
    ty: &str,
    fields: &'static [&'static str],
) -> Vec<(usize, &'static str)> {
    let required = reg.required.get(ty);
    fields
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, f)| !reg.fill || required.is_some_and(|r| r.contains(*f)))
        .collect()
}

/// A struct's fields, each traced into the registry as it goes.
struct StructFields<'a> {
    reg: &'a mut Registry,
    ty: String,
    fields: Vec<(usize, &'static str)>,
    next: usize,
}

impl<'de> de::MapAccess<'de> for StructFields<'_> {
    type Error = TraceError;
    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, TraceError> {
        let Some(&(_, field)) = self.fields.get(self.next) else {
            return Ok(None);
        };
        let key: de::value::StrDeserializer<'_, TraceError> = field.into_deserializer();
        seed.deserialize(key).map(Some)
    }
    fn next_value_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<T::Value, TraceError> {
        let mut shape = Shape::Any;
        let value = seed.deserialize(Tracer {
            reg: self.reg,
            shape: &mut shape,
        });
        if let Some(&(index, _)) = self.fields.get(self.next) {
            self.reg.set_field(&self.ty, index, shape);
        }
        self.next += 1;
        value
    }
}

/// The chosen variant of an enum.
struct EnumTrace<'a> {
    reg: &'a mut Registry,
    ty: &'static str,
    index: usize,
    variant: &'static str,
}

impl<'de> de::EnumAccess<'de> for EnumTrace<'_> {
    type Error = TraceError;
    type Variant = Self;
    fn variant_seed<V: DeserializeSeed<'de>>(
        self,
        seed: V,
    ) -> Result<(V::Value, Self), TraceError> {
        let key: de::value::StrDeserializer<'_, TraceError> = self.variant.into_deserializer();
        let value = seed.deserialize(key)?;
        Ok((value, self))
    }
}

impl<'de> de::VariantAccess<'de> for EnumTrace<'_> {
    type Error = TraceError;
    fn unit_variant(self) -> Result<(), TraceError> {
        self.reg.set_variant(self.ty, self.index, Variant::Unit);
        Ok(())
    }
    fn newtype_variant_seed<T: DeserializeSeed<'de>>(
        self,
        seed: T,
    ) -> Result<T::Value, TraceError> {
        let mut shape = Shape::Any;
        let value = seed.deserialize(Tracer {
            reg: self.reg,
            shape: &mut shape,
        });
        self.reg
            .set_variant(self.ty, self.index, Variant::Newtype(shape));
        value
    }
    fn tuple_variant<V: Visitor<'de>>(
        self,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, TraceError> {
        let mut shapes = Vec::new();
        let value = visitor.visit_seq(FixedSeq {
            reg: self.reg,
            shapes: &mut shapes,
            left: len,
        });
        self.reg
            .set_variant(self.ty, self.index, Variant::Tuple(shapes));
        value
    }
    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, TraceError> {
        // Traced as a struct of its own, then moved into the variant.
        let key = format!("{}::{}", self.ty, self.variant);
        self.reg.types.entry(key.clone()).or_insert_with(|| {
            TypeDef::Struct(
                fields
                    .iter()
                    .map(|f| ((*f).to_string(), Shape::Any))
                    .collect(),
            )
        });
        let chosen = chosen_fields(self.reg, &key, fields);
        let value = visitor.visit_map(StructFields {
            reg: self.reg,
            ty: key.clone(),
            fields: chosen,
            next: 0,
        });
        if let Some(TypeDef::Struct(fields)) = self.reg.types.remove(&key) {
            self.reg
                .set_variant(self.ty, self.index, Variant::Struct(fields));
        }
        note_missing(self.reg, &key, value)
    }
}

/// Traces `T` until every enum variant reached has been tried.
fn trace<'de, T: de::Deserialize<'de>>(reg: &mut Registry) -> Shape {
    let mut shape = Shape::Any;
    for _ in 0..64 {
        let _ = T::deserialize(Tracer {
            reg,
            shape: &mut shape,
        });
        if reg.untried() == 0 {
            break;
        }
    }
    shape
}

// ---------------------------------------------------------------------------
// Values (defaults), read from Debug

/// A JSON value.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Value {
    Null,
    Bool(bool),
    Int(i128),
    Float(f64),
    Str(String),
    Arr(Vec<Value>),
    Obj(Vec<(String, Value)>),
}

impl Value {
    fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Obj(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Writes it as JSON, indented by `indent` levels when `pretty`.
    pub(crate) fn write(&self, out: &mut String, pretty: bool, indent: usize) {
        let pad = |out: &mut String, n: usize| {
            if pretty {
                out.push('\n');
                out.extend(std::iter::repeat_n("  ", n));
            }
        };
        match self {
            Value::Null => out.push_str("null"),
            Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Value::Int(i) => {
                let _ = write!(out, "{i}");
            }
            Value::Float(f) if !f.is_finite() => out.push_str("null"),
            Value::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => {
                let _ = write!(out, "{f:.1}");
            }
            Value::Float(f) => {
                let _ = write!(out, "{f}");
            }
            Value::Str(s) => out.push_str(&crate::json_string(s)),
            Value::Arr(items) if items.is_empty() => out.push_str("[]"),
            Value::Arr(items) => {
                // Short arrays of numbers stay on one line.
                let flat = items.len() <= 4
                    && items
                        .iter()
                        .all(|v| matches!(v, Value::Int(_) | Value::Float(_)));
                out.push('[');
                for (i, v) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                        if flat && pretty {
                            out.push(' ');
                        }
                    }
                    if !flat {
                        pad(out, indent + 1);
                    }
                    v.write(out, pretty, indent + 1);
                }
                if !flat {
                    pad(out, indent);
                }
                out.push(']');
            }
            Value::Obj(fields) if fields.is_empty() => out.push_str("{}"),
            Value::Obj(fields) => {
                out.push('{');
                for (i, (k, v)) in fields.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    pad(out, indent + 1);
                    out.push_str(&crate::json_string(k));
                    out.push_str(if pretty { ": " } else { ":" });
                    v.write(out, pretty, indent + 1);
                }
                pad(out, indent);
                out.push('}');
            }
        }
    }

    /// As pretty JSON text.
    pub(crate) fn to_json(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, true, 0);
        out
    }
}

/// `{"a": …, "b": …}` from pairs.
pub(crate) fn obj<const N: usize>(pairs: [(&str, Value); N]) -> Value {
    Value::Obj(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

/// A value as Rust's `Debug` prints it: every field, defaults included
/// (serialization leaves defaults out of scene files).
#[derive(Debug, Clone, PartialEq)]
enum Dbg {
    /// `Name { a: 1 }` (or `{ a: 1 }`-less unit `Name` as [`Dbg::Word`]).
    Struct(String, Vec<(String, Dbg)>),
    /// `Name(1, 2)`, or `(1, 2)` with an empty name.
    Tuple(String, Vec<Dbg>),
    List(Vec<Dbg>),
    Map(Vec<(Dbg, Dbg)>),
    Str(String),
    Num(f64),
    /// `true`, `None`, a unit variant, `inf`.
    Word(String),
}

/// Reads `Debug` text.
struct DbgParser<'a> {
    s: &'a [u8],
    i: usize,
}

impl DbgParser<'_> {
    fn ws(&mut self) {
        while self.s.get(self.i).is_some_and(u8::is_ascii_whitespace) {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.s.get(self.i) == Some(&c) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn word(&mut self) -> String {
        self.ws();
        let start = self.i;
        while self
            .s
            .get(self.i)
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
        {
            self.i += 1;
        }
        String::from_utf8_lossy(&self.s[start..self.i]).into_owned()
    }
    /// Items up to `close`, separated by commas (a trailing `..` is skipped).
    fn items<T>(
        &mut self,
        close: u8,
        mut item: impl FnMut(&mut Self) -> Option<T>,
    ) -> Option<Vec<T>> {
        let mut out = Vec::new();
        loop {
            if self.eat(close) {
                return Some(out);
            }
            if self.eat(b'.') && self.eat(b'.') {
                continue;
            }
            out.push(item(self)?);
            if !self.eat(b',') {
                return self.eat(close).then_some(out);
            }
        }
    }
    fn string(&mut self, quote: u8) -> Option<String> {
        let mut out = Vec::new();
        loop {
            let c = *self.s.get(self.i)?;
            self.i += 1;
            match c {
                b'\\' => {
                    let e = *self.s.get(self.i)?;
                    self.i += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'0' => out.push(0),
                        b'u' => {
                            // \u{1f600}
                            let close = self.s[self.i..].iter().position(|&c| c == b'}')?;
                            let hex =
                                std::str::from_utf8(&self.s[self.i + 1..self.i + close]).ok()?;
                            let ch = char::from_u32(u32::from_str_radix(hex, 16).ok()?)?;
                            out.extend_from_slice(ch.to_string().as_bytes());
                            self.i += close + 1;
                        }
                        other => out.push(other),
                    }
                }
                c if c == quote => return Some(String::from_utf8_lossy(&out).into_owned()),
                c => out.push(c),
            }
        }
    }
    fn value(&mut self) -> Option<Dbg> {
        self.ws();
        let c = *self.s.get(self.i)?;
        match c {
            b'"' | b'\'' => {
                self.i += 1;
                self.string(c).map(Dbg::Str)
            }
            b'[' => {
                self.i += 1;
                self.items(b']', Self::value).map(Dbg::List)
            }
            b'(' => {
                self.i += 1;
                self.items(b')', Self::value)
                    .map(|v| Dbg::Tuple(String::new(), v))
            }
            b'{' => {
                self.i += 1;
                // A map ({k: v}) or a set ({a, b}).
                let mut set = Vec::new();
                let entries = self.items(b'}', |p| {
                    let k = p.value()?;
                    if p.eat(b':') {
                        Some(Some((k, p.value()?)))
                    } else {
                        set.push(k);
                        Some(None)
                    }
                })?;
                if set.is_empty() {
                    Some(Dbg::Map(entries.into_iter().flatten().collect()))
                } else {
                    Some(Dbg::List(set))
                }
            }
            b'-' | b'0'..=b'9' => {
                let start = self.i;
                self.i += 1;
                while self
                    .s
                    .get(self.i)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'+'))
                {
                    self.i += 1;
                }
                let text = std::str::from_utf8(&self.s[start..self.i]).ok()?;
                match text.parse::<f64>() {
                    Ok(n) => Some(Dbg::Num(n)),
                    Err(_) => Some(Dbg::Word(text.to_string())),
                }
            }
            _ => {
                let name = self.word();
                if name.is_empty() {
                    return None;
                }
                if self.eat(b'{') {
                    self.items(b'}', |p| {
                        let field = p.word();
                        (p.eat(b':') && !field.is_empty()).then_some(())?;
                        Some((field, p.value()?))
                    })
                    .map(|f| Dbg::Struct(name, f))
                } else if self.eat(b'(') {
                    self.items(b')', Self::value).map(|v| Dbg::Tuple(name, v))
                } else {
                    Some(Dbg::Word(name))
                }
            }
        }
    }
}

fn parse_debug(text: &str) -> Option<Dbg> {
    DbgParser {
        s: text.as_bytes(),
        i: 0,
    }
    .value()
}

/// `d` as JSON, read the way `shape` says (`None` where they disagree).
fn debug_value(reg: &Registry, shape: &Shape, d: &Dbg) -> Option<Value> {
    let list = |shapes: &mut dyn Iterator<Item = &Shape>, items: &[Dbg]| {
        items
            .iter()
            .zip(shapes)
            .map(|(d, s)| debug_value(reg, s, d))
            .collect::<Option<Vec<_>>>()
            .map(Value::Arr)
    };
    match (shape, d) {
        (Shape::Bool, Dbg::Word(w)) => w.parse().ok().map(Value::Bool),
        #[allow(clippy::cast_possible_truncation)]
        (Shape::Int(..), Dbg::Num(n)) if n.fract() == 0.0 => Some(Value::Int(*n as i128)),
        (Shape::Float, Dbg::Num(n)) => Some(Value::Float(*n)),
        (Shape::Float, Dbg::Word(_)) => Some(Value::Float(f64::NAN)),
        (Shape::Str | Shape::Char, Dbg::Str(s)) => Some(Value::Str(s.clone())),
        (Shape::Unit, _) => Some(Value::Null),
        (Shape::Option(_), Dbg::Word(w)) if w == "None" => Some(Value::Null),
        (Shape::Option(inner), Dbg::Tuple(n, items)) if n == "Some" && items.len() == 1 => {
            debug_value(reg, inner, &items[0])
        }
        (Shape::Seq(inner), Dbg::List(items) | Dbg::Tuple(_, items)) => {
            list(&mut std::iter::repeat(&**inner), items)
        }
        (Shape::Tuple(shapes), Dbg::List(items) | Dbg::Tuple(_, items))
            if shapes.len() == items.len() =>
        {
            list(&mut shapes.iter(), items)
        }
        (Shape::Map(_, v), Dbg::Map(entries)) => entries
            .iter()
            .map(|(k, val)| {
                let key = match k {
                    Dbg::Str(s) | Dbg::Word(s) => s.clone(),
                    Dbg::Num(n) => n.to_string(),
                    _ => return None,
                };
                Some((key, debug_value(reg, v, val)?))
            })
            .collect::<Option<Vec<_>>>()
            .map(Value::Obj),
        (Shape::Named(name), d) => named_value(reg, name, d),
        _ => None,
    }
}

fn named_value(reg: &Registry, name: &str, d: &Dbg) -> Option<Value> {
    let loose = |s: &str| s.replace('_', "").to_ascii_lowercase();
    match (reg.types.get(name)?, d) {
        (TypeDef::Struct(fields), Dbg::Struct(_, values)) => {
            Some(struct_value(reg, fields, values))
        }
        (TypeDef::TupleStruct(shapes), Dbg::Tuple(_, items)) if shapes.len() == items.len() => {
            items
                .iter()
                .zip(shapes)
                .map(|(d, s)| debug_value(reg, s, d))
                .collect::<Option<Vec<_>>>()
                .map(Value::Arr)
        }
        (TypeDef::Newtype(inner), Dbg::Tuple(_, items)) if items.len() == 1 => {
            debug_value(reg, inner, &items[0])
        }
        (TypeDef::Newtype(inner), d) => debug_value(reg, inner, d),
        (TypeDef::Enum(variants), d) => {
            let (word, content) = match d {
                Dbg::Word(w) => (w, None),
                Dbg::Tuple(w, _) | Dbg::Struct(w, _) => (w, Some(d)),
                _ => return None,
            };
            let (serde_name, variant) = variants.iter().find(|(v, _)| loose(v) == loose(word))?;
            let inner = match (variant, content) {
                (Variant::Unit, None) => return Some(Value::Str(serde_name.clone())),
                (Variant::Newtype(s), Some(Dbg::Tuple(_, items))) if items.len() == 1 => {
                    debug_value(reg, s, &items[0])?
                }
                (Variant::Tuple(shapes), Some(Dbg::Tuple(_, items)))
                    if shapes.len() == items.len() =>
                {
                    items
                        .iter()
                        .zip(shapes)
                        .map(|(d, s)| debug_value(reg, s, d))
                        .collect::<Option<Vec<_>>>()
                        .map(Value::Arr)?
                }
                (Variant::Struct(fields), Some(Dbg::Struct(_, values))) => {
                    struct_value(reg, fields, values)
                }
                _ => return None,
            };
            Some(Value::Obj(vec![(serde_name.clone(), inner)]))
        }
        (TypeDef::Unit, _) => Some(Value::Null),
        _ => None,
    }
}

/// The fields of a struct that both the traced shape and `Debug` have.
fn struct_value(reg: &Registry, fields: &[(String, Shape)], values: &[(String, Dbg)]) -> Value {
    Value::Obj(
        fields
            .iter()
            .filter_map(|(f, s)| {
                let (_, d) = values.iter().find(|(n, _)| n == f)?;
                Some((f.clone(), debug_value(reg, s, d)?))
            })
            .collect(),
    )
}

// ---------------------------------------------------------------------------
// The schema

/// Doc text for `(type, item)`, matching names loosely (serde renames
/// variants to snake case).
fn doc(ty: &str, item: &str) -> Option<&'static str> {
    let loose = |s: &str| s.replace('_', "").to_ascii_lowercase();
    let (ty, item) = (ty.rsplit("::").next().unwrap_or(ty), loose(item));
    docs::DOCS
        .iter()
        .find(|(t, i, _)| *t == ty && loose(i) == item)
        .map(|(_, _, d)| *d)
}

/// A range stated in a description: `0..1`, `0.0..=1.0`, `-1..1`.
fn stated_range(text: &str) -> Option<(f64, f64)> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while let Some(at) = text[i..].find("..") {
        let dots = i + at;
        let start = text[..dots]
            .rfind(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
            .map_or(0, |p| p + 1);
        let mut end = dots + 2;
        if bytes.get(end) == Some(&b'=') {
            end += 1;
        }
        let num_end = text[end..]
            .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
            .map_or(text.len(), |p| end + p);
        let lo = text[start..dots].parse::<f64>();
        let hi = text[end..num_end].trim_end_matches('.').parse::<f64>();
        if let (Ok(lo), Ok(hi)) = (lo, hi) {
            if lo < hi {
                return Some((lo, hi));
            }
        }
        i = dots + 2;
    }
    None
}

fn num(f: f64) -> Value {
    if f.fract() == 0.0 && f.abs() < 1e15 {
        // Whole numbers as integers, so integer fields' bounds read well.
        #[allow(clippy::cast_possible_truncation)]
        Value::Int(f as i128)
    } else {
        Value::Float(f)
    }
}

/// The schema of `shape`, with `range` applied to its numbers.
fn shape_schema(shape: &Shape, range: Option<(f64, f64)>) -> Value {
    let mut out: Vec<(String, Value)> = Vec::new();
    let mut push = |k: &str, v: Value| out.push((k.to_string(), v));
    match shape {
        Shape::Bool => push("type", Value::Str("boolean".into())),
        Shape::Int(lo, hi) => {
            push("type", Value::Str("integer".into()));
            let (mut lo, mut hi) = (*lo, *hi);
            if let Some((a, b)) = range {
                #[allow(clippy::cast_possible_truncation)]
                {
                    lo = lo.max(a.ceil() as i128);
                    hi = hi.min(b.floor() as i128);
                }
            }
            if lo > -(1 << 53) {
                push("minimum", Value::Int(lo));
            }
            if hi < (1 << 53) {
                push("maximum", Value::Int(hi));
            }
        }
        Shape::Float => {
            push("type", Value::Str("number".into()));
            if let Some((lo, hi)) = range {
                push("minimum", num(lo));
                push("maximum", num(hi));
            }
        }
        Shape::Str => push("type", Value::Str("string".into())),
        Shape::Char => {
            push("type", Value::Str("string".into()));
            push("maxLength", Value::Int(1));
        }
        Shape::Unit => push("type", Value::Str("null".into())),
        Shape::Bytes => {
            push("type", Value::Str("array".into()));
            push("items", obj([("type", Value::Str("integer".into()))]));
        }
        Shape::Option(inner) => push(
            "anyOf",
            Value::Arr(vec![
                shape_schema(inner, range),
                obj([("type", Value::Str("null".into()))]),
            ]),
        ),
        Shape::Seq(inner) => {
            push("type", Value::Str("array".into()));
            push("items", shape_schema(inner, range));
        }
        Shape::Tuple(items) => return tuple_schema(items, range),
        Shape::Map(_, v) => {
            push("type", Value::Str("object".into()));
            push("additionalProperties", shape_schema(v, range));
        }
        Shape::Named(name) => push("$ref", Value::Str(format!("#/$defs/{name}"))),
        Shape::Any => {}
    }
    Value::Obj(out)
}

fn tuple_schema(items: &[Shape], range: Option<(f64, f64)>) -> Value {
    let n = Value::Int(i128::try_from(items.len()).unwrap_or(0));
    let same = items.windows(2).all(|w| w[0] == w[1]);
    let first = items.first().cloned().unwrap_or(Shape::Any);
    Value::Obj(vec![
        ("type".into(), Value::Str("array".into())),
        if same {
            ("items".into(), shape_schema(&first, range))
        } else {
            (
                "prefixItems".into(),
                Value::Arr(items.iter().map(|s| shape_schema(s, range)).collect()),
            )
        },
        ("minItems".into(), n.clone()),
        ("maxItems".into(), n),
    ])
}

fn with_description(schema: Value, description: Option<&str>) -> Value {
    let Some(d) = description.filter(|d| !d.is_empty()) else {
        return schema;
    };
    let mut fields = vec![("description".to_string(), Value::Str(d.to_string()))];
    if let Value::Obj(rest) = schema {
        fields.extend(rest);
    }
    Value::Obj(fields)
}

fn fields_schema(
    ty: &str,
    fields: &[(String, Shape)],
    defaults: Option<&Value>,
    required: Option<&BTreeSet<String>>,
) -> Value {
    let props = fields
        .iter()
        .map(|(name, shape)| {
            let description = doc(ty, name);
            let mut schema = shape_schema(shape, description.and_then(stated_range));
            if let (Value::Obj(f), Some(default)) =
                (&mut schema, defaults.and_then(|d| d.get(name)))
            {
                f.push(("default".into(), default.clone()));
            }
            (name.clone(), with_description(schema, description))
        })
        .collect();
    let mut out = vec![
        ("type".into(), Value::Str("object".into())),
        ("properties".into(), Value::Obj(props)),
    ];
    // In field order.
    let required: Vec<Value> = fields
        .iter()
        .filter(|(f, _)| required.is_some_and(|r| r.contains(f)))
        .map(|(f, _)| Value::Str(f.clone()))
        .collect();
    if !required.is_empty() {
        out.push(("required".into(), Value::Arr(required)));
    }
    out.push(("additionalProperties".into(), Value::Bool(false)));
    Value::Obj(out)
}

fn def_schema(name: &str, def: &TypeDef, t: &Traced) -> Value {
    let schema = match def {
        TypeDef::Struct(fields) => {
            fields_schema(name, fields, t.defaults.get(name), t.reg.required.get(name))
        }
        TypeDef::Newtype(inner) => shape_schema(inner, None),
        TypeDef::TupleStruct(items) => tuple_schema(items, None),
        TypeDef::Unit => obj([("type", Value::Str("null".into()))]),
        TypeDef::Enum(variants) => {
            let options = variants
                .iter()
                .map(|(v, content)| {
                    let schema = match content {
                        Variant::Unit => obj([("const", Value::Str(v.clone()))]),
                        other => {
                            let inner = match other {
                                Variant::Newtype(s) => shape_schema(s, None),
                                Variant::Tuple(items) => tuple_schema(items, None),
                                Variant::Struct(fields) => {
                                    let key = format!("{name}::{v}");
                                    fields_schema(&key, fields, None, t.reg.required.get(&key))
                                }
                                Variant::Unit | Variant::Untraced => Value::Obj(Vec::new()),
                            };
                            obj([
                                ("type", Value::Str("object".into())),
                                ("properties", Value::Obj(vec![(v.clone(), inner)])),
                                ("required", Value::Arr(vec![Value::Str(v.clone())])),
                                ("additionalProperties", Value::Bool(false)),
                            ])
                        }
                    };
                    with_description(schema, doc(name, v))
                })
                .collect();
            obj([("oneOf", Value::Arr(options))])
        }
    };
    with_description(schema, doc(name, ""))
}

/// Records the first value seen of every struct type under `shape`.
fn note_defaults(reg: &Registry, shape: &Shape, value: &Value, out: &mut BTreeMap<String, Value>) {
    match (shape, value) {
        (Shape::Option(inner), v) if *v != Value::Null => note_defaults(reg, inner, v, out),
        (Shape::Seq(inner), Value::Arr(items)) => {
            for v in items {
                note_defaults(reg, inner, v, out);
            }
        }
        (Shape::Tuple(shapes), Value::Arr(items)) => {
            for (s, v) in shapes.iter().zip(items) {
                note_defaults(reg, s, v, out);
            }
        }
        (Shape::Named(name), v) => match reg.types.get(name) {
            Some(TypeDef::Struct(fields)) => {
                if let Value::Obj(_) = v {
                    out.entry(name.clone())
                        .or_insert_with(|| without_required(reg, name, v));
                    for (f, s) in fields {
                        if let Some(fv) = v.get(f) {
                            note_defaults(reg, s, fv, out);
                        }
                    }
                }
            }
            Some(TypeDef::Newtype(inner)) => note_defaults(reg, inner, v, out),
            _ => {}
        },
        _ => {}
    }
}

/// `v` without the fields `ty` requires (their values were made up).
fn without_required(reg: &Registry, ty: &str, v: &Value) -> Value {
    match (v, reg.required.get(ty)) {
        (Value::Obj(fields), Some(required)) => Value::Obj(
            fields
                .iter()
                .filter(|(k, _)| !required.contains(k))
                .cloned()
                .collect(),
        ),
        _ => v.clone(),
    }
}

/// The types `shape` refers to, and theirs.
fn refs(reg: &Registry, shape: &Shape, seen: &mut BTreeSet<String>) {
    let mut walk = |s: &Shape| refs(reg, s, seen);
    match shape {
        Shape::Option(s) | Shape::Seq(s) | Shape::Map(_, s) => walk(s),
        Shape::Tuple(items) => items.iter().for_each(walk),
        Shape::Named(name) => {
            if !seen.insert(name.clone()) {
                return;
            }
            match reg.types.get(name) {
                Some(TypeDef::Struct(fields)) => {
                    for (_, s) in fields {
                        refs(reg, s, seen);
                    }
                }
                Some(TypeDef::Enum(vs)) => {
                    for (_, v) in vs {
                        match v {
                            Variant::Newtype(s) => refs(reg, s, seen),
                            Variant::Tuple(items) => items.iter().for_each(|s| refs(reg, s, seen)),
                            Variant::Struct(fields) => {
                                for (_, s) in fields {
                                    refs(reg, s, seen);
                                }
                            }
                            Variant::Unit | Variant::Untraced => {}
                        }
                    }
                }
                Some(TypeDef::Newtype(s)) => refs(reg, s, seen),
                Some(TypeDef::TupleStruct(items)) => items.iter().for_each(|s| refs(reg, s, seen)),
                Some(TypeDef::Unit) | None => {}
            }
        }
        _ => {}
    }
}

/// One component of an entity.
#[derive(Debug, Clone, PartialEq)]
pub struct Component {
    /// Its key in a scene file's entity (`point_light`).
    pub name: String,
    /// What it does.
    pub description: String,
}

/// The traced scene format.
struct Traced {
    reg: Registry,
    root: Shape,
    defaults: BTreeMap<String, Value>,
    /// Each component's own default, by key.
    component_defaults: BTreeMap<String, Value>,
}

fn traced() -> Traced {
    use automata_core::scene_file::SceneFile;
    let mut reg = Registry::default();
    let root = trace::<SceneFile>(&mut reg);
    let mut defaults = BTreeMap::new();
    let mut component_defaults = BTreeMap::new();
    let fields = match reg.types.get("EntityData") {
        Some(TypeDef::Struct(f)) => f.clone(),
        _ => Vec::new(),
    };
    reg.fill = true;
    for (name, shape) in &fields {
        let Some(entity) = fill_component(&mut reg, name) else {
            continue;
        };
        let Some(Dbg::Struct(_, values)) = parse_debug(&format!("{entity:?}")) else {
            continue;
        };
        let Some(v) = values
            .iter()
            .find(|(n, _)| n == name)
            .and_then(|(_, d)| debug_value(&reg, shape, d))
        else {
            continue;
        };
        let v = &v;
        {
            note_defaults(&reg, shape, v, &mut defaults);
            let own = match shape {
                Shape::Option(inner) => match &**inner {
                    Shape::Named(ty) => without_required(&reg, ty, v),
                    _ => v.clone(),
                },
                Shape::Named(ty) => without_required(&reg, ty, v),
                _ => v.clone(),
            };
            component_defaults.insert(name.clone(), own);
        }
    }
    reg.fill = false;
    Traced {
        reg,
        root,
        defaults,
        component_defaults,
    }
}

/// An entity with just component `name`, given only the fields it can't
/// do without (learnt by asking until it loads); the rest are defaults.
fn fill_component(reg: &mut Registry, name: &str) -> Option<automata_core::scene_file::EntityData> {
    reg.required
        .insert("EntityData".into(), BTreeSet::from([name.to_string()]));
    let mut result = None;
    for _ in 0..256 {
        let mut shape = Shape::Any;
        match <automata_core::scene_file::EntityData as de::Deserialize>::deserialize(Tracer {
            reg,
            shape: &mut shape,
        }) {
            Ok(entity) => {
                result = Some(entity);
                break;
            }
            Err(e) if e.noted => {}
            Err(_) => break,
        }
    }
    reg.required.remove("EntityData");
    result
}

/// Every component an entity can have, in scene-file order.
#[must_use]
pub fn components() -> Vec<Component> {
    let t = traced();
    match t.reg.types.get("EntityData") {
        Some(TypeDef::Struct(fields)) => fields
            .iter()
            .map(|(name, _)| Component {
                name: name.clone(),
                description: doc("EntityData", name).unwrap_or_default().to_string(),
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The JSON Schema of scene files, or of one component (`point_light`):
/// `None` for a component that doesn't exist.
#[must_use]
pub fn schema(component: Option<&str>) -> Option<String> {
    let t = traced();
    let entity_fields = match t.reg.types.get("EntityData") {
        Some(TypeDef::Struct(f)) => f.clone(),
        _ => Vec::new(),
    };
    let (root, title, description, extra): (Shape, String, String, Vec<(String, Value)>) =
        match component {
            None => (
                t.root.clone(),
                "AUTOMATA scene file".into(),
                "The data of an AUTOMATA scene (.ron): a version and the entities, each with \
                 a name and at most one of each component. Scene files are RON; this \
                 describes the same data as JSON: structs are objects, Options are the value \
                 or null, enums are \"Variant\" or {\"Variant\": content}. Missing fields \
                 take their defaults."
                    .into(),
                vec![(
                    "x-components".into(),
                    Value::Arr(
                        entity_fields
                            .iter()
                            .map(|(name, _)| {
                                obj([
                                    ("name", Value::Str(name.clone())),
                                    (
                                        "description",
                                        Value::Str(
                                            doc("EntityData", name).unwrap_or_default().into(),
                                        ),
                                    ),
                                ])
                            })
                            .collect(),
                    ),
                )],
            ),
            Some(c) => {
                let (_, shape) = entity_fields.iter().find(|(n, _)| n == c)?;
                let mut extra = vec![("x-component".into(), Value::Str(c.into()))];
                if let Some(d) = t.component_defaults.get(c) {
                    extra.push(("default".into(), d.clone()));
                }
                (
                    shape.clone(),
                    format!("AUTOMATA component {c}"),
                    doc("EntityData", c).unwrap_or_default().into(),
                    extra,
                )
            }
        };
    let mut used = BTreeSet::new();
    refs(&t.reg, &root, &mut used);
    let defs: Vec<(String, Value)> = used
        .iter()
        .filter_map(|name| {
            t.reg
                .types
                .get(name)
                .map(|def| (name.clone(), def_schema(name, def, &t)))
        })
        .collect();
    let mut out = vec![
        (
            "$schema".to_string(),
            Value::Str("https://json-schema.org/draft/2020-12/schema".into()),
        ),
        ("title".into(), Value::Str(title)),
        ("description".into(), Value::Str(description)),
        ("x-protocol".into(), Value::Int(i128::from(TOOL_PROTOCOL))),
        ("x-engine-version".into(), Value::Str(crate::VERSION.into())),
        (
            "x-scene-version".into(),
            Value::Int(i128::from(automata_core::scene_file::SCENE_FILE_VERSION)),
        ),
    ];
    out.extend(extra);
    if let Value::Obj(root_schema) = shape_schema(&root, None) {
        // An Option component: the component itself (null means absent).
        let unwrapped = match (&root, component) {
            (Shape::Option(inner), Some(_)) => match shape_schema(inner, None) {
                Value::Obj(f) => f,
                _ => root_schema,
            },
            _ => root_schema,
        };
        out.extend(unwrapped);
    }
    out.push(("$defs".into(), Value::Obj(defs)));
    Some(Value::Obj(out).to_json())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_component_is_traced_with_a_description() {
        let all = components();
        assert!(all.len() > 40, "{} components", all.len());
        let point = all.iter().find(|c| c.name == "point_light").unwrap();
        assert!(point.description.contains("every way"), "{point:?}");
        let undocumented: Vec<_> = all.iter().filter(|c| c.description.is_empty()).collect();
        assert!(undocumented.is_empty(), "{undocumented:?}");
    }

    #[test]
    fn the_schema_has_types_defaults_ranges_and_docs() {
        let text = schema(None).unwrap();
        assert!(text.contains("\"$schema\": \"https://json-schema.org/draft/2020-12/schema\""));
        assert!(text.contains("\"x-components\""));
        assert!(text.contains("\"EntityData\""));
        assert!(text.contains("\"PointLight\""));
        // A documented range becomes minimum/maximum.
        let light = schema(Some("directional_light")).unwrap();
        let ambient = light.find("\"ambient\"").unwrap();
        let tail = &light[ambient..ambient + 300];
        assert!(
            tail.contains("\"minimum\": 0") && tail.contains("\"maximum\": 1"),
            "{tail}"
        );
        // Fields with serde defaults have them, even ones scene files leave
        // out; the rest are required.
        let softness = light.find("\"shadow_softness\": {").unwrap();
        assert!(light[softness..softness + 300].contains("\"default\": 1.0"));
        assert!(
            light.contains("\"required\": [\n        \"direction\""),
            "{light}"
        );
        assert!(!light.contains("](crate::"), "rustdoc links are made plain");
        // Enums list their variants.
        assert!(text.contains("\"oneOf\""));
        assert!(text.contains("\"const\": \"Dynamic\"") || text.contains("\"Dynamic\""));
    }

    #[test]
    fn every_component_and_variant_is_traced_with_defaults() {
        let t = traced();
        let Some(TypeDef::Struct(components)) = t.reg.types.get("EntityData") else {
            panic!("no EntityData");
        };
        for (name, _) in components {
            assert!(
                t.component_defaults.contains_key(name),
                "{name} has no defaults"
            );
        }
        for (ty, def) in &t.reg.types {
            if let TypeDef::Enum(variants) = def {
                for (v, content) in variants {
                    assert_ne!(*content, Variant::Untraced, "{ty}::{v}");
                }
            }
            if let TypeDef::Struct(fields) = def {
                for (f, shape) in fields {
                    // Untagged data is the one thing serde can't describe.
                    assert!(*shape != Shape::Any || ty == "TilemapFile", "{ty}.{f}");
                }
            }
        }
    }

    #[test]
    fn debug_text_reads_back() {
        let d = parse_debug(r#"A { b: Some(Vec3(1.0, -2.5, 3e-3)), c: [true, false], d: "x\"y", e: {"k": None}, f: Unit, .. }"#)
            .unwrap();
        let Dbg::Struct(name, fields) = d else {
            panic!()
        };
        assert_eq!(name, "A");
        assert_eq!(fields.len(), 5);
        assert_eq!(
            fields[0].1,
            Dbg::Tuple(
                "Some".into(),
                vec![Dbg::Tuple(
                    "Vec3".into(),
                    vec![Dbg::Num(1.0), Dbg::Num(-2.5), Dbg::Num(0.003)]
                )]
            )
        );
        assert_eq!(fields[2].1, Dbg::Str("x\"y".into()));
        assert_eq!(fields[4].1, Dbg::Word("Unit".into()));
    }

    #[test]
    fn one_component_carries_only_what_it_uses() {
        let point = schema(Some("point_light")).unwrap();
        assert!(point.contains("\"x-component\": \"point_light\""));
        assert!(
            point.contains("\"$ref\": \"#/$defs/PointLight\""),
            "{point}"
        );
        assert!(!point.contains("\"Vehicle\""));
        assert!(schema(Some("nonsense")).is_none());
    }

    #[test]
    fn stated_ranges_are_read_from_descriptions() {
        assert_eq!(
            stated_range("Ambient light fraction, 0.0..=1.0."),
            Some((0.0, 1.0))
        );
        assert_eq!(
            stated_range("Engine input, -1..1 (negative: brake)"),
            Some((-1.0, 1.0))
        );
        assert_eq!(
            stated_range("Light color (linear RGB, 0..1)."),
            Some((0.0, 1.0))
        );
        assert_eq!(stated_range("See `a..b`"), None);
        assert_eq!(stated_range("no range"), None);
    }

    #[test]
    fn values_write_as_json() {
        let v = obj([
            ("a", Value::Float(0.5)),
            ("b", Value::Arr(vec![Value::Int(1), Value::Float(2.0)])),
            ("c", Value::Str("q\"".into())),
            ("d", Value::Float(f64::INFINITY)),
        ]);
        assert_eq!(
            v.to_json(),
            "{\n  \"a\": 0.5,\n  \"b\": [1, 2.0],\n  \"c\": \"q\\\"\",\n  \"d\": null\n}"
        );
    }
}

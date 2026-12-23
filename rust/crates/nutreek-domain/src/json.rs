//! JSON written by others, read as Go's `encoding/json` does but for DV-24 and DV-26: field names in
//! any case, `null` as a missing field, broken characters replaced.

use std::borrow::Cow;
use std::fmt;
use std::sync::LazyLock;

use regex::{Captures, Regex};
use serde::de::{Deserialize, DeserializeOwned, Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;
use serde_json::{Map, Value};

use crate::text::same_fold;

/// The value has another type than the one asked for: Go refuses the whole document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WrongType;

/// A JSON document. Nested 128 deep or more it is refused (DV-24).
pub fn parse(text: &str) -> Option<Value> {
    serde_json::from_str(&mend(text)).ok()
}

/// Half of a surrogate pair, which Rust has no character for, becomes U+FFFD.
fn mend(text: &str) -> Cow<'_, str> {
    static ESCAPES: LazyLock<Regex> = LazyLock::new(|| {
        let half = |range| format!(r"\\u[dD][{range}][0-9a-fA-F]{{2}}");
        let (first, second) = (half("89abAB"), half("c-fC-F"));
        Regex::new(&format!(r"\\\\|{first}{second}|(?P<half>{first}|{second})")).unwrap()
    });
    ESCAPES.replace_all(text, |c: &Captures| {
        c.name("half").map_or(&c[0], |_| r"\ufffd").to_owned()
    })
}

/// The fields of an object as they are written, repeated ones too: the last that is not null counts.
#[derive(Default)]
pub(crate) struct Fields(Vec<(String, Box<RawValue>)>);

impl Fields {
    fn named(&self, name: &str) -> impl Iterator<Item = &RawValue> {
        let named = self.0.iter().filter(move |(k, _)| same_fold(k, name));
        named.map(|(_, v)| &**v)
    }

    /// The text of the field, whatever it holds.
    pub fn raw(&self, name: &str) -> Option<Box<RawValue>> {
        self.named(name).last().map(ToOwned::to_owned)
    }

    /// The default when the field is missing; an error when any of that name has another type.
    pub fn read<T: DeserializeOwned + Default>(&self, name: &str) -> serde_json::Result<T> {
        let mut out = T::default();
        for v in self.named(name) {
            if let Some(v) = serde_json::from_str(&mend(v.get()))? {
                out = v;
            }
        }
        Ok(out)
    }
}

impl<'de> Deserialize<'de> for Fields {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct InOrder;
        impl<'de> Visitor<'de> for InOrder {
            type Value = Fields;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Fields, A::Error> {
                let mut fields = Vec::new();
                while let Some(field) = map.next_entry()? {
                    fields.push(field);
                }
                Ok(Fields(fields))
            }
        }
        d.deserialize_map(InOrder)
    }
}

/// An object, or nothing at all: every field of a missing object is missing.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Object<'a>(Option<&'a Map<String, Value>>);

impl<'a> Object<'a> {
    pub fn new(v: &'a Value) -> Result<Self, WrongType> {
        match v {
            Value::Object(fields) => Ok(Self(Some(fields))),
            Value::Null => Ok(Self(None)),
            _ => Err(WrongType),
        }
    }

    pub fn get(self, name: &str) -> Option<&'a Value> {
        let fields = self.0?;
        let any_case = || fields.iter().find(|(k, _)| same_fold(k, name));
        let found = fields.get(name).or_else(|| Some(any_case()?.1));
        found.filter(|v| !v.is_null())
    }

    fn typed<T>(
        self,
        name: &str,
        read: fn(&'a Value) -> Option<T>,
    ) -> Result<Option<T>, WrongType> {
        self.get(name).map(|v| read(v).ok_or(WrongType)).transpose()
    }

    pub fn text(self, name: &str) -> Result<&'a str, WrongType> {
        Ok(self.typed(name, Value::as_str)?.unwrap_or_default())
    }

    pub fn number(self, name: &str) -> Result<Option<f64>, WrongType> {
        self.typed(name, Value::as_f64)
    }

    pub fn flag(self, name: &str) -> Result<Option<bool>, WrongType> {
        self.typed(name, Value::as_bool)
    }

    pub fn object(self, name: &str) -> Result<Self, WrongType> {
        self.get(name).map_or(Ok(Self(None)), Self::new)
    }

    pub fn list(self, name: &str) -> Result<&'a [Value], WrongType> {
        let list = self.typed(name, Value::as_array)?;
        Ok(list.map_or(&[], Vec::as_slice))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_lenient_as_go() {
        let text = r#"{"a":"\ud83c","b":"\ud83c\udf55","c":"\\ud83c","D":1,"e":null}"#;
        let v = parse(text).unwrap();
        let o = Object::new(&v).unwrap();
        assert_eq!(o.text("a"), Ok("\u{fffd}"));
        assert_eq!(o.text("b"), Ok("🍕"));
        assert_eq!(o.text("c"), Ok(r"\ud83c"));
        assert_eq!(o.number("d"), Ok(Some(1.0)));
        assert_eq!((o.text("d"), o.text("e")), (Err(WrongType), Ok("")));
    }

    /// DV-24.
    #[test]
    fn deep_nesting_is_refused() {
        let nested = |n| "[".repeat(n) + &"]".repeat(n);
        assert!(parse(&nested(127)).is_some());
        assert!(parse(&nested(128)).is_none());
    }
}

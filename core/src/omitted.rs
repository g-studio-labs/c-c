//! What an answer means when Go left its `data` out.
//!
//! The envelope of the server says `omitempty`, so an empty list, an empty map,
//! `false`, `0`, `""` and a nil pointer are all the same `{"success":true}`.
//! Only the type that was expected knows which one it was. It is asked here,
//! once, so that no reader has to remember it: `get::<Vec<_>>` said «Request
//! failed» to whoever had nothing yet.

use serde::de::value::{Error, MapDeserializer, SeqDeserializer};
use serde::de::{Deserialize, Deserializer, Error as _, Expected, Visitor};
use serde::forward_to_deserialize_any;

/// The empty `T` that Go does not write; an object is never that, and its
/// absence is a failure.
pub(crate) fn omitted<T: for<'de> Deserialize<'de>>() -> Option<T> {
    T::deserialize(Omitted).ok()
}

/// Go writes `null` for a list or a map nobody created: here it is an empty one.
pub(crate) fn or_empty<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(deserializer: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

struct Omitted;

/// A struct with a flattened field asks for a map too, and one whose fields all
/// have a default would pass for empty. What tells them apart is what serde
/// says each one expects.
fn is_a_map(visitor: &dyn Expected) -> bool {
    visitor.to_string() == "a map"
}

macro_rules! zero {
    ($($ask:ident $visit:ident $value:expr;)*) => {$(
        fn $ask<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            visitor.$visit($value)
        }
    )*};
}

impl<'de> Deserializer<'de> for Omitted {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Error> {
        Err(Error::custom("no data"))
    }
    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_seq(SeqDeserializer::<_, Error>::new(std::iter::empty::<()>()))
    }
    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match is_a_map(&visitor) {
            true => visitor.visit_map(MapDeserializer::<_, Error>::new(std::iter::empty::<((), ())>())),
            false => self.deserialize_any(visitor),
        }
    }
    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_none()
    }
    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _: &'static str, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_newtype_struct(self)
    }

    zero! {
        deserialize_bool visit_bool false;
        deserialize_i32 visit_i32 0;
        deserialize_i64 visit_i64 0;
        deserialize_u32 visit_u32 0;
        deserialize_u64 visit_u64 0;
        deserialize_f64 visit_f64 0.0;
        deserialize_str visit_str "";
        deserialize_string visit_str "";
    }

    forward_to_deserialize_any! {
        i8 i16 i128 u8 u16 u128 f32 char bytes byte_buf unit unit_struct
        tuple tuple_struct struct enum identifier ignored_any
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashMap};

    use serde::Deserialize;

    use super::omitted;

    #[derive(Debug, PartialEq, Default, Deserialize)]
    #[serde(default)]
    struct Page {
        rows: Vec<String>,
    }

    #[derive(Debug, PartialEq, Default, Deserialize)]
    #[serde(default)]
    struct Flat {
        #[serde(flatten)]
        page: Page,
        next: String,
    }

    /// Breakage it catches: an empty list, map or flag read as a failure; or an
    /// object that did not come taken for one with nothing in it.
    #[test]
    fn only_what_go_leaves_out_when_empty_is_empty() {
        assert_eq!(omitted::<Vec<Page>>(), Some(vec![]));
        assert_eq!(omitted::<HashMap<String, Page>>(), Some(HashMap::new()));
        assert_eq!(omitted::<BTreeMap<String, Page>>(), Some(BTreeMap::new()));
        assert_eq!(omitted::<Option<Page>>(), Some(None));
        assert_eq!((omitted::<bool>(), omitted::<i64>(), omitted::<String>()), (Some(false), Some(0), Some(String::new())));
        assert_eq!(omitted::<Page>(), None);
        assert_eq!(omitted::<Flat>(), None);
        assert_eq!(omitted::<serde_json::Value>(), None);
    }
}

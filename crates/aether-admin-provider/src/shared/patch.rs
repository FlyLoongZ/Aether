//! "which fields did the client actually send?" — the patch vocabulary of the
//! provider request bodies.
//!
//! ```ignore
//! let (fields, payload) = patch.into_parts();
//! if fields.contains("name") { … }
//! ```
//!
//! The admin tree's one definition of that vocabulary: `aether-admin-auth`'s standalone API keys
//! and `aether-admin-model`'s global models build their patches on these types instead of carrying
//! their own. Same field classification, same `from_object`, same `into_parts` for every caller.
//! Nothing here reads the host or the data layer; the items are `pub` and re-exported from
//! [`super`] so a leaf crate can name them.

use serde::{de, de::DeserializeOwned, Deserialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Deserialize an optional `f64` the console may send as a number or a numeric string.
///
/// `price_per_request`, `monthly_quota_usd` and the two timeout fields all go through it: a form input
/// arriving as `"1.5"` must not become a `400`.
pub fn deserialize_optional_f64_from_number_or_string<'de, D>(
    deserializer: D,
) -> Result<Option<f64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => number
            .as_f64()
            .filter(|value| value.is_finite())
            .map(Some)
            .ok_or_else(|| de::Error::custom("expected a finite number")),
        Some(Value::String(raw)) => raw
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .map(Some)
            .ok_or_else(|| de::Error::custom("expected a finite number or numeric string")),
        Some(_) => Err(de::Error::custom(
            "expected a finite number or numeric string",
        )),
    }
}

/// How a field appeared in the raw JSON object a `PATCH` carried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminJsonFieldState {
    /// Absent — "leave the stored value alone".
    Missing,
    /// Present and `null` — "clear it".
    Null,
    /// Present with a value — "set it".
    Present,
}

impl AdminJsonFieldState {
    pub fn is_present(self) -> bool {
        !matches!(self, Self::Missing)
    }

    pub fn is_null(self) -> bool {
        matches!(self, Self::Null)
    }
}

/// Per-field presence for one raw JSON object.
#[derive(Debug, Clone)]
pub struct AdminJsonObjectPatch {
    field_states: BTreeMap<String, AdminJsonFieldState>,
}

impl AdminJsonObjectPatch {
    fn from_object(raw_payload: &Map<String, Value>) -> Self {
        let field_states = raw_payload
            .iter()
            .map(|(key, value)| {
                let state = if value.is_null() {
                    AdminJsonFieldState::Null
                } else {
                    AdminJsonFieldState::Present
                };
                (key.clone(), state)
            })
            .collect();
        Self { field_states }
    }

    pub fn state(&self, field: &str) -> AdminJsonFieldState {
        self.field_states
            .get(field)
            .copied()
            .unwrap_or(AdminJsonFieldState::Missing)
    }

    pub fn contains(&self, field: &str) -> bool {
        self.state(field).is_present()
    }

    pub fn is_null(&self, field: &str) -> bool {
        self.state(field).is_null()
    }
}

/// A typed payload plus the field-presence map of the object it came from.
///
/// The typed struct cannot tell "absent" from "explicitly null", since both are `None` after
/// `serde`, and every provider `PATCH` route needs that distinction.
#[derive(Debug, Clone)]
pub struct AdminTypedObjectPatch<T> {
    fields: AdminJsonObjectPatch,
    pub payload: T,
}

impl<T> AdminTypedObjectPatch<T>
where
    T: DeserializeOwned,
{
    pub fn from_object(raw_payload: Map<String, Value>) -> Result<Self, serde_json::Error> {
        let fields = AdminJsonObjectPatch::from_object(&raw_payload);
        let payload = serde_json::from_value(Value::Object(raw_payload))?;
        Ok(Self { fields, payload })
    }

    pub fn state(&self, field: &str) -> AdminJsonFieldState {
        self.fields.state(field)
    }

    pub fn contains(&self, field: &str) -> bool {
        self.fields.contains(field)
    }

    pub fn is_null(&self, field: &str) -> bool {
        self.fields.is_null(field)
    }

    pub fn into_parts(self) -> (AdminJsonObjectPatch, T) {
        (self.fields, self.payload)
    }
}

#[cfg(test)]
mod tests {
    use super::{AdminJsonFieldState, AdminTypedObjectPatch};
    use serde::Deserialize;
    use serde_json::json;

    #[derive(Debug, Deserialize)]
    struct ExamplePatchPayload {
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        enabled: Option<bool>,
    }

    #[test]
    fn patch_distinguishes_missing_null_and_present() {
        let patch = AdminTypedObjectPatch::<ExamplePatchPayload>::from_object(
            json!({"description": null, "enabled": true})
                .as_object()
                .cloned()
                .expect("object"),
        )
        .expect("patch should parse");

        assert_eq!(patch.state("description"), AdminJsonFieldState::Null);
        assert!(patch.is_null("description"));
        assert!(patch.contains("description"));
        assert_eq!(patch.state("enabled"), AdminJsonFieldState::Present);
        assert_eq!(patch.state("absent"), AdminJsonFieldState::Missing);
        assert!(!patch.contains("absent"));

        let (fields, payload) = patch.into_parts();
        assert!(!fields.contains("absent"));
        assert_eq!(payload.description, None);
        assert_eq!(payload.enabled, Some(true));
    }
}

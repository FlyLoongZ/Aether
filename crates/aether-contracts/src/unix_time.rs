//! Strongly typed unix timestamps.
//!
//! # The rule
//!
//! **An instant is a value of [`UnixSecs`], [`UnixMillis`], or
//! [`DateTime<Utc>`]. A raw `u64` in a timestamp position is a bug**, even when
//! a field name such as `created_at_unix_ms` claims a unit. Field names are
//! documentation that nothing enforces; these two types are the enforcement.
//!
//! # Why this module exists
//!
//! PostgreSQL's `EXTRACT(EPOCH FROM ts)` returns **seconds**, not
//! milliseconds. A projection written as
//!
//! ```sql
//! EXTRACT(EPOCH FROM created_at)::bigint AS created_at_unix_ms
//! ```
//!
//! therefore stores seconds in a field whose name promises milliseconds. This
//! codebase named such a projection by two conventions at once — the value was
//! seconds, the name said millis — and consumers had no way to tell which they
//! were holding. Formatting a seconds value as if it were millis
//! renders 1970; the unit confusion was papered over by a runtime guess,
//! `stored_timestamp_unix_secs`, which treats anything below `10^10` as seconds
//! and anything above it as millis. Every value that heuristic accepts is a
//! value the type system could have rejected.
//!
//! # Deliberate non-features
//!
//! * **No `From<u64>` / `Into<u64>`.** Constructor and accessor are explicit:
//!   `UnixSecs::new(raw)` and `.get()`. A blanket `From` would let any bare
//!   `u64` slide into a timestamp position through `?`, `into()`, or a struct
//!   literal, restoring exactly the ambiguity this module removes. Writing
//!   `UnixMillis::new(x)` at the call site is one line of friction in exchange
//!   for a unit the compiler checks.
//! * **No conversion between [`UnixSecs`] and [`UnixMillis`] outside the two
//!   named methods** [`UnixSecs::to_millis`] and
//!   [`UnixMillis::to_secs_truncating`]. Mixing the two units must be a
//!   compile error, and it is: neither type derefs, coerces, or converts into
//!   the other implicitly.
//! * **No `Sub` between two instants.** Instants do not subtract into another
//!   instant; [`UnixSecs::saturating_sub`] returns a scalar duration so it
//!   cannot be mistaken for a timestamp.
//! * **No `Default`.** `UnixSecs::default()` would be the epoch, which is what
//!   a missing or uninitialized field looks like once it has been formatted.
//!   Absence stays `Option<UnixSecs>`.
//! * **No silent wrapping.** Every narrowing conversion uses `try_from` and
//!   every widening one saturates. `as i64` is banned from this module: it
//!   wraps `u64::MAX` to `-1`, which is how a far-future sentinel used to render
//!   as 1969.
//!
//! `Debug` keeps the derived `UnixSecs(1700000000)` shape so logs show the raw
//! integer next to the type that names its unit. `Display` is the human
//! rendering and is always RFC 3339 UTC.

use std::fmt;
use std::ops::Add;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, SecondsFormat, TimeZone, Utc};
use serde::{Deserialize, Serialize};

/// Rendered by `Display` when the stored value cannot be represented as a
/// `DateTime<Utc>`.
///
/// Printing the raw integer instead would be indistinguishable from a real
/// timestamp of that magnitude, which is the confusion this module exists to
/// end; callers that need the number can ask for it through the typed
/// `get()` accessor.
const INVALID_DISPLAY: &str = "<invalid unix time>";

/// An instant counted in whole seconds since the unix epoch.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UnixSecs(u64);

impl UnixSecs {
    /// Wraps a count of seconds since the epoch.
    pub const fn new(unix_secs: u64) -> Self {
        Self(unix_secs)
    }

    /// Wraps a count of seconds since the epoch.
    ///
    /// Alias of [`UnixSecs::new`] for call sites that are deliberately taking
    /// over a raw stored integer, so that "this number really is seconds" is
    /// visible in the code that claims it.
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// Seconds since the epoch.
    ///
    /// The only way out of the type: the unit is visible on the binding, not
    /// inferred from the field name it was stored in.
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Calendar rendering in UTC, or `None` when the value is outside the range
    /// `DateTime<Utc>` can represent (roughly ±262 000 years).
    ///
    /// `i64::try_from` is used instead of `as i64` on purpose: the cast wraps
    /// `u64::MAX` to `-1` and would silently answer 1969.
    /// Render as RFC 3339 UTC with second precision, e.g. `2023-11-14T22:13:20Z`.
    ///
    /// `None` when the value is outside the representable calendar range, so a
    /// caller can omit the field instead of printing a sentinel. This is the
    /// replacement for the old `unix_secs_to_rfc3339(u64)` helper: the unit is
    /// now named at the call site by the type it is called on.
    pub fn to_rfc3339(self) -> Option<String> {
        Some(
            self.try_to_datetime()?
                .to_rfc3339_opts(SecondsFormat::Secs, true),
        )
    }

    pub fn try_to_datetime(self) -> Option<DateTime<Utc>> {
        let unix_secs = i64::try_from(self.0).ok()?;
        DateTime::<Utc>::from_timestamp(unix_secs, 0)
    }

    /// Converts to milliseconds, saturating at [`u64::MAX`].
    pub const fn to_millis(self) -> UnixMillis {
        UnixMillis(self.0.saturating_mul(1_000))
    }

    /// Adds whole seconds, saturating at [`u64::MAX`].
    pub const fn saturating_add(self, delta_secs: u64) -> Self {
        Self(self.0.saturating_add(delta_secs))
    }

    /// Whole seconds elapsed from `other` to `self`, saturating at zero.
    ///
    /// Returns a scalar, not an instant: a duration must not be usable as a
    /// timestamp.
    pub const fn saturating_sub(self, other: Self) -> u64 {
        self.0.saturating_sub(other.0)
    }
}

impl Add<u64> for UnixSecs {
    type Output = Self;

    // Saturating rather than wrapping: an `Add` that panics in debug and
    // produces 1970 in release is the failure mode this module replaces.
    fn add(self, delta_secs: u64) -> Self {
        self.saturating_add(delta_secs)
    }
}

impl fmt::Display for UnixSecs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.try_to_datetime() {
            Some(datetime) => f.write_str(&datetime.to_rfc3339_opts(SecondsFormat::Secs, true)),
            None => f.write_str(INVALID_DISPLAY),
        }
    }
}

/// An instant counted in whole milliseconds since the unix epoch.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UnixMillis(u64);

impl UnixMillis {
    /// Wraps a count of milliseconds since the epoch.
    pub const fn new(unix_millis: u64) -> Self {
        Self(unix_millis)
    }

    /// Wraps a count of milliseconds since the epoch.
    ///
    /// Alias of [`UnixMillis::new`] for call sites that are deliberately taking
    /// over a raw stored integer, so that "this number really is milliseconds"
    /// is visible in the code that claims it.
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// Milliseconds since the epoch.
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Calendar rendering in UTC, or `None` when the value is outside the range
    /// `DateTime<Utc>` can represent.
    ///
    /// `i64::try_from` is used instead of `as i64` on purpose: the cast wraps
    /// `u64::MAX` to `-1` and would silently answer 1969.
    /// Render as RFC 3339 UTC with fixed millisecond precision,
    /// e.g. `2023-11-14T22:13:20.123Z`.
    ///
    /// Fixed width on purpose: a millisecond value never collapses into the
    /// seconds shape, so the two units stay distinguishable in output too.
    pub fn to_rfc3339(self) -> Option<String> {
        Some(
            self.try_to_datetime()?
                .to_rfc3339_opts(SecondsFormat::Millis, true),
        )
    }

    pub fn try_to_datetime(self) -> Option<DateTime<Utc>> {
        let unix_millis = i64::try_from(self.0).ok()?;
        DateTime::<Utc>::from_timestamp_millis(unix_millis)
    }

    /// Truncates to whole seconds, dropping the sub-second remainder.
    ///
    /// Lossy by construction, hence the name: `1_700_000_000_999` becomes
    /// `1_700_000_000`, never a rounded instant.
    pub const fn to_secs_truncating(self) -> UnixSecs {
        UnixSecs(self.0 / 1_000)
    }

    /// Adds whole milliseconds, saturating at [`u64::MAX`].
    pub const fn saturating_add(self, delta_millis: u64) -> Self {
        Self(self.0.saturating_add(delta_millis))
    }

    /// Whole milliseconds elapsed from `other` to `self`, saturating at zero.
    ///
    /// Returns a scalar, not an instant: a duration must not be usable as a
    /// timestamp.
    pub const fn saturating_sub(self, other: Self) -> u64 {
        self.0.saturating_sub(other.0)
    }
}

impl Add<u64> for UnixMillis {
    type Output = Self;

    // Saturating for the same reason as `UnixSecs`: silent wrap is the bug.
    fn add(self, delta_millis: u64) -> Self {
        self.saturating_add(delta_millis)
    }
}

impl fmt::Display for UnixMillis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.try_to_datetime() {
            Some(datetime) => f.write_str(&datetime.to_rfc3339_opts(SecondsFormat::Millis, true)),
            None => f.write_str(INVALID_DISPLAY),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{rfc3339_utc, rfc3339_utc_opt, rfc3339_with_offset, UnixMillis, UnixSecs};
    use chrono::{DateTime, TimeZone, Utc};

    /// A whole second, 2023-11-14T22:13:20Z, paired with a millis sibling that
    /// carries a non-zero sub-second part.
    const SAMPLE_SECS: u64 = 1_700_000_000;
    const SAMPLE_MILLIS: u64 = 1_700_000_000_123;

    /// The one shape every timestamp string this service emits must have.
    ///
    /// `^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?Z$`
    ///
    /// Hand-rolled instead of a regex so this crate does not depend on the regex
    /// engine for a test, and so a failure can name the byte that broke shape.
    fn assert_golden_rfc3339(value: &str) {
        let bytes = value.as_bytes();
        let fail = |why: String| -> ! {
            panic!("`{value}` is not the golden RFC 3339 shape: {why}");
        };

        if bytes.len() < 20 {
            fail(format!("only {} bytes, need at least 20", bytes.len()));
        }
        for offset in [0, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17, 18] {
            if !bytes[offset].is_ascii_digit() {
                fail(format!("byte {offset} is not a digit"));
            }
        }
        for (offset, expected) in [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')] {
            if bytes[offset] != expected {
                fail(format!(
                    "byte {offset} is `{}`, expected `{}`",
                    bytes[offset] as char, expected as char
                ));
            }
        }

        // Either an immediate `Z`, or `.` + at least one digit + `Z`.
        let tail = &bytes[19..];
        match tail {
            [b'Z'] => {}
            [b'.', fraction @ .., b'Z'] => {
                if fraction.is_empty() || !fraction.iter().all(u8::is_ascii_digit) {
                    fail("the fractional part is empty or not all digits".to_string());
                }
            }
            _ => fail(
                "must end with `Z`, or `.<digits>Z` (no `+00:00`, no lowercase `z`, no missing suffix)"
                    .to_string(),
            ),
        }
    }

    /// Every instant a consumer might realistically hold, from the epoch to the
    /// last second of a year, at second through nanosecond precision.
    fn golden_samples() -> Vec<DateTime<Utc>> {
        let utc = Utc;
        vec![
            // The epoch is a valid instant, not a sentinel.
            utc.timestamp_opt(0, 0).unwrap(),
            // A whole second: no fractional part may be invented.
            utc.timestamp_opt(1_700_000_000, 0).unwrap(),
            // Millisecond, microsecond and nanosecond precision.
            utc.timestamp_opt(1_700_000_000, 123_000_000).unwrap(),
            utc.timestamp_opt(1_700_000_000, 123_456_000).unwrap(),
            utc.timestamp_opt(1_700_000_000, 123_456_789).unwrap(),
            // Last second of 2024, so the year/month/day boundaries are exercised.
            utc.timestamp_opt(1_735_689_599, 999_999_999).unwrap(),
        ]
    }

    #[test]
    fn golden_shape_holds_for_the_z_renderers() {
        // Protects: the single output contract. Every sanctioned UTC renderer
        // produces exactly one shape, so two producers can never spell the same
        // instant differently and break string comparison or sorting.
        for sample in golden_samples() {
            assert_golden_rfc3339(&rfc3339_utc(sample));
            let optional = rfc3339_utc_opt(Some(sample)).expect("Some stays Some");
            assert_golden_rfc3339(&optional);
        }
        assert_eq!(rfc3339_utc_opt(None), None);
    }

    #[test]
    fn golden_shape_rejects_what_the_renderers_used_to_emit() {
        // Protects the *validator* itself: a shape check that accepts everything
        // would let the old spellings back in silently.
        for bad in [
            // chrono's plain `to_rfc3339()` spelling for UTC.
            "2023-11-14T22:13:20+00:00",
            // Lowercase designator (RFC 3339 allows it, we do not: it sorts
            // differently).
            "2023-11-14T22:13:20z",
            // `Display`-style space separator.
            "2023-11-14 22:13:20Z",
            // Empty fractional part.
            "2023-11-14T22:13:20.Z",
            // Missing suffix entirely (a naive local time).
            "2023-11-14T22:13:20",
            // Truncated.
            "2023-11-14T22:13:2Z",
        ] {
            let outcome = std::panic::catch_unwind(|| assert_golden_rfc3339(bad));
            assert!(outcome.is_err(), "`{bad}` should have been rejected");
        }
    }

    #[test]
    fn offset_renderer_keeps_its_offset_and_is_the_only_exception() {
        // Protects: `rfc3339_with_offset` exists for calendar labels in a
        // caller-requested zone, so it must NOT be forced to `Z` — and the
        // golden shape must therefore stay scoped to the two `Z` renderers.
        let shanghai = chrono::FixedOffset::east_opt(8 * 3600).expect("+08:00 is valid");
        let value = shanghai
            .with_ymd_and_hms(2024, 4, 1, 0, 0, 0)
            .single()
            .expect("2024-04-01T00:00:00+08:00 is valid");
        let rendered = rfc3339_with_offset(value);

        assert_eq!(rendered, "2024-04-01T00:00:00+08:00");
        assert!(!rendered.ends_with('Z'));
        assert!(
            rendered.ends_with("+08:00"),
            "the offset is the whole reason this renderer exists: {rendered}"
        );

        // And the same instant through the `Z` renderer moves the calendar date
        // back a day in UTC — which is exactly why the offset form is kept.
        let as_utc = rfc3339_utc(value.with_timezone(&Utc));
        assert_eq!(as_utc, "2024-03-31T16:00:00Z");
        assert_golden_rfc3339(&as_utc);
    }

    #[test]
    fn display_secs_is_rfc3339_utc_without_subseconds() {
        // Protects: the seconds rendering keeps the `Z` suffix and never
        // invents a fractional part.
        assert_eq!(
            UnixSecs::new(SAMPLE_SECS).to_string(),
            "2023-11-14T22:13:20Z"
        );
    }

    #[test]
    fn display_millis_is_rfc3339_utc_with_fixed_millis() {
        // Protects: a millis value always renders exactly three sub-second
        // digits, so it can never be mistaken for a seconds value.
        assert_eq!(
            UnixMillis::new(SAMPLE_MILLIS).to_string(),
            "2023-11-14T22:13:20.123Z"
        );
    }

    #[test]
    fn display_millis_keeps_trailing_zero_millis() {
        // Protects: `SecondsFormat::Millis` is fixed-width; a whole-second
        // millis value must not collapse to the `Secs` shape and hide that a
        // millis value was formatted.
        assert_eq!(
            UnixMillis::new(1_700_000_000_000).to_string(),
            "2023-11-14T22:13:20.000Z"
        );
    }

    #[test]
    fn display_epoch_zero_for_both_units() {
        // Protects: 0 is a valid instant (the epoch), not an absent-value
        // sentinel or an error.
        assert_eq!(UnixSecs::new(0).to_string(), "1970-01-01T00:00:00Z");
        assert_eq!(UnixMillis::new(0).to_string(), "1970-01-01T00:00:00.000Z");
    }

    #[test]
    fn out_of_range_secs_is_none_and_does_not_wrap() {
        // Protects: `u64::MAX` seconds is out of range, reports `None`, and
        // renders the invalid marker instead of panicking.
        let value = UnixSecs::new(u64::MAX);
        assert!(value.try_to_datetime().is_none());
        assert_eq!(value.to_string(), "<invalid unix time>");
    }

    #[test]
    fn out_of_range_secs_does_not_render_1969() {
        // Protects: the removed `as i64` behaviour. `u64::MAX as i64 == -1`,
        // which formats as 1969-12-31T23:59:59Z; the type must never reproduce
        // that wrap.
        let rendered = UnixSecs::new(u64::MAX).to_string();
        assert_ne!(rendered, "1969-12-31T23:59:59Z");
        assert!(
            !rendered.contains("1969"),
            "wrapped to pre-epoch: {rendered}"
        );
    }

    #[test]
    fn out_of_range_millis_is_none_and_does_not_wrap() {
        // Protects: the same no-wrap/no-panic guarantee for the millis type,
        // which would otherwise render 1969-12-31T23:59:59.999Z.
        let value = UnixMillis::new(u64::MAX);
        assert!(value.try_to_datetime().is_none());
        assert_eq!(value.to_string(), "<invalid unix time>");
        assert!(!value.to_string().contains("1969"));
    }

    #[test]
    fn out_of_range_just_inside_i64_still_does_not_panic() {
        // Protects: `i64::try_from` succeeding is not enough — values past
        // chrono's calendar range must also degrade to the marker rather than
        // panic.
        let value = UnixMillis::new(u64::try_from(i64::MAX).expect("i64::MAX is positive"));
        assert!(value.try_to_datetime().is_none());
        assert_eq!(value.to_string(), "<invalid unix time>");
    }

    #[test]
    fn far_future_in_range_display_does_not_panic() {
        // Protects: a value chrono can represent but a four-digit RFC 3339 year
        // cannot must still format (chrono emits an explicit year sign) instead
        // of unwinding inside `Display`.
        let value = UnixSecs::new(300_000_000_000);
        assert!(value.try_to_datetime().is_some());
        let rendered = value.to_string();
        assert!(!rendered.is_empty());
        assert_ne!(rendered, "<invalid unix time>");
    }

    #[test]
    fn secs_millis_round_trip_preserves_whole_seconds() {
        // Protects: the seconds -> millis -> seconds path is lossless for whole
        // seconds, so the widening conversion is safe to apply anywhere.
        let secs = UnixSecs::new(SAMPLE_SECS);
        assert_eq!(secs.to_millis().to_secs_truncating(), secs);
    }

    #[test]
    fn millis_to_secs_truncates_the_sub_second_part() {
        // Protects: conversion truncates instead of rounding (1_700_000_000_999
        // must not become 1_700_000_001) and drops sub-second millis entirely.
        assert_eq!(
            UnixMillis::new(SAMPLE_MILLIS).to_secs_truncating(),
            UnixSecs::new(SAMPLE_SECS)
        );
        assert_eq!(
            UnixMillis::new(1_700_000_000_999).to_secs_truncating(),
            UnixSecs::new(SAMPLE_SECS)
        );
        assert_eq!(UnixMillis::new(999).to_secs_truncating(), UnixSecs::new(0));
    }

    #[test]
    fn serde_is_transparent_plain_integer() {
        // Protects: caches and JSON payloads keep the bare-integer wire shape, so
        // introducing the type does not change any stored or transmitted data.
        assert_eq!(serde_json::to_string(&UnixSecs::new(5)).unwrap(), "5");
        assert_eq!(serde_json::to_string(&UnixMillis::new(5)).unwrap(), "5");

        let secs: UnixSecs = serde_json::from_str("5").unwrap();
        assert_eq!(secs, UnixSecs::new(5));
        let millis: UnixMillis = serde_json::from_str("5").unwrap();
        assert_eq!(millis, UnixMillis::new(5));
    }

    #[test]
    fn serde_round_trips_large_and_zero_values() {
        // Protects: the transparent representation survives the full range the
        // wire format can carry, including the epoch and out-of-range sentinels.
        for raw in [0, 1, SAMPLE_MILLIS, u64::MAX] {
            let millis = UnixMillis::new(raw);
            let encoded = serde_json::to_string(&millis).unwrap();
            assert_eq!(encoded, raw.to_string());
            assert_eq!(
                serde_json::from_str::<UnixMillis>(&encoded).unwrap(),
                millis
            );
        }
    }

    #[test]
    fn saturating_add_clamps_at_the_boundary() {
        // Protects: arithmetic near `u64::MAX` clamps instead of wrapping to
        // zero for both units, and `Add` cannot panic in debug builds.
        assert_eq!(
            UnixSecs::new(u64::MAX).saturating_add(7),
            UnixSecs::new(u64::MAX)
        );
        assert_eq!(
            UnixMillis::new(u64::MAX).saturating_add(7),
            UnixMillis::new(u64::MAX)
        );
        assert_eq!(UnixSecs::new(u64::MAX) + 7, UnixSecs::new(u64::MAX));
        assert_eq!(UnixMillis::new(u64::MAX) + 7, UnixMillis::new(u64::MAX));

        // Below the boundary the addition is ordinary.
        assert_eq!(UnixSecs::new(10) + 5, UnixSecs::new(15));
        assert_eq!(UnixMillis::new(10).saturating_add(5), UnixMillis::new(15));
    }

    #[test]
    fn to_millis_saturates_instead_of_wrapping() {
        // Protects: the seconds -> millis multiply cannot wrap `u64::MAX` back
        // to a small (1970-looking) value.
        assert_eq!(
            UnixSecs::new(u64::MAX).to_millis(),
            UnixMillis::new(u64::MAX)
        );
        assert_eq!(UnixSecs::new(1).to_millis(), UnixMillis::new(1_000));
    }

    #[test]
    fn saturating_sub_returns_a_scalar_duration() {
        // Protects: subtracting instants yields a scalar, floors at zero for a
        // reversed range, and never fabricates an instant.
        assert_eq!(
            UnixSecs::new(SAMPLE_SECS).saturating_sub(UnixSecs::new(SAMPLE_SECS - 20)),
            20
        );
        assert_eq!(
            UnixSecs::new(SAMPLE_SECS - 20).saturating_sub(UnixSecs::new(SAMPLE_SECS)),
            0
        );
        assert_eq!(
            UnixMillis::new(SAMPLE_MILLIS).saturating_sub(UnixMillis::new(SAMPLE_MILLIS - 20)),
            20
        );
        assert_eq!(
            UnixMillis::new(SAMPLE_MILLIS - 20).saturating_sub(UnixMillis::new(SAMPLE_MILLIS)),
            0
        );
    }

    #[test]
    fn ordering_and_accessors_follow_the_raw_value() {
        // Protects: derived `Ord`/`Eq`/`Hash` compare the epoch count, so the
        // types stay usable as `BTreeMap` keys and sort correctly.
        assert!(UnixSecs::new(1) < UnixSecs::new(2));
        assert!(UnixMillis::new(999) < UnixMillis::new(1_000));
        assert_eq!(UnixSecs::from_raw(SAMPLE_SECS).get(), SAMPLE_SECS);
        assert_eq!(UnixMillis::from_raw(SAMPLE_MILLIS).get(), SAMPLE_MILLIS);
    }
}

/// Render an instant as RFC 3339 in UTC with the `Z` suffix.
///
/// This is the **only** sanctioned boundary formatter. chrono's plain
/// `to_rfc3339()` writes UTC as `+00:00`; RFC 3339 §5.1 only guarantees that
/// timestamps sort as strings when every producer spells the suffix the same
/// way, so the project standardises on `Z`.
///
/// `SecondsFormat::AutoSi` keeps whatever fractional precision the value has
/// (0, 3, 6 or 9 digits) instead of forcing a width, so a millisecond-precision
/// instant still renders its milliseconds.
pub fn rfc3339_utc(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::AutoSi, true)
}

/// [`rfc3339_utc`] for an optional instant; `None` stays `None` so a caller can
/// omit the field rather than print a sentinel.
pub fn rfc3339_utc_opt(value: Option<DateTime<Utc>>) -> Option<String> {
    value.map(rfc3339_utc)
}

/// Render an instant as RFC 3339 **keeping its own UTC offset**.
///
/// There is exactly one legitimate reason to prefer this over [`rfc3339_utc`]:
/// the value is a *calendar label in a caller-requested time zone*, not an
/// instant consumers compare across zones. A monthly bucket end rendered in
/// `Asia/Shanghai` must stay `2024-04-01T00:00:00+08:00`; converting it to `Z`
/// would print `2024-03-31T16:00:00Z` and move the calendar date back a day, so
/// anything that reads the date part of the string would disagree with the
/// bucket it labels.
///
/// Everything else must use [`rfc3339_utc`]: two producers that spell the same
/// instant differently cannot be compared or sorted as strings.
///
/// Generic over the zone so this crate does not have to depend on a time-zone
/// database; any `TimeZone` whose offset implements `Display` works, which
/// includes `chrono_tz::Tz`.
pub fn rfc3339_with_offset<Tz>(value: DateTime<Tz>) -> String
where
    Tz: TimeZone,
    Tz::Offset: std::fmt::Display,
{
    value.to_rfc3339_opts(SecondsFormat::AutoSi, false)
}

// ---------------------------------------------------------------------------
// Clock readers
// ---------------------------------------------------------------------------
//
// The three functions below are deliberately thin readers of the system clock.
// They carry no policy: no caching, no monotonic guard, no rounding, and no
// "take it once and remember it" state, because a caller that needs any of
// those things owns the value itself and must be able to inject it. The untyped
// `u64` these return is the edge of the type system, not its centre: the moment
// a clock reading enters a struct field, a database column, or a log field, it
// belongs in [`UnixSecs`] or [`UnixMillis`], which name its unit and are what
// callers should carry. These readers exist so that the two-line
// `SystemTime::now().duration_since(UNIX_EPOCH)` dance is written once instead
// of in every crate that needs the current instant.

/// Wall-clock time now, as whole seconds since the unix epoch.
pub fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// 注入型 `now` 是整秒（`u64`），而库里的瞬时列是 `timestamptz`。
///
/// 这个函数存在的意义是「把**同一个** `now_unix_secs` 折算成瞬时」，
/// 而不是另取一次 `Utc::now()`：窗口边界是用同一个 `now_unix_secs` 算出来的，
/// 记录的时间若来自另一次读数，就可能落在自己所属的窗口之外。
pub fn instant_from_unix_secs(unix_secs: u64) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::<chrono::Utc>::from_timestamp(i64::try_from(unix_secs).unwrap_or(i64::MAX), 0)
        .unwrap_or(chrono::DateTime::<chrono::Utc>::MAX_UTC)
}

/// Wall-clock time now, as whole milliseconds since the unix epoch.
pub fn current_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

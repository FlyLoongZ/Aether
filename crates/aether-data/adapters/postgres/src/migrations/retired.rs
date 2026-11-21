//! Applied migration versions whose SQL files were deliberately removed.
//!
//! A tombstone is not "ignore every unknown version": only versions listed here
//! are accepted without an embedded file. Add a version only after its effect
//! is present in the baseline snapshot, otherwise a fresh database and an
//! upgraded database stop agreeing on the schema.
//!
//! Keep the list sorted and unique; the validation path binary-searches it.

pub(super) const RETIRED_MIGRATION_VERSIONS: &[i64] = &[];

#[cfg(test)]
pub(super) fn list_is_sorted_and_unique(versions: &[i64]) -> bool {
    versions.windows(2).all(|pair| pair[0] < pair[1])
}

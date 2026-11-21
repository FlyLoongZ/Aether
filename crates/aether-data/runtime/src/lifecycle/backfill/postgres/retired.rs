//! Applied backfill versions whose SQL files were deliberately removed.
//!
//! The backfill runner keeps every historical manifest by default because
//! deployed databases retain their versions. A version may be removed only
//! after its effect is covered elsewhere and the version is added here. The
//! list is sorted and unique; validation binary-searches it.

pub(super) const RETIRED_BACKFILL_VERSIONS: &[i64] =
    &[20260517012000, 20260722140744, 20261121000000];

#[cfg(test)]
pub(super) fn list_is_sorted_and_unique(versions: &[i64]) -> bool {
    versions.windows(2).all(|pair| pair[0] < pair[1])
}

//! The three pure vocabularies this family shares with the rest of the admin tree.
//!
//! `paths` and `payloads` came over verbatim from
//! `handlers/admin/model/shared/`; `patch` is a copy, and its module doc says why.

pub(crate) mod patch;
pub(crate) mod paths;
pub(crate) mod payloads;

pub(crate) use self::paths::*;
pub(crate) use self::payloads::*;

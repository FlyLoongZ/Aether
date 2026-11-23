//! The two pure vocabularies this family shares with the rest of the admin tree.
//!
//! `paths` and `payloads` came over verbatim from `handlers/admin/model/shared/`. The
//! PATCH-presence vocabulary they are written against is not defined here: it is
//! [`aether_domain_provider::shared`]'s, imported rather than copied.

pub(crate) mod paths;
pub(crate) mod payloads;

pub(crate) use self::paths::*;
pub(crate) use self::payloads::*;

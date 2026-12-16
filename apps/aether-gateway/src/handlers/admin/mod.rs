mod announcements;
pub(crate) mod auth;
mod billing;
pub(super) mod endpoint;
pub(crate) mod features;
mod model;
pub(crate) mod observability;
pub(crate) mod provider;
mod routing;
pub(crate) mod system;
mod users;

pub(super) mod request;
pub(super) mod routes;

pub(crate) use self::routes::maybe_build_local_admin_response;
pub(crate) use aether_domain_provider::ops::providers::admin_provider_ops_credential_snapshot;

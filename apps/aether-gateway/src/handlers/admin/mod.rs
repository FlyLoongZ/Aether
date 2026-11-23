mod announcements;
pub(crate) mod auth;
mod billing;
pub(super) mod endpoint;
pub(crate) mod features;
mod model;
pub(crate) mod observability;
pub(crate) mod provider;
mod referrals;
mod routing;
pub(crate) mod system;
mod users;

pub(super) mod request;
pub(super) mod routes;

#[cfg(test)]
pub(crate) use self::model::{
    set_admin_external_models_source_url_for_tests, ADMIN_EXTERNAL_MODELS_CONFIG_MUTATION_LOCK_KEY,
};
#[cfg(test)]
pub(crate) use self::request::AdminAppState;
#[cfg(test)]
pub(crate) use self::request::AdminRequestContext;
pub(crate) use self::routes::maybe_build_local_admin_response;
pub(crate) use self::system::{
    execute_admin_system_import_exclusively, AdminSystemImportLockError,
};
pub(crate) use aether_domain_provider::ops::providers::admin_provider_ops_credential_snapshot;

#[cfg(test)]
pub(crate) use aether_domain_system::export::SystemExportMode;

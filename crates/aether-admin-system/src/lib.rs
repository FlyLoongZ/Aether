//! The admin system handler family, below the gateway binary.
//!
//! `handlers/admin/system/**` moved out of `apps/aether-gateway` whole — 9,087
//! lines across 22 files — together with the four `AppState` extension files in
//! `handlers/admin/request/system/` whose only callers were this family's routes.
//! It reaches the process only through [`SystemHost`].
//!
//! # What this family is
//!
//! Everything an operator does to the *instance* rather than to a user or a
//! provider: the system settings and the config document, the three
//! export/import pairs, the in-place self-update, the module registry and its
//! enable switches, the hand-registered proxy nodes, the management tokens, the
//! per-key adaptive RPM mode, the email templates, and the maintenance tasks
//! (cleanup, purge, manual usage cleanup).
//!
//! Those look like ten families. They are one because they share a vocabulary:
//! the same `system_manage` route family and the same config document, and a
//! change to one usually reaches the others (an export that must redact what the
//! config endpoint writes; a module whose enable key lives in the settings the
//! settings endpoint owns).
//!
//! # What stayed in the app
//!
//! * `impl SystemHost for AppState` — the single place that says "this process is
//!   the system host", with `GatewayError::into_contract_error` at each method so
//!   a `Client { status }` survives the boundary.
//! * `handlers/admin/system/{mod,routes}.rs` — thin re-exports plus the
//!   cross-family dispatch order. This family's dispatcher chains into three
//!   *other* admin families (`auth::oauth`, `model::catalog`, `provider::pool`)
//!   at fixed positions, so the composition has to live where those families are
//!   nameable.
//! * The family's tests that construct an `AppState` (the import-lock round trip,
//!   the update-capability shape). They assert on process-level behaviour, which
//!   is exactly what a crate-side host would have to reimplement.
//!
//! # What moved *in* from elsewhere
//!
//! Four small vocabularies that only this family used, and that the app now
//! re-exports from here:
//!
//! * [`export::SystemExportMode`] — from `handlers/admin/request/system/export.rs`.
//!   The import side reads it too, so it cannot live above either one.
//! * [`cleanup::ManualUsageCleanupMode`] / [`cleanup::ManualUsageCleanupOptions`] /
//!   [`cleanup::ManualUsageCleanupPreview`] — from
//!   `maintenance/runtime/usage_cleanup.rs`. They are the *request* shape; the
//!   maintenance runner only consumes them.
//! * The four `handlers/admin/request/system/{adaptive,modules,proxy_nodes,templates}.rs`
//!   `AppState` blocks. Each method there had exactly one caller: this family's
//!   route dispatcher.
//!
//! # How a handler reaches the host
//!
//! Every entry point takes `&AdminAppState<'_, H>` where `H: SystemHost`.
//! `AdminAppState` derefs to `H`, so `state.<trait method>()` resolves through the
//! deref and the spelled name did not change when the trait appeared. Three kinds
//! of call site did change:
//!
//! * the ~30 one-line app forwards became `state.data().<x>()` — listed in
//!   [`host`], under "the rule this file applies";
//! * the 20 `state.read_system_config_json_value(..)` calls became
//!   `state.read_system_config_value(..)`, the `SystemConfigSource` port the app's
//!   method already implements;
//! * `state.app()` disappeared except where a `&H` is genuinely needed (the ports
//!   that want `&impl Trait` rather than a `&dyn`).
//!
//! # Deliberate duplications
//!
//! Four pure things are copied rather than reached, each with a `**if this
//! changes, that copy must learn it**` note at the definition:
//! `pure::endpoint_signature::admin_endpoint_signature` (the app's
//! `api/ai/registry.rs` table, as `aether-admin-users` already copied it),
//! `proxy_error::build_proxy_error_response` (the app's admin-proxy envelope),
//! `pure::upstream_text::{format_upstream_request_error, normalize_socks5_proxy_url}`
//! (the app's transport module), and two module config-key constants in
//! [`modules`].

pub mod adaptive;
pub mod cleanup;
pub mod configs;
pub mod export;
pub mod host;
pub mod import_lock;
pub mod management_tokens;
pub mod modules;
pub mod paths;
pub mod proxy_error;
pub mod proxy_nodes;
pub mod settings;
pub mod smtp;
pub mod system_routes;
pub mod templates;
pub mod update;

mod pure;

pub use self::cleanup::{
    ManualUsageCleanupMode, ManualUsageCleanupOptions, ManualUsageCleanupPreview,
};
pub use self::configs::{apply_admin_system_config_update, is_sensitive_admin_system_config_key};
pub use self::export::{
    build_admin_system_export_providers_payload, project_admin_system_export_json,
    project_admin_system_export_optional_url, project_admin_system_export_url, SystemExportMode,
    ADMIN_SYSTEM_EXPORT_CREDENTIALS_NOT_EXPORTED, ADMIN_SYSTEM_EXPORT_PAGE_LIMIT,
};
pub use self::host::{
    data_layer_error, ManualUsageCleanupStartError, ManualUsageCleanupStarted,
    ProviderOpsCredentialSnapshot, PurgeTaskStarted, SystemCleanupReport, SystemHost,
    SystemPurgeTaskKind,
};
pub use self::import_lock::{
    execute_admin_system_import_exclusively, release_admin_system_import_lease,
    try_acquire_admin_system_import_lease, AdminSystemImportLockError,
};
pub use self::settings::current_aether_version;

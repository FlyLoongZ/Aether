//! The capabilities this family needs from the process it runs in.
//!
//! The only implementor is the gateway's `AppState`, inside the binary. The rule: anything
//! reachable through `AdminHostCore`, `runtime` or [`SystemConfigSource`] does not go here;
//! [`SystemConfigSource`] is a supertrait because the app already implements it.
//! [`ProviderHost`] is extended rather than duplicated: four catalogue reads open
//! credential envelopes where the plain data-layer read hands back ciphertext, and the payload
//! builders take the provider family's own request types.
//! The one gate that stays in the app is the external-model source check: inside
//! this crate `cfg!(test)` means this crate's test build, which the app's tests
//! never enable.

use std::future::Future;

use aether_domain_provider::host::ProviderHost;
use aether_contracts::{ContractError, ProxySnapshot};
use aether_data_contracts::repository::global_models::{
    CreateAdminGlobalModelRecord, StoredAdminGlobalModel, UpdateAdminGlobalModelRecord,
};
use aether_scheduler_core::SchedulerOrderingConfig;
use aether_system_config::SystemConfigSource;
use serde_json::Value;

/// What `model` cannot get from the data-layer forwards / `runtime()`, the system-config port,
/// or [`ProviderHost`].
pub trait ModelHost: ProviderHost + SystemConfigSource {
    // ---------------------------------------------------------------------
    // 1. The scheduler's own view of the system-default routing group
    // ---------------------------------------------------------------------

    /// The ordering config of the enabled system-default routing group. Not
    /// a plain `data_find_routing_group(SystemDefault)`: "no group" and "its `default_policy`
    /// does not parse" are decided next to the scheduler, with the `warn!` an operator
    /// reads. `ObservabilityHost` declares the same method.
    fn system_default_routing_ordering_config<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Option<SchedulerOrderingConfig>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 2. A system-config write with the process's cache fan-out
    // ---------------------------------------------------------------------

    /// Write one system-config value and publish it to the process's caches. Not
    /// a plain `upsert_system_config_value(..)` forward: the write also publishes to
    /// `AppState::system_config_cache` and drops five derived caches when the key is one
    /// they read.
    fn upsert_system_config_json_value<'a>(
        &'a self,
        key: &'a str,
        value: &'a Value,
        description: Option<&'a str>,
    ) -> impl Future<Output = Result<Value, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 3. Proxy nodes: the catalogue row plus its decrypted password
    // ---------------------------------------------------------------------

    /// The proxy snapshot a configured proxy-node id resolves to, if it is usable. Reads
    /// the node, refuses it unless it is `online`, decrypts `proxy_password` with the
    /// process key ring and rebuilds the URL. `None` covers both "no such node" and "not
    /// usable now", which lets the `PUT` distinguish 404 from 409.
    fn resolve_admin_proxy_node_snapshot<'a>(
        &'a self,
        node_id: Option<&'a str>,
    ) -> impl Future<Output = Option<ProxySnapshot>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 4. Global-model writes that also drop the routing caches
    // ---------------------------------------------------------------------

    /// Insert one global model, then drop the routing caches if it landed. The row comes
    /// from the data layer's `create_admin_global_model()`; the invalidation is nine caches on
    /// `AppState`. A model an operator just created has to be routable immediately.
    fn create_admin_global_model<'a>(
        &'a self,
        record: &'a CreateAdminGlobalModelRecord,
    ) -> impl Future<Output = Result<Option<StoredAdminGlobalModel>, ContractError>> + Send + 'a;

    /// Replace one global model, then drop the routing caches. Same argument.
    fn update_admin_global_model<'a>(
        &'a self,
        record: &'a UpdateAdminGlobalModelRecord,
    ) -> impl Future<Output = Result<Option<StoredAdminGlobalModel>, ContractError>> + Send + 'a;

    /// Delete one global model, then drop the routing caches. Same argument.
    ///
    /// `Ok(false)` means the row was already gone, which the batch-delete route
    /// reports per item rather than as a failure.
    fn delete_admin_global_model<'a>(
        &'a self,
        global_model_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 5. The one `cfg(test)` gate
    // ---------------------------------------------------------------------

    /// Whether the external-model source URL may be plain `http://` and resolve to a private
    /// address. The app answers `cfg!(test)`: its own tests point the fetcher at a loopback
    /// server and a release build must refuse both, so the gate stays where `cfg!(test)` still
    /// means the app's test build.
    fn external_models_source_allows_insecure_target(&self) -> bool;
}

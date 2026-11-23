//! The capabilities this module needs from the process it runs in.
//!
//! `H` is a generic; the only implementor is the gateway's `AppState`. The
//! trait declares no methods, because every `AppState` call the module makes is
//! served by a trait the app already implements ([`AdminDataAccess`] for the two
//! `state.data()` reads, `SystemConfigSource`, `SecretKeyRing`, `SystemHost` and
//! its `AdminHostCore` supertrait, `BackgroundTaskJournal`). It names that union
//! once instead of repeating five bounds on every signature.
//!
//! `Send + Sync` arrives with `SystemHost`, so spawn points write
//! `H: BackupHost + Clone + 'static` and not `+ Send`. `Clone` is not part of
//! the trait; the three spawning entry points state that bound themselves.

use aether_admin_api::AdminDataAccess;
use aether_domain_system::SystemHost;
use aether_contracts::ContractError;
use aether_data_contracts::DataLayerError;
use aether_task_runtime::BackgroundTaskJournal;

/// What `backup` cannot resolve from `&dyn` data/runtime handles alone.
///
/// [`AdminDataAccess`] is here rather than on `AdminHostCore` on purpose: the admin host
/// names the operations its routes call, and the backup task's two data reads are not
/// admin ones.
pub trait BackupHost: SystemHost + AdminDataAccess + BackgroundTaskJournal {}

/// `DataLayerError` → `ContractError`.
///
/// Defers to the `From<DataLayerError> for ContractError` conversion in
/// `aether-data-contracts`: every variant becomes `Internal` with the payload
/// preserved. The wrapper stays so `task.rs` keeps its `.map_err(...)` spelling.
pub fn data_layer_error(err: DataLayerError) -> ContractError {
    err.into()
}

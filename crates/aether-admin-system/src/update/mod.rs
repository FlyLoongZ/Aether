//! In-place self-update: the release download, the checksum, the staged tree and
//! the symlink switch.
//!
//! Moved from `handlers/admin/system/shared/{update,update_client}.rs` with its
//! tests. Nothing here touches the host: it is a filesystem state machine rooted
//! at `AETHER_BASE_DIR` plus an HTTP client that only talks to github.com and its
//! release-asset hosts. The two places that *do* need a process answer — "may this
//! binary update itself" and "what should the operator read instead" — take the
//! `AdminAppState` and ask [`crate::host::SystemHost`].

pub(crate) mod http_client;

mod update;

pub use self::update::{
    build_admin_system_update_capability_payload, current_self_update_blocker_for_release_build,
    current_update_strategy, get_prepared_version, is_release_build,
    prepare_admin_system_update_task, read_update_history, read_update_task_status,
    self_update_supported_for_release_build, start_admin_system_rollback_task,
    start_admin_system_update_task, SystemUpdateTaskStatus, UpdateHistoryEntry, UpdateStrategy,
};

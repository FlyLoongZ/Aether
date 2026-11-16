use crate::AppState;

/// Admin-handler methods `Deref` puts within reach of `AdminAppState<'_>`.
///
/// `resolve_usage_user_group_member_ids` moved with its only caller: the
/// `user_group_id` scope resolver in `aether-admin-observability`. It only ever
/// read `GatewayDataState`, so it is `quota_scope.rs` there now.
impl AppState {}

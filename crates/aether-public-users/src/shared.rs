use chrono::{DateTime, Utc};

use aether_contracts::rfc3339_utc_opt;

use aether_data_contracts::repository::users::StoredUserSessionRecord;

pub(super) fn format_users_me_optional_datetime_iso8601(
    value: Option<DateTime<Utc>>,
) -> Option<String> {
    rfc3339_utc_opt(value)
}

pub(super) fn format_users_me_optional_instant_rfc3339(
    value: Option<DateTime<Utc>>,
) -> Option<String> {
    rfc3339_utc_opt(value)
}

pub(super) fn format_users_me_required_session_datetime_iso8601(
    session: &StoredUserSessionRecord,
) -> Option<String> {
    rfc3339_utc_opt(
        session
            .created_at
            .or(session.updated_at)
            .or(session.last_seen_at),
    )
}

use chrono::{DateTime, Utc};

use aether_data_contracts::repository::usage::UsageCounterHealthSnapshot;
use serde_json::{json, Value};

fn instant_from_unix_secs(secs: u64) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp(i64::try_from(secs).unwrap_or(i64::MAX), 0)
        .unwrap_or(DateTime::<Utc>::UNIX_EPOCH)
}

/// The payload field names say `_unix_secs`, so the stored instants are narrowed
/// exactly here. Emitting the instant directly would put a string in a field whose
/// name promises a number.
fn instant_unix_secs_or_null(at: Option<DateTime<Utc>>) -> Value {
    at.map_or(Value::Null, |at| {
        Value::from(u64::try_from(at.timestamp()).unwrap_or_default())
    })
}

pub(crate) fn build_admin_usage_counter_health_payload(
    snapshot: &UsageCounterHealthSnapshot,
    now_unix_secs: u64,
) -> Value {
    let now = instant_from_unix_secs(now_unix_secs);
    let oldest_pending_age_secs = snapshot
        .oldest_pending_created_at
        .map(|created_at| u64::try_from((now - created_at).num_seconds()).unwrap_or_default());
    let status = match (snapshot.pending_rows, oldest_pending_age_secs) {
        (0, _) => "idle",
        (_, Some(age)) if age >= 60 => "backlogged",
        _ => "catching_up",
    };

    json!({
        "status": status,
        "outbox_pending_rows": snapshot.pending_rows,
        "outbox_processed_rows": snapshot.processed_rows,
        "oldest_pending_created_at_unix_secs":
            instant_unix_secs_or_null(snapshot.oldest_pending_created_at),
        "oldest_pending_age_secs": oldest_pending_age_secs,
        "latest_processed_at_unix_secs": instant_unix_secs_or_null(snapshot.latest_processed_at),
        "pending_by_kind": snapshot.pending_by_kind,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use aether_data_contracts::repository::usage::UsageCounterHealthSnapshot;
    use serde_json::json;

    use super::{build_admin_usage_counter_health_payload, instant_from_unix_secs};

    #[test]
    fn usage_counter_health_payload_reports_idle_without_pending_rows() {
        let snapshot = UsageCounterHealthSnapshot {
            processed_rows: 42,
            latest_processed_at: Some(instant_from_unix_secs(1_000)),
            ..UsageCounterHealthSnapshot::default()
        };

        let payload = build_admin_usage_counter_health_payload(&snapshot, 1_100);

        assert_eq!(payload["status"], json!("idle"));
        assert_eq!(payload["outbox_pending_rows"], json!(0));
        assert_eq!(payload["outbox_processed_rows"], json!(42));
        assert_eq!(payload["oldest_pending_age_secs"], json!(null));
        assert_eq!(payload["latest_processed_at_unix_secs"], json!(1_000));
    }

    #[test]
    fn usage_counter_health_payload_reports_catching_up_for_fresh_backlog() {
        let mut pending_by_kind = BTreeMap::new();
        pending_by_kind.insert("api_key".to_string(), 3);
        let snapshot = UsageCounterHealthSnapshot {
            pending_rows: 3,
            oldest_pending_created_at: Some(instant_from_unix_secs(1_050)),
            pending_by_kind,
            ..UsageCounterHealthSnapshot::default()
        };

        let payload = build_admin_usage_counter_health_payload(&snapshot, 1_100);

        assert_eq!(payload["status"], json!("catching_up"));
        assert_eq!(payload["oldest_pending_age_secs"], json!(50));
        assert_eq!(payload["pending_by_kind"]["api_key"], json!(3));
    }

    #[test]
    fn usage_counter_health_payload_reports_backlogged_for_old_backlog() {
        let snapshot = UsageCounterHealthSnapshot {
            pending_rows: 1,
            oldest_pending_created_at: Some(instant_from_unix_secs(1_000)),
            ..UsageCounterHealthSnapshot::default()
        };

        let payload = build_admin_usage_counter_health_payload(&snapshot, 1_060);

        assert_eq!(payload["status"], json!("backlogged"));
        assert_eq!(payload["oldest_pending_age_secs"], json!(60));
    }
}

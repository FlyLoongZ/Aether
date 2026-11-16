//! The public health-timeline view: 60 segment statuses plus their detail rows.
//!
//! Three pure functions over `PublicHealthTimelineBucket` and
//! `StoredRequestUsageAudit` rows plus the metric bucket arithmetic they share:
//! [`api_format_display_name`], [`build_public_health_timeline`] and
//! [`build_public_health_timeline_details`] (the hover object).
//!
//! The public catalogue and the admin console draw the same bar chart, so both
//! call this one implementation. The app's usage-aggregation path reuses the
//! segment arithmetic here, and the two paths must agree segment for segment.
//! The admin api-format status route passes `usage_events: &[]`; the fold exists
//! because the public and model views include usage audits.

use std::collections::BTreeMap;

use aether_contracts::UnixSecs;
use aether_data_contracts::repository::candidates::PublicHealthTimelineBucket;
use aether_data_contracts::repository::usage::StoredRequestUsageAudit;
use chrono::{DateTime, Utc};
use serde_json::json;

/// One segment's usage-audit metric sums, before they are averaged.
///
/// Fields are `pub` because the app's usage-aggregation path builds one from a
/// `StoredUsageHealthTimelineRow`; averaging stays here so both callers agree.
#[derive(Clone, Copy, Debug, Default)]
pub struct HealthTimelineMetricBucket {
    /// Requests attributed to this segment.
    pub total_count: u64,
    /// Of those, the ones that succeeded.
    pub success_count: u64,
    /// Of those, the ones that failed.
    pub failed_count: u64,
    /// Sum of `response_time_ms` over the samples that carry one.
    pub latency_sum_ms: u64,
    /// How many samples `latency_sum_ms` is over.
    pub latency_samples: u64,
    /// Sum of `first_byte_time_ms` over the samples that carry one.
    pub first_byte_sum_ms: u64,
    /// How many samples `first_byte_sum_ms` is over.
    pub first_byte_samples: u64,
    /// Output tokens, for the TPS reading.
    pub output_tokens: u64,
    /// Sum of response times, the TPS denominator.
    pub response_time_sum_ms: u64,
}

/// The count side of one detail row, already resolved from bucket or metrics.
#[derive(Clone, Copy, Debug)]
pub struct HealthTimelineDetailCounts {
    /// The status word for the segment.
    pub status: &'static str,
    /// Requests attributed to the segment.
    pub total_attempts: u64,
    /// Of those, the ones that succeeded.
    pub success_count: u64,
    /// Of those, the ones that failed.
    pub failed_count: u64,
}

/// The whole timeline's bounds, carried so the per-segment payload can address
/// its own window without re-deriving it.
#[derive(Clone, Copy, Debug)]
pub struct HealthTimelineWindow {
    /// Window start, epoch seconds.
    pub since_unix_secs: u64,
    /// Window end, epoch seconds.
    pub until_unix_secs: u64,
    /// How many segments the window is divided into.
    pub segments: u32,
}

impl HealthTimelineMetricBucket {
    fn add_usage_event(&mut self, event: &StoredRequestUsageAudit) {
        self.total_count = self.total_count.saturating_add(1);
        if model_health_event_success(event) {
            self.success_count = self.success_count.saturating_add(1);
        } else {
            self.failed_count = self.failed_count.saturating_add(1);
        }
        if let Some(response_time_ms) = event.response_time_ms {
            self.latency_sum_ms = self.latency_sum_ms.saturating_add(response_time_ms);
            self.latency_samples = self.latency_samples.saturating_add(1);
            self.response_time_sum_ms = self.response_time_sum_ms.saturating_add(response_time_ms);
        }
        if let Some(first_byte_time_ms) = event.first_byte_time_ms {
            self.first_byte_sum_ms = self.first_byte_sum_ms.saturating_add(first_byte_time_ms);
            self.first_byte_samples = self.first_byte_samples.saturating_add(1);
        }
        self.output_tokens = self.output_tokens.saturating_add(event.output_tokens);
    }

    fn avg_latency_ms(self) -> Option<f64> {
        if self.latency_samples == 0 {
            None
        } else {
            Some(self.latency_sum_ms as f64 / self.latency_samples as f64)
        }
    }

    fn avg_first_byte_ms(self) -> Option<f64> {
        if self.first_byte_samples == 0 {
            None
        } else {
            Some(self.first_byte_sum_ms as f64 / self.first_byte_samples as f64)
        }
    }

    fn avg_tps(self) -> Option<f64> {
        if self.output_tokens == 0 || self.response_time_sum_ms == 0 {
            None
        } else {
            Some(self.output_tokens as f64 / (self.response_time_sum_ms as f64 / 1000.0))
        }
    }
}

fn instant_from_unix_secs(secs: u64) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp(i64::try_from(secs).unwrap_or(i64::MAX), 0)
        .unwrap_or(DateTime::<Utc>::UNIX_EPOCH)
}

/// Whether one usage-audit row counts as a success.
///
/// Three ways to fail, all of them the stored row's own vocabulary: an explicit
/// `failed` status, a `4xx`/`5xx` code, or a non-empty error message.
pub fn model_health_event_success(event: &StoredRequestUsageAudit) -> bool {
    !event.status.eq_ignore_ascii_case("failed")
        && event.status_code.is_none_or(|status| status < 400)
        && event
            .error_message
            .as_deref()
            .map(str::trim)
            .unwrap_or_default()
            .is_empty()
}

/// The status word for a segment's counts: `unknown` with no completions, then
/// `healthy` (`≥ 0.95`), `warning` (`≥ 0.7`), `unhealthy`.
pub fn health_timeline_status(success_count: u64, failed_count: u64) -> &'static str {
    let actual_completed = success_count.saturating_add(failed_count);
    if actual_completed == 0 {
        return "unknown";
    }
    let success_rate = success_count as f64 / actual_completed as f64;
    if success_rate >= 0.95 {
        "healthy"
    } else if success_rate >= 0.7 {
        "warning"
    } else {
        "unhealthy"
    }
}

fn health_timeline_success_rate(success_count: u64, failed_count: u64) -> Option<f64> {
    let actual_completed = success_count.saturating_add(failed_count);
    if actual_completed == 0 {
        None
    } else {
        Some(success_count as f64 / actual_completed as f64)
    }
}

/// Which segment an instant falls into, or `None` when it is outside the window.
///
/// The last segment absorbs the closing instant, so a row stamped exactly at
/// `until_unix_secs` is counted instead of dropped.
pub fn health_timeline_segment_index(
    timestamp: DateTime<Utc>,
    since_unix_secs: u64,
    until_unix_secs: u64,
    segments: u32,
) -> Option<usize> {
    let since = instant_from_unix_secs(since_unix_secs);
    let until = instant_from_unix_secs(until_unix_secs);
    if segments == 0 || timestamp < since || timestamp > until {
        return None;
    }
    let safe_range = until_unix_secs.saturating_sub(since_unix_secs).max(1);
    let offset = u64::try_from((timestamp - since).num_seconds()).unwrap_or_default();
    let mut segment_idx = ((offset as u128 * segments as u128) / safe_range as u128) as usize;
    if segment_idx >= segments as usize {
        segment_idx = segments.saturating_sub(1) as usize;
    }
    Some(segment_idx)
}

fn health_timeline_segment_bounds(
    since_unix_secs: u64,
    until_unix_secs: u64,
    segments: u32,
    segment_idx: u32,
) -> (u64, u64) {
    let segment_count = segments.max(1);
    let safe_range = until_unix_secs.saturating_sub(since_unix_secs).max(1);
    let start_offset =
        (safe_range as u128 * u128::from(segment_idx) / u128::from(segment_count)) as u64;
    let end_offset = (safe_range as u128 * u128::from(segment_idx.saturating_add(1))
        / u128::from(segment_count)) as u64;
    let start = since_unix_secs.saturating_add(start_offset);
    let end = if segment_idx.saturating_add(1) >= segment_count {
        until_unix_secs
    } else {
        since_unix_secs.saturating_add(end_offset)
    };
    (start, end.max(start))
}

fn aggregate_usage_timeline_metrics(
    events: &[StoredRequestUsageAudit],
    since_unix_secs: u64,
    until_unix_secs: u64,
    segments: u32,
) -> Vec<HealthTimelineMetricBucket> {
    let mut buckets = (0..segments)
        .map(|_| HealthTimelineMetricBucket::default())
        .collect::<Vec<_>>();
    for event in events {
        let Some(segment_idx) = health_timeline_segment_index(
            event.created_at,
            since_unix_secs,
            until_unix_secs,
            segments,
        ) else {
            continue;
        };
        if let Some(bucket) = buckets.get_mut(segment_idx) {
            bucket.add_usage_event(event);
        }
    }
    buckets
}

/// One segment's payload object: its own time range, its counts, and the three
/// averaged readings the hover panel shows.
pub fn health_timeline_detail_payload(
    segment_idx: u32,
    counts: HealthTimelineDetailCounts,
    metrics: HealthTimelineMetricBucket,
    window: HealthTimelineWindow,
) -> serde_json::Value {
    let (range_start, range_end) = health_timeline_segment_bounds(
        window.since_unix_secs,
        window.until_unix_secs,
        window.segments,
        segment_idx,
    );
    json!({
        "segment_index": segment_idx,
        "status": counts.status,
        "time_range_start": UnixSecs::new(range_start).to_rfc3339(),
        "time_range_end": UnixSecs::new(range_end).to_rfc3339(),
        "total_attempts": counts.total_attempts,
        "success_count": counts.success_count,
        "failed_count": counts.failed_count,
        "success_rate": health_timeline_success_rate(counts.success_count, counts.failed_count),
        "avg_latency_ms": metrics.avg_latency_ms(),
        "avg_first_byte_ms": metrics.avg_first_byte_ms(),
        "avg_tps": metrics.avg_tps(),
    })
}

/// One detail row per segment, for the console's hover panel.
///
/// A segment with no candidate bucket falls back to the usage-audit metrics for
/// that segment, and a segment with neither reports `unknown` with zero counts.
pub fn build_public_health_timeline_details(
    buckets_by_segment: &BTreeMap<u32, PublicHealthTimelineBucket>,
    since_unix_secs: u64,
    until_unix_secs: u64,
    segments: u32,
    usage_events: &[StoredRequestUsageAudit],
) -> Vec<serde_json::Value> {
    let usage_metrics =
        aggregate_usage_timeline_metrics(usage_events, since_unix_secs, until_unix_secs, segments);
    let window = HealthTimelineWindow {
        since_unix_secs,
        until_unix_secs,
        segments,
    };
    (0..segments)
        .map(|segment_idx| {
            let count_bucket = buckets_by_segment.get(&segment_idx);
            let metrics = usage_metrics
                .get(segment_idx as usize)
                .copied()
                .unwrap_or_default();
            let total_attempts = count_bucket
                .map(|bucket| bucket.total_count)
                .unwrap_or(metrics.total_count);
            let success_count = count_bucket
                .map(|bucket| bucket.success_count)
                .unwrap_or(metrics.success_count);
            let failed_count = count_bucket
                .map(|bucket| bucket.failed_count)
                .unwrap_or(metrics.failed_count);
            let status = health_timeline_status(success_count, failed_count);
            health_timeline_detail_payload(
                segment_idx,
                HealthTimelineDetailCounts {
                    status,
                    total_attempts,
                    success_count,
                    failed_count,
                },
                metrics,
                window,
            )
        })
        .collect()
}

/// One status word per segment, plus the window's first and last covered instant.
///
/// A segment with no bucket, or an empty one, reports `unknown`. Completions
/// with no failure count as `healthy` by construction, not by `>= 0.95`.
pub fn build_public_health_timeline(
    buckets_by_segment: &BTreeMap<u32, PublicHealthTimelineBucket>,
    segments: u32,
) -> (
    Vec<&'static str>,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
) {
    let mut timeline = Vec::with_capacity(segments as usize);
    let mut earliest_time: Option<DateTime<Utc>> = None;
    let mut latest_time: Option<DateTime<Utc>> = None;

    for segment_idx in 0..segments {
        let Some(bucket) = buckets_by_segment.get(&segment_idx) else {
            timeline.push("unknown");
            continue;
        };
        if bucket.total_count == 0 {
            timeline.push("unknown");
            continue;
        }

        earliest_time = match (earliest_time, bucket.min_created_at) {
            (Some(left), Some(right)) => Some(left.min(right)),
            (None, Some(right)) => Some(right),
            (left, None) => left,
        };
        latest_time = match (latest_time, bucket.max_created_at) {
            (Some(left), Some(right)) => Some(left.max(right)),
            (None, Some(right)) => Some(right),
            (left, None) => left,
        };

        let actual_completed = bucket.success_count + bucket.failed_count;
        let success_rate = if actual_completed > 0 {
            bucket.success_count as f64 / actual_completed as f64
        } else {
            1.0
        };
        if success_rate >= 0.95 {
            timeline.push("healthy");
        } else if success_rate >= 0.7 {
            timeline.push("warning");
        } else {
            timeline.push("unhealthy");
        }
    }

    (timeline, earliest_time, latest_time)
}

/// The console's label for one api format: `"openai:responses"` →
/// `"OpenAI Responses"`. An unknown family or kind keeps its own word, so a
/// format added upstream renders as itself rather than as `"Other"`.
pub fn api_format_display_name(api_format: &str) -> String {
    let raw = api_format.trim();
    let normalized = raw.to_ascii_lowercase();
    let Some((family, kind)) = normalized.split_once(':') else {
        return if raw.is_empty() {
            api_format.to_string()
        } else {
            raw.to_string()
        };
    };

    let family_label = match family {
        "claude" => "Claude",
        "openai" => "OpenAI",
        "gemini" => "Gemini",
        other => other,
    };
    let kind_label = match kind {
        "chat" => "Chat",
        "messages" => "Messages",
        "generate_content" => "Generate Content",
        "responses" => "Responses",
        "responses:compact" => "Responses Compact",
        "compact" => "Compact",
        "image" => "Image",
        "files" => "Files",
        other => other,
    };
    format!("{family_label} {kind_label}")
}

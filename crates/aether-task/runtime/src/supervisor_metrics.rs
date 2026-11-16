//! Prometheus samples for the task supervisor.
//!
//! The supervisor owns both the counters and the shape it publishes them in, so
//! the projection lives here rather than in whichever service happens to scrape
//! it.

use aether_runtime::{MetricKind, MetricLabel, MetricSample};

use crate::TaskSupervisorMetricsSnapshot;

pub fn task_supervisor_metric_samples(
    snapshot: &TaskSupervisorMetricsSnapshot,
) -> Vec<MetricSample> {
    let unexpected_exits_total = snapshot
        .completed_total
        .saturating_add(snapshot.panicked_total)
        .saturating_add(snapshot.aborted_total);
    let mut samples = vec![
        MetricSample::new(
            "gateway_background_tasks_active",
            "Current active background tasks supervised by the gateway task supervisor.",
            MetricKind::Gauge,
            snapshot.active_tasks,
        ),
        MetricSample::new(
            "gateway_background_tasks_supervised_total",
            "Total background tasks registered with the gateway task supervisor.",
            MetricKind::Counter,
            snapshot.supervised_total,
        ),
        MetricSample::new(
            "gateway_background_tasks_completed_total",
            "Total supervised gateway background tasks that returned without supervisor cancellation.",
            MetricKind::Counter,
            snapshot.completed_total,
        ),
        MetricSample::new(
            "gateway_background_tasks_panicked_total",
            "Total supervised gateway background tasks that ended with a panic.",
            MetricKind::Counter,
            snapshot.panicked_total,
        ),
        MetricSample::new(
            "gateway_background_tasks_aborted_total",
            "Total supervised gateway background tasks that were externally aborted.",
            MetricKind::Counter,
            snapshot.aborted_total,
        ),
        MetricSample::new(
            "gateway_background_tasks_cancelled_total",
            "Total supervised gateway background tasks cancelled by supervisor shutdown.",
            MetricKind::Counter,
            snapshot.cancelled_total,
        ),
        MetricSample::new(
            "gateway_background_tasks_unexpected_exits_total",
            "Total supervised gateway background tasks that exited without supervisor shutdown.",
            MetricKind::Counter,
            unexpected_exits_total,
        ),
    ];

    for task in &snapshot.tasks {
        let labels = vec![MetricLabel::new("task_key", task.task_name)];
        let task_unexpected_exits_total = task
            .completed_total
            .saturating_add(task.panicked_total)
            .saturating_add(task.aborted_total);
        samples.push(
            MetricSample::new(
                "gateway_background_task_active",
                "Current active supervised gateway background tasks by task key.",
                MetricKind::Gauge,
                task.active_tasks,
            )
            .with_labels(labels.clone()),
        );
        samples.push(
            MetricSample::new(
                "gateway_background_task_supervised_total",
                "Total supervised gateway background tasks registered by task key.",
                MetricKind::Counter,
                task.supervised_total,
            )
            .with_labels(labels.clone()),
        );
        samples.push(
            MetricSample::new(
                "gateway_background_task_completed_total",
                "Total supervised gateway background tasks that returned by task key.",
                MetricKind::Counter,
                task.completed_total,
            )
            .with_labels(labels.clone()),
        );
        samples.push(
            MetricSample::new(
                "gateway_background_task_panicked_total",
                "Total supervised gateway background tasks that panicked by task key.",
                MetricKind::Counter,
                task.panicked_total,
            )
            .with_labels(labels.clone()),
        );
        samples.push(
            MetricSample::new(
                "gateway_background_task_aborted_total",
                "Total supervised gateway background tasks externally aborted by task key.",
                MetricKind::Counter,
                task.aborted_total,
            )
            .with_labels(labels.clone()),
        );
        samples.push(
            MetricSample::new(
                "gateway_background_task_cancelled_total",
                "Total supervised gateway background tasks cancelled by supervisor shutdown by task key.",
                MetricKind::Counter,
                task.cancelled_total,
            )
            .with_labels(labels.clone()),
        );
        samples.push(
            MetricSample::new(
                "gateway_background_task_unexpected_exits_total",
                "Total supervised gateway background tasks that exited without supervisor shutdown by task key.",
                MetricKind::Counter,
                task_unexpected_exits_total,
            )
            .with_labels(labels.clone()),
        );
        samples.push(
            MetricSample::new(
                "gateway_background_task_singleton_lease_contention_total",
                "Total singleton lease acquisition attempts blocked by another owner by task key.",
                MetricKind::Counter,
                task.singleton_lease_contention_total,
            )
            .with_labels(labels.clone()),
        );
        samples.push(
            MetricSample::new(
                "gateway_background_task_singleton_lease_lost_total",
                "Total singleton leases lost while a gateway background task was running by task key.",
                MetricKind::Counter,
                task.singleton_lease_lost_total,
            )
            .with_labels(labels.clone()),
        );
        samples.push(
            MetricSample::new(
                "gateway_background_task_singleton_lease_error_total",
                "Total singleton lease backend errors observed by gateway background task key.",
                MetricKind::Counter,
                task.singleton_lease_error_total,
            )
            .with_labels(labels),
        );
    }

    samples
}

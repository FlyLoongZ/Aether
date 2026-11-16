use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use aether_usage_runtime::{UsageProducerGuard, UsageRuntime};
use axum::body::{Body, Bytes, HttpBody};
use http::Response;
use http_body::{Frame, SizeHint};
use http_body_util::BodyExt;

use aether_request_diagnostics::{scope_request_diagnostics_with, RequestDiagnostics};

tokio::task_local! {
    static REQUEST_ACTIVITY: Arc<Mutex<Option<aether_runtime::AdmissionPermit>>>;
}

/// The disconnect flag and its reader belong to routing:
/// `aether_routing_core::client_routing` declares the task local and publishes
/// it from every resolved policy. Re-exported here so the request lifecycle
/// stays the one module that opens the scope and answers for it.
pub use aether_routing_core::{cancel_on_client_disconnect, CANCEL_ON_CLIENT_DISCONNECT};

/// Only request-scoped tests set the flag directly; production code publishes it
/// from [`aether_routing_core::resolve_gateway_routing_policy`]. Kept `cfg(test)`
/// here, which means callers outside this crate must reach `aether_routing_core`
/// directly — a `#[cfg(test)]` re-export would be invisible in the lib build.
#[cfg(test)]
pub use aether_routing_core::configure_client_disconnect;

/// Begin observing only after routing chose local AI execution. The surrounding
/// request/body lifecycle keeps this holder alive through disconnect draining.
pub fn track_request_activity(permit: aether_runtime::AdmissionPermit) {
    let _ = REQUEST_ACTIVITY.try_with(|activity| {
        *activity.lock().unwrap_or_else(|error| error.into_inner()) = Some(permit);
    });
}

pub async fn run_request<F, E>(future: F) -> Result<Response<Body>, E>
where
    F: Future<Output = Result<Response<Body>, E>> + Send + 'static,
    E: Send + 'static,
{
    run_tracked_request(future, None).await
}

pub async fn run_request_with_usage<F, E>(
    usage: Arc<UsageRuntime>,
    future: F,
) -> Result<Response<Body>, E>
where
    F: Future<Output = Result<Response<Body>, E>> + Send + 'static,
    E: Send + 'static,
{
    run_tracked_request(future, Some(Arc::new(usage.track_producer()))).await
}

async fn run_tracked_request<F, E>(
    future: F,
    producer: Option<Arc<UsageProducerGuard>>,
) -> Result<Response<Body>, E>
where
    F: Future<Output = Result<Response<Body>, E>> + Send + 'static,
    E: Send + 'static,
{
    let cancel = Arc::new(AtomicBool::new(true));
    let diagnostics = Arc::new(RequestDiagnostics::default());
    let cancel_for_response = Arc::clone(&cancel);
    let producer_for_request = producer.clone();
    let activity = Arc::new(Mutex::new(None));
    let activity_for_response = Arc::clone(&activity);
    let future = REQUEST_ACTIVITY.scope(
        activity,
        CANCEL_ON_CLIENT_DISCONNECT.scope(
            Arc::clone(&cancel),
            scope_request_diagnostics_with(Some(Arc::clone(&diagnostics)), async move {
                let response = future.await?;
                let complete_on_disconnect = !cancel_for_response.load(Ordering::Acquire);
                if !complete_on_disconnect
                    && producer.is_none()
                    && activity_for_response
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .is_none()
                {
                    return Ok(response);
                }
                Ok(response.map(|body| {
                    Body::new(CompleteOnDisconnectBody {
                        body: Some(body),
                        diagnostics,
                        complete_on_disconnect,
                        producer,
                        activity: Some(activity_for_response),
                    })
                }))
            }),
        ),
    );
    CompleteOnDisconnectRequest {
        future: Some(Box::pin(future)),
        cancel,
        producer: producer_for_request,
    }
    .await
}

struct CompleteOnDisconnectRequest<F, E>
where
    F: Future<Output = Result<Response<Body>, E>> + Send + 'static,
    E: Send + 'static,
{
    future: Option<Pin<Box<F>>>,
    cancel: Arc<AtomicBool>,
    producer: Option<Arc<UsageProducerGuard>>,
}

impl<F, E> Future for CompleteOnDisconnectRequest<F, E>
where
    F: Future<Output = Result<Response<Body>, E>> + Send + 'static,
    E: Send + 'static,
{
    type Output = Result<Response<Body>, E>;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        let result = self
            .future
            .as_mut()
            .expect("request future")
            .as_mut()
            .poll(context);
        if result.is_ready() {
            self.future.take();
        }
        result
    }
}

impl<F, E> Drop for CompleteOnDisconnectRequest<F, E>
where
    F: Future<Output = Result<Response<Body>, E>> + Send + 'static,
    E: Send + 'static,
{
    fn drop(&mut self) {
        if self.cancel.load(Ordering::Acquire) {
            return;
        }
        if let (Some(future), Ok(runtime)) =
            (self.future.take(), tokio::runtime::Handle::try_current())
        {
            let producer = self.producer.take();
            runtime.spawn(async move {
                let _producer = producer;
                if let Ok(response) = future.await {
                    drain_body(response.into_body()).await;
                }
            });
        }
    }
}

struct CompleteOnDisconnectBody {
    body: Option<Body>,
    diagnostics: Arc<RequestDiagnostics>,
    complete_on_disconnect: bool,
    // Drop the body first so its terminal handoff registers before this guard ends.
    producer: Option<Arc<UsageProducerGuard>>,
    activity: Option<Arc<Mutex<Option<aether_runtime::AdmissionPermit>>>>,
}

impl HttpBody for CompleteOnDisconnectBody {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        let Some(body) = self.body.as_mut() else {
            return Poll::Ready(None);
        };
        let result = Pin::new(body).poll_frame(context);
        if matches!(result, Poll::Ready(None | Some(Err(_)))) {
            self.body.take();
            self.producer.take();
            self.activity.take();
        }
        result
    }

    fn is_end_stream(&self) -> bool {
        self.body.as_ref().is_none_or(HttpBody::is_end_stream)
    }

    fn size_hint(&self) -> SizeHint {
        self.body
            .as_ref()
            .map(HttpBody::size_hint)
            .unwrap_or_else(|| SizeHint::with_exact(0))
    }
}

impl Drop for CompleteOnDisconnectBody {
    fn drop(&mut self) {
        if !self.complete_on_disconnect {
            return;
        }
        let Some(body) = self.body.take().filter(|body| !body.is_end_stream()) else {
            return;
        };
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let producer = self.producer.take();
            let activity = self.activity.take();
            runtime.spawn(scope_request_diagnostics_with(
                Some(Arc::clone(&self.diagnostics)),
                async move {
                    let _producer = producer;
                    let _activity = activity;
                    drain_body(body).await;
                },
            ));
        }
    }
}

async fn drain_body(mut body: Body) {
    while let Some(frame) = body.frame().await {
        if frame.is_err() {
            break;
        }
    }
}

#[cfg(test)]
#[path = "request_lifecycle_tests.rs"]
mod request_lifecycle_tests;

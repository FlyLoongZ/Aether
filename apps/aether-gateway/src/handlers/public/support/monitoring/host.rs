//! `impl SupportHost for AppState`: the single place that says this process is the
//! public support host, for all three blocks `aether-public-support` moved:
//! announcements, the user's audit log and rate-limit status, the connection probe.
//!
//! Each method forwards and narrows the error with `GatewayError::into_contract_error`,
//! which preserves `Client { status }`; the fully-qualified `AppState::x(self, …)` form
//! stops a future inherent method from being mistaken for the trait's.
//!
//! Two methods are not plain forwards. `list_user_audit_logs` projects stored audit
//! rows into the six JSON keys the payload renders; `frontdoor_user_rpm` hands the
//! crate a handle onto the process's `Arc<FrontdoorUserRpmLimiter>`, so the bucket
//! arithmetic and counter-key formats stay in one place.

use std::future::Future;
use std::sync::Arc;

use aether_contracts::ContractError;
use aether_public_support::{FrontdoorUserRpmStatus, SupportHost};
use async_trait::async_trait;
use chrono::{DateTime, Utc};

use crate::rate_limit::FrontdoorUserRpmLimiter;
use crate::{AppState, GatewayError};

impl SupportHost for AppState {
    // --- the monitoring projection ----------------------------------------

    fn list_user_audit_logs<'a>(
        &'a self,
        user_id: &'a str,
        cutoff_time: DateTime<Utc>,
        event_type: Option<&'a str>,
        limit: usize,
        offset: usize,
    ) -> impl Future<Output = Result<(Vec<serde_json::Value>, usize), ContractError>> + Send + 'a
    {
        async move {
            AppState::list_user_audit_logs(self, user_id, cutoff_time, event_type, limit, offset)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- the process's front-door limiter ---------------------------------

    fn frontdoor_user_rpm(&self) -> Box<dyn FrontdoorUserRpmStatus + '_> {
        Box::new(AppFrontdoorUserRpmStatus {
            state: self,
            limiter: AppState::frontdoor_user_rpm(self),
        })
    }
}

/// The limiter handle `aether-public-support` reads through. It holds the borrow the
/// two async capabilities resolve against, plus the same `Arc` the front door clones
/// per request, so the counts rendered here are the counts consumed there.
struct AppFrontdoorUserRpmStatus<'a> {
    state: &'a AppState,
    limiter: Arc<FrontdoorUserRpmLimiter>,
}

#[async_trait]
impl<'a> FrontdoorUserRpmStatus for AppFrontdoorUserRpmStatus<'a> {
    fn bucket_seconds(&self) -> u64 {
        self.limiter.config().bucket_seconds()
    }

    fn current_bucket(&self, now_ts: u64) -> u64 {
        self.limiter.current_bucket(now_ts)
    }

    fn retry_after(&self, now_ts: u64) -> u64 {
        self.limiter.retry_after(now_ts)
    }

    fn user_scope_key(&self, user_id: &str, bucket: u64) -> String {
        self.limiter.user_scope_key(user_id, bucket)
    }

    fn key_scope_key(&self, api_key_id: &str, bucket: u64) -> String {
        self.limiter.key_scope_key(api_key_id, bucket)
    }

    fn standalone_scope_key(&self, api_key_id: &str, bucket: u64) -> String {
        self.limiter.standalone_scope_key(api_key_id, bucket)
    }

    async fn current_system_default_limit(&self) -> Result<u32, ContractError> {
        self.limiter
            .current_system_default_limit(self.state)
            .await
            .map_err(GatewayError::into_contract_error)
    }

    async fn get_scope_count(&self, scope_key: &str, bucket: u64) -> Result<u32, ContractError> {
        self.limiter
            .get_scope_count(self.state, scope_key, bucket)
            .await
            .map_err(GatewayError::into_contract_error)
    }
}

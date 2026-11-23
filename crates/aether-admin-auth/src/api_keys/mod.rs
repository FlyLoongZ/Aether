//! The standalone API-key routes: `/api/admin/api-keys`.
//!
//! "Standalone" means the key owns a wallet instead of belonging to a user, which
//! is why creation mints balance, the detail route can reveal the plaintext, and
//! the compensation path has to undo a half-provisioned wallet. The per-user key
//! routes are `aether-domain-users`'; the two families share the key vocabulary
//! through [`aether_domain_users`] and the wallet-field permission policy with it.

use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::ContractError;
use axum::{body::Body, response::Response};

use crate::host::AuthHost;

mod mutation_routes;
mod read_routes;
mod routes;
mod shared;

pub use self::mutation_routes::compensate_standalone_api_key_creation;

pub(crate) async fn maybe_build_local_admin_api_keys_response<H: AuthHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&axum::body::Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    routes::maybe_build_local_admin_api_keys_routes_response(state, request_context, request_body)
        .await
}

use crate::admin_api::AdminRouteRequest;
use crate::admin_api::AdminRouteResult;
use crate::handlers::public::support;

pub(crate) async fn maybe_build_local_admin_announcements_response(
    request: AdminRouteRequest<'_>,
) -> AdminRouteResult {
    support::maybe_build_local_admin_announcements_response(
        request.state().app(),
        &request.request_context(),
        request.request_body(),
    )
    .await
}

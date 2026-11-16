use crate::AppState;
use crate::GatewayError;

/// Admin-handler methods `Deref` puts within reach of `AdminAppState<'_>`.
impl AppState {
    pub(crate) async fn store_local_gemini_file_mapping(
        &self,
        file_name: &str,
        key_id: &str,
        user_id: Option<&str>,
        display_name: Option<&str>,
        mime_type: Option<&str>,
    ) -> Result<(), GatewayError> {
        crate::orchestration::store_local_gemini_file_mapping(
            self,
            file_name,
            key_id,
            user_id,
            display_name,
            mime_type,
        )
        .await
    }
}

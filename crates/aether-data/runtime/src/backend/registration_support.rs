//! Registration writes.

use super::DataBackends;
use crate::DataLayerError;

impl DataBackends {
    /// Record that the user accepted a privacy-policy version.
    pub async fn record_user_privacy_policy_acceptance(
        &self,
        user_id: &str,
        version: &str,
    ) -> Result<bool, DataLayerError> {
        let Some(backend) = self.postgres() else {
            return Ok(false);
        };
        let affected = sqlx::query(
            r#"
UPDATE users
SET privacy_policy_accepted_version = $2,
    privacy_policy_accepted_at = NOW()
WHERE id = $1
"#,
        )
        .bind(user_id)
        .bind(version)
        .execute(&backend.pool_clone())
        .await
        .map_err(DataLayerError::postgres)?
        .rows_affected();
        Ok(affected > 0)
    }
}

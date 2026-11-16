//! SMTP delivery — the implementation now lives in `aether-notification`.
//!
//! This module is the gateway-side boundary: it keeps the
//! `crate::email_delivery::…` paths every caller already uses and converts the
//! crate's `ContractError` into `GatewayError` once, here, so no handler has to
//! learn the new error type. `From<ContractError> for GatewayError` preserves
//! the payload, so the message a handler renders is unchanged.
//!
//! `system_config_u16` never fails, so it is re-exported as-is rather than
//! wrapped.

use crate::{AppState, GatewayError};

pub(crate) use aether_notification::smtp::{system_config_u16, ComposedEmail, SmtpDeliveryConfig};

pub(crate) async fn read_smtp_delivery_config(
    state: &AppState,
) -> Result<Option<SmtpDeliveryConfig>, GatewayError> {
    aether_notification::smtp::read_smtp_delivery_config(state)
        .await
        .map_err(GatewayError::from)
}

pub(crate) async fn send_smtp_email(
    config: SmtpDeliveryConfig,
    email: ComposedEmail,
) -> Result<(), GatewayError> {
    aether_notification::smtp::send_smtp_email(config, email)
        .await
        .map_err(GatewayError::from)
}

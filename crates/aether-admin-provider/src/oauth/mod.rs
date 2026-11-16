//! The provider OAuth surface: the admin routes behind `route_family =
//! "provider_oauth_manage"`, plus the state machine they drive.
//!
//! [`state`] is the protocol step: which template a provider type uses, and how an
//! authorization URL, a code, a refresh token or a Claude `session_key` becomes a token
//! payload, with no catalogue rows. [`duplicates`] and [`errors`] hold the shared
//! vocabulary (is this account already in this provider, and the redacting error
//! projection), [`dispatch`] the routes from start to task status.
//!
//! [`host`] is the seam to the process: the OAuth state store, the device-session store,
//! the Kiro OIDC calls and the refresh cache live in `AppState`. The quota and
//! provisioning half is [`crate::oauth_quota`], reached as plain functions.
pub mod dispatch;
pub mod duplicates;
pub mod errors;
pub mod host;
pub mod session;
pub mod state;

pub use self::host::ProviderOAuthHost;
pub use self::session::{
    ProviderOAuthHttpResponse, StoredAdminProviderOAuthDeviceSession,
    StoredAdminProviderOAuthState, KIRO_DEVICE_AUTH_SESSION_TTL_BUFFER_SECS,
};

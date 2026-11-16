//! The `/api/oauth/**` and `/api/user/oauth/**` surfaces: eight route kinds and the
//! identity OAuth flows behind them.
//!
//! `dispatch` holds the route kinds (list providers, authorize, callback, bindable
//! providers, links, bind token, bind, unbind), the login and account-binding flows
//! they share, and the browser-binding cookie helpers. [`host`] holds
//! [`PublicOAuthHost`], the capabilities a route needs from the process, with a
//! blanket impl so the app writes none.
//!
//! The `aether_oauth::gateway` ports stay outside, where the state store, the proxy
//! resolver, the runtime secret envelope and the execution pipeline are reachable.
//! The identity account logic is also `aether-oauth`'s.

mod dispatch;
mod host;

pub use self::dispatch::maybe_build_local_oauth_response;
pub use self::host::PublicOAuthHost;

//! Outbound notification delivery: one message over SMTP email, [Bark] push or [ServerChan]
//! push, plus the dispatcher that decides which transport a given "important notification"
//! goes to.
//!
//! The layer validates what it is given, resolves the destination, speaks the protocol, and
//! reports per-channel results. It owns no request handling, no admin state and no database.
//!
//! Two things it needs from its host, declared as the narrow ports
//! [`aether_system_config::SecretOpener`] and [`aether_system_config::SystemConfigSource`]:
//! reading system-config values (every notification setting is one key), and opening stored
//! secrets, which turns a destination-bound envelope into its plaintext while lazily migrating
//! it to the current root key.
//!
//! Secrets stay in `aether-system-config` because the envelope stack (current and previous
//! root keys, compare-and-set migration) is shared with LDAP, payment gateways, provider
//! credentials and the backup path. The destination descriptors the transports build
//! ([`smtp::SmtpPasswordBinding`], [`bark::BarkDeviceKeyBinding`]) are re-exported from there
//! for the same reason: the purpose string is computed from those fields.
//!
//! [Bark]: https://bark.day.app
//! [ServerChan]: https://sct.ftqq.com

pub mod bark;
pub mod dispatch;
pub mod server_chan;
pub mod smtp;

#[cfg(test)]
mod test_support;

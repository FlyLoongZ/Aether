//! The one billing-family test that needs a whole `AppState`.
//!
//! `wallets::mutations::referral_preview` proves that a refund-risk confirmation
//! token cannot be forged, replayed after it expires, replayed against a different
//! refund stage or operator, or reused after the risk changed. The token is a
//! purpose-bound `aether-secret:v1` envelope, so the test has to seal one, and the
//! only thing it needs from the host is a key ring.
//!
//! `aether_domain_billing::referral_confirmation` takes a `&dyn SecretKeyRing`, so
//! the assertions still drive the production code path rather than a
//! reimplementation of it.

use aether_domain_billing::referral_confirmation::{confirmation_matches, confirmation_purpose};
use aether_system_config::seal_runtime_secret_payload;
use serde_json::json;

#[test]
fn referral_refund_confirmation_rejects_forged_expired_reused_and_changed_risk() {
    let state = crate::AppState::new()
        .expect("state")
        .with_data_state_for_tests(
            aether_gateway_data::GatewayDataState::disabled()
                .with_encryption_key_for_tests(aether_crypto::DEVELOPMENT_ENCRYPTION_KEY),
        );
    let purpose = confirmation_purpose("wallet", "refund", "complete", "admin");
    let risk = json!({"total_shortfall_usd":3.0,"total_deductible_usd":2.0,"rewards":[{"inviter_user_id":"inviter","available_gift_usd":2.0}]});
    let token = seal_runtime_secret_payload(
        &state,
        &purpose,
        &json!({"expires_at":1300,"risk":risk}).to_string(),
    )
    .expect("token");
    assert!(confirmation_matches(
        &state,
        &purpose,
        Some(&token),
        &risk,
        1000
    ));
    assert!(!confirmation_matches(
        &state,
        &purpose,
        Some("forged"),
        &risk,
        1000
    ));
    assert!(!confirmation_matches(
        &state,
        &purpose,
        Some(&token),
        &risk,
        1300
    ));
    assert!(!confirmation_matches(
        &state,
        &confirmation_purpose("wallet", "refund", "process", "admin"),
        Some(&token),
        &risk,
        1000
    ));
    assert!(!confirmation_matches(
        &state,
        &confirmation_purpose("wallet", "refund", "complete", "other-admin"),
        Some(&token),
        &risk,
        1000
    ));
    let changed = json!({"total_shortfall_usd":4.0,"total_deductible_usd":1.0,"rewards":[{"inviter_user_id":"inviter","available_gift_usd":1.0}]});
    assert!(!confirmation_matches(
        &state,
        &purpose,
        Some(&token),
        &changed,
        1000
    ));
}

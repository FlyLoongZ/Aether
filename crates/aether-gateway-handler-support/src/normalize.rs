//! JSON / IP-rule normalization helpers.
//!
//! The implementations are pure value coercion and live in
//! `aether_contracts::handler_values` — they are contract vocabulary, not
//! gateway rules. They are re-exported here so the handler-facing import surface
//! keeps one path, and the tests below pin the rules the handlers rely on: which
//! IP-rule spellings normalize, and that a deny rule always wins.

pub use aether_contracts::handler_values::{
    deserialize_optional_json_patch, deserialize_optional_string_list_patch,
    ip_rule_pattern_matches, ip_rules_allow, json_ip_rules_allow, normalize_feature_settings,
    normalize_ip_rules, normalize_json_array, normalize_json_object, normalize_string_list,
    normalize_user_self_feature_settings_update, parse_json_ip_rules,
};

#[cfg(test)]
mod tests {
    use super::{
        ip_rules_allow, json_ip_rules_allow, normalize_feature_settings, normalize_ip_rules,
        normalize_user_self_feature_settings_update, parse_json_ip_rules,
    };
    use serde_json::json;
    use std::net::{IpAddr, Ipv4Addr};

    fn v4(a: u8, b: u8, c: u8, d: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(a, b, c, d))
    }

    #[test]
    fn normalize_ip_rules_accepts_ip_cidr_wildcard_and_deny_rules() {
        let rules = normalize_ip_rules(Some(vec![
            " 203.0.113.10 ".to_string(),
            "10.0.0.0/24".to_string(),
            "192.168.*.*".to_string(),
            "! 10.0.0.13 ".to_string(),
            "203.0.113.10".to_string(),
        ]))
        .expect("valid IP rules should normalize");

        assert_eq!(
            rules,
            Some(vec![
                "203.0.113.10".to_string(),
                "10.0.0.0/24".to_string(),
                "192.168.*.*".to_string(),
                "!10.0.0.13".to_string(),
            ]),
        );
    }

    #[test]
    fn normalize_feature_settings_accepts_notification_push_service_permission() {
        let normalized = normalize_feature_settings(Some(json!({
            "notification_push_service": {"enabled": true}
        })))
        .expect("feature settings should normalize")
        .expect("feature settings should remain set");

        assert_eq!(
            normalized["notification_push_service"]["enabled"],
            json!(true)
        );
    }

    #[test]
    fn user_self_feature_update_preserves_notification_push_permission() {
        let normalized = normalize_user_self_feature_settings_update(
            Some(json!({
                "chat_pii_redaction": {"enabled": true},
                "notification_push_service": {"enabled": false}
            })),
            Some(json!({
                "notification_push_service": {"enabled": true}
            })),
        )
        .expect("feature settings should normalize")
        .expect("feature settings should remain set");

        assert_eq!(
            normalized["notification_push_service"]["enabled"],
            json!(true)
        );
        assert_eq!(normalized["chat_pii_redaction"]["enabled"], json!(true));
    }

    #[test]
    fn ip_rules_allow_applies_allow_rules_and_deny_overrides() {
        let rules = vec![
            "10.0.0.0/24".to_string(),
            "192.168.*.*".to_string(),
            "!10.0.0.13".to_string(),
        ];

        assert!(ip_rules_allow(Some(&rules), v4(10, 0, 0, 12)));
        assert!(ip_rules_allow(Some(&rules), v4(192, 168, 2, 3)));
        assert!(!ip_rules_allow(Some(&rules), v4(10, 0, 0, 13)));
        assert!(!ip_rules_allow(Some(&rules), v4(203, 0, 113, 10)));
    }

    #[test]
    fn ip_rules_allow_defaults_to_allow_when_only_deny_rules_exist() {
        let rules = vec!["!10.0.*.*".to_string()];

        assert!(!ip_rules_allow(Some(&rules), v4(10, 0, 0, 13)));
        assert!(ip_rules_allow(Some(&rules), v4(203, 0, 113, 10)));
    }

    #[test]
    fn parse_json_ip_rules_normalizes_empty_and_string_arrays() {
        assert_eq!(
            parse_json_ip_rules(Some(&json!([" 203.0.113.10 ", "!10.0.0.13"])))
                .expect("valid JSON IP rules should parse"),
            Some(json!(["203.0.113.10", "!10.0.0.13"])),
        );
        assert_eq!(
            parse_json_ip_rules(Some(&json!([]))).expect("empty rules should parse"),
            None,
        );
    }

    #[test]
    fn json_ip_rules_allow_rejects_invalid_stored_shape() {
        assert!(!json_ip_rules_allow(
            Some(&serde_json::Value::Null),
            v4(10, 0, 0, 1)
        ));
        assert!(!json_ip_rules_allow(Some(&json!([])), v4(10, 0, 0, 1)));
        assert!(!json_ip_rules_allow(
            Some(&json!({"bad": true})),
            v4(10, 0, 0, 1)
        ));
        assert!(!json_ip_rules_allow(Some(&json!([123])), v4(10, 0, 0, 1)));
        assert!(!json_ip_rules_allow(
            Some(&json!(["!not-an-ip"])),
            v4(10, 0, 0, 1)
        ));
        assert!(!json_ip_rules_allow(
            Some(&json!(["203.0.113.0/999"])),
            v4(203, 0, 113, 1)
        ));
        assert!(!json_ip_rules_allow(Some(&json!([""])), v4(10, 0, 0, 1)));
    }
}

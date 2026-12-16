pub(in super::super) fn normalize_admin_wallet_description(
    value: Option<String>,
) -> Result<Option<String>, String> {
    match value {
        None => Ok(None),
        Some(value) => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            Ok(Some(trimmed.chars().take(500).collect()))
        }
    }
}
pub(in super::super) fn normalize_admin_wallet_payment_method(
    value: String,
) -> Result<String, String> {
    let normalized = aether_data_contracts::repository::wallet::canonicalize_payment_method(&value)
        .map_err(|detail| format!("payment_method 无效: {detail}"))?;
    if normalized.chars().count() > 30 {
        return Err("payment_method 长度不能超过 30".to_string());
    }
    Ok(normalized)
}

pub(in super::super) fn normalize_admin_wallet_balance_type(
    value: String,
) -> Result<String, String> {
    let normalized = value.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "recharge" | "gift" => Ok(normalized),
        _ => Err("balance_type 必须为 recharge 或 gift".to_string()),
    }
}

pub(in super::super) fn normalize_admin_wallet_positive_amount(
    value: f64,
    field_name: &str,
) -> Result<f64, String> {
    if !value.is_finite() || value <= 0.0 {
        return Err(format!("{field_name} 必须为大于 0 的有限数字"));
    }
    Ok(value)
}

pub(in super::super) fn normalize_admin_wallet_non_zero_amount(
    value: f64,
    field_name: &str,
) -> Result<f64, String> {
    if !value.is_finite() || value == 0.0 {
        return Err(format!("{field_name} 不能为 0，且必须为有限数字"));
    }
    Ok(value)
}

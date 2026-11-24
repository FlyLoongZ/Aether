use super::*;

pub(super) fn build_request_conversion_report(
    source_format: &str,
    target_format: &str,
    body: &Value,
    output: &Value,
) -> ConversionReport {
    let mut report = ConversionReport::new(source_format, target_format);
    let source = body.as_object();
    let target = output.as_object();
    if let Some(source) = source {
        for key in source.keys() {
            let status = if target.is_some_and(|target| target.contains_key(key)) {
                ConversionFieldStatus::Native
            } else if request_field_has_known_mapping(source_format, target_format, key.as_str()) {
                ConversionFieldStatus::Mapped
            } else {
                ConversionFieldStatus::ExtensionPreserved
            };
            report.record(key.clone(), status, None);
        }
    }
    if let Some(target) = target {
        for key in target.keys() {
            if source.is_some_and(|source| source.contains_key(key)) {
                continue;
            }
            if request_field_is_target_native(source_format, target_format, key.as_str()) {
                report.record(
                    key.clone(),
                    ConversionFieldStatus::Mapped,
                    Some("emitted from canonical field".to_string()),
                );
            }
        }
    }
    report
}

pub(super) fn build_response_conversion_report(
    source_format: &str,
    target_format: &str,
    body: &Value,
    output: &Value,
) -> ConversionReport {
    let mut report = ConversionReport::new(source_format, target_format);
    let source = body.as_object();
    let target = output.as_object();
    if let Some(source) = source {
        for key in source.keys() {
            let status = if target.is_some_and(|target| target.contains_key(key)) {
                ConversionFieldStatus::Native
            } else if response_field_has_known_mapping(source_format, target_format, key.as_str()) {
                ConversionFieldStatus::Mapped
            } else {
                ConversionFieldStatus::ExtensionPreserved
            };
            report.record(key.clone(), status, None);
        }
    }
    if let Some(target) = target {
        for key in target.keys() {
            if source.is_some_and(|source| source.contains_key(key)) {
                continue;
            }
            if response_field_is_target_native(source_format, target_format, key.as_str()) {
                report.record(
                    key.clone(),
                    ConversionFieldStatus::Mapped,
                    Some("emitted from canonical response field".to_string()),
                );
            }
        }
    }
    report
}

pub(super) fn request_field_has_known_mapping(
    source_format: &str,
    target_format: &str,
    field: &str,
) -> bool {
    matches!(
        (
            normalize_known_format(source_format),
            normalize_known_format(target_format),
            field,
        ),
        (
            Some(FormatId::OpenAiChat),
            Some(FormatId::OpenAiResponses),
            "messages"
        ) | (
            Some(FormatId::OpenAiChat),
            Some(FormatId::OpenAiResponses),
            "max_tokens"
        ) | (
            Some(FormatId::OpenAiChat),
            Some(FormatId::OpenAiResponses),
            "max_completion_tokens"
        ) | (
            Some(FormatId::OpenAiChat),
            Some(FormatId::OpenAiResponses),
            "response_format"
        ) | (
            Some(FormatId::OpenAiChat),
            Some(FormatId::OpenAiResponses),
            "reasoning_effort"
        ) | (
            Some(FormatId::OpenAiResponses),
            Some(FormatId::OpenAiChat),
            "input"
        ) | (
            Some(FormatId::OpenAiResponses),
            Some(FormatId::OpenAiChat),
            "instructions"
        ) | (
            Some(FormatId::OpenAiResponses),
            Some(FormatId::OpenAiChat),
            "max_output_tokens"
        ) | (
            Some(FormatId::OpenAiResponses),
            Some(FormatId::OpenAiChat),
            "text"
        ) | (
            Some(FormatId::OpenAiResponses),
            Some(FormatId::OpenAiChat),
            "reasoning"
        )
    )
}

pub(super) fn request_field_is_target_native(
    source_format: &str,
    target_format: &str,
    field: &str,
) -> bool {
    matches!(
        (
            normalize_known_format(source_format),
            normalize_known_format(target_format),
            field,
        ),
        (
            Some(FormatId::OpenAiChat),
            Some(FormatId::OpenAiResponses),
            "input"
        ) | (
            Some(FormatId::OpenAiChat),
            Some(FormatId::OpenAiResponses),
            "max_output_tokens"
        ) | (
            Some(FormatId::OpenAiChat),
            Some(FormatId::OpenAiResponses),
            "text"
        ) | (
            Some(FormatId::OpenAiChat),
            Some(FormatId::OpenAiResponses),
            "reasoning"
        ) | (
            Some(FormatId::OpenAiResponses),
            Some(FormatId::OpenAiChat),
            "messages"
        ) | (
            Some(FormatId::OpenAiResponses),
            Some(FormatId::OpenAiChat),
            "max_completion_tokens"
        ) | (
            Some(FormatId::OpenAiResponses),
            Some(FormatId::OpenAiChat),
            "response_format"
        ) | (
            Some(FormatId::OpenAiResponses),
            Some(FormatId::OpenAiChat),
            "reasoning_effort"
        )
    )
}

pub(super) fn response_field_has_known_mapping(
    source_format: &str,
    target_format: &str,
    field: &str,
) -> bool {
    match (
        normalize_known_format(source_format),
        normalize_known_format(target_format),
    ) {
        (Some(FormatId::OpenAiChat), Some(FormatId::OpenAiResponses)) => {
            matches!(field, "choices")
        }
        (Some(FormatId::OpenAiResponses), Some(FormatId::OpenAiChat)) => {
            matches!(
                field,
                "output" | "status" | "incomplete_details" | "output_text"
            )
        }
        (
            Some(FormatId::ClaudeMessages),
            Some(FormatId::OpenAiChat | FormatId::OpenAiResponses),
        ) => {
            matches!(field, "content" | "stop_reason" | "stop_sequence")
        }
        (
            Some(FormatId::GeminiGenerateContent),
            Some(FormatId::OpenAiChat | FormatId::OpenAiResponses),
        ) => {
            matches!(field, "candidates" | "usageMetadata" | "usage_metadata")
        }
        (
            Some(FormatId::OpenAiChat | FormatId::OpenAiResponses),
            Some(FormatId::ClaudeMessages),
        ) => {
            matches!(
                field,
                "choices" | "output" | "status" | "incomplete_details"
            )
        }
        (
            Some(FormatId::OpenAiChat | FormatId::OpenAiResponses),
            Some(FormatId::GeminiGenerateContent),
        ) => {
            matches!(
                field,
                "choices" | "output" | "status" | "incomplete_details"
            )
        }
        _ => false,
    }
}

pub(super) fn response_field_is_target_native(
    source_format: &str,
    target_format: &str,
    field: &str,
) -> bool {
    match (
        normalize_known_format(source_format),
        normalize_known_format(target_format),
    ) {
        (Some(FormatId::OpenAiChat), Some(FormatId::OpenAiResponses)) => {
            matches!(field, "output" | "status" | "output_text")
        }
        (Some(FormatId::OpenAiResponses), Some(FormatId::OpenAiChat)) => matches!(field, "choices"),
        (_, Some(FormatId::OpenAiChat)) => matches!(field, "choices"),
        (_, Some(FormatId::OpenAiResponses)) => {
            matches!(field, "output" | "status" | "output_text")
        }
        (_, Some(FormatId::ClaudeMessages)) => matches!(field, "content" | "stop_reason"),
        (_, Some(FormatId::GeminiGenerateContent)) => matches!(field, "candidates"),
        _ => false,
    }
}

pub(super) fn normalize_known_format(format: &str) -> Option<FormatId> {
    match FormatId::parse(format)? {
        FormatId::OpenAiResponsesCompact => Some(FormatId::OpenAiResponses),
        value => Some(value),
    }
}

//! The OpenAI-image generation limits the model-test surface advertises.
//!
//! A verbatim copy of the app's `image_capabilities.rs`, which the image serving path still uses:
//! same provider set (`openai` / `codex` / `xai` → 10, everything else → 1), same `dall-e-3`
//! override to 1. It has no host or data-layer dependency, so the two cannot diverge
//! behaviourally.
//!
//! It stays private: nothing outside `shared::model_test_capabilities` in this crate calls it.

use aether_ai_formats::api::OpenAiImageNormalizeOptions;

const DEFAULT_IMAGE_MAX_GENERATION_COUNT: u64 = 1;
const OPENAI_IMAGE_MAX_GENERATION_COUNT: u64 = 10;

fn openai_image_provider_max_generation_count(provider_type: &str) -> u64 {
    if matches!(
        provider_type.trim().to_ascii_lowercase().as_str(),
        "openai" | "codex" | "xai"
    ) {
        OPENAI_IMAGE_MAX_GENERATION_COUNT
    } else {
        DEFAULT_IMAGE_MAX_GENERATION_COUNT
    }
}

pub(super) fn openai_image_provider_max_generation_count_for_model(
    provider_type: &str,
    provider_model: Option<&str>,
) -> u64 {
    let provider_limit = openai_image_provider_max_generation_count(provider_type);
    provider_model.map_or(provider_limit, |model| {
        if is_dall_e_3_model(model) {
            1
        } else {
            provider_limit
        }
    })
}

pub(super) fn openai_image_normalize_options_for_provider(
    provider_type: &str,
    provider_model: Option<&str>,
) -> OpenAiImageNormalizeOptions {
    OpenAiImageNormalizeOptions::with_max_generation_count(
        openai_image_provider_max_generation_count_for_model(provider_type, provider_model),
    )
}

fn is_dall_e_3_model(model: &str) -> bool {
    model.trim().to_ascii_lowercase().starts_with("dall-e-3")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generation_counts_follow_the_provider_and_model_contracts() {
        assert_eq!(
            openai_image_provider_max_generation_count_for_model("openai", None),
            10
        );
        assert_eq!(
            openai_image_provider_max_generation_count_for_model("codex", None),
            10
        );
        assert_eq!(
            openai_image_provider_max_generation_count_for_model("xai", None),
            10
        );
        assert_eq!(
            openai_image_provider_max_generation_count_for_model("anthropic", None),
            1
        );
        assert_eq!(
            openai_image_provider_max_generation_count_for_model("openai", Some("dall-e-3")),
            1
        );
        assert_eq!(
            openai_image_provider_max_generation_count_for_model("openai", Some("gpt-image-1")),
            10
        );
    }

    #[test]
    fn normalize_options_never_report_a_zero_limit() {
        assert_eq!(
            openai_image_normalize_options_for_provider("anthropic", None),
            OpenAiImageNormalizeOptions::with_max_generation_count(1)
        );
    }
}

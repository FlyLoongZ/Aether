//! What the model-test surface advertises for one provider model.
//!
//! Used from two call sites that must agree: `models::payloads` (the admin
//! provider-model views in this crate) and
//! `handlers/admin/provider/query/models/…` in the app (the model *test*
//! endpoint, which has not moved yet). That is why these are `pub` and
//! re-exported through the app's `shared` module rather than kept internal.

use super::image_capabilities::{
    openai_image_normalize_options_for_provider,
    openai_image_provider_max_generation_count_for_model,
};
use serde_json::{json, Value};

/// The generation limits one provider/model offers for `openai:image`.
///
/// A newtype so the two call sites cannot pass a bare `u64` where a count is
/// expected and get the provider list's limit instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdminProviderOpenAiImageTestCapability {
    pub max_generation_count: u64,
}

impl AdminProviderOpenAiImageTestCapability {
    /// Whether a request asking for `count` images is inside the limit.
    pub fn supports_generation_count(self, count: u64) -> bool {
        count >= 1 && count <= self.max_generation_count
    }
}

/// Resolve the capability for one provider/model pair.
pub fn admin_provider_openai_image_test_capability(
    provider_type: &str,
    provider_model: Option<&str>,
) -> AdminProviderOpenAiImageTestCapability {
    AdminProviderOpenAiImageTestCapability {
        max_generation_count: openai_image_provider_max_generation_count_for_model(
            provider_type,
            provider_model,
        ),
    }
}

/// The options the image normalizer needs for one provider/model pair.
pub fn admin_provider_openai_image_normalize_options(
    provider_type: &str,
    provider_model: Option<&str>,
) -> aether_ai_formats::api::OpenAiImageNormalizeOptions {
    openai_image_normalize_options_for_provider(provider_type, provider_model)
}

/// The `model_test_capabilities` block embedded in a provider-model payload.
///
/// `openai:image` is `null` for models that cannot generate images; the console
/// keys off the null rather than off the key's absence, so the key is always
/// written.
pub fn admin_provider_model_test_capabilities_payload(
    provider_type: &str,
    model_id: &str,
    supports_image_generation: bool,
) -> Value {
    let provider_type = provider_type.trim();
    let model_id = model_id.trim();
    let openai_image = if supports_image_generation {
        Some(json!({
            "max_generation_count": admin_provider_openai_image_test_capability(provider_type, Some(model_id)).max_generation_count,
            "supports_generation": true,
            "supports_edit": false,
        }))
    } else {
        None
    };

    json!({
        "openai:image": openai_image,
    })
}

/// Whether a provider model may generate images.
///
/// Today this is the stored flag and nothing else: provider- and model-specific
/// overrides were considered and are not part of the contract, so the two
/// parameters are accepted (the call sites pass them) and ignored. Kept as a
/// function rather than inlined so that adding an override later changes one
/// place.
pub fn admin_provider_model_supports_image_generation(
    _provider_type: &str,
    _model_id: &str,
    fallback_supports_image_generation: bool,
) -> bool {
    fallback_supports_image_generation
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_image_models_report_null_image_test_capability() {
        let payload = admin_provider_model_test_capabilities_payload("openai", "gpt-5.5", false);

        assert!(payload["openai:image"].is_null());
    }

    #[test]
    fn dall_e_3_reports_its_model_specific_generation_limit() {
        let payload = admin_provider_model_test_capabilities_payload("openai", "dall-e-3", true);

        assert_eq!(payload["openai:image"]["max_generation_count"], 1);
    }

    #[test]
    fn generation_counts_are_one_based_and_inclusive() {
        let capability = admin_provider_openai_image_test_capability("openai", Some("gpt-image-1"));

        assert!(!capability.supports_generation_count(0));
        assert!(capability.supports_generation_count(1));
        assert!(capability.supports_generation_count(10));
        assert!(!capability.supports_generation_count(11));
    }

    #[test]
    fn supports_image_generation_falls_back_to_the_stored_flag() {
        assert!(admin_provider_model_supports_image_generation(
            "openai", "dall-e-3", true
        ));
        assert!(!admin_provider_model_supports_image_generation(
            "openai", "dall-e-3", false
        ));
    }
}

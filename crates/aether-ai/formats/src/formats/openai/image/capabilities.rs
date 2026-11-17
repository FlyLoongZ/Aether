//! OpenAI 图片请求的张数上限策略。
//!
//! 图片代理与模型测试打的是同一个上游，两边必须得出同一个张数上限：同一请求若一边按 10 张
//! 放行、另一边按 1 张拒绝，模型测试就复现代理路径的行为。

use super::request::{
    openai_image_model_family, OpenAiImageModelFamily, OpenAiImageNormalizeOptions,
};

/// 单个 OpenAI 图片请求允许的最大张数。
pub const OPENAI_IMAGE_MAX_GENERATION_COUNT: u64 = 10;

/// 不按 OpenAI 图片协议计数的 provider 只接受单张。
const DEFAULT_IMAGE_MAX_GENERATION_COUNT: u64 = 1;

/// `dall-e-3` 每次请求只生成一张，与 provider 上限无关。
const DALL_E_3_IMAGE_MAX_GENERATION_COUNT: u64 = 1;

/// 供调用方核对张数上限本身，而非复制字面量。
///
/// 不带 `cfg(test)`：调用方在别的 crate 里，本 crate 的测试编译配置不会传给依赖方。
pub fn openai_image_gateway_max_generation_count() -> u64 {
    OPENAI_IMAGE_MAX_GENERATION_COUNT
}

pub fn openai_image_provider_max_generation_count(provider_type: &str) -> u64 {
    if matches!(
        provider_type.trim().to_ascii_lowercase().as_str(),
        "openai" | "codex" | "xai"
    ) {
        OPENAI_IMAGE_MAX_GENERATION_COUNT
    } else {
        DEFAULT_IMAGE_MAX_GENERATION_COUNT
    }
}

/// provider 类型与模型共同决定的上限。
///
/// 模型名可能带 `openai/` 这类 provider 前缀，判定必须走 `openai_image_model_family` 的取末段
/// 规则；按整串前缀比较会把 `openai/dall-e-3` 漏判成非 DALL·E-3，于是一边按 1 张拒绝、另一边按
/// 10 张放行。
pub fn openai_image_provider_max_generation_count_for_model(
    provider_type: &str,
    provider_model: Option<&str>,
) -> u64 {
    let provider_limit = openai_image_provider_max_generation_count(provider_type);
    provider_model.map_or(provider_limit, |model| {
        if openai_image_model_family(model) == OpenAiImageModelFamily::DallE3 {
            DALL_E_3_IMAGE_MAX_GENERATION_COUNT
        } else {
            provider_limit
        }
    })
}

pub fn openai_image_normalize_options_for_provider(
    provider_type: &str,
    provider_model: Option<&str>,
) -> OpenAiImageNormalizeOptions {
    OpenAiImageNormalizeOptions::with_max_generation_count(
        openai_image_provider_max_generation_count_for_model(provider_type, provider_model),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_type_decides_the_ceiling() {
        assert_eq!(
            openai_image_gateway_max_generation_count(),
            OPENAI_IMAGE_MAX_GENERATION_COUNT
        );
        assert_eq!(OPENAI_IMAGE_MAX_GENERATION_COUNT, 10);
        assert_eq!(openai_image_provider_max_generation_count("openai"), 10);
        assert_eq!(openai_image_provider_max_generation_count("codex"), 10);
        assert_eq!(openai_image_provider_max_generation_count(" XAI "), 10);
        assert_eq!(openai_image_provider_max_generation_count("anthropic"), 1);
        assert_eq!(openai_image_provider_max_generation_count(""), 1);
    }

    #[test]
    fn dall_e_3_falls_to_one_image_behind_a_provider_prefix() {
        for model in ["dall-e-3", "openai/dall-e-3", "DALL-E-3", "dall-e-3-2024"] {
            assert_eq!(
                openai_image_provider_max_generation_count_for_model("openai", Some(model)),
                1,
                "{model} must be capped at one image"
            );
        }
        assert_eq!(
            openai_image_provider_max_generation_count_for_model("openai", Some("gpt-image-1")),
            10
        );
        assert_eq!(
            openai_image_provider_max_generation_count_for_model("openai", None),
            10
        );
        assert_eq!(
            openai_image_provider_max_generation_count_for_model("anthropic", Some("dall-e-3")),
            1
        );
    }

    #[test]
    fn normalize_options_carry_the_derived_ceiling() {
        assert_eq!(
            openai_image_normalize_options_for_provider("openai", Some("openai/dall-e-3")),
            OpenAiImageNormalizeOptions::with_max_generation_count(1)
        );
        assert_eq!(
            openai_image_normalize_options_for_provider("codex", Some("gpt-image-2")),
            OpenAiImageNormalizeOptions::with_max_generation_count(10)
        );
        assert_eq!(
            openai_image_normalize_options_for_provider("anthropic", None),
            OpenAiImageNormalizeOptions::with_max_generation_count(1)
        );
    }
}

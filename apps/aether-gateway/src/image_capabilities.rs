//! OpenAI 图片请求的张数上限：策略归 `aether-ai-formats`，代理路径与管理端模型测试读同一份。
//!
//! 这里只保留 app 侧的名字。上限值、provider 类型判定和 DALL·E-3 的模型名判定都在 crate 里，
//! 按整串前缀判模型名会把 `openai/dall-e-3` 漏判成 10 张，所以判定不能有第二份。

pub(crate) use aether_ai_formats::formats::openai::image::capabilities::{
    openai_image_normalize_options_for_provider,
    openai_image_provider_max_generation_count_for_model,
};

/// 只有 frontdoor 图片测试读这个上限：用它构造「多一张」的请求体。
#[cfg(test)]
pub(crate) use aether_ai_formats::formats::openai::image::capabilities::openai_image_gateway_max_generation_count;

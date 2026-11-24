use super::*;

pub fn from_openai_chat_to_canonical_request(body_json: &Value) -> Option<CanonicalRequest> {
    crate::formats::openai::chat::request::from_raw(body_json)
}

pub fn canonical_to_openai_chat_request(canonical: &CanonicalRequest) -> Option<Value> {
    crate::formats::openai::chat::request::to(
        canonical,
        &crate::formats::context::FormatContext::default(),
    )
}

pub fn from_openai_responses_to_canonical_request(body_json: &Value) -> Option<CanonicalRequest> {
    crate::formats::openai::responses::request::from_raw(body_json)
}

pub(crate) fn canonical_to_openai_responses_request_with_profile(
    canonical: &CanonicalRequest,
    mapped_model: &str,
    upstream_is_stream: bool,
    compact: bool,
) -> Option<Value> {
    crate::formats::openai::responses::request::to_raw(
        canonical,
        mapped_model,
        upstream_is_stream,
        compact,
    )
}

pub fn canonical_to_openai_responses_request(
    canonical: &CanonicalRequest,
    mapped_model: &str,
    upstream_is_stream: bool,
) -> Option<Value> {
    canonical_to_openai_responses_request_with_profile(
        canonical,
        mapped_model,
        upstream_is_stream,
        false,
    )
}

pub fn canonical_to_openai_responses_compact_request(
    canonical: &CanonicalRequest,
    mapped_model: &str,
) -> Option<Value> {
    canonical_to_openai_responses_request_with_profile(canonical, mapped_model, false, true)
}

pub fn from_claude_to_canonical_request(body_json: &Value) -> Option<CanonicalRequest> {
    crate::formats::claude::messages::request::from_raw(body_json)
}

pub fn canonical_to_claude_request(
    canonical: &CanonicalRequest,
    mapped_model: &str,
    upstream_is_stream: bool,
) -> Option<Value> {
    crate::formats::claude::messages::request::to_raw(canonical, mapped_model, upstream_is_stream)
}

pub fn from_gemini_to_canonical_request(
    body_json: &Value,
    request_path: &str,
) -> Option<CanonicalRequest> {
    crate::formats::gemini::generate_content::request::from_raw(body_json, request_path)
}

pub fn canonical_to_gemini_request(
    canonical: &CanonicalRequest,
    mapped_model: &str,
    upstream_is_stream: bool,
) -> Option<Value> {
    crate::formats::gemini::generate_content::request::to_raw(
        canonical,
        mapped_model,
        upstream_is_stream,
    )
}

#[cfg(test)]
pub(crate) fn from_embedding_to_canonical_request(
    body_json: &Value,
    namespace: &str,
) -> Option<CanonicalRequest> {
    match namespace {
        "openai" => crate::formats::openai::embedding::request::from_namespace(body_json, "openai"),
        "jina" => crate::formats::openai::embedding::request::from_namespace(body_json, "jina"),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) fn canonical_to_embedding_request(
    canonical: &CanonicalRequest,
    mapped_model: &str,
    namespace: &str,
) -> Option<Value> {
    let ctx = crate::formats::context::FormatContext::default().with_mapped_model(mapped_model);
    match namespace {
        "openai" => crate::formats::openai::embedding::request::to(canonical, &ctx),
        "jina" => crate::formats::jina::embedding::request::to(canonical, &ctx),
        "gemini" => crate::formats::gemini::embedding::request::to(canonical, &ctx),
        "doubao" => crate::formats::doubao::embedding::request::to(canonical, &ctx),
        "aliyun" => crate::formats::aliyun::embedding::request::to(canonical, &ctx),
        _ => None,
    }
}

pub fn from_openai_chat_to_canonical_response(body_json: &Value) -> Option<CanonicalResponse> {
    crate::formats::openai::chat::response::from_raw(body_json)
}

pub fn from_openai_responses_to_canonical_response(body_json: &Value) -> Option<CanonicalResponse> {
    crate::formats::openai::responses::response::from_raw(body_json)
}

pub fn from_claude_to_canonical_response(body_json: &Value) -> Option<CanonicalResponse> {
    crate::formats::claude::messages::response::from_raw(body_json)
}

pub fn from_gemini_to_canonical_response(body_json: &Value) -> Option<CanonicalResponse> {
    crate::formats::gemini::generate_content::response::from_raw(body_json)
}

pub fn canonical_to_openai_chat_response(canonical: &CanonicalResponse) -> Value {
    crate::formats::openai::chat::response::to_raw(canonical)
}

pub(crate) fn canonical_to_openai_responses_response_with_profile(
    canonical: &CanonicalResponse,
    report_context: &Value,
    compact: bool,
) -> Value {
    crate::formats::openai::responses::response::to_raw(canonical, report_context, compact)
}

pub fn canonical_to_openai_responses_response(
    canonical: &CanonicalResponse,
    report_context: &Value,
) -> Value {
    canonical_to_openai_responses_response_with_profile(canonical, report_context, false)
}

pub fn canonical_to_openai_responses_compact_response(
    canonical: &CanonicalResponse,
    report_context: &Value,
) -> Value {
    canonical_to_openai_responses_response_with_profile(canonical, report_context, true)
}

pub fn canonical_to_claude_response(canonical: &CanonicalResponse) -> Value {
    crate::formats::claude::messages::response::to_raw(canonical)
}

pub fn canonical_to_gemini_response(
    canonical: &CanonicalResponse,
    report_context: &Value,
) -> Option<Value> {
    crate::formats::gemini::generate_content::response::to_raw(canonical, report_context)
}

pub fn from_embedding_to_canonical_response(
    body_json: &Value,
    namespace: &str,
) -> Option<CanonicalEmbeddingResponse> {
    match namespace {
        "openai" => {
            crate::formats::openai::embedding::response::from_namespace(body_json, "openai")
        }
        "jina" => crate::formats::openai::embedding::response::from_namespace(body_json, "jina"),
        "gemini" => crate::formats::gemini::embedding::response::from(body_json),
        "aliyun" => crate::formats::aliyun::embedding::response::from(body_json),
        _ => None,
    }
}

pub fn canonical_to_embedding_response(
    canonical: &CanonicalEmbeddingResponse,
    namespace: &str,
) -> Option<Value> {
    match namespace {
        "openai" => crate::formats::openai::embedding::response::to(canonical),
        "jina" => crate::formats::jina::embedding::response::to(canonical),
        _ => None,
    }
}

pub fn canonical_unknown_block_count(blocks: &[CanonicalContentBlock]) -> usize {
    blocks
        .iter()
        .filter(|block| matches!(block, CanonicalContentBlock::Unknown { .. }))
        .count()
}

pub fn canonical_request_unknown_block_count(request: &CanonicalRequest) -> usize {
    request
        .messages
        .iter()
        .map(|message| canonical_unknown_block_count(&message.content))
        .sum()
}

pub fn canonical_response_unknown_block_count(response: &CanonicalResponse) -> usize {
    canonical_unknown_block_count(&response.content)
}


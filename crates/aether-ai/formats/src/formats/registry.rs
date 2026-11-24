use std::borrow::Cow;

use serde_json::{Map, Value};

use crate::formats::openai::namespace::NamespaceToolAliases;
use crate::formats::{
    aliyun,
    claude::messages as claude_messages,
    doubao,
    gemini::{self, generate_content as gemini_generate_content},
    id::FormatId,
    jina,
    openai::{self, chat as openai_chat, responses as openai_responses},
};
use crate::protocol::canonical::{
    CanonicalContentBlock, CanonicalEmbeddingInput, CanonicalRequest, CanonicalResponse,
    CanonicalStopReason,
};

pub use crate::formats::context::{
    ConversionFieldStatus, ConversionReport, Converted, FormatContext, FormatError,
};

mod validation;
use validation::*;
mod report;
use report::*;
mod format_validation;
use format_validation::*;
mod protocol_validation;
use protocol_validation::*;
mod embedding_validation;
use embedding_validation::*;
mod request_validation;
use request_validation::*;
mod response_validation;
use response_validation::*;

pub fn parse_request(
    source_format: &str,
    body: &Value,
    ctx: &FormatContext,
) -> Result<CanonicalRequest, FormatError> {
    let source = parse_format(source_format)?;
    match source {
        FormatId::OpenAiChat => openai_chat::request::from(body, ctx),
        FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact => {
            openai_responses::request::from(body, ctx)
        }
        FormatId::ClaudeMessages => claude_messages::request::from(body, ctx),
        FormatId::GeminiGenerateContent => gemini_generate_content::request::from(body, ctx),
        FormatId::OpenAiEmbedding => openai::embedding::request::from(body, ctx),
        FormatId::JinaEmbedding => jina::embedding::request::from(body, ctx),
        FormatId::OpenAiRerank => openai::rerank::request::from(body, ctx),
        FormatId::JinaRerank => jina::rerank::request::from(body, ctx),
        FormatId::GeminiEmbedding => gemini::embedding::request::from(body, ctx),
        FormatId::DoubaoEmbedding => doubao::embedding::request::from(body, ctx),
        FormatId::AliyunMultimodalEmbedding => aliyun::embedding::request::from(body, ctx),
        FormatId::OpenAiRealtime
        | FormatId::OpenAiSearch
        | FormatId::CodexLive
        | FormatId::GeminiInteractions => None,
    }
    .ok_or_else(|| FormatError::RequestParseFailed {
        format: source.as_str().to_string(),
    })
}

pub fn emit_request(
    target_format: &str,
    request: &CanonicalRequest,
    ctx: &FormatContext,
) -> Result<Value, FormatError> {
    emit_request_inner(target_format, request, &ctx.without_runtime_request_edits())
}

fn emit_request_inner(
    target_format: &str,
    request: &CanonicalRequest,
    ctx: &FormatContext,
) -> Result<Value, FormatError> {
    let target = parse_format(target_format)?;
    match target {
        FormatId::OpenAiChat => openai_chat::request::to(request, ctx),
        FormatId::OpenAiResponses => openai_responses::request::to(request, ctx),
        FormatId::OpenAiResponsesCompact => openai_responses::request::to_compact(request, ctx),
        FormatId::ClaudeMessages => claude_messages::request::to(request, ctx),
        FormatId::GeminiGenerateContent => gemini_generate_content::request::to(request, ctx),
        FormatId::OpenAiEmbedding => openai::embedding::request::to(request, ctx),
        FormatId::JinaEmbedding => jina::embedding::request::to(request, ctx),
        FormatId::OpenAiRerank => openai::rerank::request::to(request, ctx),
        FormatId::JinaRerank => jina::rerank::request::to(request, ctx),
        FormatId::GeminiEmbedding => gemini::embedding::request::to(request, ctx),
        FormatId::DoubaoEmbedding => doubao::embedding::request::to(request, ctx),
        FormatId::AliyunMultimodalEmbedding => aliyun::embedding::request::to(request, ctx),
        FormatId::OpenAiRealtime
        | FormatId::OpenAiSearch
        | FormatId::CodexLive
        | FormatId::GeminiInteractions => None,
    }
    .ok_or_else(|| FormatError::RequestEmitFailed {
        format: target.as_str().to_string(),
    })
}

pub fn parse_request_pure(
    source_format: &str,
    body: &Value,
) -> Result<CanonicalRequest, FormatError> {
    parse_request(source_format, body, &FormatContext::default())
}

pub fn emit_request_pure(
    target_format: &str,
    request: &CanonicalRequest,
) -> Result<Value, FormatError> {
    emit_request_inner(target_format, request, &FormatContext::default())
}

pub fn convert_request_pure(
    source_format: &str,
    target_format: &str,
    body: &Value,
) -> Result<Converted<Value>, FormatError> {
    convert_request_pure_with_context(
        source_format,
        target_format,
        body,
        &FormatContext::default(),
    )
}

pub fn convert_request_pure_with_context(
    source_format: &str,
    target_format: &str,
    body: &Value,
    ctx: &FormatContext,
) -> Result<Converted<Value>, FormatError> {
    let pure_ctx = ctx.without_runtime_request_edits();
    let source = parse_format(source_format)?;
    let target = parse_format(target_format)?;
    let body = strip_cross_format_responses_state(source, target, body)?;
    let normalized_body = normalize_openai_responses_to_chat_body(source, target, body.as_ref())?;
    let request = parse_request(source_format, &normalized_body, &pure_ctx)?;
    validate_openai_responses_target_contract(target_format, &normalized_body)?;
    validate_request_conversion(
        source_format,
        target_format,
        &normalized_body,
        &request,
        ctx.mapped_model.as_deref(),
    )?;
    let value = emit_request_inner(target_format, &request, &pure_ctx)?;
    let report =
        build_request_conversion_report(source_format, target_format, body.as_ref(), &value);
    Ok(Converted { value, report })
}

pub(crate) fn convert_request_with_runtime_edits(
    source_format: &str,
    target_format: &str,
    body: &Value,
    ctx: &FormatContext,
) -> Result<Value, FormatError> {
    let source = parse_format(source_format)?;
    let target = parse_format(target_format)?;
    let body = strip_cross_format_responses_state(source, target, body)?;
    let normalized_body = normalize_openai_responses_to_chat_body(source, target, body.as_ref())?;
    validate_openai_responses_target_contract(target_format, &normalized_body)?;
    let mut request = parse_request(source_format, &normalized_body, ctx)?;
    validate_runtime_request_conversion(
        source,
        target,
        &normalized_body,
        &request,
        ctx.mapped_model.as_deref(),
    )?;
    if let Some(mapped_model) = ctx
        .mapped_model
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        request.model = mapped_model.to_string();
    }
    emit_request_inner(target_format, &request, ctx)
}

pub fn parse_response(
    source_format: &str,
    body: &Value,
    ctx: &FormatContext,
) -> Result<CanonicalResponse, FormatError> {
    let source = parse_format(source_format)?;
    match source {
        FormatId::OpenAiChat => openai_chat::response::from(body, ctx),
        FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact => {
            openai_responses::response::from(body, ctx)
        }
        FormatId::ClaudeMessages => claude_messages::response::from(body, ctx),
        FormatId::GeminiGenerateContent => gemini_generate_content::response::from(body, ctx),
        FormatId::OpenAiEmbedding
        | FormatId::OpenAiRealtime
        | FormatId::OpenAiSearch
        | FormatId::JinaEmbedding
        | FormatId::OpenAiRerank
        | FormatId::JinaRerank
        | FormatId::GeminiEmbedding
        | FormatId::DoubaoEmbedding
        | FormatId::AliyunMultimodalEmbedding
        | FormatId::CodexLive
        | FormatId::GeminiInteractions => None,
    }
    .ok_or_else(|| FormatError::ResponseParseFailed {
        format: source.as_str().to_string(),
    })
}

pub fn emit_response(
    target_format: &str,
    response: &CanonicalResponse,
    ctx: &FormatContext,
) -> Result<Value, FormatError> {
    emit_response_inner(
        target_format,
        response,
        &ctx.without_runtime_request_edits(),
    )
}

fn emit_response_inner(
    target_format: &str,
    response: &CanonicalResponse,
    ctx: &FormatContext,
) -> Result<Value, FormatError> {
    let target = parse_format(target_format)?;
    match target {
        FormatId::OpenAiChat => openai_chat::response::to(response, ctx),
        FormatId::OpenAiResponses => openai_responses::response::to(response, ctx),
        FormatId::OpenAiResponsesCompact => openai_responses::response::to_compact(response, ctx),
        FormatId::ClaudeMessages => claude_messages::response::to(response, ctx),
        FormatId::GeminiGenerateContent => gemini_generate_content::response::to(response, ctx),
        FormatId::OpenAiEmbedding
        | FormatId::OpenAiRealtime
        | FormatId::OpenAiSearch
        | FormatId::JinaEmbedding
        | FormatId::OpenAiRerank
        | FormatId::JinaRerank
        | FormatId::GeminiEmbedding
        | FormatId::DoubaoEmbedding
        | FormatId::AliyunMultimodalEmbedding
        | FormatId::CodexLive
        | FormatId::GeminiInteractions => None,
    }
    .ok_or_else(|| FormatError::ResponseEmitFailed {
        format: target.as_str().to_string(),
    })
}

pub fn parse_response_pure(
    source_format: &str,
    body: &Value,
) -> Result<CanonicalResponse, FormatError> {
    parse_response(source_format, body, &FormatContext::default())
}

pub fn emit_response_pure(
    target_format: &str,
    response: &CanonicalResponse,
) -> Result<Value, FormatError> {
    emit_response_inner(target_format, response, &FormatContext::default())
}

pub fn convert_response_pure(
    source_format: &str,
    target_format: &str,
    body: &Value,
) -> Result<Converted<Value>, FormatError> {
    let response = parse_response_pure(source_format, body)?;
    validate_response_conversion(source_format, target_format, body, &response)?;
    let value = emit_response_pure(target_format, &response)?;
    let report = build_response_conversion_report(source_format, target_format, body, &value);
    Ok(Converted { value, report })
}

pub(crate) fn convert_response_with_runtime_edits(
    source_format: &str,
    target_format: &str,
    body: &Value,
    ctx: &FormatContext,
) -> Result<Value, FormatError> {
    let mut response = parse_response(source_format, body, ctx)?;
    validate_response_conversion(source_format, target_format, body, &response)?;
    if response.model.trim().is_empty() || response.model == "unknown" {
        if let Some(mapped_model) = ctx
            .mapped_model
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        {
            response.model = mapped_model.to_string();
        }
    }
    emit_response_inner(target_format, &response, ctx)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamTranscoderSpec {
    pub source: FormatId,
    pub target: FormatId,
}

pub fn build_stream_transcoder(
    source_format: &str,
    target_format: &str,
    _ctx: &FormatContext,
) -> Result<StreamTranscoderSpec, FormatError> {
    Ok(StreamTranscoderSpec {
        source: parse_format(source_format)?,
        target: parse_format(target_format)?,
    })
}

fn parse_format(format: &str) -> Result<FormatId, FormatError> {
    FormatId::parse(format).ok_or_else(|| FormatError::UnsupportedFormat(format.to_string()))
}

#[cfg(test)]
#[path = "registry/tests.rs"]
mod tests;

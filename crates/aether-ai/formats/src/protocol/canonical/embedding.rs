use super::*;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CanonicalEmbeddingInput {
    String(String),
    StringArray(Vec<String>),
    TokenArray(Vec<i64>),
    TokenArrayArray(Vec<Vec<i64>>),
    Multimodal(Vec<CanonicalEmbeddingContent>),
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct CanonicalEmbeddingContent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multi_images: Option<Vec<String>>,
}

impl CanonicalEmbeddingInput {
    pub(crate) fn is_empty(&self) -> bool {
        match self {
            Self::String(value) => value.trim().is_empty(),
            Self::StringArray(values) => {
                values.is_empty() || values.iter().any(|value| value.trim().is_empty())
            }
            Self::TokenArray(values) => values.is_empty(),
            Self::TokenArrayArray(values) => values.is_empty() || values.iter().any(Vec::is_empty),
            Self::Multimodal(values) => {
                values.is_empty() || values.iter().any(CanonicalEmbeddingContent::is_empty)
            }
        }
    }

    pub(crate) fn as_string_items(&self) -> Option<Vec<&str>> {
        match self {
            Self::String(value) => Some(vec![value.as_str()]),
            Self::StringArray(values) => Some(values.iter().map(String::as_str).collect()),
            Self::TokenArray(_) | Self::TokenArrayArray(_) | Self::Multimodal(_) => None,
        }
    }
}

impl CanonicalEmbeddingContent {
    pub(crate) fn is_empty(&self) -> bool {
        let text_empty = self
            .text
            .as_ref()
            .is_some_and(|value| value.trim().is_empty());
        let image_empty = self
            .image
            .as_ref()
            .is_some_and(|value| value.trim().is_empty());
        let video_empty = self
            .video
            .as_ref()
            .is_some_and(|value| value.trim().is_empty());
        let multi_images_empty = self.multi_images.as_ref().is_some_and(|values| {
            values.is_empty() || values.iter().any(|value| value.trim().is_empty())
        });
        let has_any = self
            .text
            .as_ref()
            .is_some_and(|value| !value.trim().is_empty())
            || self
                .image
                .as_ref()
                .is_some_and(|value| !value.trim().is_empty())
            || self
                .video
                .as_ref()
                .is_some_and(|value| !value.trim().is_empty())
            || self.multi_images.as_ref().is_some_and(|values| {
                !values.is_empty() && values.iter().all(|value| !value.trim().is_empty())
            });
        !has_any || text_empty || image_empty || video_empty || multi_images_empty
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct CanonicalEmbeddingRequest {
    pub input: CanonicalEmbeddingInput,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoding_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dimensions: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameters: Option<Map<String, Value>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, Value>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct CanonicalRerankRequest {
    pub query: String,
    #[serde(default)]
    pub documents: Vec<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_n: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_documents: Option<bool>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, Value>,
}

impl CanonicalRerankRequest {
    pub(crate) fn is_empty(&self) -> bool {
        self.query.trim().is_empty()
            || self.documents.is_empty()
            || self.documents.iter().any(rerank_document_is_empty)
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct CanonicalEmbedding {
    #[serde(default)]
    pub index: usize,
    #[serde(default)]
    pub embedding: Vec<f64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, Value>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct CanonicalEmbeddingResponse {
    pub id: String,
    pub model: String,
    #[serde(default)]
    pub embeddings: Vec<CanonicalEmbedding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<CanonicalUsage>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, Value>,
}

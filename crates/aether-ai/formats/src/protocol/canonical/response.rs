use super::*;

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CanonicalRequest {
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub instructions: Vec<CanonicalInstruction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    #[serde(default)]
    pub messages: Vec<CanonicalMessage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedding: Option<CanonicalEmbeddingRequest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rerank: Option<CanonicalRerankRequest>,
    #[serde(default)]
    pub generation: CanonicalGenerationConfig,
    #[serde(default)]
    pub tools: Vec<CanonicalToolDefinition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_choice: Option<CanonicalToolChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<CanonicalThinkingConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response_format: Option<CanonicalResponseFormat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parallel_tool_calls: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, Value>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct CanonicalResponseOutput {
    #[serde(default)]
    pub index: usize,
    #[serde(default)]
    pub role: CanonicalRole,
    #[serde(default)]
    pub content: Vec<CanonicalContentBlock>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<CanonicalStopReason>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, Value>,
}

impl Default for CanonicalResponseOutput {
    fn default() -> Self {
        Self {
            index: 0,
            role: CanonicalRole::Assistant,
            content: Vec::new(),
            stop_reason: None,
            extensions: BTreeMap::new(),
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct CanonicalResponse {
    pub id: String,
    pub model: String,
    #[serde(default)]
    pub outputs: Vec<CanonicalResponseOutput>,
    #[serde(default)]
    pub content: Vec<CanonicalContentBlock>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<CanonicalStopReason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<CanonicalUsage>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, Value>,
}


mod aliyun;
mod claude;
mod doubao;
mod gemini;
mod jina;
mod openai;
mod registry;

pub(crate) use registry::{mount_ai_routes, public_api_format_local_path};

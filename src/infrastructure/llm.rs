//! LLM 接入：genai 模型实现。
//!
//! 端口定义在 [`crate::domain::llm::ChatModel`]；这里只提供基于 genai 的实现。

mod genai;

pub use genai::GenaiModel;

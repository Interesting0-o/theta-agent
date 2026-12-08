//! 工具调用/结果批次及其配对不变量。

use std::collections::{HashMap, HashSet};
use std::ops::Deref;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::error::ConversationError;
use super::tool::{ToolCall, ToolResult};

/// 一组模型发起的工具调用。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolCallBatch {
    calls: Vec<ToolCall>,
}

impl ToolCallBatch {
    /// 创建空批次。
    pub fn empty() -> Self {
        Self { calls: Vec::new() }
    }

    /// 校验并创建批次；重复的 call id 会失败。
    pub fn try_new(calls: Vec<ToolCall>) -> Result<Self, ConversationError> {
        let mut seen = HashSet::with_capacity(calls.len());
        for call in &calls {
            if !seen.insert(call.call_id()) {
                return Err(ConversationError::DuplicateToolCallId(
                    call.call_id().to_string(),
                ));
            }
        }
        Ok(Self { calls })
    }

    /// 所有调用。
    pub fn calls(&self) -> &[ToolCall] {
        &self.calls
    }

    /// 调用数量。
    pub fn len(&self) -> usize {
        self.calls.len()
    }

    /// 是否没有调用。
    pub fn is_empty(&self) -> bool {
        self.calls.is_empty()
    }

    /// 消费批次并返回调用列表。
    pub fn into_calls(self) -> Vec<ToolCall> {
        self.calls
    }
}

impl Serialize for ToolCallBatch {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        self.calls.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ToolCallBatch {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let calls = Vec::<ToolCall>::deserialize(deserializer)?;
        Self::try_new(calls).map_err(serde::de::Error::custom)
    }
}

impl Deref for ToolCallBatch {
    type Target = [ToolCall];

    fn deref(&self) -> &Self::Target {
        &self.calls
    }
}

impl AsRef<[ToolCall]> for ToolCallBatch {
    fn as_ref(&self) -> &[ToolCall] {
        &self.calls
    }
}

/// 一组工具执行结果。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolResultBatch {
    results: Vec<ToolResult>,
}

impl ToolResultBatch {
    /// 校验并创建结果批次；重复的 call id 会失败。
    pub fn try_new(results: Vec<ToolResult>) -> Result<Self, ConversationError> {
        let mut seen = HashSet::with_capacity(results.len());
        for result in &results {
            if !seen.insert(result.call_id()) {
                return Err(ConversationError::DuplicateToolResultId(
                    result.call_id().to_string(),
                ));
            }
        }
        Ok(Self { results })
    }

    /// 为一批调用构造结果，要求一一对应且 call id 一致。
    pub fn for_calls(
        calls: &ToolCallBatch,
        results: Vec<ToolResult>,
    ) -> Result<Self, ConversationError> {
        if results.len() != calls.len() {
            return Err(ConversationError::ToolResultCountMismatch {
                expected: calls.len(),
                actual: results.len(),
            });
        }

        let mut by_call_id = HashMap::with_capacity(results.len());
        for result in &results {
            if by_call_id.insert(result.call_id(), result).is_some() {
                return Err(ConversationError::DuplicateToolResultId(
                    result.call_id().to_string(),
                ));
            }
        }

        for call in calls.calls() {
            let result = by_call_id.remove(call.call_id()).ok_or_else(|| {
                ConversationError::MissingToolResult {
                    call_id: call.call_id().to_string(),
                }
            })?;
            if let Some(name) = result.name()
                && name != call.name()
            {
                return Err(ConversationError::ToolResultNameMismatch {
                    call_id: call.call_id().to_string(),
                    expected: call.name().to_string(),
                    actual: name.to_string(),
                });
            }
        }

        if let Some((call_id, _)) = by_call_id.into_iter().next() {
            return Err(ConversationError::UnexpectedToolResult {
                call_id: call_id.to_string(),
            });
        }

        Ok(Self { results })
    }

    /// 所有结果。
    pub fn results(&self) -> &[ToolResult] {
        &self.results
    }

    /// 结果数量。
    pub fn len(&self) -> usize {
        self.results.len()
    }

    /// 是否没有结果。
    pub fn is_empty(&self) -> bool {
        self.results.is_empty()
    }

    /// 消费批次并返回结果列表。
    pub fn into_results(self) -> Vec<ToolResult> {
        self.results
    }
}

impl Serialize for ToolResultBatch {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        self.results.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ToolResultBatch {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let results = Vec::<ToolResult>::deserialize(deserializer)?;
        Self::try_new(results).map_err(serde::de::Error::custom)
    }
}

impl Deref for ToolResultBatch {
    type Target = [ToolResult];

    fn deref(&self) -> &Self::Target {
        &self.results
    }
}

impl AsRef<[ToolResult]> for ToolResultBatch {
    fn as_ref(&self) -> &[ToolResult] {
        &self.results
    }
}

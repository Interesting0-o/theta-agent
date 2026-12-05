//! Agent 状态与状态仓储。

use std::sync::Arc;

use crate::domain::conversation::{
    ContextValidationError, ConversationError, Message, PersistedConversation, SendableContext,
    StateInvariant, ToolCall, ToolResult,
};
use crate::messaging::{AgentStateId, BoxError};
use async_trait::async_trait;

/// 一份 agent 会话状态。
#[derive(Debug, Clone)]
pub struct AgentState {
    state_id: AgentStateId,
    revision: u64,
    context: Vec<Message>,
}

impl AgentState {
    /// 创建指定会话的空状态。
    pub fn new(state_id: AgentStateId) -> Self {
        Self {
            state_id,
            revision: 0,
            context: Vec::new(),
        }
    }

    /// 会话标识。
    pub fn state_id(&self) -> AgentStateId {
        self.state_id
    }

    /// 当前状态修订号，用于仓储 CAS 更新。
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// 有序的 domain 对话消息。
    pub fn context(&self) -> &[Message] {
        &self.context
    }

    /// 追加一条对话消息。
    pub fn append_message(&mut self, message: Message) {
        self.context.push(message);
    }

    /// 追加多条对话消息。
    pub fn append_messages(&mut self, messages: impl IntoIterator<Item = Message>) {
        self.context.extend(messages);
    }

    /// 尚未收到结果的工具调用，按出现顺序返回。
    pub fn pending_tool_calls(&self) -> Vec<&ToolCall> {
        let mut pending: Vec<&ToolCall> = Vec::new();
        for message in &self.context {
            for call in message.tool_calls() {
                pending.push(call);
            }
            for result in message.tool_results() {
                pending.retain(|call| call.call_id() != result.call_id());
            }
        }
        pending
    }

    /// 是否存在尚未收到结果的工具调用。
    pub fn has_pending_tool_calls(&self) -> bool {
        !self.pending_tool_calls().is_empty()
    }

    /// 用 `Unknown` 状态为所有 pending 工具调用补齐结果。
    ///
    /// 补齐结果插入在对应工具调用事务的边界：正常尾部 pending 追加在末尾；
    /// 若状态中已经出现了后续 User/System 消息，则插入在该消息之前。崩溃
    /// 恢复和执行结果丢失后，应先调用该方法收敛会话，再追加新的用户输入或
    /// 发送模型请求。返回补齐的调用数量；没有 pending 时不修改状态。
    pub fn resolve_pending_tool_calls_as_unknown(
        &mut self,
        reason: impl Into<String>,
    ) -> Result<usize, ConversationError> {
        let reason = reason.into();
        let mut repaired = Vec::with_capacity(self.context.len());
        let mut pending: Vec<ToolCall> = Vec::new();
        let mut resolved = 0;

        for message in &self.context {
            match message {
                Message::Assistant(_) => {
                    pending.extend(message.tool_calls().into_iter().cloned());
                    repaired.push(message.clone());
                }
                Message::Tool(_) => {
                    for result in message.tool_results() {
                        pending.retain(|call| call.call_id() != result.call_id());
                    }
                    repaired.push(message.clone());
                }
                Message::User(_) | Message::System(_) => {
                    resolved += close_pending(&mut pending, &mut repaired, &reason)?;
                    repaired.push(message.clone());
                }
            }
        }

        resolved += close_pending(&mut pending, &mut repaired, &reason)?;

        if resolved > 0 {
            self.context = repaired;
        }
        Ok(resolved)
    }

    /// 校验运行中的会话状态；允许以 pending 工具调用结尾。
    pub fn validate_state(&self) -> Result<(), ContextValidationError> {
        StateInvariant.validate(&self.context)
    }

    /// 校验当前上下文是否可以直接发送给模型。
    pub fn validate_sendable(&self) -> Result<(), ContextValidationError> {
        SendableContext.validate(&self.context)
    }

    /// 导出为带版本的持久化会话。
    pub fn to_persisted(&self) -> PersistedConversation {
        PersistedConversation::new(self.context.clone())
    }

    /// 从持久化会话恢复上下文；revision 由仓储在写入时重新分配。
    pub fn from_persisted(state_id: AgentStateId, persisted: PersistedConversation) -> Self {
        Self {
            state_id,
            revision: 0,
            context: persisted.into_messages(),
        }
    }

    pub(crate) fn with_revision(mut self, revision: u64) -> Self {
        self.revision = revision;
        self
    }
}

fn close_pending(
    pending: &mut Vec<ToolCall>,
    messages: &mut Vec<Message>,
    reason: &str,
) -> Result<usize, ConversationError> {
    if pending.is_empty() {
        return Ok(0);
    }

    let calls = std::mem::take(pending);
    let resolved = calls.len();
    let results = calls
        .iter()
        .map(|call| ToolResult::unknown(call, reason.to_string()))
        .collect();
    messages.push(Message::try_tool_batch(results)?);
    Ok(resolved)
}

/// 状态仓储错误。
#[derive(Debug)]
pub enum AgentStateError {
    /// 创建时状态已经存在。
    AlreadyExists(AgentStateId),
    /// 更新时目标状态不存在。
    NotFound(AgentStateId),
    /// 更新时状态标识与仓储分区不一致。
    StateIdMismatch {
        /// 目标分区标识。
        expected: AgentStateId,
        /// 提交状态携带的标识。
        actual: AgentStateId,
    },
    /// 更新时 revision 已变化，说明发生了并发写。
    RevisionConflict {
        /// 调用方期望的 revision。
        expected: u64,
        /// 仓储当前 revision。
        actual: u64,
    },
    /// 底层存储错误。
    Backend(BoxError),
}

impl std::fmt::Display for AgentStateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AlreadyExists(state_id) => {
                write!(f, "agent state `{state_id}` already exists")
            }
            Self::NotFound(state_id) => write!(f, "agent state `{state_id}` not found"),
            Self::StateIdMismatch { expected, actual } => {
                write!(
                    f,
                    "agent state `{actual}` does not match repository partition `{expected}`"
                )
            }
            Self::RevisionConflict { expected, actual } => {
                write!(
                    f,
                    "agent state revision conflict: expected {expected}, actual {actual}"
                )
            }
            Self::Backend(source) => write!(f, "agent state backend error: {source}"),
        }
    }
}

impl std::error::Error for AgentStateError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Backend(source) => Some(source.as_ref()),
            Self::AlreadyExists(_)
            | Self::NotFound(_)
            | Self::StateIdMismatch { .. }
            | Self::RevisionConflict { .. } => None,
        }
    }
}

/// `AgentState` 的持久化仓储。
///
/// 只应由 `AgentMailbox` 的消费任务调用写方法；上层节点通过 mailbox
/// 提交状态变更，不能直接修改仓储中的数据。
///
/// 所有方法使用 `&self`，因为 SQLx 连接池等实现本身是 `Send + Sync` 且可
/// 克隆的；仓储实现可以在内部开启事务。`update` 通过 `expected_revision`
/// 做 CAS，避免把 `get` 与 `update` 拆成两次调用造成丢更新。SQLite 等实现
/// 应在同一个事务中完成状态 CAS、事件追加和 outbox 写入。
#[async_trait]
pub trait AgentStateRepository: Send + Sync + 'static {
    /// 创建新状态；标识已存在时返回 [`AgentStateError::AlreadyExists`]。
    async fn create(&self, state: Arc<AgentState>) -> Result<(), AgentStateError>;

    /// 读取状态快照；不存在时返回 `Ok(None)`。
    async fn get(&self, state_id: AgentStateId)
    -> Result<Option<Arc<AgentState>>, AgentStateError>;

    /// 以 CAS 方式覆盖已有状态；revision 不匹配时返回
    /// [`AgentStateError::RevisionConflict`]。
    async fn update(
        &self,
        state_id: AgentStateId,
        expected_revision: u64,
        state: Arc<AgentState>,
    ) -> Result<(), AgentStateError>;

    /// 删除状态，返回是否真的删除了一条记录。
    async fn delete(&self, state_id: AgentStateId) -> Result<bool, AgentStateError>;
}

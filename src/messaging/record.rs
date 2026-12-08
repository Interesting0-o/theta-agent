//! 可持久化的事件记录与编解码注册表。

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::event::{Event, EventEnvelope, EventScope};
use super::id::{AgentStateId, EventId, RunId};

/// 事件记录编解码错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodecError {
    /// 事件 kind 未注册。
    UnknownKind(String),
    /// 同一 kind 重复注册。
    DuplicateKind(String),
    /// 同一事件类型重复注册。
    DuplicateType(&'static str),
    /// 注册的编码器无法处理该事件对象。
    TypeMismatch(&'static str),
    /// payload 序列化失败。
    Encode(String),
    /// payload 反序列化失败。
    Decode(String),
    /// 时间戳无法转换成毫秒。
    InvalidTimestamp,
}

impl std::fmt::Display for CodecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownKind(kind) => write!(f, "event kind `{kind}` is not registered"),
            Self::DuplicateKind(kind) => write!(f, "event kind `{kind}` is already registered"),
            Self::DuplicateType(kind) => {
                write!(f, "event kind `{kind}` already has a registered type")
            }
            Self::TypeMismatch(kind) => {
                write!(f, "registered codec for `{kind}` cannot encode this event")
            }
            Self::Encode(message) => write!(f, "failed to encode event payload: {message}"),
            Self::Decode(message) => write!(f, "failed to decode event payload: {message}"),
            Self::InvalidTimestamp => f.write_str("event timestamp is outside the supported range"),
        }
    }
}

impl std::error::Error for CodecError {}

/// 可持久化的事件记录。
///
/// `EventRecord` 自包含发布所需的全部元数据；outbox 不依赖于回查
/// `agent_events`，因为 effect 请求不一定进入事件日志。
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
pub struct EventRecord {
    /// 事件全局唯一标识。
    pub event_id: EventId,
    /// 事件所属会话。
    pub state_id: AgentStateId,
    /// 父 agent 会话标识。
    pub parent_state_id: Option<AgentStateId>,
    /// 本次执行尝试标识。
    pub run_id: RunId,
    /// 同一会话内由提交事务分配的单调序号。
    pub sequence: u64,
    /// 请求/响应配对标识。
    pub correlation_id: Option<EventId>,
    /// 直接因果事件标识。
    pub causation_id: Option<EventId>,
    /// 稳定、带版本的事件名。
    pub kind: String,
    /// JSON payload。
    pub payload: Value,
    /// 事件创建时间，Unix epoch 毫秒。
    pub created_at_ms: i64,
}

impl EventEnvelope {
    /// 使用注册表把内存事件信封转换为可持久化记录。
    pub fn to_record(&self, registry: &EventRegistry) -> Result<EventRecord, CodecError> {
        let (kind, payload) = registry.encode(&*self.payload)?;
        Ok(EventRecord {
            event_id: self.event_id,
            state_id: self.scope.state_id,
            parent_state_id: self.scope.parent_state_id,
            run_id: self.scope.run_id,
            sequence: self.sequence,
            correlation_id: self.correlation_id,
            causation_id: self.causation_id,
            kind,
            payload,
            created_at_ms: system_time_to_ms(self.timestamp)?,
        })
    }
}

impl EventRecord {
    /// 使用注册表把持久化记录还原为内存事件信封。
    pub fn into_envelope(self, registry: &EventRegistry) -> Result<EventEnvelope, CodecError> {
        let payload = registry.decode(&self.kind, self.payload)?;
        Ok(EventEnvelope {
            event_id: self.event_id,
            scope: EventScope {
                state_id: self.state_id,
                parent_state_id: self.parent_state_id,
                run_id: self.run_id,
            },
            correlation_id: self.correlation_id,
            causation_id: self.causation_id,
            sequence: self.sequence,
            timestamp: ms_to_system_time(self.created_at_ms)?,
            payload,
        })
    }
}

type EncodeFn = fn(&dyn Event) -> Result<Value, CodecError>;
type DecodeFn = fn(Value) -> Result<Arc<dyn Event>, CodecError>;

struct RegisteredEvent {
    encode: EncodeFn,
    decode: DecodeFn,
}

/// 事件 kind ↔ Rust 事件类型的编解码注册表。
#[derive(Default)]
pub struct EventRegistry {
    by_kind: HashMap<&'static str, RegisteredEvent>,
    kind_by_type: HashMap<TypeId, &'static str>,
}

impl EventRegistry {
    /// 创建空注册表。
    pub fn new() -> Self {
        Self::default()
    }

    /// 注册一个可序列化的事件类型。
    ///
    /// `kind` 必须与该类型实例的 [`Event::event_name`] 一致；编码时会校验，
    /// 不一致会返回 [`CodecError::UnknownKind`]。
    pub fn register<E>(&mut self, kind: &'static str) -> Result<(), CodecError>
    where
        E: Event + Serialize + DeserializeOwned + 'static,
    {
        if self.by_kind.contains_key(kind) {
            return Err(CodecError::DuplicateKind(kind.to_string()));
        }
        if self.kind_by_type.contains_key(&TypeId::of::<E>()) {
            return Err(CodecError::DuplicateType(kind));
        }

        fn encode<E>(event: &dyn Event) -> Result<Value, CodecError>
        where
            E: Event + Serialize + 'static,
        {
            let event = (event as &dyn Any)
                .downcast_ref::<E>()
                .ok_or(CodecError::TypeMismatch(event.event_name()))?;
            serde_json::to_value(event).map_err(|error| CodecError::Encode(error.to_string()))
        }

        fn decode<E>(payload: Value) -> Result<Arc<dyn Event>, CodecError>
        where
            E: Event + DeserializeOwned + 'static,
        {
            let event = serde_json::from_value::<E>(payload)
                .map_err(|error| CodecError::Decode(error.to_string()))?;
            Ok(Arc::new(event))
        }

        self.by_kind.insert(
            kind,
            RegisteredEvent {
                encode: encode::<E>,
                decode: decode::<E>,
            },
        );
        self.kind_by_type.insert(TypeId::of::<E>(), kind);
        Ok(())
    }

    /// 编码事件并返回稳定 kind 与 JSON payload。
    pub fn encode(&self, event: &dyn Event) -> Result<(String, Value), CodecError> {
        let kind = event.event_name();
        let registered = self
            .by_kind
            .get(kind)
            .ok_or_else(|| CodecError::UnknownKind(kind.to_string()))?;
        let payload = (registered.encode)(event)?;
        Ok((kind.to_string(), payload))
    }

    /// 按稳定 kind 解码 JSON payload。
    pub fn decode(&self, kind: &str, payload: Value) -> Result<Arc<dyn Event>, CodecError> {
        let registered = self
            .by_kind
            .get(kind)
            .ok_or_else(|| CodecError::UnknownKind(kind.to_string()))?;
        (registered.decode)(payload)
    }
}

fn system_time_to_ms(time: SystemTime) -> Result<i64, CodecError> {
    let duration = time
        .duration_since(UNIX_EPOCH)
        .map_err(|_| CodecError::InvalidTimestamp)?;
    i64::try_from(duration.as_millis()).map_err(|_| CodecError::InvalidTimestamp)
}

fn ms_to_system_time(ms: i64) -> Result<SystemTime, CodecError> {
    let ms = u64::try_from(ms).map_err(|_| CodecError::InvalidTimestamp)?;
    Ok(UNIX_EPOCH + Duration::from_millis(ms))
}

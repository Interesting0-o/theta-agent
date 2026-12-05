//! provider-neutral 消息选项。

use serde::{Deserialize, Serialize};

/// 消息级选项。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageOptions {
    /// prompt cache 控制。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cache_control: Option<CacheControl>,
}

impl MessageOptions {
    /// 使用可选 cache 控制创建消息选项。
    pub fn new(cache_control: Option<CacheControl>) -> Self {
        Self { cache_control }
    }

    /// prompt cache 控制。
    pub fn cache_control(&self) -> Option<CacheControl> {
        self.cache_control
    }
}

impl From<CacheControl> for MessageOptions {
    fn from(value: CacheControl) -> Self {
        Self::new(Some(value))
    }
}

/// provider-neutral prompt cache 策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheControl {
    /// 默认短期缓存。
    Ephemeral,
    /// memory cache。
    Memory,
    /// 显式 5 分钟缓存。
    Ephemeral5m,
    /// 1 小时缓存。
    Ephemeral1h,
    /// 24 小时缓存。
    Ephemeral24h,
}

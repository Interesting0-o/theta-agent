//! 稳定的订阅者标识。

use std::fmt;

/// 一个逻辑订阅者的稳定标识。
///
/// 该标识用于死信、指标和后续的消费去重；它必须显式指定，不能从 Rust
/// 类型名推导，否则模块路径或类型重命名会悄悄改变去重命名空间。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SubscriberId(&'static str);

impl SubscriberId {
    /// 使用稳定字符串创建订阅者标识。
    ///
    /// 字符串应全局唯一，且在重构中保持不变；语义变化需要换新 ID。
    pub const fn new(id: &'static str) -> Self {
        Self(id)
    }

    /// 返回稳定字符串。
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for SubscriberId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

//! 编解码过程中的有损转换审计。

use crate::domain::id::ItemId;

/// 有损转换的处理方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversionAction {
    /// 丢弃非关键信息并记录警告。
    WarnAndDrop,
    /// 调用方明确允许的能力降级。
    Degrade,
    /// 修改导致原同源回放状态失效。
    ReplayStateInvalidated,
}

/// 一条转换警告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversionWarning {
    /// 稳定的警告代码，便于日志过滤和测试。
    pub code: String,
    /// 相关 Item；请求级问题为 `None`。
    pub item_id: Option<ItemId>,
    /// 人类可读说明。
    pub message: String,
    /// 处理方式。
    pub action: ConversionAction,
}

impl ConversionWarning {
    /// 创建一条转换警告。
    pub fn new(
        code: impl Into<String>,
        item_id: Option<ItemId>,
        message: impl Into<String>,
        action: ConversionAction,
    ) -> Self {
        Self {
            code: code.into(),
            item_id,
            message: message.into(),
            action,
        }
    }
}

/// 一次编解码产生的转换报告。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConversionReport {
    /// 所有有损转换警告。
    pub warnings: Vec<ConversionWarning>,
}

impl ConversionReport {
    /// 创建空报告。
    pub fn new() -> Self {
        Self::default()
    }

    /// 记录一条警告。
    pub fn push(&mut self, warning: ConversionWarning) {
        self.warnings.push(warning);
    }

    /// 记录一条警告。
    pub fn warn(
        &mut self,
        code: impl Into<String>,
        item_id: Option<ItemId>,
        message: impl Into<String>,
        action: ConversionAction,
    ) {
        self.push(ConversionWarning::new(code, item_id, message, action));
    }

    /// 是否没有任何警告。
    pub fn is_empty(&self) -> bool {
        self.warnings.is_empty()
    }

    /// 警告数量。
    pub fn len(&self) -> usize {
        self.warnings.len()
    }

    /// 合并另一份报告。
    pub fn merge(&mut self, other: ConversionReport) {
        self.warnings.extend(other.warnings);
    }
}

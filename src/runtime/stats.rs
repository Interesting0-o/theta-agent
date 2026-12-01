//! 运行时统计与一次运行的汇总。

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// 分发器的累计统计与当前积压量。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DispatchStats {
    /// 成功进入事件队列的事件数。
    pub published: u64,
    /// 消费者成功处理的次数；一个事件被多个消费者处理会累计多次。
    pub delivered: u64,
    /// 进入死信队列的次数。
    pub dead_lettered: u64,
    /// 尚未完成的事件或投递数量；`0` 表示队列已排空。
    pub pending: usize,
}

/// 一次 `run` 调用的汇总结果。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunReport {
    /// 生产者产出并成功入队的事件数。
    pub events: usize,
    /// 本次 `run` 期间的消费者成功处理的次数。
    pub delivered: u64,
    /// 本次 `run` 期间产生的死信数。
    pub dead_lettered: u64,
}

/// 无锁累加的分发统计。
#[derive(Default)]
pub(crate) struct Metrics {
    pub(crate) published: AtomicU64,
    pub(crate) delivered: AtomicU64,
    pub(crate) dead_lettered: AtomicU64,
    pub(crate) pending: AtomicUsize,
}

impl Metrics {
    /// 生成当前统计快照。
    pub(crate) fn snapshot(&self) -> DispatchStats {
        DispatchStats {
            published: self.published.load(Ordering::Relaxed),
            delivered: self.delivered.load(Ordering::Relaxed),
            dead_lettered: self.dead_lettered.load(Ordering::Relaxed),
            pending: self.pending.load(Ordering::SeqCst),
        }
    }
}

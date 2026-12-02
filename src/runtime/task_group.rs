//! 后台任务生命周期管理。
//!
//! [`TaskGroup`] 只负责记录、取消和等待任务，不定义业务语义。运行时、
//! mailbox 和装配层可以共享同一个 group，由生命周期 owner 统一关闭。

use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard};

use tokio::task::{JoinError, JoinHandle};

/// 一个后台任务 panic 的记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskPanic {
    /// 创建任务时指定的名称。
    pub name: &'static str,
    /// `JoinError` 的文本表示，包含 panic 信息。
    pub message: String,
}

/// [`TaskGroup::join`] 的汇总结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskGroupReport {
    /// 本次 join 等待的任务数。
    pub joined: usize,
    /// 被取消的任务数。
    pub cancelled: usize,
    /// panic 的任务列表。
    pub panics: Vec<TaskPanic>,
}

/// 可克隆的后台任务组。
///
/// clone 之间共享同一组任务。`join` 只等待调用时已经登记的任务；调用后新
/// spawn 的任务属于下一批，需要再次 join。不要在组内任务里等待同一个 group
/// 的 `join`，否则可能等待自身。
#[derive(Clone, Default)]
pub struct TaskGroup {
    inner: Arc<Mutex<Inner>>,
}

#[derive(Default)]
struct Inner {
    tasks: Vec<TaskEntry>,
}

struct TaskEntry {
    name: &'static str,
    handle: JoinHandle<()>,
}

impl TaskGroup {
    /// 创建一个空任务组。
    pub fn new() -> Self {
        Self::default()
    }

    /// 登记一个后台任务。
    pub fn spawn<F>(&self, name: &'static str, future: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let handle = tokio::spawn(future);
        self.lock().tasks.push(TaskEntry { name, handle });
    }

    /// 当前登记但尚未 join 的任务数。
    pub fn len(&self) -> usize {
        self.lock().tasks.len()
    }

    /// 当前是否没有待 join 的任务。
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 请求取消当前所有任务，返回取消的任务数。
    ///
    /// 取消是异步生效的；调用 [`Self::join`] 或 [`Self::cancel_and_join`]
    /// 才能等待任务真正结束。
    pub fn cancel(&self) -> usize {
        let inner = self.lock();
        for task in &inner.tasks {
            task.handle.abort();
        }
        inner.tasks.len()
    }

    /// 等待当前所有任务结束，并收集 panic 与取消信息。
    pub async fn join(&self) -> TaskGroupReport {
        let tasks = {
            let mut inner = self.lock();
            std::mem::take(&mut inner.tasks)
        };

        let mut report = TaskGroupReport::default();
        for task in tasks {
            report.joined += 1;
            match task.handle.await {
                Ok(()) => {}
                Err(error) if error.is_cancelled() => {
                    report.cancelled += 1;
                }
                Err(error) => {
                    report.panics.push(TaskPanic {
                        name: task.name,
                        message: join_error_message(error),
                    });
                }
            }
        }
        report
    }

    /// 先取消所有任务，再等待它们结束。
    pub async fn cancel_and_join(&self) -> TaskGroupReport {
        self.cancel();
        self.join().await
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn join_error_message(error: JoinError) -> String {
    if error.is_cancelled() {
        return error.to_string();
    }

    let panic = error.into_panic();
    if let Some(message) = panic.downcast_ref::<&str>() {
        (*message).to_string()
    } else if let Some(message) = panic.downcast_ref::<String>() {
        message.clone()
    } else {
        "task panicked with non-string payload".to_string()
    }
}

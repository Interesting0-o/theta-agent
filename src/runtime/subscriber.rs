//! 订阅者注册句柄与投递/消费任务。

use std::any::Any;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};

use tokio::sync::mpsc;

use crate::messaging::{Consumer, Event, EventEnvelope, EventError, SubscriberId};

use super::dead_letter::DeadLetter;
use super::dispatcher::Shared;

/// 注册表中的订阅者句柄，worker 通过它把事件投递给对应的消费任务。
#[derive(Clone)]
pub(crate) struct Subscriber {
    pub(crate) id: SubscriberId,
    /// 无界投递队列：worker 只做同步入队，不会等待慢订阅者。
    pub(crate) sender: mpsc::UnboundedSender<Arc<EventEnvelope>>,
}

/// 单个订阅者的投递转发任务。
///
/// worker 只向无界投递队列同步入队，因此慢订阅者不会阻塞其他订阅者。
/// 本任务再按顺序把事件送入有界消费通道，背压只作用在单个订阅者内部。
pub(crate) async fn run_forwarder(
    mut rx: mpsc::UnboundedReceiver<Arc<EventEnvelope>>,
    sender: mpsc::Sender<Arc<EventEnvelope>>,
    shared: Weak<Shared>,
    subscriber: SubscriberId,
) {
    while let Some(envelope) = rx.recv().await {
        if let Err(error) = sender.send(envelope).await {
            let envelope = error.0;
            let event_name = envelope.event_name();
            if let Some(shared) = shared.upgrade() {
                shared.dead_letter(DeadLetter {
                    envelope,
                    event_name,
                    subscriber,
                    error: Box::new(EventError::SubscriberClosed {
                        consumer: subscriber.as_str(),
                    }),
                });
                shared.finish_pending();
            }
            // 消费任务已经退出，丢弃后续无法投递的事件并归还 pending，
            // 避免 flush 永久等待。
            while rx.recv().await.is_some() {
                if let Some(shared) = shared.upgrade() {
                    shared.finish_pending();
                }
            }
            break;
        }
    }
}

/// 单个订阅者的消费循环，串行处理自己通道中的事件。
///
/// 这里持有 `Weak<Shared>` 而不是 `Arc`，避免
/// `Shared -> 注册表 -> Sender -> 订阅任务 -> Shared` 形成引用环。
pub(crate) async fn run_subscriber<E, C>(
    subscriber: SubscriberId,
    consumer: Arc<C>,
    mut rx: mpsc::Receiver<Arc<EventEnvelope>>,
    shared: Weak<Shared>,
) where
    E: Event,
    C: Consumer<E>,
{
    let expected = std::any::type_name::<E>();

    while let Some(envelope) = rx.recv().await {
        // 所有 Dispatcher 句柄都释放后，worker 会退出并释放 Shared，
        // 此时订阅任务也可以结束。
        let Some(shared) = shared.upgrade() else {
            break;
        };

        let event_name = envelope.event_name();
        // 信封本身保留下来，消费失败时放进死信。
        let payload: Arc<dyn Event> = Arc::clone(&envelope.payload);
        let any: Arc<dyn Any + Send + Sync> = payload;

        let Ok(event) = any.downcast::<E>() else {
            shared.dead_letter(DeadLetter {
                envelope,
                event_name,
                subscriber,
                error: Box::new(EventError::EventTypeMismatch {
                    expected,
                    actual: event_name,
                }),
            });
            shared.finish_pending();
            continue;
        };

        // 用独立 task 执行消费，把 panic 转成 JoinError，
        // 避免一个事件让整个订阅任务退出。
        let consumer = Arc::clone(&consumer);
        let task_envelope = Arc::clone(&envelope);
        let result =
            tokio::spawn(async move { consumer.consume(event, &task_envelope).await }).await;

        match result {
            Ok(Ok(())) => {
                shared.metrics.delivered.fetch_add(1, Ordering::Relaxed);
            }
            Ok(Err(error)) => {
                shared.dead_letter(DeadLetter {
                    envelope,
                    event_name,
                    subscriber,
                    error,
                });
            }
            Err(error) => {
                shared.dead_letter(DeadLetter {
                    envelope,
                    event_name,
                    subscriber,
                    error: Box::new(error),
                });
            }
        }

        shared.finish_pending();
    }
}

//! 基于 Tokio channel 的事件分发器。
//!
//! 处理链路：
//!
//! ```text
//! publish
//!   -> 有界事件队列
//!   -> worker 按 TypeId 路由
//!   -> 每个订阅者的无界投递队列
//!   -> 转发任务
//!   -> 每个订阅者的有界通道
//!   -> 订阅者任务串行消费
//! ```
//!
//! 同一订阅者的事件保持顺序；不同订阅者之间并发处理。
//! 主队列满时 `publish` 会等待；单个订阅者变慢只会堆积自己的投递队列，
//! 不会阻塞 worker 向其他订阅者分发。

use std::any::TypeId;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, RwLock};

use tokio::sync::{Notify, mpsc};

use crate::messaging::{Consumer, Event, EventEnvelope, EventError, Producer, PublishError};

use super::dead_letter::{DeadLetter, DeadLetterQueue};
use super::publisher::EventPublisher;
use super::stats::{DispatchStats, Metrics, RunReport};
use super::subscriber::{Subscriber, run_forwarder, run_subscriber};

/// 所有 `Dispatcher` clone 与后台任务共享的状态。
pub(crate) struct Shared {
    /// 按事件 `TypeId` 分组的订阅者列表。
    subscribers: RwLock<HashMap<TypeId, Vec<Subscriber>>>,
    /// 保存消费失败的事件。
    dead_letters: DeadLetterQueue,
    /// 运行统计。
    pub(crate) metrics: Metrics,
    /// `pending` 归零时唤醒 `flush` 的等待者。
    idle: Notify,
    /// 每个订阅者接收通道的创建容量。
    subscriber_capacity: usize,
}

impl Shared {
    fn new(subscriber_capacity: usize, dead_letter_capacity: usize) -> Self {
        Self {
            subscribers: RwLock::new(HashMap::new()),
            dead_letters: DeadLetterQueue::new(dead_letter_capacity),
            metrics: Metrics::default(),
            idle: Notify::new(),
            subscriber_capacity,
        }
    }

    /// 记录一个待完成单元：一个排队事件或一次投递。
    pub(crate) fn begin_pending(&self) {
        self.metrics.pending.fetch_add(1, Ordering::SeqCst);
    }

    /// 完成一个待完成单元；计数归零时唤醒 `flush`。
    pub(crate) fn finish_pending(&self) {
        if self.metrics.pending.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.idle.notify_one();
        }
    }

    /// 记录一条死信并更新统计。
    pub(crate) fn dead_letter(&self, letter: DeadLetter) {
        self.metrics.dead_lettered.fetch_add(1, Ordering::Relaxed);
        self.dead_letters.push(letter);
    }
}

/// 事件分发器。
///
/// 除发布外还提供订阅、统计、死信等管理能力；只需要回发事件的节点应通过
/// [`Self::publisher`] 获取窄句柄。所有 clone 共享同一个事件队列、订阅表、
/// 统计和死信队列。
#[derive(Clone)]
pub struct Dispatcher {
    /// 发布句柄，内部持有主事件队列发送端。
    publisher: EventPublisher,
    /// 订阅表、统计、死信等共享状态。
    shared: Arc<Shared>,
}

impl Default for Dispatcher {
    fn default() -> Self {
        Self::with_capacity(1024, 1024, 1024)
    }
}

impl Dispatcher {
    /// 使用显式容量创建分发器，并在当前 Tokio runtime 上启动后台 worker。
    pub fn new(
        main_queue_capacity: usize,
        subscriber_capacity: usize,
        dead_letter_capacity: usize,
    ) -> Self {
        Self::with_capacity(
            main_queue_capacity,
            subscriber_capacity,
            dead_letter_capacity,
        )
    }

    /// 自定义事件队列、订阅者通道和死信队列的容量。
    ///
    /// 三个容量都会被限制为至少 1。
    pub fn with_capacity(
        queue_capacity: usize,
        subscriber_capacity: usize,
        dead_letter_capacity: usize,
    ) -> Self {
        let (tx, rx) = mpsc::channel(queue_capacity.max(1));
        let shared = Arc::new(Shared::new(
            subscriber_capacity.max(1),
            dead_letter_capacity.max(1),
        ));
        tokio::spawn(run_worker(rx, Arc::clone(&shared)));
        let publisher = EventPublisher::new(tx, Arc::clone(&shared));
        Self { publisher, shared }
    }

    /// 注册一个消费者并启动其专属消费任务。
    ///
    /// 同一事件类型的多个消费者都会收到该事件，彼此独立处理。
    /// 同一消费者类型可以为多种事件实现 [`Consumer`] 并分别订阅：
    ///
    /// ```text
    /// dispatcher.subscribe::<Ping, _>(handler.clone());
    /// dispatcher.subscribe::<Pong, _>(handler);
    /// ```
    pub fn subscribe<E, C>(&self, consumer: C) -> &Self
    where
        E: Event,
        C: Consumer<E>,
    {
        let name = consumer.name();
        let (tx, rx) = mpsc::channel(self.shared.subscriber_capacity);
        let (delivery_tx, delivery_rx) = mpsc::unbounded_channel();
        let shared = Arc::downgrade(&self.shared);
        tokio::spawn(run_subscriber::<E, C>(
            Arc::new(consumer),
            rx,
            shared.clone(),
        ));
        tokio::spawn(run_forwarder(delivery_rx, tx, shared, name));

        let mut subscribers = self
            .shared
            .subscribers
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        subscribers
            .entry(TypeId::of::<E>())
            .or_default()
            .push(Subscriber {
                name,
                sender: delivery_tx,
            });
        drop(subscribers);
        self
    }

    /// 获取一个只包含发布能力的事件总线句柄。
    ///
    /// 句柄与分发器共享同一条主事件队列；消费者可以用它回发事件，
    /// 但无法订阅或访问统计、死信等管理接口。
    pub fn publisher(&self) -> EventPublisher {
        self.publisher.clone()
    }

    /// 发布一个事件信封。
    ///
    /// 只保证事件成功入队，不等待消费者处理完成；需要等待时调用 [`Self::flush`]。
    pub async fn publish(&self, envelope: EventEnvelope) -> Result<(), PublishError> {
        self.publisher.publish(envelope).await
    }

    /// 发布一个已经包在 `Arc` 中的事件信封。
    ///
    /// 队列满时会等待，形成向生产者的背压。
    pub async fn publish_shared(&self, envelope: Arc<EventEnvelope>) -> Result<(), PublishError> {
        self.publisher.publish_shared(envelope).await
    }

    /// 等待所有已入队事件及其派生投递完成。
    ///
    /// 不要在一个消费者内部调用，否则会等待自身而永远无法返回。
    pub async fn flush(&self) {
        loop {
            // 先创建 notified future 再检查计数，避免检查与等待之间丢失通知。
            let notified = self.shared.idle.notified();
            if self.shared.metrics.pending.load(Ordering::SeqCst) == 0 {
                return;
            }
            notified.await;
        }
    }

    /// 获取当前统计快照。
    pub fn stats(&self) -> DispatchStats {
        self.shared.metrics.snapshot()
    }

    /// 获取死信队列，可用于查看、取走或重放失败事件。
    pub fn dead_letters(&self) -> &DeadLetterQueue {
        &self.shared.dead_letters
    }

    /// 在独立任务中拉取生产者事件并发布，生产结束后等待队列排空。
    ///
    /// 返回的 `JoinHandle` 需要 `await` 两次：外层表示任务是否 panic，
    /// 内层是生产者结果。调用方可以继续做别的事，最后再等待 handle。
    ///
    /// 返回的统计是本次调用期间的增量，不包含调用前已经处理的事件。
    ///
    /// 生产者如果是阻塞实现（例如同步读取 stdin），应在 `next` 内部使用
    /// `tokio::task::spawn_blocking`，否则会占住 runtime 工作线程。
    pub fn run<P>(&self, producer: P) -> tokio::task::JoinHandle<Result<RunReport, EventError>>
    where
        P: Producer + 'static,
    {
        let dispatcher = self.clone();
        let before = self.stats();
        tokio::spawn(async move { dispatcher.drive_producer(producer, before).await })
    }

    async fn drive_producer<P: Producer>(
        &self,
        mut producer: P,
        before: DispatchStats,
    ) -> Result<RunReport, EventError> {
        // 用调用 run 时的快照做差值，避免后台任务启动前的其他事件混入统计。
        let mut events = 0;

        loop {
            let next = match producer.next().await {
                Ok(next) => next,
                Err(source) => {
                    return Err(EventError::Producer {
                        producer: producer.name(),
                        source,
                    });
                }
            };

            let Some(event) = next else {
                break;
            };

            self.publish_shared(event)
                .await
                .map_err(|_| EventError::BusClosed)?;
            events += 1;
        }

        self.flush().await;
        let after = self.stats();

        Ok(RunReport {
            events,
            delivered: after.delivered.saturating_sub(before.delivered),
            dead_lettered: after.dead_lettered.saturating_sub(before.dead_lettered),
        })
    }
}

/// 后台路由任务：从事件队列取出信封，按负载的 `TypeId` 投递给所有匹配的订阅者。
async fn run_worker(mut rx: mpsc::Receiver<Arc<EventEnvelope>>, shared: Arc<Shared>) {
    while let Some(event) = rx.recv().await {
        let event_name = event.event_name();
        let event_type = event.event_type_id();

        // 先复制订阅者快照，读锁在后续 await 之前释放。
        let subscribers = {
            let subscribers = shared
                .subscribers
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            subscribers.get(&event_type).cloned().unwrap_or_default()
        };

        if subscribers.is_empty() {
            // 没有订阅者的事件直接丢弃，但仍要结束该事件的 pending。
            shared.finish_pending();
            continue;
        }

        // 逐个投递；这里只做无界队列的同步入队，慢订阅者不会阻塞
        // worker 继续处理后续事件或其他订阅者。
        for subscriber in subscribers {
            // 每次成功入队都算一个待完成单元，由订阅者处理完后归还。
            shared.begin_pending();
            if subscriber.sender.send(Arc::clone(&event)).is_err() {
                shared.dead_letter(DeadLetter {
                    envelope: Arc::clone(&event),
                    event_name,
                    consumer: subscriber.name,
                    error: Box::new(EventError::SubscriberClosed {
                        consumer: subscriber.name,
                    }),
                });
                {
                    let mut subscribers = shared
                        .subscribers
                        .write()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    if let Some(subscribers) = subscribers.get_mut(&event_type) {
                        subscribers
                            .retain(|candidate| !candidate.sender.same_channel(&subscriber.sender));
                    }
                }
                shared.finish_pending();
            }
        }

        // 事件已完成路由，结束发布时占用的 pending。
        shared.finish_pending();
    }
}

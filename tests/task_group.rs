use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use theta::runtime::TaskGroup;

#[tokio::test]
async fn join_waits_for_all_tasks() {
    let tasks = TaskGroup::new();
    let counter = Arc::new(AtomicUsize::new(0));

    for _ in 0..2 {
        let counter = Arc::clone(&counter);
        tasks.spawn("counter", async move {
            tokio::task::yield_now().await;
            counter.fetch_add(1, Ordering::SeqCst);
        });
    }

    assert_eq!(tasks.len(), 2);
    let report = tasks.join().await;

    assert_eq!(counter.load(Ordering::SeqCst), 2);
    assert_eq!(report.joined, 2);
    assert_eq!(report.cancelled, 0);
    assert!(report.panics.is_empty());
    assert!(tasks.is_empty());
}

#[tokio::test]
async fn join_collects_panics_with_task_names() {
    let tasks = TaskGroup::new();
    tasks.spawn("ok", async {});
    tasks.spawn("boom", async { panic!("boom") });

    let report = tasks.join().await;

    assert_eq!(report.joined, 2);
    assert_eq!(report.panics.len(), 1);
    assert_eq!(report.panics[0].name, "boom");
    assert!(report.panics[0].message.contains("boom"));
}

#[tokio::test]
async fn cancel_and_join_stops_pending_tasks() {
    let tasks = TaskGroup::new();
    tasks.spawn("pending", async {
        std::future::pending::<()>().await;
    });

    let report = tokio::time::timeout(Duration::from_secs(2), tasks.cancel_and_join())
        .await
        .expect("cancel_and_join timed out");

    assert_eq!(report.joined, 1);
    assert_eq!(report.cancelled, 1);
    assert!(report.panics.is_empty());
    assert!(tasks.is_empty());
}

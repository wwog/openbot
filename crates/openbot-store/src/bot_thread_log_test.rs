use openbot_core::{BotThreadEventKind, BotThreadMessageRole};

use super::*;
use crate::bot_thread::{BotThreadStore, InMemoryBotThreadStore};
use crate::sqlite::SqliteStore;
use openbot_core::{BotScope, BotThread, ConversationId};

fn thread(id: &str) -> ConversationId {
    ConversationId::from_string(id)
}

fn user_bot_thread(id: &str) -> BotThread {
    BotThread::user_bot(
        thread(id),
        openbot_core::BotId::from_string("bot_a"),
        BotScope::default_scope(),
        1,
    )
}

fn message(text: &str) -> BotThreadEventKind {
    BotThreadEventKind::MessageAppended {
        role: BotThreadMessageRole::User,
        text: text.to_owned(),
    }
}

#[tokio::test]
async fn memory_log_appends_monotonic_seq_and_replays() {
    let log = MemoryBotThreadLog::new();
    let id = thread("conv_a");
    let first = log
        .append(&id, 1, None, None, message("one"))
        .await
        .expect("first");
    let second = log
        .append(&id, 2, None, None, message("two"))
        .await
        .expect("second");
    assert_eq!((first.seq, second.seq), (1, 2));
    let after = log.after(&id, 1, 10).await.expect("after");
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].seq, 2);
    let recent = log.recent(&id, 1).await.expect("recent");
    assert_eq!(recent[0].seq, 2);
}

#[tokio::test]
async fn file_log_resumes_seq_from_the_index_after_reopen() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = SqliteStore::open(dir.path().join("openbot.db")).expect("open");
    let id = user_bot_thread("conv_a");
    store.ensure(&id).await.expect("thread");
    let shared: crate::bot_thread::SharedBotThreadStore = Arc::new(store.clone());
    let log = FileBotThreadLog::new(dir.path().join("bot_threads"), shared);
    let first = log
        .append(&id.id, 1, None, None, message("one"))
        .await
        .expect("first");
    assert_eq!(first.seq, 1);
    drop(log);

    let shared: crate::bot_thread::SharedBotThreadStore = Arc::new(store);
    let reopened = FileBotThreadLog::new(dir.path().join("bot_threads"), shared);
    let second = reopened
        .append(&id.id, 2, None, None, message("two"))
        .await
        .expect("second");
    assert_eq!(second.seq, 2);
    let events = reopened.recent(&id.id, 10).await.expect("recent");
    assert_eq!(
        events.iter().map(|event| event.seq).collect::<Vec<_>>(),
        vec![1, 2]
    );
}

#[tokio::test]
async fn file_log_drops_a_partial_tail_before_appending() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = SqliteStore::open(dir.path().join("openbot.db")).expect("open");
    let id = user_bot_thread("conv_a");
    store.ensure(&id).await.expect("thread");
    let shared: crate::bot_thread::SharedBotThreadStore = Arc::new(store);
    let log = FileBotThreadLog::new(dir.path().join("bot_threads"), shared);
    log.append(&id.id, 1, None, None, message("one"))
        .await
        .expect("first");
    let path = dir
        .path()
        .join("bot_threads")
        .join("conv_a")
        .join("events.jsonl");
    let mut raw = tokio::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .await
        .expect("open");
    raw.write_all(b"{\"broken\"").await.expect("partial");
    raw.sync_data().await.expect("sync");

    log.append(&id.id, 2, None, None, message("two"))
        .await
        .expect("second");
    let events = log.recent(&id.id, 10).await.expect("recent");
    assert_eq!(
        events.iter().map(|event| event.seq).collect::<Vec<_>>(),
        vec![1, 2]
    );
    let contents = tokio::fs::read_to_string(&path).await.expect("read");
    assert_eq!(contents.lines().count(), 2, "{contents}");
}

#[tokio::test]
async fn append_for_an_unknown_thread_is_rejected() {
    let store = InMemoryBotThreadStore::new();
    let shared: crate::bot_thread::SharedBotThreadStore = Arc::new(store);
    let log = MemoryBotThreadLog::new();
    // Memory log 自己的 seq 与目录解耦；这里只验证 File 实现会查目录。
    let unknown = thread("conv_missing");
    assert!(
        log.append(&unknown, 1, None, None, message("x"))
            .await
            .is_ok()
    );
    let dir = tempfile::tempdir().expect("tempdir");
    let file_log = FileBotThreadLog::new(dir.path(), shared);
    assert!(
        file_log
            .append(&unknown, 1, None, None, message("x"))
            .await
            .is_err()
    );
}

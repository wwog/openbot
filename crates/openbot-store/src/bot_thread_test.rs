use openbot_core::{
    BotId, BotScope, BotThread, BotThreadParticipant, BotThreadStatus, ConversationId,
};

use super::*;

fn bot(id: &str) -> BotId {
    BotId::from_string(id)
}

fn user_thread(id: &str, bot_id: &str) -> BotThread {
    BotThread::user_bot(
        ConversationId::from_string(id),
        bot(bot_id),
        BotScope::default_scope(),
        1,
    )
}

#[tokio::test]
async fn ensure_is_idempotent_for_same_participants() {
    let store = InMemoryBotThreadStore::new();
    let thread = user_thread("conv_thread", "bot_a");
    let created = store.ensure(&thread).await.expect("create");
    assert!(created.created);
    assert_eq!(created.thread.created_at_ms, 1);
    let again = store.ensure(&thread).await.expect("reuse");
    assert!(!again.created);
    assert_eq!(again.thread, created.thread);
}

#[tokio::test]
async fn ensure_rejects_participant_mismatch() {
    let store = InMemoryBotThreadStore::new();
    store
        .ensure(&user_thread("conv_thread", "bot_a"))
        .await
        .expect("create");
    let error = store
        .ensure(&user_thread("conv_thread", "bot_b"))
        .await
        .expect_err("different owner must not reuse the id");
    assert!(matches!(error, BotThreadError::ParticipantMismatch(_)));
}

#[tokio::test]
async fn closed_thread_rejects_new_messages() {
    let store = InMemoryBotThreadStore::new();
    let thread = user_thread("conv_thread", "bot_a");
    store.ensure(&thread).await.expect("create");
    assert!(store.close(&thread.id, 2).await.expect("close"));
    assert!(!store.close(&thread.id, 3).await.expect("already closed"));
    let error = store
        .ensure(&thread)
        .await
        .expect_err("closed thread must reject ensure");
    assert!(matches!(error, BotThreadError::Closed(_)));
    let stored = store.get(&thread.id).await.expect("get").expect("thread");
    assert_eq!(stored.status, BotThreadStatus::Closed);
    assert_eq!(stored.updated_at_ms, 2);
}

#[tokio::test]
async fn list_for_bot_only_returns_participating_threads() {
    let store = InMemoryBotThreadStore::new();
    store
        .ensure(&user_thread("conv_a", "bot_a"))
        .await
        .expect("thread a");
    store
        .ensure(&user_thread("conv_b", "bot_b"))
        .await
        .expect("thread b");
    let dm = BotThread::bot_dm(
        ConversationId::from_string("conv_dm"),
        bot("bot_b"),
        bot("bot_a"),
        BotScope::default_scope(),
        2,
    );
    store.ensure(&dm).await.expect("dm");
    let threads = store.list_for_bot(&bot("bot_a"), 10).await.expect("list");
    let ids = threads
        .iter()
        .map(|thread| thread.id.as_str().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(ids, vec!["conv_dm".to_owned(), "conv_a".to_owned()]);
}

#[tokio::test]
async fn dm_participants_are_normalized_regardless_of_order() {
    let dm = BotThread::bot_dm(
        ConversationId::from_string("conv_dm"),
        bot("bot_z"),
        bot("bot_a"),
        BotScope::default_scope(),
        1,
    );
    assert_eq!(
        dm.participants,
        vec![
            BotThreadParticipant::bot(bot("bot_a")),
            BotThreadParticipant::bot(bot("bot_z")),
        ]
    );
}

#[tokio::test]
async fn next_seq_is_monotonic_and_persists() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("openbot.db");
    let thread = user_thread("conv_seq", "bot_a");
    {
        let store = SqliteStore::open(&path).expect("open");
        store.ensure(&thread).await.expect("create");
        assert_eq!(store.next_seq(&thread.id, 2).await.expect("seq"), 1);
        assert_eq!(store.next_seq(&thread.id, 3).await.expect("seq"), 2);
    }
    let reopened = SqliteStore::open(&path).expect("reopen");
    assert_eq!(
        reopened.next_seq(&thread.id, 4).await.expect("seq"),
        3,
        "seq must resume from the persisted index"
    );
}

#[tokio::test]
async fn next_seq_rejects_closed_and_missing_threads() {
    let store = InMemoryBotThreadStore::new();
    let thread = user_thread("conv_seq", "bot_a");
    store.ensure(&thread).await.expect("create");
    store.close(&thread.id, 2).await.expect("close");
    assert!(matches!(
        store.next_seq(&thread.id, 3).await,
        Err(BotThreadError::Closed(_))
    ));
    assert!(matches!(
        store
            .next_seq(&ConversationId::from_string("conv_missing"), 3)
            .await,
        Err(BotThreadError::Invalid(_))
    ));
}

#[tokio::test]
async fn sqlite_roundtrips_threads_across_reopen() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("openbot.db");
    let thread = user_thread("conv_thread", "bot_a");
    {
        let store = SqliteStore::open(&path).expect("open");
        store.ensure(&thread).await.expect("create");
    }
    let reopened = SqliteStore::open(&path).expect("reopen");
    let stored = reopened
        .get(&thread.id)
        .await
        .expect("get")
        .expect("thread persists");
    assert_eq!(stored, thread);
    let error = reopened
        .ensure(&user_thread("conv_thread", "bot_b"))
        .await
        .expect_err("mismatch");
    assert!(matches!(error, BotThreadError::ParticipantMismatch(_)));
}

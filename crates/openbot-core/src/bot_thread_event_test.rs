use serde_json::json;

use super::*;
use crate::bot::BotThreadParticipant;
use crate::ids::BotId;

fn thread() -> ConversationId {
    ConversationId::from_string("conv_a")
}

fn turn() -> BotTurnId {
    BotTurnId::from_string("bturn_a")
}

#[test]
fn message_event_has_stable_wire_shape() {
    let event = BotThreadEvent::new(
        thread(),
        7,
        1_000,
        Some(turn()),
        None,
        BotThreadEventKind::MessageAppended {
            role: BotThreadMessageRole::User,
            text: "hi".to_owned(),
        },
    );
    assert_eq!(
        serde_json::to_value(&event).expect("json"),
        json!({
            "v": 1,
            "thread_id": "conv_a",
            "seq": 7,
            "ts": 1000,
            "turn_id": "bturn_a",
            "kind": "message_appended",
            "role": "user",
            "text": "hi"
        })
    );
}

#[test]
fn thread_started_carries_participants_and_scope() {
    let event = BotThreadEvent::new(
        thread(),
        1,
        2,
        None,
        None,
        BotThreadEventKind::ThreadStarted {
            participants: vec![
                BotThreadParticipant::User,
                BotThreadParticipant::bot(BotId::from_string("bot_a")),
            ],
            scope: BotScope::default_scope(),
        },
    );
    let value = serde_json::to_value(&event).expect("json");
    assert_eq!(value["kind"], "thread_started");
    assert_eq!(value["scope"], "default");
    assert_eq!(value["participants"][0]["kind"], "user");
    assert_eq!(value["participants"][1]["bot_id"], "bot_a");
}

#[test]
fn event_roundtrips_through_json() {
    let event = BotThreadEvent::new(
        thread(),
        3,
        4,
        Some(turn()),
        Some(BotTurnId::from_string("bturn_parent")),
        BotThreadEventKind::TurnStopped {
            reason: "user".to_owned(),
        },
    );
    let encoded = serde_json::to_string(&event).expect("encode");
    let decoded: BotThreadEvent = serde_json::from_str(&encoded).expect("decode");
    assert_eq!(decoded, event);
}

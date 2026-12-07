//! M0 微基准基线：turn 状态机与事件序列化。
//! 用法：`cargo run --release -p openbot-core --example bench`
//! 只打印单机数字；跨机器比较请固定 release/LTO 与负载。

use std::time::{Duration, Instant};

use openbot_core::{
    ClientMsgId, EventEnvelope, EventPayload, SessionId, TraceId, Turn, TurnBudget, TurnEvent,
    TurnId, TurnKind, TurnOutcome, TurnUsage,
};
use openbot_model::{ContentPart, StopReason};

const ITERATIONS: u32 = 200_000;

fn main() {
    let transition = measure(ITERATIONS, || {
        let mut turn = Turn::new(
            TurnId::from_string("turn_bench"),
            SessionId::from_string("sess_bench"),
            None,
            TraceId::from_string("trace_bench"),
            TurnKind::AgentRun,
            1,
            TurnBudget::default(),
            0,
        );
        turn.apply(TurnEvent::Start).expect("start");
        turn.apply(TurnEvent::ContextReady).expect("context");
        turn.apply(TurnEvent::Step {
            has_tool_calls: false,
        })
        .expect("step");
        turn.apply(TurnEvent::Finish {
            outcome: TurnOutcome::Completed {
                stop: StopReason::EndTurn,
                usage: TurnUsage::default(),
            },
        })
        .expect("finish");
    });

    let envelope = EventEnvelope::new(
        SessionId::from_string("sess_bench"),
        1,
        TraceId::from_string("trace_bench"),
        1,
        Some(TurnId::from_string("turn_bench")),
        EventPayload::UserInput {
            client_msg_id: ClientMsgId::from_string("cmsg_bench"),
            parts: vec![ContentPart::Text("hello benchmark".to_owned())],
        },
    );
    let serialize = measure(ITERATIONS, || {
        let json = serde_json::to_string(&envelope).expect("serialize");
        let _: EventEnvelope = serde_json::from_str(&json).expect("deserialize");
    });

    println!("iterations: {ITERATIONS}");
    println!(
        "turn full transition: {:.1} ns/op",
        transition.as_nanos() as f64 / f64::from(ITERATIONS)
    );
    println!(
        "event serde roundtrip: {:.1} ns/op",
        serialize.as_nanos() as f64 / f64::from(ITERATIONS)
    );
}

fn measure(iterations: u32, mut operation: impl FnMut()) -> Duration {
    let started = Instant::now();
    for _ in 0..iterations {
        operation();
    }
    started.elapsed()
}

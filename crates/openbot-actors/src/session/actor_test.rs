//! SessionActor 行为测试：文本/工具/审批/取消/队列/恢复/幂等。
//! 装配与事件收集 helper 在 test_support.rs。

use std::sync::Arc;
use std::time::Duration;

use openbot_core::{
    AgentId, ApprovalPolicy, ClientMsgId, EventKind, EventPayload, SessionStatus, TurnId,
};
use openbot_store::{MemorySessionLog, SessionLog};
use openbot_testkit::fake_model::{FakeExchange, response_with_text, response_with_tool_calls};

use crate::session::{
    CancelRequest, EnqueueRejected, EnqueueTurn, RecoveredSession, ResolveRequest, SessionConfig,
    SessionState, SetSessionModel, WorkerConfig, recover,
};

use crate::session::test_support::*;

#[tokio::test]
async fn session_model_switch_applies_to_next_turn_and_writes_event() {
    let harness = harness(
        vec![FakeExchange::completed(response_with_text("hello"))],
        ApprovalPolicy::Never,
        fast_config(),
    )
    .await;
    let mut rx = harness.bus.subscribe();
    let reply = harness
        .actor
        .ask(SetSessionModel {
            model: openbot_core::ModelRef::new("fake", "fake-model"),
        })
        .await
        .expect("reply");
    assert_eq!(
        reply.result.expect("valid model"),
        openbot_core::ModelRef::new("fake", "fake-model")
    );

    send(&harness, "hello").await;
    let events = collect_until(&mut rx, &harness.session_id, is_terminal).await;
    let started = events
        .iter()
        .find(|event| event.kind == EventKind::TurnStarted)
        .expect("turn started");
    let EventPayload::TurnStarted {
        provider, model, ..
    } = &started.payload
    else {
        panic!("expected turn started");
    };
    assert_eq!(provider.as_deref(), Some("fake"));
    assert_eq!(model, "fake-model");
    assert!(
        events
            .iter()
            .any(|event| event.kind == EventKind::SessionModelChanged),
        "switch must be durable"
    );
    assert_eq!(
        snapshot(&harness).await.model,
        Some(openbot_core::ModelRef::new("fake", "fake-model"))
    );
}

#[tokio::test]
async fn stale_recovered_model_falls_back_to_agent_default() {
    let mut state = SessionState::new(Vec::new(), 0, SessionStatus::Idle);
    state.model = Some(openbot_core::ModelRef::new("gone", "gone"));
    let harness = harness_with(
        openbot_core::SessionId::generate(),
        Arc::new(MemorySessionLog::new()),
        vec![FakeExchange::completed(response_with_text("hello"))],
        ApprovalPolicy::Never,
        fast_config(),
        Some(RecoveredSession {
            state,
            interrupted: Vec::new(),
        }),
    )
    .await;
    let mut rx = harness.bus.subscribe();
    send(&harness, "hello").await;
    let events = collect_until(&mut rx, &harness.session_id, is_terminal).await;
    let started = events
        .iter()
        .find(|event| event.kind == EventKind::TurnStarted)
        .expect("turn started");
    let EventPayload::TurnStarted {
        provider, model, ..
    } = &started.payload
    else {
        panic!("expected turn started");
    };
    assert_eq!(provider.as_deref(), Some("fake"));
    assert_eq!(model, "fake-model");
    assert!(
        events
            .iter()
            .any(|event| event.kind == EventKind::SessionModelChanged),
        "fallback must be durable"
    );
}

#[tokio::test]
async fn enqueue_rejects_unknown_per_turn_model() {
    let harness = harness(Vec::new(), ApprovalPolicy::Never, fast_config()).await;
    let mut turn = EnqueueTurn::text("hello", ClientMsgId::generate());
    turn.model = Some(openbot_core::ModelRef::new("gone", "gone"));
    let reply = harness.actor.ask(turn).await.expect("reply");
    assert!(matches!(
        reply.result,
        Err(EnqueueRejected::ModelUnavailable(model)) if model == "gone/gone"
    ));
}

#[tokio::test]
async fn text_turn_completes_and_persists_contiguous_events() {
    let harness = harness(
        vec![FakeExchange::completed(response_with_text("hello back"))],
        ApprovalPolicy::Never,
        fast_config(),
    )
    .await;
    let mut rx = harness.bus.subscribe();
    let accepted = send(&harness, "hello").await;
    let events = collect_until(&mut rx, &harness.session_id, is_terminal).await;
    let terminal = events.last().expect("terminal");
    assert_eq!(terminal.turn_id.as_ref(), Some(&accepted.turn_id));
    let EventPayload::TurnCompleted { final_text, .. } = &terminal.payload else {
        panic!("expected completed, got {:?}", terminal.payload);
    };
    assert_eq!(final_text, "hello back");
    assert!(
        events
            .iter()
            .any(|event| event.kind == EventKind::AssistantStep)
    );

    let logged = harness
        .log
        .read_all(&harness.session_id)
        .await
        .expect("read");
    let seqs = logged.iter().map(|event| event.seq).collect::<Vec<_>>();
    assert_eq!(
        seqs,
        (1..=u64::try_from(logged.len()).unwrap()).collect::<Vec<_>>()
    );
    assert_eq!(
        logged
            .iter()
            .filter(|event| event.payload.is_terminal())
            .count(),
        1
    );
    let snapshot = snapshot(&harness).await;
    assert_eq!(snapshot.status, SessionStatus::Idle);
    assert_eq!(snapshot.last_seq, u64::try_from(logged.len()).unwrap());

    let requests = harness.model.requests();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].items.iter().any(
        |item| matches!(item, openbot_model::ModelItem::System { text } if text == "be precise")
    ));
    assert!(requests[0].items.iter().any(
        |item| matches!(item, openbot_model::ModelItem::User { parts }
            if parts == &vec![openbot_model::ContentPart::Text("hello".to_owned())])
    ));
}

#[tokio::test]
async fn tool_turn_executes_and_feeds_result_back() {
    let call = openbot_model::ModelToolCall {
        id: "call_1".to_owned(),
        name: "shell".to_owned(),
        arguments: r#"{"command":"printf tool-output"}"#.to_owned(),
    };
    let harness = harness(
        vec![
            FakeExchange::completed(response_with_tool_calls(vec![call])),
            FakeExchange::completed(response_with_text("done")),
        ],
        ApprovalPolicy::Never,
        fast_config(),
    )
    .await;
    let mut rx = harness.bus.subscribe();
    send(&harness, "run it").await;
    let events = collect_until(&mut rx, &harness.session_id, is_terminal).await;
    assert!(events.iter().any(|event| matches!(
        &event.payload,
        EventPayload::ToolResult {
            is_error: false,
            ..
        }
    )));
    let EventPayload::TurnCompleted { final_text, .. } = &events.last().expect("terminal").payload
    else {
        panic!("expected completed");
    };
    assert_eq!(final_text, "done");

    let requests = harness.model.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[1].items.iter().any(|item| matches!(
        item,
        openbot_model::ModelItem::ToolResult { parts, is_error: false, .. }
            if parts.iter().any(|part| matches!(part, openbot_model::ContentPart::Text(text) if text.contains("tool-output")))
    )));
}

#[tokio::test]
async fn approval_can_be_granted_and_allows_tool_execution() {
    let call = openbot_model::ModelToolCall {
        id: "call_1".to_owned(),
        name: "shell".to_owned(),
        arguments: r#"{"command":"printf approved"}"#.to_owned(),
    };
    let harness = harness(
        vec![
            FakeExchange::completed(response_with_tool_calls(vec![call])),
            FakeExchange::completed(response_with_text("finished")),
        ],
        ApprovalPolicy::Always,
        fast_config(),
    )
    .await;
    let mut rx = harness.bus.subscribe();
    send(&harness, "approve please").await;
    let events = collect_until(&mut rx, &harness.session_id, |event| {
        matches!(event.payload, EventPayload::ApprovalRequested { .. })
    })
    .await;
    let EventPayload::ApprovalRequested { approval_id, .. } =
        &events.last().expect("approval").payload
    else {
        panic!("expected approval");
    };
    let ack = harness
        .actor
        .ask(ResolveRequest {
            approval_id: approval_id.clone(),
            decision: openbot_core::ApprovalDecision::Approve,
            reason: None,
        })
        .await
        .expect("resolve")
        .result
        .expect("resolve result");
    assert!(ack.resolved);
    let rest = collect_until(&mut rx, &harness.session_id, is_terminal).await;
    assert!(rest.iter().any(|event| matches!(
        &event.payload,
        EventPayload::ToolResult {
            is_error: false,
            ..
        }
    )));
}

#[tokio::test]
async fn approval_denial_is_model_visible_and_skips_execution() {
    let target = "denied.txt";
    let call = openbot_model::ModelToolCall {
        id: "call_1".to_owned(),
        name: "shell".to_owned(),
        arguments: format!(r#"{{"command":"printf nope > {target}"}}"#),
    };
    let harness = harness(
        vec![
            FakeExchange::completed(response_with_tool_calls(vec![call])),
            FakeExchange::completed(response_with_text("ok")),
        ],
        ApprovalPolicy::Always,
        fast_config(),
    )
    .await;
    let mut rx = harness.bus.subscribe();
    send(&harness, "deny please").await;
    let events = collect_until(&mut rx, &harness.session_id, |event| {
        matches!(event.payload, EventPayload::ApprovalRequested { .. })
    })
    .await;
    let EventPayload::ApprovalRequested { approval_id, .. } =
        &events.last().expect("approval").payload
    else {
        panic!("expected approval");
    };
    harness
        .actor
        .ask(ResolveRequest {
            approval_id: approval_id.clone(),
            decision: openbot_core::ApprovalDecision::Deny,
            reason: Some("test".to_owned()),
        })
        .await
        .expect("resolve")
        .result
        .expect("resolve result");
    let rest = collect_until(&mut rx, &harness.session_id, is_terminal).await;
    assert!(rest.iter().any(|event| matches!(
        &event.payload,
        EventPayload::ToolResult { is_error: true, .. }
    )));
    assert!(!harness._dir.path().join(target).exists());
}

#[tokio::test]
async fn cancel_while_sampling_writes_exactly_one_terminal() {
    let harness = harness(
        vec![FakeExchange::Hang],
        ApprovalPolicy::Never,
        fast_config(),
    )
    .await;
    let mut rx = harness.bus.subscribe();
    let accepted = send(&harness, "wait forever").await;
    collect_until(&mut rx, &harness.session_id, |event| {
        event.kind == EventKind::TurnStarted
    })
    .await;
    let ack = harness
        .actor
        .ask(CancelRequest::default())
        .await
        .expect("cancel send");
    assert_eq!(ack.cancelled_turn, Some(accepted.turn_id.clone()));
    let events = collect_until(&mut rx, &harness.session_id, is_terminal).await;
    assert!(matches!(
        events.last().expect("terminal").payload,
        EventPayload::TurnCancelled { .. }
    ));
    let logged = harness
        .log
        .read_all(&harness.session_id)
        .await
        .expect("log");
    assert_eq!(
        logged
            .iter()
            .filter(|event| event.payload.is_terminal())
            .count(),
        1
    );
    assert!(
        !logged
            .iter()
            .any(|event| matches!(event.payload, EventPayload::TurnCompleted { .. }))
    );
}

#[tokio::test]
async fn two_queued_turns_complete_in_order() {
    let harness = harness(
        vec![
            FakeExchange::completed(response_with_text("first")),
            FakeExchange::completed(response_with_text("second")),
        ],
        ApprovalPolicy::Never,
        fast_config(),
    )
    .await;
    let mut rx = harness.bus.subscribe();
    let first = send(&harness, "one").await;
    let second = send(&harness, "two").await;
    assert!(first.queue_position >= 1);
    assert!(second.queue_position >= 1);
    let first_events = collect_until(&mut rx, &harness.session_id, is_terminal).await;
    let second_events = collect_until(&mut rx, &harness.session_id, is_terminal).await;
    assert_eq!(
        first_events.last().expect("first").turn_id.as_ref(),
        Some(&first.turn_id)
    );
    assert_eq!(
        second_events.last().expect("second").turn_id.as_ref(),
        Some(&second.turn_id)
    );
}

#[tokio::test]
async fn recovery_marks_active_turn_interrupted_and_keeps_history() {
    let log = Arc::new(MemorySessionLog::new());
    let session_id = openbot_core::SessionId::from_string("sess_recovered");
    let trace = openbot_core::TraceId::generate();
    let turn = TurnId::from_string("turn_old");
    let events = vec![
        openbot_core::EventEnvelope::new(
            session_id.clone(),
            1,
            trace.clone(),
            1,
            None,
            EventPayload::SessionCreated {
                agent_id: AgentId::from_string("coder"),
                agent_version: 1,
                cwd: std::path::PathBuf::from("/tmp"),
            },
        ),
        openbot_core::EventEnvelope::new(
            session_id.clone(),
            2,
            trace.clone(),
            2,
            Some(turn.clone()),
            EventPayload::UserInput {
                client_msg_id: ClientMsgId::generate(),
                parts: vec![openbot_model::ContentPart::Text("old input".to_owned())],
            },
        ),
        openbot_core::EventEnvelope::new(
            session_id.clone(),
            3,
            trace.clone(),
            3,
            Some(turn.clone()),
            EventPayload::TurnQueued {
                kind: openbot_core::TurnKind::AgentRun,
            },
        ),
        openbot_core::EventEnvelope::new(
            session_id.clone(),
            4,
            trace,
            4,
            Some(turn.clone()),
            EventPayload::TurnStarted {
                epoch: 1,
                agent_version: 1,
                model: "fake-model".to_owned(),
                provider: Some("fake".to_owned()),
            },
        ),
    ];
    log.append(&session_id, &events).await.expect("seed log");
    let recovery = recover(&*log, &session_id).await.expect("recover");
    let harness = harness_with(
        session_id.clone(),
        log.clone(),
        vec![FakeExchange::completed(response_with_text("new answer"))],
        ApprovalPolicy::Never,
        fast_config(),
        Some(recovery),
    )
    .await;

    // 恢复补事件由 actor 启动时异步写入；轮询日志直到出现 TurnInterrupted。
    let mut interrupted_written = false;
    for _ in 0..200 {
        let logged = log.read_all(&session_id).await.expect("read");
        if logged
            .iter()
            .any(|event| matches!(event.payload, EventPayload::TurnInterrupted { .. }))
        {
            interrupted_written = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(interrupted_written, "TurnInterrupted must be persisted");

    let mut rx = harness.bus.subscribe();
    send(&harness, "after restart").await;
    let events = collect_until(&mut rx, &session_id, is_terminal).await;
    assert!(matches!(
        events.last().expect("terminal").payload,
        EventPayload::TurnCompleted { .. }
    ));
    let requests = harness.model.requests();
    assert!(requests[0].items.iter().any(|item| matches!(
        item,
        openbot_model::ModelItem::User { parts }
            if parts == &vec![openbot_model::ContentPart::Text("old input".to_owned())]
    )));
    assert_eq!(snapshot(&harness).await.status, SessionStatus::Idle);
}

#[tokio::test]
async fn cancel_queued_turn_removes_it_without_starting() {
    let harness = harness(
        vec![FakeExchange::Hang],
        ApprovalPolicy::Never,
        fast_config(),
    )
    .await;
    let mut rx = harness.bus.subscribe();
    let first = send(&harness, "first").await;
    collect_until(&mut rx, &harness.session_id, |event| {
        event.kind == EventKind::TurnStarted
    })
    .await;
    let second = send(&harness, "second").await;
    let ack = harness
        .actor
        .ask(CancelRequest {
            turn_id: Some(second.turn_id.clone()),
            reason: Some(openbot_core::CancelReason::User),
        })
        .await
        .expect("cancel send");
    assert_eq!(ack.cancelled_turn, Some(second.turn_id.clone()));
    let events = collect_until(&mut rx, &harness.session_id, |event| {
        event.turn_id.as_ref() == Some(&second.turn_id) && event.payload.is_terminal()
    })
    .await;
    assert!(matches!(
        events.last().expect("cancelled").payload,
        EventPayload::TurnCancelled { .. }
    ));
    // 第一个 turn 仍然是 active；清理它，避免测试结束时留下 worker。
    harness
        .actor
        .ask(CancelRequest {
            turn_id: Some(first.turn_id),
            reason: Some(openbot_core::CancelReason::User),
        })
        .await
        .expect("cancel first");
}

#[tokio::test]
async fn approval_timeout_denies_and_lets_the_model_continue() {
    let call = openbot_model::ModelToolCall {
        id: "call_1".to_owned(),
        name: "shell".to_owned(),
        arguments: r#"{"command":"printf timeout"}"#.to_owned(),
    };
    let harness = harness(
        vec![
            FakeExchange::completed(response_with_tool_calls(vec![call])),
            FakeExchange::completed(response_with_text("after timeout")),
        ],
        ApprovalPolicy::Always,
        SessionConfig {
            approval_timeout_ms: 50,
            worker: WorkerConfig {
                max_retries: 0,
                retry_base_ms: 1,
            },
            ..SessionConfig::default()
        },
    )
    .await;
    let mut rx = harness.bus.subscribe();
    send(&harness, "wait for timeout").await;
    collect_until(&mut rx, &harness.session_id, |event| {
        matches!(event.payload, EventPayload::ApprovalRequested { .. })
    })
    .await;
    let rest = collect_until(&mut rx, &harness.session_id, is_terminal).await;
    assert!(rest.iter().any(|event| matches!(
        &event.payload,
        EventPayload::ApprovalResolved {
            decision: openbot_core::ApprovalDecision::Deny,
            ..
        }
    )));
    assert!(rest.iter().any(|event| matches!(
        &event.payload,
        EventPayload::ToolResult { is_error: true, .. }
    )));
    assert!(matches!(
        rest.last().expect("terminal").payload,
        EventPayload::TurnCompleted { .. }
    ));
}

#[tokio::test]
async fn retryable_preflight_error_is_retried_before_first_output() {
    let mut error = openbot_model::ModelError::new(
        openbot_model::ModelErrorKind::RateLimit,
        openbot_model::ErrorPhase::Connect,
        "retry me",
    );
    error.retryable = true;
    let harness = harness(
        vec![
            FakeExchange::PreflightError(error),
            FakeExchange::completed(response_with_text("recovered")),
        ],
        ApprovalPolicy::Never,
        SessionConfig {
            approval_timeout_ms: 100,
            worker: WorkerConfig {
                max_retries: 1,
                retry_base_ms: 1,
            },
            ..SessionConfig::default()
        },
    )
    .await;
    let mut rx = harness.bus.subscribe();
    send(&harness, "retry").await;
    let events = collect_until(&mut rx, &harness.session_id, is_terminal).await;
    assert!(matches!(
        events.last().expect("terminal").payload,
        EventPayload::TurnCompleted { .. }
    ));
    assert_eq!(harness.model.requests().len(), 2);
}

#[tokio::test]
async fn retryable_error_after_delta_is_not_retried() {
    let mut error = openbot_model::ModelError::new(
        openbot_model::ModelErrorKind::Unavailable,
        openbot_model::ErrorPhase::Stream,
        "connection reset",
    );
    error.retryable = true;
    let harness = harness(
        vec![
            FakeExchange::StreamError {
                before: vec![openbot_model::ModelEvent::Delta {
                    item_index: 0,
                    part_index: 0,
                    channel: openbot_model::DeltaChannel::Text,
                    text: "partial".to_owned(),
                }],
                error,
            },
            FakeExchange::completed(response_with_text("must not be used")),
        ],
        ApprovalPolicy::Never,
        SessionConfig {
            approval_timeout_ms: 100,
            worker: WorkerConfig {
                max_retries: 3,
                retry_base_ms: 1,
            },
            ..SessionConfig::default()
        },
    )
    .await;
    let mut rx = harness.bus.subscribe();
    send(&harness, "stream once").await;
    let events = collect_until(&mut rx, &harness.session_id, is_terminal).await;
    assert!(matches!(
        events.last().expect("terminal").payload,
        EventPayload::TurnFailed { .. }
    ));
    assert_eq!(harness.model.requests().len(), 1);
}

#[tokio::test]
async fn cancel_while_waiting_approval_drops_resolver_and_writes_one_terminal() {
    let target = "cancel-approval.txt";
    let call = openbot_model::ModelToolCall {
        id: "call_1".to_owned(),
        name: "shell".to_owned(),
        arguments: format!(r#"{{"command":"printf nope > {target}"}}"#),
    };
    let harness = harness(
        vec![FakeExchange::completed(response_with_tool_calls(vec![
            call,
        ]))],
        ApprovalPolicy::Always,
        fast_config(),
    )
    .await;
    let mut rx = harness.bus.subscribe();
    send(&harness, "cancel approval").await;
    let events = collect_until(&mut rx, &harness.session_id, |event| {
        matches!(event.payload, EventPayload::ApprovalRequested { .. })
    })
    .await;
    let EventPayload::ApprovalRequested { approval_id, .. } =
        &events.last().expect("approval").payload
    else {
        panic!("expected approval");
    };
    harness
        .actor
        .ask(CancelRequest::default())
        .await
        .expect("cancel");
    let rest = collect_until(&mut rx, &harness.session_id, is_terminal).await;
    assert!(matches!(
        rest.last().expect("terminal").payload,
        EventPayload::TurnCancelled { .. }
    ));
    let late = harness
        .actor
        .ask(ResolveRequest {
            approval_id: approval_id.clone(),
            decision: openbot_core::ApprovalDecision::Approve,
            reason: None,
        })
        .await
        .expect("resolve")
        .result
        .expect("resolve result");
    assert!(!late.resolved, "late approval after cancel must be a no-op");
    assert!(!harness._dir.path().join(target).exists());
    let logged = harness
        .log
        .read_all(&harness.session_id)
        .await
        .expect("log");
    assert_eq!(
        logged
            .iter()
            .filter(|event| event.payload.is_terminal())
            .count(),
        1
    );
    assert!(
        !logged
            .iter()
            .any(|event| matches!(event.payload, EventPayload::ToolResult { .. }))
    );
}

#[tokio::test]
async fn worker_panic_is_contained_and_fails_the_turn_once() {
    let harness = harness(
        vec![FakeExchange::Panic],
        ApprovalPolicy::Never,
        fast_config(),
    )
    .await;
    let mut rx = harness.bus.subscribe();
    send(&harness, "panic").await;
    let events = collect_until(&mut rx, &harness.session_id, is_terminal).await;
    assert!(matches!(
        events.last().expect("terminal").payload,
        EventPayload::TurnFailed { .. }
    ));
    let logged = harness
        .log
        .read_all(&harness.session_id)
        .await
        .expect("log");
    assert_eq!(
        logged
            .iter()
            .filter(|event| event.payload.is_terminal())
            .count(),
        1
    );
    let snapshot = snapshot(&harness).await;
    assert_eq!(snapshot.status, SessionStatus::Idle);
}

#[tokio::test]
async fn enqueue_accepted_p99_stays_within_memory_slo() {
    let harness = harness(
        vec![FakeExchange::Hang],
        ApprovalPolicy::Never,
        fast_config(),
    )
    .await;
    let mut timings = Vec::new();
    for index in 0..30 {
        let started = std::time::Instant::now();
        let accepted = send(&harness, &format!("queued {index}")).await;
        assert!(accepted.queue_position >= 1);
        timings.push(started.elapsed());
    }
    timings.sort();
    let p99 = timings[(timings.len() * 99 / 100).min(timings.len() - 1)];
    println!("enqueue Accepted p99: {p99:?}");
    assert!(
        p99 < Duration::from_millis(20),
        "in-memory Accepted p99 {p99:?} exceeds 20ms"
    );
    // 清理 active turn，避免留下挂起的 worker。
    harness
        .actor
        .ask(CancelRequest::default())
        .await
        .expect("cancel");
}

#[tokio::test]
async fn duplicate_client_msg_id_is_idempotent() {
    let harness = harness(
        vec![FakeExchange::completed(response_with_text("once"))],
        ApprovalPolicy::Never,
        fast_config(),
    )
    .await;
    let mut rx = harness.bus.subscribe();
    let request = EnqueueTurn::text("once", ClientMsgId::from_string("client-msg-same"));
    let first = harness
        .actor
        .ask(request.clone())
        .await
        .expect("first")
        .result
        .expect("accepted");
    let second = harness
        .actor
        .ask(request)
        .await
        .expect("second")
        .result
        .expect("accepted");
    assert_eq!(first.turn_id, second.turn_id);
    let events = collect_until(&mut rx, &harness.session_id, is_terminal).await;
    assert!(
        events
            .iter()
            .any(|event| matches!(event.payload, EventPayload::TurnCompleted { .. }))
    );
    let logged = harness
        .log
        .read_all(&harness.session_id)
        .await
        .expect("log");
    assert_eq!(
        logged
            .iter()
            .filter(|event| matches!(event.payload, EventPayload::UserInput { .. }))
            .count(),
        1
    );
    assert_eq!(harness.model.requests().len(), 1);
}

#[tokio::test]
async fn request_user_input_uses_approval_reason_as_answer() {
    let call = openbot_model::ModelToolCall {
        id: "call_input".to_owned(),
        name: "request_user_input".to_owned(),
        arguments: serde_json::json!({
            "questions": [{
                "id": "color",
                "header": "Color",
                "question": "Which color?",
                "options": [
                    { "label": "Blue (Recommended)", "description": "calm" },
                    { "label": "Red", "description": "bold" }
                ]
            }]
        })
        .to_string(),
    };
    let harness = harness(
        vec![
            FakeExchange::completed(response_with_tool_calls(vec![call])),
            FakeExchange::completed(response_with_text("done")),
        ],
        ApprovalPolicy::Never,
        fast_config(),
    )
    .await;
    let mut rx = harness.bus.subscribe();
    send(&harness, "ask me").await;
    let events = collect_until(&mut rx, &harness.session_id, |event| {
        matches!(event.payload, EventPayload::ApprovalRequested { .. })
    })
    .await;
    let EventPayload::ApprovalRequested {
        approval_id,
        tool_name,
        summary,
        ..
    } = &events.last().expect("approval").payload
    else {
        panic!("expected approval");
    };
    assert_eq!(tool_name, "request_user_input");
    assert!(summary.contains("Which color?"));
    harness
        .actor
        .ask(ResolveRequest {
            approval_id: approval_id.clone(),
            decision: openbot_core::ApprovalDecision::Approve,
            reason: Some("blue".to_owned()),
        })
        .await
        .expect("resolve")
        .result
        .expect("resolve result");
    let rest = collect_until(&mut rx, &harness.session_id, is_terminal).await;
    assert!(rest.iter().any(|event| matches!(
        &event.payload,
        EventPayload::ToolResult { is_error: false, parts, .. }
            if parts.iter().any(|part| matches!(part, openbot_model::ContentPart::Text(text)
                if text.contains("\"color\"") && text.contains("blue")))
    )));
}

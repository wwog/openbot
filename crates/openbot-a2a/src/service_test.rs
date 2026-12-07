use std::collections::HashMap;

use a2a::errors::error_code;
use a2a::types::{Message as A2aMessage, Part as A2aPart, Role, Task as A2aTask, TaskState};
use futures_util::StreamExt;
use openbot_core::{ApprovalDecision, ApprovalPolicy, EventPayload};
use openbot_testkit::fake_model::{FakeExchange, response_with_text, response_with_tool_calls};
use serde_json::json;

use super::*;
use crate::test_support::{fixture, poll_state};

fn user_message(message_id: &str, text: &str) -> A2aMessage {
    let mut message = A2aMessage::new(Role::User, vec![A2aPart::text(text)]);
    message.message_id = message_id.to_owned();
    message
}

fn send_params(message_id: &str, text: &str) -> SendMessageParams {
    SendMessageParams {
        message: user_message(message_id, text),
        configuration: None,
        metadata: None,
        tenant: None,
    }
}

fn continuation(
    task: &A2aTask,
    message_id: &str,
    approval_id: &str,
    decision: &str,
) -> SendMessageParams {
    let mut message = user_message(message_id, "approve");
    message.context_id = Some(task.context_id.clone());
    message.task_id = Some(task.id.clone());
    message.metadata = Some(HashMap::from([(
        "approvals".to_owned(),
        json!([{ "approvalId": approval_id, "decision": decision }]),
    )]));
    SendMessageParams {
        message,
        configuration: None,
        metadata: None,
        tenant: None,
    }
}

#[tokio::test]
async fn send_get_task_and_message_id_idempotency() {
    let fixture = fixture(
        vec![FakeExchange::completed(response_with_text("a2a answer"))],
        ApprovalPolicy::Never,
        Vec::new(),
    )
    .await;
    let first = fixture
        .service
        .send_message(send_params("msg_1", "hello a2a"))
        .await
        .expect("send");
    assert_eq!(first.status.state, TaskState::Submitted);
    let again = fixture
        .service
        .send_message(send_params("msg_1", "hello a2a"))
        .await
        .expect("idempotent send");
    assert_eq!(again.id, first.id);
    let completed = poll_state(&fixture, &first, TaskState::Completed).await;
    assert_eq!(completed.status.state, TaskState::Completed);
    assert_eq!(
        completed.artifacts.as_ref().unwrap()[0].parts,
        vec![A2aPart::text("a2a answer")]
    );
    assert_eq!(fixture.model.requests().len(), 1);
    let events = fixture
        .log
        .read_all(&openbot_core::SessionId::from_string(
            first.context_id.clone(),
        ))
        .await
        .expect("log");
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.payload, EventPayload::UserInput { .. }))
            .count(),
        1
    );
    let sessions = fixture
        .supervisor
        .ask(openbot_actors::supervisor::ListSessions)
        .await
        .expect("list");
    assert_eq!(sessions.len(), 1);
}

#[tokio::test]
async fn unknown_task_returns_protocol_error() {
    let fixture = fixture(Vec::new(), ApprovalPolicy::Never, Vec::new()).await;
    let error = fixture
        .service
        .get_task(&TurnId::from_string("turn_missing"))
        .await
        .expect_err("missing");
    assert_eq!(error.code, error_code::TASK_NOT_FOUND);
}

#[tokio::test]
async fn cancel_task_maps_to_canceled() {
    let fixture = fixture(vec![FakeExchange::Hang], ApprovalPolicy::Never, Vec::new()).await;
    let task = fixture
        .service
        .send_message(send_params("msg_cancel", "hang"))
        .await
        .expect("send");
    poll_state(&fixture, &task, TaskState::Working).await;
    let canceled = fixture
        .service
        .cancel_task(&TurnId::from_string(task.id.clone()))
        .await
        .expect("cancel");
    assert_eq!(canceled.status.state, TaskState::Canceled);
}

#[tokio::test]
async fn approval_maps_to_input_required_and_resumes() {
    let call = openbot_model::ModelToolCall {
        id: "call_1".to_owned(),
        name: "shell".to_owned(),
        arguments: r#"{"command":"printf a2a"}"#.to_owned(),
    };
    let fixture = fixture(
        vec![
            FakeExchange::completed(response_with_tool_calls(vec![call])),
            FakeExchange::completed(response_with_text("approved a2a")),
        ],
        ApprovalPolicy::Always,
        vec!["shell"],
    )
    .await;
    let task = fixture
        .service
        .send_message(send_params("msg_approval", "run shell"))
        .await
        .expect("send");
    let waiting = poll_state(&fixture, &task, TaskState::InputRequired).await;
    assert!(
        waiting
            .status
            .message
            .as_ref()
            .and_then(|message| message.text())
            .is_some_and(|text| text.contains("等待审批"))
    );

    let handle = fixture
        .supervisor
        .ask(openbot_actors::supervisor::GetSessionHandle {
            session_id: SessionId::from_string(task.context_id.clone()),
        })
        .await
        .expect("handle")
        .expect("exists");
    let snapshot = handle.query().await.expect("query");
    let approval_id = snapshot.pending_approvals[0].approval_id.clone();
    handle
        .resolve_approval(approval_id, ApprovalDecision::Approve, None)
        .await
        .expect("resolve");
    let completed = poll_state(&fixture, &task, TaskState::Completed).await;
    assert_eq!(
        completed.artifacts.as_ref().unwrap()[0].parts,
        vec![A2aPart::text("approved a2a")]
    );
}

#[tokio::test]
async fn approval_input_required_continues_same_task_via_task_id() {
    let call = openbot_model::ModelToolCall {
        id: "call_cont".to_owned(),
        name: "shell".to_owned(),
        arguments: r#"{"command":"printf continued"}"#.to_owned(),
    };
    let fixture = fixture(
        vec![
            FakeExchange::completed(response_with_tool_calls(vec![call])),
            FakeExchange::completed(response_with_text("continued via a2a")),
        ],
        ApprovalPolicy::Always,
        vec!["shell"],
    )
    .await;
    let task = fixture
        .service
        .send_message(send_params("msg_continue", "run shell"))
        .await
        .expect("send");
    let waiting = poll_state(&fixture, &task, TaskState::InputRequired).await;

    let pending = waiting.metadata.as_ref().expect("metadata")["pendingApprovals"]
        .as_array()
        .expect("pending approvals");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0]["toolName"], "shell");
    assert_eq!(pending[0]["risk"], "low");
    let approval_id = pending[0]["approvalId"].as_str().expect("approval id");

    let params = continuation(&task, "msg_continue_approve", approval_id, "approve");
    let continued = fixture
        .service
        .send_message(params.clone())
        .await
        .expect("continue");
    assert_eq!(continued.id, task.id);
    assert!(matches!(
        continued.status.state,
        TaskState::Working | TaskState::Completed
    ));

    let completed = poll_state(&fixture, &task, TaskState::Completed).await;
    assert_eq!(
        completed.artifacts.as_ref().unwrap()[0].parts,
        vec![A2aPart::text("continued via a2a")]
    );
    assert_eq!(fixture.model.requests().len(), 2);
    let events = fixture
        .log
        .read_all(&SessionId::from_string(task.context_id.clone()))
        .await
        .expect("log");
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.payload, EventPayload::UserInput { .. }))
            .count(),
        1,
        "continuation must not enqueue a second user input"
    );
    let linked = fixture
        .service
        .tasks()
        .get_by_message(&openbot_core::ClientMsgId::from_string(
            "msg_continue_approve",
        ))
        .await
        .expect("link lookup")
        .expect("linked");
    assert_eq!(linked.task_id.to_string(), task.id);

    // 重试同一个续接 messageId 必须幂等，不重复 resolve/推进 turn。
    let again = fixture
        .service
        .send_message(params)
        .await
        .expect("idempotent continuation");
    assert_eq!(again.id, task.id);
    assert_eq!(fixture.model.requests().len(), 2);
}

#[tokio::test]
async fn streaming_input_required_includes_pending_approval_metadata() {
    let call = openbot_model::ModelToolCall {
        id: "call_stream_approval".to_owned(),
        name: "shell".to_owned(),
        arguments: r#"{"command":"printf stream"}"#.to_owned(),
    };
    let fixture = fixture(
        vec![FakeExchange::completed(response_with_tool_calls(vec![
            call,
        ]))],
        ApprovalPolicy::Always,
        vec!["shell"],
    )
    .await;
    let task = fixture
        .service
        .send_message(send_params("msg_stream_approval", "run shell"))
        .await
        .expect("send");
    let mut frames = fixture
        .service
        .subscribe_frames(
            &TurnId::from_string(task.id.clone()),
            0,
            a2a::jsonrpc::JsonRpcId::String("stream".to_owned()),
        )
        .await
        .expect("stream");

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let frame = tokio::time::timeout_at(deadline, frames.next())
            .await
            .expect("frame timeout")
            .expect("frame");
        let result: a2a::event::StreamResponse =
            serde_json::from_value(frame.response.result.expect("result")).expect("stream result");
        let a2a::event::StreamResponse::StatusUpdate(update) = result else {
            continue;
        };
        if update.status.state != TaskState::InputRequired {
            continue;
        }
        let pending = &update
            .status
            .message
            .as_ref()
            .expect("message")
            .metadata
            .as_ref()
            .expect("metadata")["pendingApprovals"];
        assert_eq!(pending[0]["toolName"], "shell");
        assert!(pending[0]["approvalId"].is_string());
        break;
    }
}

#[tokio::test]
async fn continuation_rejects_unknown_approval_and_context_mismatch() {
    let call = openbot_model::ModelToolCall {
        id: "call_guard".to_owned(),
        name: "shell".to_owned(),
        arguments: r#"{"command":"printf guard"}"#.to_owned(),
    };
    let fixture = fixture(
        vec![
            FakeExchange::completed(response_with_tool_calls(vec![call])),
            FakeExchange::completed(response_with_text("unused")),
        ],
        ApprovalPolicy::Always,
        vec!["shell"],
    )
    .await;
    let task = fixture
        .service
        .send_message(send_params("msg_guard", "run shell"))
        .await
        .expect("send");
    let waiting = poll_state(&fixture, &task, TaskState::InputRequired).await;
    let approval_id =
        waiting.metadata.as_ref().expect("metadata")["pendingApprovals"][0]["approvalId"]
            .as_str()
            .expect("approval id")
            .to_owned();

    let unknown = continuation(&task, "msg_unknown_approval", "appr_missing", "approve");
    let error = fixture
        .service
        .send_message(unknown)
        .await
        .expect_err("unknown approval");
    assert_eq!(error.code, error_code::INVALID_PARAMS);

    let mut wrong_context = continuation(&task, "msg_wrong_context", &approval_id, "approve");
    wrong_context.message.context_id = Some("sess_other".to_owned());
    let error = fixture
        .service
        .send_message(wrong_context)
        .await
        .expect_err("wrong context");
    assert_eq!(error.code, error_code::INVALID_PARAMS);

    let still_waiting = fixture
        .service
        .get_task(&TurnId::from_string(task.id.clone()))
        .await
        .expect("get");
    assert_eq!(still_waiting.status.state, TaskState::InputRequired);
}

#[tokio::test]
async fn continuation_after_terminal_task_is_rejected() {
    let fixture = fixture(
        vec![FakeExchange::completed(response_with_text("done"))],
        ApprovalPolicy::Never,
        Vec::new(),
    )
    .await;
    let task = fixture
        .service
        .send_message(send_params("msg_terminal", "hello"))
        .await
        .expect("send");
    let completed = poll_state(&fixture, &task, TaskState::Completed).await;

    let mut message = user_message("msg_after_terminal", "again");
    message.task_id = Some(task.id.clone());
    message.metadata = Some(HashMap::from([("approvals".to_owned(), json!([]))]));
    let error = fixture
        .service
        .send_message(SendMessageParams {
            message,
            configuration: None,
            metadata: None,
            tenant: None,
        })
        .await
        .expect_err("terminal continuation");
    assert_eq!(error.code, error_code::INVALID_REQUEST);
    assert_eq!(completed.id, task.id);
}

#[tokio::test]
async fn continuation_requires_approval_metadata() {
    let call = openbot_model::ModelToolCall {
        id: "call_missing_meta".to_owned(),
        name: "shell".to_owned(),
        arguments: r#"{"command":"printf x"}"#.to_owned(),
    };
    let fixture = fixture(
        vec![FakeExchange::completed(response_with_tool_calls(vec![
            call,
        ]))],
        ApprovalPolicy::Always,
        vec!["shell"],
    )
    .await;
    let task = fixture
        .service
        .send_message(send_params("msg_missing_meta", "run shell"))
        .await
        .expect("send");
    poll_state(&fixture, &task, TaskState::InputRequired).await;

    let mut message = user_message("msg_continue_no_meta", "approve");
    message.task_id = Some(task.id.clone());
    let error = fixture
        .service
        .send_message(SendMessageParams {
            message,
            configuration: None,
            metadata: None,
            tenant: None,
        })
        .await
        .expect_err("missing metadata");
    assert_eq!(error.code, error_code::INVALID_PARAMS);
}

#[tokio::test]
async fn jsonrpc_contract_errors_are_stable() {
    let fixture = fixture(Vec::new(), ApprovalPolicy::Never, Vec::new()).await;
    let unknown = fixture
        .service
        .handle_jsonrpc(r#"{"jsonrpc":"2.0","id":1,"method":"Nope"}"#)
        .await;
    let response: JsonRpcResponse = serde_json::from_str(&unknown).expect("response");
    assert_eq!(
        response.error.expect("error").code,
        error_code::METHOD_NOT_FOUND
    );

    let parse = fixture.service.handle_jsonrpc("{not json").await;
    let response: JsonRpcResponse = serde_json::from_str(&parse).expect("response");
    assert_eq!(response.error.expect("error").code, error_code::PARSE_ERROR);

    let invalid = fixture
        .service
        .handle_jsonrpc(r#"{"jsonrpc":"2.0","id":2,"method":"GetTask","params":{}}"#)
        .await;
    let response: JsonRpcResponse = serde_json::from_str(&invalid).expect("response");
    assert_eq!(
        response.error.expect("error").code,
        error_code::INVALID_PARAMS
    );
}

#[tokio::test]
async fn jsonrpc_send_and_get_roundtrip() {
    let fixture = fixture(
        vec![FakeExchange::completed(response_with_text(
            "jsonrpc answer",
        ))],
        ApprovalPolicy::Never,
        Vec::new(),
    )
    .await;
    let send = fixture
        .service
        .handle_jsonrpc(
            r#"{"jsonrpc":"2.0","id":"a","method":"SendMessage","params":{"message":{"role":"ROLE_USER","parts":[{"text":"hello"}],"messageId":"msg_jsonrpc"}}}"#,
        )
        .await;
    let response: JsonRpcResponse = serde_json::from_str(&send).expect("send response");
    let result = response.result.expect("task");
    let task: A2aTask =
        serde_json::from_value(result.get("task").cloned().unwrap_or(result)).expect("task");
    assert_eq!(task.status.state, TaskState::Submitted);
    let get = fixture
        .service
        .handle_jsonrpc(&format!(
            r#"{{"jsonrpc":"2.0","id":"b","method":"GetTask","params":{{"id":"{}"}}}}"#,
            task.id
        ))
        .await;
    let response: JsonRpcResponse = serde_json::from_str(&get).expect("get response");
    let task: A2aTask = serde_json::from_value(response.result.expect("task")).expect("task");
    assert!(matches!(
        task.status.state,
        TaskState::Submitted | TaskState::Working | TaskState::Completed
    ));
}

#[tokio::test]
async fn streaming_frames_cover_statuses_and_terminal_artifact() {
    use futures_util::StreamExt;

    let fixture = fixture(
        vec![FakeExchange::completed(response_with_text("stream answer"))],
        ApprovalPolicy::Never,
        Vec::new(),
    )
    .await;
    let frames = fixture
        .service
        .send_streaming_frames(
            send_params("msg_stream", "stream me"),
            0,
            a2a::jsonrpc::JsonRpcId::Number(1),
        )
        .await
        .expect("stream");
    let frames: Vec<_> = frames.collect().await;
    assert!(frames.len() >= 3, "frames: {frames:?}");
    let seqs = frames.iter().map(|frame| frame.seq).collect::<Vec<_>>();
    let mut sorted = seqs.clone();
    sorted.sort_unstable();
    assert_eq!(seqs, sorted, "SSE ids must be durable seq order");
    let states = frames
        .iter()
        .map(|frame| {
            let result = frame.response.result.as_ref().expect("result");
            result
                .get("statusUpdate")
                .and_then(|update| update["status"]["state"].as_str())
                .or_else(|| {
                    result
                        .get("task")
                        .and_then(|task| task["status"]["state"].as_str())
                })
                .expect("state")
                .to_owned()
        })
        .collect::<Vec<_>>();
    assert!(
        states.contains(&"TASK_STATE_SUBMITTED".to_owned()),
        "{states:?}"
    );
    assert!(
        states.contains(&"TASK_STATE_WORKING".to_owned()),
        "{states:?}"
    );
    let terminal = frames.last().expect("terminal");
    assert_eq!(
        terminal.response.result.as_ref().expect("result")["task"]["status"]["state"],
        "TASK_STATE_COMPLETED"
    );
    assert_eq!(
        terminal.response.result.as_ref().expect("result")["task"]["artifacts"][0]["parts"][0]["text"],
        "stream answer"
    );
    assert!(frames.iter().all(|frame| frame.event == "a2a"));
}

#[tokio::test]
async fn subscribe_from_terminal_seq_returns_final_task() {
    use futures_util::StreamExt;

    let fixture = fixture(
        vec![FakeExchange::completed(response_with_text("resume answer"))],
        ApprovalPolicy::Never,
        Vec::new(),
    )
    .await;
    let frames = fixture
        .service
        .send_streaming_frames(
            send_params("msg_resume", "resume"),
            0,
            a2a::jsonrpc::JsonRpcId::Number(1),
        )
        .await
        .expect("stream");
    let frames: Vec<_> = frames.collect().await;
    let terminal = frames.last().expect("terminal");
    let from_seq = terminal.seq;
    let resumed = fixture
        .service
        .subscribe_frames(
            &terminal_task_id(&frames),
            from_seq,
            a2a::jsonrpc::JsonRpcId::Number(2),
        )
        .await
        .expect("resume");
    let resumed: Vec<_> = resumed.collect().await;
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed[0].seq, from_seq);
    assert_eq!(
        resumed[0].response.result.as_ref().expect("result")["task"]["status"]["state"],
        "TASK_STATE_COMPLETED"
    );

    let replay = fixture
        .service
        .subscribe_frames(
            &terminal_task_id(&frames),
            0,
            a2a::jsonrpc::JsonRpcId::Number(3),
        )
        .await
        .expect("replay");
    let replay: Vec<_> = replay.collect().await;
    assert!(replay.len() >= frames.len());
    assert_eq!(
        replay
            .last()
            .expect("final")
            .response
            .result
            .as_ref()
            .expect("result")["task"]["status"]["state"],
        "TASK_STATE_COMPLETED"
    );
}

fn terminal_task_id(frames: &[crate::service::stream::TaskStreamFrame]) -> TurnId {
    let result = frames
        .last()
        .expect("frames")
        .response
        .result
        .as_ref()
        .expect("result");
    TurnId::from_string(result["task"]["id"].as_str().expect("task id"))
}

#[tokio::test]
async fn jsonrpc_shape_error_is_invalid_request_not_parse_error() {
    let fixture = fixture(Vec::new(), ApprovalPolicy::Never, Vec::new()).await;
    let response = fixture
        .service
        .handle_jsonrpc(r#"{"jsonrpc":"2.0","id":"x","params":{}}"#)
        .await;
    let response: JsonRpcResponse = serde_json::from_str(&response).expect("response");
    assert_eq!(
        response.error.expect("error").code,
        error_code::INVALID_REQUEST
    );
}

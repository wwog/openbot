use crate::task::A2aPart;
use openbot_core::{ApprovalDecision, ApprovalPolicy, EventPayload};
use openbot_testkit::fake_model::{FakeExchange, response_with_text, response_with_tool_calls};

use super::*;
use crate::task::TaskState;
use crate::test_support::{fixture, poll_state};

fn send_params(message_id: &str, text: &str) -> SendMessageParams {
    SendMessageParams {
        message: A2aMessage::user(message_id, text),
        configuration: None,
        metadata: None,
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
        completed.artifacts[0].parts,
        vec![A2aPart::text("a2a answer")]
    );
    assert_eq!(fixture.model.requests().len(), 1);
    let events = fixture.log.read_all(&first.context_id).await.expect("log");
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
    assert_eq!(error.code, codes::TASK_NOT_FOUND);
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
    let canceled = fixture.service.cancel_task(&task.id).await.expect("cancel");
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
            .and_then(|message| message.text_content())
            .is_some_and(|text| text.contains("等待审批"))
    );

    let handle = fixture
        .supervisor
        .ask(openbot_actors::supervisor::GetSessionHandle {
            session_id: task.context_id.clone(),
        })
        .await
        .expect("handle")
        .expect("exists");
    let snapshot = handle
        .ask(openbot_actors::session::QueryRequest)
        .await
        .expect("query");
    let approval_id = snapshot.pending_approvals[0].approval_id.clone();
    handle
        .ask(openbot_actors::session::ResolveRequest {
            approval_id,
            decision: ApprovalDecision::Approve,
            reason: None,
        })
        .await
        .expect("resolve")
        .result
        .expect("resolved");
    let completed = poll_state(&fixture, &task, TaskState::Completed).await;
    assert_eq!(
        completed.artifacts[0].parts,
        vec![A2aPart::text("approved a2a")]
    );
}

#[tokio::test]
async fn jsonrpc_contract_errors_are_stable() {
    let fixture = fixture(Vec::new(), ApprovalPolicy::Never, Vec::new()).await;
    let unknown = fixture
        .service
        .handle_jsonrpc(r#"{"jsonrpc":"2.0","id":1,"method":"Nope"}"#)
        .await;
    let response: JsonRpcResponse = serde_json::from_str(&unknown).expect("response");
    assert_eq!(response.error.expect("error").code, codes::METHOD_NOT_FOUND);

    let parse = fixture.service.handle_jsonrpc("{not json").await;
    let response: JsonRpcResponse = serde_json::from_str(&parse).expect("response");
    assert_eq!(response.error.expect("error").code, codes::PARSE_ERROR);

    let invalid = fixture
        .service
        .handle_jsonrpc(r#"{"jsonrpc":"2.0","id":2,"method":"GetTask","params":{}}"#)
        .await;
    let response: JsonRpcResponse = serde_json::from_str(&invalid).expect("response");
    assert_eq!(response.error.expect("error").code, codes::INVALID_PARAMS);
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
            r#"{"jsonrpc":"2.0","id":"a","method":"SendMessage","params":{"message":{"role":"user","parts":[{"kind":"text","text":"hello"}],"messageId":"msg_jsonrpc"}}}"#,
        )
        .await;
    let response: JsonRpcResponse = serde_json::from_str(&send).expect("send response");
    let task: A2aTask = serde_json::from_value(response.result.expect("task")).expect("task");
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
            serde_json::json!(1),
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
            frame.response.result.as_ref().expect("result")["status"]["state"]
                .as_str()
                .expect("state")
                .to_owned()
        })
        .collect::<Vec<_>>();
    assert!(states.contains(&"submitted".to_owned()), "{states:?}");
    assert!(states.contains(&"working".to_owned()), "{states:?}");
    let terminal = frames.last().expect("terminal");
    assert_eq!(
        terminal.response.result.as_ref().expect("result")["status"]["state"],
        "completed"
    );
    assert_eq!(
        terminal.response.result.as_ref().expect("result")["artifacts"][0]["parts"][0]["text"],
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
        .send_streaming_frames(send_params("msg_resume", "resume"), 0, serde_json::json!(1))
        .await
        .expect("stream");
    let frames: Vec<_> = frames.collect().await;
    let terminal = frames.last().expect("terminal");
    let from_seq = terminal.seq;
    let resumed = fixture
        .service
        .subscribe_frames(&terminal_task_id(&frames), from_seq, serde_json::json!(2))
        .await
        .expect("resume");
    let resumed: Vec<_> = resumed.collect().await;
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed[0].seq, from_seq);
    assert_eq!(
        resumed[0].response.result.as_ref().expect("result")["status"]["state"],
        "completed"
    );

    let replay = fixture
        .service
        .subscribe_frames(&terminal_task_id(&frames), 0, serde_json::json!(3))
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
            .expect("result")["status"]["state"],
        "completed"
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
    TurnId::from_string(result["id"].as_str().expect("task id"))
}

use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::Client;
use serde_json::{Value, json};
use tokio::process::Command;

struct SupervisordGuard {
    child: tokio::process::Child,
    pid_file: PathBuf,
}

impl Drop for SupervisordGuard {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
        if let Ok(raw) = std::fs::read_to_string(&self.pid_file)
            && let Ok(pid) = raw.trim().parse::<u32>()
        {
            let _ = std::process::Command::new("kill")
                .arg("-9")
                .arg(pid.to_string())
                .status();
        }
    }
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.local_addr().expect("addr").port()
}

async fn wait_health(client: &Client, url: &str) {
    for _ in 0..300 {
        if let Ok(response) = client.get(url).send().await
            && response.status().is_success()
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("server did not become healthy: {url}");
}

fn read_pid(path: &Path) -> Option<u32> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| raw.trim().parse::<u32>().ok())
}

async fn wait_new_pid(path: &Path, old: u32, client: &Client, health_url: &str) -> u32 {
    for _ in 0..300 {
        if let Some(pid) = read_pid(path)
            && pid != old
        {
            wait_health(client, health_url).await;
            return pid;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("supervisord did not respawn child (old pid {old})");
}

fn event_present(path: &Path, event: &str, turn_id: &str) -> bool {
    let Ok(contents) = std::fs::read_to_string(path) else {
        return false;
    };
    contents.lines().any(|line| {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            return false;
        };
        value["payload"]["event"] == event
            && value["turn_id"].as_str().is_some_and(|id| id == turn_id)
    })
}

async fn wait_event(path: &Path, event: &str, turn_id: &str) {
    for _ in 0..300 {
        if event_present(path, event, turn_id) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!(
        "timed out waiting for {event} on {turn_id}; log={}",
        std::fs::read_to_string(path).unwrap_or_default()
    );
}

async fn wait_turn_started(path: &Path, turn_id: &str) {
    wait_event(path, "turn_started", turn_id).await;
}

async fn create_session(client: &Client, base: &str) -> String {
    let response: Value = client
        .post(format!("{base}/api/sessions"))
        .json(&json!({}))
        .send()
        .await
        .expect("create")
        .json()
        .await
        .expect("create json");
    response["session_id"]
        .as_str()
        .expect("session id")
        .to_owned()
}

async fn send_message(client: &Client, base: &str, session_id: &str, text: &str) -> String {
    let response: Value = client
        .post(format!("{base}/api/sessions/{session_id}/messages"))
        .json(&json!({ "text": text }))
        .send()
        .await
        .expect("send")
        .json()
        .await
        .expect("send json");
    response["turn_id"].as_str().expect("turn id").to_owned()
}

#[tokio::test]
async fn supervisord_recovers_child_after_kill9_and_drains_on_update() {
    let dir = tempfile::tempdir().expect("tempdir");
    let data = dir.path().join("data");
    let workspace = dir.path().join("workspace");
    std::fs::create_dir_all(&data).expect("data");
    std::fs::create_dir_all(&workspace).expect("workspace");
    // 模型唯一来源是 models.json；这里让子进程默认使用可 hang 的 mock。
    std::fs::write(
        data.join("models.json"),
        r#"{"version":1,"providers":[{"id":"mock","name":"Mock","api":"chat","baseUrl":"http://127.0.0.1:1","apiKey":"","enabled":true,"models":[{"id":"mock-model","contextWindow":128000,"maxOutputTokens":128,"enabled":true}]}],"defaults":{"defaultModel":{"provider":"mock","model":"mock-model"},"fastModel":null}}"#,
    )
    .expect("models");
    let port = free_port();
    let base = format!("http://127.0.0.1:{port}");
    let health_url = format!("{base}/healthz");
    let pid_file = data.join("child.pid");
    let token = "test-admin-token";

    let supervisord = Command::new(env!("CARGO_BIN_EXE_openbot-supervisord"))
        .env(
            "OPENBOT_SUPERVISORD_BIN",
            env!("CARGO_BIN_EXE_openbot-server"),
        )
        .env("OPENBOT_SUPERVISORD_HEALTH_URL", &health_url)
        .env(
            "OPENBOT_SUPERVISORD_DRAIN_URL",
            format!("{base}/admin/drain"),
        )
        .env("OPENBOT_SUPERVISORD_PID_FILE", &pid_file)
        .env("OPENBOT_SUPERVISORD_HEALTH_TIMEOUT_MS", "20000")
        .env("OPENBOT_SUPERVISORD_RESTART_DELAY_MS", "100")
        .env("OPENBOT_SUPERVISORD_DRAIN_TIMEOUT_MS", "1000")
        .env("OPENBOT_ADMIN_TOKEN", token)
        .env("OPENBOT_BIND", format!("127.0.0.1:{port}"))
        .env("OPENBOT_DATA_DIR", &data)
        .env("OPENBOT_WORKSPACE", &workspace)
        .env("OPENBOT_MOCK_MODE", "hang")
        .env("OPENBOT_DRAIN_TIMEOUT_MS", "500")
        .env("RUST_LOG", "warn")
        .kill_on_drop(true)
        .spawn()
        .expect("spawn supervisord");
    let mut guard = SupervisordGuard {
        child: supervisord,
        pid_file: pid_file.clone(),
    };
    let supervisord_pid = guard.child.id().expect("supervisord pid");

    let client = Client::builder()
        .timeout(Duration::from_secs(2))
        .build()
        .expect("client");
    wait_health(&client, &health_url).await;
    let first_pid = read_pid(&pid_file).expect("child pid");

    let session_id = create_session(&client, &base).await;
    let first_turn = send_message(&client, &base, &session_id, "first hang").await;
    let log_path = data.join("sessions").join(&session_id).join("events.jsonl");
    wait_turn_started(&log_path, &first_turn).await;

    // 进程级 kill -9：supervisord 必须重启 child，恢复时把 in-flight turn 置 Interrupted。
    let status = std::process::Command::new("kill")
        .arg("-9")
        .arg(first_pid.to_string())
        .status()
        .expect("kill child");
    assert!(status.success());
    let second_pid = wait_new_pid(&pid_file, first_pid, &client, &health_url).await;
    wait_event(&log_path, "turn_interrupted", &first_turn).await;
    let response = client
        .get(format!("{base}/api/sessions/{session_id}"))
        .send()
        .await
        .expect("get session");
    assert_eq!(response.status(), reqwest::StatusCode::OK);

    // drain/自更新：SIGHUP 让 supervisord drain 后重启；active turn 应为 Cancelled。
    let second_turn = send_message(&client, &base, &session_id, "second hang").await;
    wait_turn_started(&log_path, &second_turn).await;
    let status = std::process::Command::new("kill")
        .arg("-HUP")
        .arg(supervisord_pid.to_string())
        .status()
        .expect("hup supervisord");
    assert!(status.success());
    let third_pid = wait_new_pid(&pid_file, second_pid, &client, &health_url).await;
    assert_ne!(third_pid, second_pid);
    wait_event(&log_path, "turn_cancelled", &second_turn).await;

    // SIGTERM 必须 drain 后退出，并留下健康检查不可达。
    let status = std::process::Command::new("kill")
        .arg("-TERM")
        .arg(supervisord_pid.to_string())
        .status()
        .expect("term supervisord");
    assert!(status.success());
    let _ = tokio::time::timeout(Duration::from_secs(10), guard.child.wait())
        .await
        .expect("supervisord did not exit");
    for _ in 0..50 {
        if client.get(&health_url).send().await.is_err() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("supervised server still healthy after supervisord exit");
}

//! 真实 Chrome 的 UI 契约：会话列表/创建、流式对话、工具审批、会话详情。
//! 需要本机 Chrome；找不到时显式跳过（`OPENBOT_CHROME_BIN` 可覆盖路径）。

use std::ffi::OsStr;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use headless_chrome::{Browser, LaunchOptions};
use openbot_a2a::MemoryTaskStore;
use openbot_actors::agent::StaticProviderResolver;
use openbot_actors::bus::EventBus;
use openbot_actors::session::{SessionConfig, WorkerConfig};
use openbot_actors::supervisor::SupervisorBots;
use openbot_core::{AgentId, ApprovalPolicy, ModelRef, PromptPlan, ToolPolicy};
use openbot_server::A2aConfig;
use openbot_server::compose_with;
use openbot_store::{
    InMemoryBotRegistry, MemorySessionLog, MemorySessionRecordStore, SharedBotRegistry,
};
use openbot_testkit::fake_model::{
    FakeExchange, FakeModelProvider, fake_capabilities, response_with_text,
    response_with_tool_calls,
};
use openbot_tools::{ApplyPatchTool, ShellTool, ToolRegistry};

fn chrome_path() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("OPENBOT_CHROME_BIN") {
        return Some(PathBuf::from(path));
    }
    [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/usr/bin/google-chrome",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
    ]
    .into_iter()
    .map(PathBuf::from)
    .find(|path| path.exists())
}

async fn start_server(cwd: PathBuf) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let tool_call = openbot_model::ModelToolCall {
        id: "call_browser".to_owned(),
        name: "shell".to_owned(),
        arguments: r#"{"command":"printf approved"}"#.to_owned(),
    };
    let model = Arc::new(FakeModelProvider::new(
        fake_capabilities(),
        vec![
            FakeExchange::completed(response_with_tool_calls(vec![tool_call])),
            FakeExchange::text_deltas("approved and done", response_with_text("approved and done")),
        ],
    ));
    let mut providers = StaticProviderResolver::new();
    providers.register("fake", "fake-model", model);
    let spec = openbot_core::AgentSpec::new(
        AgentId::from_string("coder"),
        1,
        ModelRef::new("fake", "fake-model"),
        PromptPlan {
            system: vec!["be precise".to_owned()],
            project_instructions: None,
        },
    )
    .with_tools(ToolPolicy {
        allow: vec!["shell".to_owned(), "apply_patch".to_owned()],
        deny: Vec::new(),
        approval: ApprovalPolicy::Always,
    });
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(ShellTool::new())).unwrap();
    tools.register(Arc::new(ApplyPatchTool::new())).unwrap();

    let app = compose_with(
        spec,
        Arc::new(providers),
        Arc::new(tools),
        Arc::new(MemorySessionLog::new()),
        Arc::new(MemorySessionRecordStore::new()),
        Arc::new(openbot_store::MemoryProjectStore::new()),
        EventBus::default(),
        cwd,
        SessionConfig {
            approval_timeout_ms: 5_000,
            worker: WorkerConfig {
                max_retries: 0,
                retry_base_ms: 1,
            },
            ..SessionConfig::default()
        },
        SupervisorBots::default(),
        None,
        A2aConfig {
            edge: openbot_a2a::A2aEdgeConfig::default(),
            tasks: Arc::new(MemoryTaskStore::new()),
            card: openbot_a2a::agent_card(
                "OpenBot",
                "OpenBot coding agent",
                "http://127.0.0.1/a2a",
                "0.1.0",
            ),
        },
        None,
    )
    .await
    .expect("compose");

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app.router).await;
    });
    (addr, handle)
}

async fn start_bot_server(cwd: PathBuf) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let model = Arc::new(FakeModelProvider::new(
        fake_capabilities(),
        vec![FakeExchange::completed(response_with_text(
            "hello from browser bot",
        ))],
    ));
    let mut providers = StaticProviderResolver::new();
    providers.register("fake", "fake-model", model);
    let spec = openbot_core::AgentSpec::new(
        AgentId::from_string("coder"),
        1,
        ModelRef::new("fake", "fake-model"),
        PromptPlan {
            system: vec!["be precise".to_owned()],
            project_instructions: None,
        },
    );
    let registry: SharedBotRegistry = Arc::new(InMemoryBotRegistry::new());
    let app = compose_with(
        spec,
        Arc::new(providers),
        Arc::new(ToolRegistry::new()),
        Arc::new(MemorySessionLog::new()),
        Arc::new(MemorySessionRecordStore::new()),
        Arc::new(openbot_store::MemoryProjectStore::new()),
        EventBus::default(),
        cwd,
        SessionConfig::default(),
        SupervisorBots::default(),
        None,
        A2aConfig {
            edge: openbot_a2a::A2aEdgeConfig::default(),
            tasks: Arc::new(MemoryTaskStore::new()),
            card: openbot_a2a::agent_card(
                "OpenBot",
                "OpenBot coding agent",
                "http://127.0.0.1/a2a",
                "0.1.0",
            ),
        },
        Some(registry),
    )
    .await
    .expect("compose");

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app.router).await;
    });
    (addr, handle)
}

fn bot_messages_text(tab: &headless_chrome::Tab) -> String {
    tab.evaluate(
        "document.querySelector('[data-testid=bot-messages]')?.innerText || ''",
        false,
    )
    .ok()
    .and_then(|value| value.value)
    .and_then(|value| value.as_str().map(str::to_owned))
    .unwrap_or_default()
}

fn messages_text(tab: &headless_chrome::Tab) -> String {
    tab.evaluate(
        "document.querySelector('[data-testid=messages]')?.innerText || ''",
        false,
    )
    .ok()
    .and_then(|value| value.value)
    .and_then(|value| value.as_str().map(str::to_owned))
    .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn browser_ui_covers_session_list_stream_approval_and_details() {
    let Some(chrome) = chrome_path() else {
        eprintln!("skipping browser e2e: Chrome not found (set OPENBOT_CHROME_BIN)");
        return;
    };
    let temp = tempfile::tempdir().expect("tempdir");
    let (addr, server) = start_server(temp.path().to_path_buf()).await;

    let browser = Browser::new(
        LaunchOptions::default_builder()
            .headless(true)
            .sandbox(false)
            .path(Some(chrome))
            .args(vec![OsStr::new("--disable-gpu")])
            .build()
            .expect("launch options"),
    )
    .expect("launch chrome");
    let tab = browser.new_tab().expect("new tab");
    tab.navigate_to(&format!("http://{addr}/"))
        .expect("navigate")
        .wait_until_navigated()
        .expect("navigated");

    tab.wait_for_element("[data-testid=new-session]")
        .expect("new session button");
    tab.evaluate(
        "document.querySelector('[data-testid=new-session]').click()",
        false,
    )
    .expect("create session");

    let sessions = tab
        .wait_for_elements("[data-testid=session-item]")
        .expect("session list");
    assert_eq!(sessions.len(), 1, "created session must appear in the list");
    // 会话列表先于 selectSession 渲染；等详情按钮解禁，确保 sessionId 已设置。
    tab.wait_for_element("[data-testid=details-button]:not([disabled])")
        .expect("session selected");
    tab.evaluate(
        "const i=document.querySelector('[data-testid=message-input]'); i.value='use shell'; i.dispatchEvent(new Event('input',{bubbles:true}));",
        false,
    )
    .expect("fill input");
    tab.evaluate(
        "document.querySelector('[data-testid=send-button]').click()",
        false,
    )
    .expect("send");

    tab.wait_for_element("[data-testid=approve-button]")
        .expect("approval button");
    tab.evaluate(
        "document.querySelector('[data-testid=approve-button]').click()",
        false,
    )
    .expect("approve tool");

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let text = messages_text(&tab);
        if text.contains("approved and done") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "assistant text never arrived; messages: {text}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    tab.evaluate(
        "document.querySelector('[data-testid=details-button]').click()",
        false,
    )
    .expect("open details");
    let details = tab
        .wait_for_element("[data-testid=session-details][open]")
        .expect("details dialog");
    let details_text = details.get_inner_text().expect("details text");
    assert!(details_text.contains("coder"), "details: {details_text}");
    assert!(details_text.contains("seq"), "details: {details_text}");
    assert!(
        details_text.contains(temp.path().to_str().unwrap()),
        "details should include workspace: {details_text}"
    );

    server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn browser_ui_can_create_and_chat_with_bot() {
    let Some(chrome) = chrome_path() else {
        eprintln!("skipping browser e2e: Chrome not found (set OPENBOT_CHROME_BIN)");
        return;
    };
    let temp = tempfile::tempdir().expect("tempdir");
    let (addr, server) = start_bot_server(temp.path().to_path_buf()).await;

    let browser = Browser::new(
        LaunchOptions::default_builder()
            .headless(true)
            .sandbox(false)
            .path(Some(chrome))
            .args(vec![OsStr::new("--disable-gpu")])
            .build()
            .expect("launch options"),
    )
    .expect("launch chrome");
    let tab = browser.new_tab().expect("new tab");
    tab.navigate_to(&format!("http://{addr}/"))
        .expect("navigate")
        .wait_until_navigated()
        .expect("navigated");

    tab.wait_for_element("[data-testid=tab-bots]")
        .expect("bots tab");
    tab.evaluate(
        "document.querySelector('[data-testid=tab-bots]').click()",
        false,
    )
    .expect("open bots tab");
    tab.wait_for_element("[data-testid=new-bot]")
        .expect("new bot button");
    tab.evaluate(
        "document.querySelector('[data-testid=new-bot]').click()",
        false,
    )
    .expect("open bot dialog");
    tab.wait_for_element("[data-testid=bot-dialog][open]")
        .expect("bot dialog");

    tab.evaluate(
        "const values={'bot-name':'Browser Bot','bot-description':'A browser bot.','bot-soul':'You are a browser bot.','bot-level':'1','bot-scope':'default'}; for (const [id,value] of Object.entries(values)) { const node=document.querySelector(`[data-testid=${id}]`); node.value=value; node.dispatchEvent(new Event('input',{bubbles:true})); }",
        false,
    )
    .expect("fill bot form");
    tab.evaluate(
        "document.querySelector('[data-testid=bot-create]').click()",
        false,
    )
    .expect("create bot");

    tab.wait_for_element("[data-testid=bot-input]:not([disabled])")
        .expect("bot selected");
    tab.evaluate(
        "const i=document.querySelector('[data-testid=bot-input]'); i.value='hello'; i.dispatchEvent(new Event('input',{bubbles:true}));",
        false,
    )
    .expect("fill bot input");
    tab.evaluate(
        "document.querySelector('[data-testid=bot-send]').click()",
        false,
    )
    .expect("send bot message");

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let text = bot_messages_text(&tab);
        if text.contains("hello from browser bot") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "bot reply never arrived; messages: {text}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    server.abort();
}

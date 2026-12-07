use tokio::io::{AsyncWriteExt, BufReader, duplex};

use super::*;

#[test]
fn server_command_debug_redacts_env_values() {
    let command = McpServerCommand::new("server")
        .with_args(["--flag"])
        .with_env("API_TOKEN", "super-secret");

    let debug = format!("{command:?}");
    assert!(debug.contains("API_TOKEN"));
    assert!(!debug.contains("super-secret"));
}

#[test]
fn spawn_missing_program_reports_io_error() {
    let error = StdioTransport::spawn(&McpServerCommand::new(
        "/nonexistent/openbot-mcp-test-server",
    ))
    .expect_err("spawning a missing program must fail");

    assert!(matches!(error, McpTransportError::Io(_)));
    assert!(error.to_string().contains("failed to spawn"));
}

#[test]
fn server_env_is_allowlisted_and_explicit_vars_are_added() {
    let mut process = Command::new("server");
    let command = McpServerCommand::new("server")
        .with_env("MCP_TEST_TOKEN", "visible")
        .with_env("PATH", "/explicit/path");
    configure_environment(&mut process, &command);

    let envs: Vec<_> = process
        .as_std_mut()
        .get_envs()
        .map(|(key, value)| {
            (
                key.to_string_lossy().into_owned(),
                value.map(|value| value.to_string_lossy().into_owned()),
            )
        })
        .collect();
    assert!(
        envs.iter().any(|(key, _)| key == "MCP_TEST_TOKEN"),
        "explicitly configured env must be passed"
    );
    for (key, _) in &envs {
        assert!(
            DEFAULT_INHERITED_ENV.contains(&key.as_str()) || key == "MCP_TEST_TOKEN",
            "unexpected inherited env var: {key}"
        );
    }
    // 显式 PATH 覆盖继承值；get_envs 按设置顺序返回，取最后一次。
    let path = envs
        .iter()
        .rev()
        .find(|(key, _)| key == "PATH")
        .and_then(|(_, value)| value.as_deref());
    assert_eq!(path, Some("/explicit/path"));
}

#[tokio::test]
async fn bounded_line_reader_handles_partial_lines_and_eof() {
    let (client, mut server) = duplex(1024);
    server
        .write_all(b"{\"a\":1}\n\n{\"b\":2}\n{\"tail\":3}")
        .await
        .unwrap();
    server.shutdown().await.unwrap();

    let mut reader = BufReader::new(client);
    assert_eq!(
        read_line_bounded(&mut reader).await.unwrap().unwrap(),
        b"{\"a\":1}"
    );
    assert_eq!(read_line_bounded(&mut reader).await.unwrap().unwrap(), b"");
    assert_eq!(
        read_line_bounded(&mut reader).await.unwrap().unwrap(),
        b"{\"b\":2}"
    );
    // 最后一行没有换行符也必须交付，不能丢消息。
    assert_eq!(
        read_line_bounded(&mut reader).await.unwrap().unwrap(),
        b"{\"tail\":3}"
    );
    assert!(read_line_bounded(&mut reader).await.unwrap().is_none());
}

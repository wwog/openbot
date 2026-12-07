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

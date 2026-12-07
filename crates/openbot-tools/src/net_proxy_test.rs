use super::*;

#[test]
fn allowlist_matches_exact_and_wildcard() {
    let allow = AllowList::new(vec![
        "example.com".to_owned(),
        "api.test:8443".to_owned(),
        "*.openai.org".to_owned(),
    ]);
    assert!(allow.allows("example.com", 443));
    assert!(!allow.allows("www.example.com", 443));
    assert!(allow.allows("api.test", 8443));
    assert!(allow.allows("api.openai.org", 443));
    assert!(!allow.allows("openai.org", 443));
    assert!(!allow.allows("evil-openai.org", 443));
}

#[tokio::test]
async fn connect_is_rejected_when_not_allowlisted() {
    let proxy = start(vec!["allowed.example".to_owned()])
        .await
        .expect("proxy");
    let mut client = TcpStream::connect(proxy.addr()).await.expect("connect");
    client
        .write_all(b"CONNECT blocked.example:443 HTTP/1.1\r\nHost: blocked.example\r\n\r\n")
        .await
        .expect("write");
    let mut response = Vec::new();
    client.read_to_end(&mut response).await.expect("read");
    let response = String::from_utf8_lossy(&response);
    assert!(response.starts_with("HTTP/1.1 403"), "{response}");
}

#[tokio::test]
async fn connect_tunnels_to_allowed_local_port() {
    let echo = TcpListener::bind("127.0.0.1:0").await.expect("echo");
    let echo_addr = echo.local_addr().expect("addr");
    let echo_task = tokio::spawn(async move {
        let (mut stream, _) = echo.accept().await.expect("accept");
        let mut buffer = [0_u8; 4];
        stream.read_exact(&mut buffer).await.expect("read");
        stream.write_all(&buffer).await.expect("write");
    });

    let proxy = start(vec!["127.0.0.1".to_owned()]).await.expect("proxy");
    let mut client = TcpStream::connect(proxy.addr()).await.expect("connect");
    client
        .write_all(
            format!(
                "CONNECT 127.0.0.1:{} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
                echo_addr.port()
            )
            .as_bytes(),
        )
        .await
        .expect("connect request");
    let mut response = Vec::new();
    let mut byte = [0_u8; 1];
    while !response.ends_with(b"\r\n\r\n") {
        client.read_exact(&mut byte).await.expect("header");
        response.push(byte[0]);
    }
    assert!(String::from_utf8_lossy(&response).starts_with("HTTP/1.1 200"));

    client.write_all(b"ping").await.expect("tunnel write");
    let mut echoed = [0_u8; 4];
    client.read_exact(&mut echoed).await.expect("tunnel read");
    assert_eq!(&echoed, b"ping");
    echo_task.await.expect("echo task");
}

#[tokio::test]
async fn plain_http_is_rewritten_to_origin_form() {
    let upstream = TcpListener::bind("127.0.0.1:0").await.expect("upstream");
    let upstream_addr = upstream.local_addr().expect("addr");
    let upstream_task = tokio::spawn(async move {
        let (mut stream, _) = upstream.accept().await.expect("accept");
        let mut request = Vec::new();
        let mut buffer = [0_u8; 1024];
        while !request.ends_with(b"\r\n\r\n") {
            let read = stream.read(&mut buffer).await.expect("read");
            assert!(read > 0);
            request.extend_from_slice(&buffer[..read]);
        }
        let request = String::from_utf8_lossy(&request);
        assert!(request.starts_with("GET /hello HTTP/1.1"), "{request}");
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .await
            .expect("write");
    });

    let proxy = start(vec!["127.0.0.1".to_owned()]).await.expect("proxy");
    let mut client = TcpStream::connect(proxy.addr()).await.expect("connect");
    client
        .write_all(
            format!(
                "GET http://127.0.0.1:{}/hello HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nProxy-Connection: keep-alive\r\n\r\n",
                upstream_addr.port(),
                upstream_addr.port()
            )
            .as_bytes(),
        )
        .await
        .expect("request");
    let mut response = Vec::new();
    client.read_to_end(&mut response).await.expect("response");
    let response = String::from_utf8_lossy(&response);
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.ends_with("ok"));
    upstream_task.await.expect("upstream task");
}

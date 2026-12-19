use std::{net::SocketAddr, time::Duration};

use hotaru_core::{
    app::server::Server,
    executable::{ProtocolEntryBuilder, def::Endpoint},
};
use hotaru_hyper::{
    Bytes, HyperAuto, HyperAutoContext, HyperH2, HyperH2Context, HyperHttpConfig, HyperResponse,
    HyperSafety,
};
use hotaru_io_tokio::{TcpStream as HotaruTcpStream, TcpTransport};
use hotaru_rt_tokio::TokioRuntime;
use http_body_util::{BodyExt, Empty, Full};
use hyper::{Request, StatusCode};
use hyper_util::rt::{TokioExecutor, TokioIo};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn serves_a_hotaru_endpoint_over_real_http2() {
    timeout(Duration::from_secs(5), check_http2())
        .await
        .expect("HTTP/2 request should complete");
}

async fn check_http2() {
    let app = Server::<TcpTransport, TokioRuntime>::new()
        .binding("127.0.0.1:0")
        .single_protocol(ProtocolEntryBuilder::new(HyperH2::server(
            HyperHttpConfig::default(),
        )))
        .build();

    app.insert(Endpoint::<HyperH2>::endpoint(
        "/",
        "index",
        |_context: &mut HyperH2Context| {
            Box::pin(async { HyperResponse::text("Hello over HTTP/2") })
        },
    ))
    .expect("register HTTP/2 endpoint");

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind test listener");
    let address = listener.local_addr().expect("read listener address");
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept test connection");
        app.handle_wire(HotaruTcpStream::new(stream));
    });

    let stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("connect HTTP/2 client");
    let io = TokioIo::new(stream);
    let (mut sender, connection) = hyper::client::conn::http2::Builder::new(TokioExecutor::new())
        .handshake(io)
        .await
        .expect("complete HTTP/2 handshake");
    let connection_task = tokio::spawn(connection);

    let request = Request::builder()
        .uri(format!("http://{address}/"))
        .body(Empty::<bytes::Bytes>::new())
        .expect("build HTTP/2 request");
    let response = sender
        .send_request(request)
        .await
        .expect("send HTTP/2 request");

    assert_eq!(response.status(), hyper::StatusCode::OK);
    assert_eq!(response.version(), hyper::Version::HTTP_2);
    let body = response
        .into_body()
        .collect()
        .await
        .expect("collect HTTP/2 response")
        .to_bytes();
    assert_eq!(body, "Hello over HTTP/2");

    drop(sender);
    connection_task.abort();
}

#[tokio::test]
async fn auto_shares_routes_and_keeps_http2_usable_after_rejected_streams() {
    let app = Server::<TcpTransport, TokioRuntime>::new()
        .binding("127.0.0.1:0")
        .single_protocol(ProtocolEntryBuilder::new(HyperAuto::server(
            HyperSafety::new().with_max_headers(2).with_max_body_size(4),
        )))
        .build();
    app.insert(Endpoint::<HyperAuto>::endpoint(
        "/hello/<id>",
        "hello",
        |ctx: &mut HyperAutoContext| {
            let id = ctx.param("id").unwrap();
            let version = ctx.request().version();
            Box::pin(async move { format!("{id} over {version:?}") })
        },
    ))
    .unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        for _ in 0..2 {
            let (stream, _) = listener.accept().await.unwrap();
            app.clone().handle_wire(HotaruTcpStream::new(stream));
        }
    });

    timeout(Duration::from_secs(5), async {
        check_fragmented_post(address).await;
        check_http2_limits(address).await;
    })
    .await
    .expect("both protocols should complete");
}

async fn check_fragmented_post(address: SocketAddr) {
    let mut first = TcpStream::connect(address).await.unwrap();
    first.write_all(b"P").await.unwrap();
    tokio::task::yield_now().await;
    first
        .write_all(b"OST /hello/one HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut reply = String::new();
    first.read_to_string(&mut reply).await.unwrap();
    assert!(reply.ends_with("one over HTTP/1.1"), "{reply}");
}

async fn check_http2_limits(address: SocketAddr) {
    let second = TcpStream::connect(address).await.unwrap();
    let (mut sender, connection) = hyper::client::conn::http2::Builder::new(TokioExecutor::new())
        .handshake(TokioIo::new(second))
        .await
        .unwrap();
    let task = tokio::spawn(connection);
    let request = || {
        Request::builder()
            .method("POST")
            .uri(format!("http://{address}/hello/two"))
    };
    let big_headers = request()
        .header("x-a", "1")
        .header("x-b", "2")
        .header("x-c", "3")
        .body(Full::new(Bytes::new()))
        .unwrap();
    let big_body = request()
        .body(Full::new(Bytes::from_static(b"12345")))
        .unwrap();
    let valid = request()
        .body(Full::new(Bytes::from_static(b"1234")))
        .unwrap();
    for (request, expected) in [
        (big_headers, StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE),
        (big_body, StatusCode::PAYLOAD_TOO_LARGE),
        (valid, StatusCode::OK),
    ] {
        let response = sender.send_request(request).await.unwrap();
        assert_eq!(response.status(), expected);
        assert_eq!(response.version(), hyper::Version::HTTP_2);
        assert!(!response.headers().contains_key("connection"));
        let body = response.into_body().collect().await.unwrap().to_bytes();
        if expected == StatusCode::OK {
            assert_eq!(body, "two over HTTP/2.0");
        }
    }
    task.abort();
}

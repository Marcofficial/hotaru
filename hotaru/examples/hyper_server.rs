//! Run with `cargo run -p hotaru --features hyper --example hyper_server`.
//! Both HTTP/1 and cleartext HTTP/2 prior knowledge use the same route.

use hotaru::hyper::{HyperAuto, text_response};
use hotaru::prelude::*;

LServer!(
    APP = Server::new()
        .binding("127.0.0.1:38081")
        .single_protocol(ProtocolBuilder::new(HyperAuto::default()))
        .build()
);

endpoint! {
    APP.url("/"),
    pub index<HyperAuto> {
        text_response("Hello from Hotaru + Hyper!\n")
    }
}

fn main() {
    run_server!(APP);
}

#[tokio::test]
async fn registers_hyper_endpoint() {
    let response = APP
        .request_fn::<HyperAuto>("index", Default::default())
        .await
        .expect("registered endpoint")
        .expect("successful response");
    assert_eq!(response.as_inner().status(), hotaru::hyper::StatusCode::OK);
    assert_eq!(
        response.headers()["content-type"],
        "text/plain; charset=utf-8"
    );
}

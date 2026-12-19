# hotaru_hyper

Hyper handles HTTP parsing, framing and connections. Hotaru handles route
registration, middleware and endpoint execution. This crate targets Tokio TCP
on `std` and can run independently of `hotaru_http`.

## Run the example

From the workspace root, run the [Hotaru example](../hotaru/examples/hyper_server.rs).

```sh
cargo run -p hotaru --features hyper --example hyper_server
```

In another terminal, try both versions on the same port. The second command
requires a curl build with HTTP/2 support.

```sh
curl --http1.1 -i http://127.0.0.1:38081/
curl --http2-prior-knowledge -i http://127.0.0.1:38081/
```

The optional `hyper` feature exposes `hotaru::hyper` and enables Tokio.
To use the example without the native HTTP stack, pass
`--no-default-features --features hyper,trans,auto-reg`. For manual route
registration see [the standalone HTTP/1 example](examples/http1_server.rs).

## Choose one protocol per HTTP listener

| Protocol | Endpoint context | Accepted connections |
| --- | --- | --- |
| `HyperAuto` | `HyperAutoContext` | HTTP/1 and prior-knowledge HTTP/2 with shared routes |
| `HyperH1` | `HyperH1Context` | HTTP/1 only |
| `HyperH2` | `HyperH2Context` | Prior-knowledge HTTP/2 only |

Use `.single_protocol(ProtocolBuilder::new(HyperAuto::default()))` for a
shared listener. Register endpoints under `HyperAuto` and read the negotiated
version with `ctx.request().version()`. The adapter waits for enough bytes to
distinguish a fragmented HTTP/2 preface from an HTTP/1 method such as POST.

Registering `HyperH1` and `HyperH2` separately on one listener leaves the
choice to Hotaru's first-match detector, where a single `P` matches both.
Native HTTP/1 and Hyper HTTP/1 also match the same traffic. Give competing
handlers separate listeners.

## Limits

`HyperAuto::server(HyperSafety::new().with_max_body_size(65_536))` sets
a 64 KiB body limit. The same configuration works with `HyperH1` and `HyperH2`.

| Setting | Default | Scope |
| --- | --- | --- |
| `max_body_size` | 2 MiB | Per request, including chunked uploads |
| `body_read_timeout` | 30 s | Total time to buffer each body |
| `max_headers` | 100 | HTTP/1 parser or HTTP/2 regular header fields after decoding |
| `max_header_size` | 32 KiB | HTTP/1 request head or HTTP/2 header list size |
| `header_read_timeout` | 30 s | Protocol detection in this adapter and HTTP/1 header reads |
| `keep_alive` | true | HTTP/1 connection reuse |

An endpoint can override body size and body read timeout by storing
`HyperSafety` in its `ParamsClone` configuration. Other settings apply to the
listener. Exceeding the body limit returns 413. Incomplete uploads that exceed
the time budget return 408. Neither reaches the endpoint. HTTP/2 streams share
a connection but have independent body budgets. The header timeout does not
cover later HTTP/2 frames. To bound total connection lifetime, use Hotaru's
`max_connection_time` on the server builder.

## Current scope

- Server-side cleartext TCP only. Client operations return `Unsupported`.
- HTTP/2 requires prior knowledge. TLS/ALPN, HTTP/1 Upgrade and HTTP/3 are unsupported.
- Both requests and responses are buffered. Streaming is unsupported.
- Hyper has its own request, response, context and safety types. Native
  `HttpSafety` rules and `htmstd` middleware specific to `HttpContext` do not
  carry over. Check allowed methods and content types in Hyper handlers or middleware.

## Checks

```sh
cargo test -p hotaru_hyper --all-targets
cargo test -p hotaru --no-default-features --features hyper,trans,auto-reg --example hyper_server
cargo clippy -p hotaru_hyper --all-targets --no-deps -- -D warnings
```

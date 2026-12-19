use core::time::Duration;
use std::sync::Arc;

use hotaru_core::app::common::RuntimeConfig;
use hotaru_core::connection::{ConnStream, HotaruRead, HotaruWrite, TransportSpec};
use hotaru_core::protocol::{Channel, CtxError, Protocol, ProtocolFlow, ProtocolRole};
use hotaru_core::url::UrlRoot;
use hotaru_io_tokio::{TcpStream as HotaruTcpStream, TcpTransport};
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use tokio::io::{AsyncReadExt, join};
use tokio::time::timeout;

use crate::channel::HyperChannel;
use crate::context::HyperContext;
use crate::error::HyperHttpError;
use crate::io::{HTTP2_PREFACE, sniff_http2};
use crate::protocol::dispatch::{dispatch, parse_http_path};
use crate::safety::{HyperHttpConfig, HyperSafety};

const HTTP1_METHOD_PREFIXES: &[&[u8]] = &[
    b"GET ",
    b"POST ",
    b"PUT ",
    b"DELETE ",
    b"HEAD ",
    b"OPTIONS ",
    b"PATCH ",
    b"CONNECT ",
    b"TRACE ",
];

/// HTTP/1 and prior-knowledge HTTP/2 on the same TCP listener and route tree.
pub type HyperAuto = HyperProtocol<0>;
/// HTTP/1 only.
pub type HyperHttp1Protocol = HyperProtocol<1>;
/// Cleartext prior-knowledge HTTP/2 only.
pub type HyperHttp2Protocol = HyperProtocol<2>;
pub type HyperH1 = HyperHttp1Protocol;
pub type HyperH2 = HyperHttp2Protocol;

#[derive(Debug, Clone, Default)]
pub struct HyperProtocol<const VERSION: u8> {
    safety: Arc<HyperSafety>,
}

impl<const VERSION: u8> HyperProtocol<VERSION> {
    pub fn server(config: HyperHttpConfig) -> Self {
        Self {
            safety: Arc::new(config),
        }
    }

    pub fn config(&self) -> &HyperHttpConfig {
        &self.safety
    }

    pub fn safety(&self) -> &HyperSafety {
        &self.safety
    }
}

impl<const VERSION: u8> Protocol for HyperProtocol<VERSION> {
    type Wire = HotaruTcpStream;
    type TS = TcpTransport;
    type Channel = HyperChannel<VERSION>;
    type Stream = ();
    type Message = ();
    type Context = HyperContext<VERSION>;

    fn name(&self) -> &'static str {
        match VERSION {
            1 => "hotaru-hyper/http1",
            2 => "hotaru-hyper/http2",
            _ => "hotaru-hyper/auto",
        }
    }

    fn role(&self) -> ProtocolRole {
        ProtocolRole::Server
    }

    fn default_connection_timeout(&self) -> Option<Duration> {
        None
    }

    fn lit_parser(input: &str) -> Vec<&str> {
        parse_http_path(input)
    }

    fn detect(initial_bytes: &[u8]) -> bool {
        let matches =
            |prefix: &[u8]| prefix.starts_with(initial_bytes) || initial_bytes.starts_with(prefix);
        !initial_bytes.is_empty()
            && ((VERSION != 1 && matches(HTTP2_PREFACE))
                || (VERSION != 2 && HTTP1_METHOD_PREFIXES.iter().any(|prefix| matches(prefix))))
    }

    fn open_channel(
        self,
        reader: <<<Self::TS as TransportSpec>::Wire as ConnStream>::ReadHalf as HotaruRead>::Buffered,
        writer: <<<Self::TS as TransportSpec>::Wire as ConnStream>::WriteHalf as HotaruWrite>::Buffered,
        meta: <<Self::TS as TransportSpec>::Wire as ConnStream>::Meta,
    ) -> Self::Channel {
        HyperChannel::new(reader.into_inner(), writer.into_inner(), meta, self.safety)
    }

    async fn handle(
        channel: &Self::Channel,
        runtime: Arc<RuntimeConfig>,
        root: Arc<UrlRoot<Self::Context, Self::TS>>,
    ) -> Result<ProtocolFlow, CtxError<Self>> {
        let (mut reader, writer) = channel.take_io()?;
        let safety = channel.safety();
        let (http2, prefix) = if VERSION == 1 {
            (false, &[][..])
        } else {
            timeout(safety.header_read_timeout(), sniff_http2(&mut reader))
                .await
                .map_err(|_| std::io::Error::from(std::io::ErrorKind::TimedOut))??
        };
        // Keep Hotaru's existing buffered reader, including any bytes read by
        // multi-protocol detection. A dedicated HTTP/2 listener never downgrades.
        let io = TokioIo::new(join(prefix.chain(reader), writer));
        let service_channel = channel.clone();
        let service = service_fn(move |request| {
            dispatch(
                request,
                service_channel.clone(),
                runtime.clone(),
                root.clone(),
            )
        });

        let result = if VERSION == 2 || http2 {
            hyper::server::conn::http2::Builder::new(TokioExecutor::new())
                .max_header_list_size(safety.max_header_size().try_into().unwrap_or(u32::MAX))
                .serve_connection(io, service)
                .await
        } else {
            hyper::server::conn::http1::Builder::new()
                .keep_alive(safety.keep_alive())
                .max_headers(safety.max_headers())
                .max_header_size(safety.max_header_size())
                .header_read_timeout(safety.header_read_timeout())
                .timer(TokioTimer::new())
                .serve_connection(io, service)
                .await
        };
        channel.close();
        result?;
        Ok(ProtocolFlow::Close)
    }

    async fn acquire_channel(
        &self,
        _runtime: &Arc<RuntimeConfig>,
        _outbound: Arc<<Self::TS as TransportSpec>::Outbound>,
    ) -> Result<Self::Channel, CtxError<Self>> {
        Err(HyperHttpError::Unsupported("Hyper client channels"))
    }

    async fn send(_ctx: Self::Context) -> Result<Self::Context, CtxError<Self>> {
        Err(HyperHttpError::Unsupported("Hyper client send"))
    }

    fn install_channel(ctx: &mut Self::Context, channel: Self::Channel) {
        ctx.install_channel(channel);
    }
}

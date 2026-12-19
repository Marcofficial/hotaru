use core::convert::Infallible;
use std::sync::Arc;

use hotaru_core::app::common::RuntimeConfig;
use hotaru_core::protocol::RequestContext;
use hotaru_core::url::UrlRoot;
use hotaru_io_tokio::TcpTransport;
use http_body_util::{BodyExt, Limited};
use hyper::body::{Body, Incoming};
use hyper::{Request, Response, StatusCode};
use tokio::time::timeout;

use crate::channel::HyperChannel;
use crate::context::HyperContext;
use crate::error::HyperHttpError;
use crate::message::{HyperRequest, HyperResponse};
use crate::response::response_templates;
use crate::safety::HyperSafety;

pub(super) async fn dispatch<const VERSION: u8>(
    request: Request<Incoming>,
    channel: HyperChannel<VERSION>,
    runtime: Arc<RuntimeConfig>,
    root: Arc<UrlRoot<HyperContext<VERSION>, TcpTransport>>,
) -> Result<Response<http_body_util::Full<bytes::Bytes>>, Infallible> {
    let version = request.version();
    let response = run(request, channel, runtime, root)
        .await
        .unwrap_or_else(|error| response_templates::error_response(&error, version));
    Ok(response.into_inner())
}

async fn run<const VERSION: u8>(
    request: Request<Incoming>,
    channel: HyperChannel<VERSION>,
    runtime: Arc<RuntimeConfig>,
    root: Arc<UrlRoot<HyperContext<VERSION>, TcpTransport>>,
) -> Result<HyperResponse, HyperHttpError> {
    // Hyper's HTTP/2 builder limits list size in bytes, not field count.
    if request.headers().len() > channel.safety().max_headers() {
        return Err(StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE.into());
    }

    let endpoint = root.walk_str(request.uri().path()).await;
    let mut safety = channel.safety().clone();
    if let Some(route_safety) = endpoint
        .as_ref()
        .and_then(|node| node.get_params::<HyperSafety>())
    {
        safety.apply_route(&route_safety);
    }

    let (parts, incoming) = request.into_parts();
    let limit = safety.max_body_size();
    // Avoid sending 100 Continue for an upload we already know cannot fit.
    // Chunked and HTTP/2 requests still need the running byte limit below.
    if incoming.size_hint().lower() > limit as u64 {
        return Err(HyperHttpError::BodyTooLarge);
    }
    let body = timeout(
        safety.body_read_timeout(),
        Limited::new(incoming, limit).collect(),
    )
    .await
    .map_err(|_| HyperHttpError::BodyTimeout)?
    .map_err(|error| {
        if error.is::<http_body_util::LengthLimitError>() {
            HyperHttpError::BodyTooLarge
        } else {
            HyperHttpError::BadRequest
        }
    })?
    .to_bytes();

    let endpoint = endpoint.ok_or_else(|| HyperHttpError::NoRoute(parts.uri.path().to_owned()))?;
    let request = HyperRequest::new(Request::from_parts(parts, body));
    let context = HyperContext::new_server(runtime, endpoint.clone(), request, channel, safety);
    Ok(endpoint.run(context).await?.into_response())
}

pub(super) fn parse_http_path(input: &str) -> Vec<&str> {
    if input.is_empty() {
        Vec::new()
    } else {
        input.split('/').collect()
    }
}

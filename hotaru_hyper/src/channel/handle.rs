use core::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use hotaru_core::connection::ConnMeta;
use hotaru_core::protocol::Channel;
use hotaru_io_tokio::TcpMeta;

use crate::error::HyperHttpError;
use crate::io::{TcpReader, TcpWriter};
use crate::safety::HyperSafety;

/// Cheap, cloneable handle to one Hyper-owned TCP connection.
#[derive(Clone)]
pub struct HyperChannel<const VERSION: u8> {
    inner: Arc<Connection>,
}

struct Connection {
    io: Mutex<Option<(TcpReader, TcpWriter)>>,
    open: AtomicBool,
    safety: Arc<HyperSafety>,
    local_addr: Option<core::net::SocketAddr>,
    remote_addr: Option<core::net::SocketAddr>,
}

impl<const VERSION: u8> HyperChannel<VERSION> {
    pub(crate) fn new(
        reader: TcpReader,
        writer: TcpWriter,
        meta: TcpMeta,
        safety: Arc<HyperSafety>,
    ) -> Self {
        Self {
            inner: Arc::new(Connection {
                io: Mutex::new(Some((reader, writer))),
                open: AtomicBool::new(true),
                safety,
                local_addr: meta.local_addr(),
                remote_addr: meta.remote_addr(),
            }),
        }
    }

    pub(crate) fn take_io(&self) -> Result<(TcpReader, TcpWriter), HyperHttpError> {
        self.inner
            .io
            .lock()
            .map_err(|_| HyperHttpError::ChannelPoisoned)?
            .take()
            .ok_or(HyperHttpError::ChannelAlreadyTaken)
    }

    pub fn local_addr(&self) -> Option<core::net::SocketAddr> {
        self.inner.local_addr
    }

    pub fn remote_addr(&self) -> Option<core::net::SocketAddr> {
        self.inner.remote_addr
    }

    pub fn safety(&self) -> &HyperSafety {
        &self.inner.safety
    }

    /// Backward-compatible name for the connection safety configuration.
    pub fn config(&self) -> &HyperSafety {
        self.safety()
    }
}

impl<const VERSION: u8> Channel for HyperChannel<VERSION> {
    fn is_open(&self) -> bool {
        self.inner.open.load(Ordering::Acquire)
    }

    fn close(&self) {
        self.inner.open.store(false, Ordering::Release);
    }
}

use tokio::io::{AsyncBufRead, AsyncBufReadExt, BufReader, BufWriter, ReadHalf, WriteHalf};
use tokio::net::TcpStream;

pub(crate) type TcpReader = BufReader<ReadHalf<TcpStream>>;
pub(crate) type TcpWriter = BufWriter<WriteHalf<TcpStream>>;

pub(crate) const HTTP2_PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";

/// Return the detected version and the exact prefix to replay before the reader.
/// Usually the first buffer decides and nothing is consumed. Only consume bytes
/// that matched the preface when we need another read to resolve ambiguity.
pub(crate) async fn sniff_http2(
    reader: &mut (impl AsyncBufRead + Unpin),
) -> std::io::Result<(bool, &'static [u8])> {
    let mut matched = 0;
    loop {
        let buf = reader.fill_buf().await?;
        let remaining = &HTTP2_PREFACE[matched..];
        if buf.is_empty() || buf.len() >= remaining.len() || !remaining.starts_with(buf) {
            return Ok((buf.starts_with(remaining), &HTTP2_PREFACE[..matched]));
        }
        let len = buf.len();
        reader.consume(len);
        matched += len;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;

    #[tokio::test]
    async fn detection_replays_every_fragment_even_after_a_partial_match() {
        for (input, is_h2) in [
            (HTTP2_PREFACE, true),
            (&b"POST / HTTP/1.1\r\n\r\n"[..], false),
            (b"PRI * HTTP/2.0\r\n", false),
            (b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\nmore", true),
        ] {
            for size in 1..=input.len() {
                let mut reader = BufReader::with_capacity(size, input);
                let (detected, prefix) = sniff_http2(&mut reader).await.unwrap();
                assert_eq!(detected, is_h2);
                let mut replay = Vec::new();
                prefix.chain(reader).read_to_end(&mut replay).await.unwrap();
                assert_eq!(replay, input);
            }
        }
    }
}

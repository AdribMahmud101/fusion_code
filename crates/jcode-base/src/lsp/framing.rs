//! Content-Length framing for the Language Server Protocol.
//!
//! LSP transports JSON-RPC messages with HTTP-style headers:
//!
//! ```text
//! Content-Length: <bytes>\r\n\r\n<exactly N bytes of JSON>
//! ```
//!
//! This is intentionally **not** the newline-delimited framing used by the MCP
//! client (`crates/mcp`): messages may legally contain newlines and must be
//! read byte-exactly. The reader buffers across chunk boundaries, so a message
//! may be split across reads (and multiple messages may arrive in one read)
//! without loss or corruption.
//!
//! Every parse failure is treated as a protocol error (fail the connection)
//! rather than silently skipping bytes: a malformed header from a language
//! server is not something we can recover from.

use bytes::{Buf, BytesMut};
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Upper bound on a single header block. Guards against a misbehaving server
/// that never terminates its headers (memory DoS).
pub const MAX_HEADER_BYTES: usize = 8 * 1024;
/// Upper bound on a single message body. Guards against a server claiming an
/// absurd Content-Length and forcing a giant allocation.
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;

/// A Content-Length framed message reader over an async byte stream.
pub struct FramedReader<R> {
    inner: R,
    buf: BytesMut,
}

impl<R> FramedReader<R> {
    pub fn new(inner: R) -> Self {
        Self {
            inner,
            buf: BytesMut::with_capacity(8 * 1024),
        }
    }

    /// Consume the reader, returning the underlying stream.
    pub fn into_inner(self) -> R {
        self.inner
    }
}

impl<R: AsyncRead + Unpin> FramedReader<R> {
    /// Read the next message body, or `None` on a clean EOF between messages.
    ///
    /// EOF in the middle of a message (header or body) is an error.
    pub async fn read_message(&mut self) -> io::Result<Option<Vec<u8>>> {
        loop {
            if let Some(body) = self.try_read_message()? {
                return Ok(Some(body));
            }
            self.buf.reserve(8 * 1024);
            let n = self.inner.read_buf(&mut self.buf).await?;
            if n == 0 {
                if self.buf.is_empty() {
                    return Ok(None);
                }
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "connection closed in the middle of a message",
                ));
            }
        }
    }

    /// Attempt to decode one complete message from the buffer. Returns `Ok(None)`
    /// when more bytes are needed.
    fn try_read_message(&mut self) -> io::Result<Option<Vec<u8>>> {
        let body_start = match find_header_end(&self.buf) {
            Some(pos) => pos,
            None => {
                // No terminator yet. If the buffer already exceeds the header cap,
                // the server will never produce a valid message.
                if self.buf.len() >= MAX_HEADER_BYTES {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!(
                            "LSP header exceeds {MAX_HEADER_BYTES} bytes without a terminator"
                        ),
                    ));
                }
                return Ok(None);
            }
        };

        let header = &self.buf[..body_start];
        let content_length = parse_content_length(header)?;

        if content_length > MAX_MESSAGE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "LSP Content-Length {content_length} exceeds the {MAX_MESSAGE_BYTES} byte limit"
                ),
            ));
        }

        if self.buf.len() < body_start + content_length {
            // Partial body; need more bytes.
            return Ok(None);
        }

        let mut message = self.buf.split_to(body_start + content_length);
        message.advance(body_start);
        Ok(Some(message.to_vec()))
    }
}

/// Locate the end of the header block (start of the body). Accepts both the
/// spec-mandated CRLF terminator (`\r\n\r\n`) and the common LF-only variant
/// (`\n\n`). Returns the byte offset of the body, or `None` if the header is
/// not complete yet.
fn find_header_end(buf: &[u8]) -> Option<usize> {
    find_seq(buf, b"\r\n\r\n")
        .map(|pos| pos + 4)
        .or_else(|| find_seq(buf, b"\n\n").map(|pos| pos + 2))
}

/// Position of the first occurrence of `seq` in `buf`.
fn find_seq(buf: &[u8], seq: &[u8]) -> Option<usize> {
    if seq.is_empty() || seq.len() > buf.len() {
        return None;
    }
    buf.windows(seq.len())
        .position(|window| window == seq)
}

/// Parse `Content-Length` from a header block. The header is case-insensitive
/// per HTTP conventions and may contain other headers (e.g. `Content-Type`),
/// which are ignored. Missing or invalid `Content-Length` is a protocol error.
fn parse_content_length(header: &[u8]) -> io::Result<usize> {
    let header = std::str::from_utf8(header)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "header is not UTF-8"))?;

    for line in header.split(['\r', '\n']) {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            // Header lines without a colon are tolerated (HTTP allows them).
            continue;
        };
        if key.trim().eq_ignore_ascii_case("Content-Length") {
            let value = value.trim();
            let parsed = value.parse::<usize>().map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("invalid Content-Length value {value:?}"),
                )
            })?;
            return Ok(parsed);
        }
    }

    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "missing Content-Length header",
    ))
}

/// Write one Content-Length framed message.
pub async fn write_message<W: AsyncWrite + Unpin>(writer: &mut W, body: &[u8]) -> io::Result<()> {
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    writer.write_all(header.as_bytes()).await?;
    writer.write_all(body).await?;
    writer.flush().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncWriteExt, DuplexStream};
    use tokio::task::JoinHandle;

    /// A scripted byte-stream peer: one task writes the given bytes to the
    /// reader side in the given chunk sizes, then closes it.
    fn scripted_reader(chunks: Vec<Vec<u8>>, chunk_split: Option<usize>) -> (FramedReader<DuplexStream>, JoinHandle<()>) {
        let (a, b) = tokio::io::duplex(64 * 1024);
        let mut write = a;
        let split = chunk_split.unwrap_or(usize::MAX);
        let task = tokio::spawn(async move {
            for chunk in chunks {
                if chunk.len() <= split {
                    let _ = write.write_all(&chunk).await;
                } else {
                    let _ = write.write_all(&chunk[..split]).await;
                    let _ = write.write_all(&chunk[split..]).await;
                }
            }
            let _ = write.shutdown().await;
        });
        (FramedReader::new(b), task)
    }

    fn frame(body: &str) -> Vec<u8> {
        let mut out = format!("Content-Length: {}\r\n\r\n", body.as_bytes().len()).into_bytes();
        out.extend_from_slice(body.as_bytes());
        out
    }

    async fn read_all(mut reader: FramedReader<DuplexStream>, write_task: JoinHandle<()>) -> Vec<Vec<u8>> {
        let mut messages = Vec::new();
        while let Some(body) = reader.read_message().await.expect("read message") {
            messages.push(body);
        }
        write_task.await.expect("writer task");
        messages
    }

    #[tokio::test]
    async fn round_trip_via_write_message() {
        let (a, b) = tokio::io::duplex(64 * 1024);
        let mut write = a;
        let mut reader = FramedReader::new(b);
        tokio::spawn(async move {
            write_message(&mut write, br#"{"jsonrpc":"2.0","id":1}"#).await.unwrap();
            write.shutdown().await.unwrap();
        });
        let body = reader.read_message().await.unwrap().unwrap();
        assert_eq!(body, br#"{"jsonrpc":"2.0","id":1}"#);
        assert_eq!(reader.read_message().await.unwrap(), None);
    }

    #[tokio::test]
    async fn multiple_messages_in_one_read() {
        let msg1 = "{\"id\":1}".as_bytes().to_vec();
        let msg2 = "{\"id\":2,\"name\":\"héllo\"}".as_bytes().to_vec();
        let mut stream = frame(std::str::from_utf8(&msg1).unwrap());
        stream.extend(frame(std::str::from_utf8(&msg2).unwrap()));
        let (mut reader, task) = scripted_reader(vec![stream], None);
        let messages = read_all(reader, task).await;
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0], msg1);
        assert_eq!(messages[1], msg2);
    }

    #[tokio::test]
    async fn message_split_across_chunk_boundaries() {
        // The exact bug class we fixed in the DeepInfra SSE stream: a message
        // arriving in pieces must reassemble byte-exact, including multi-byte
        // UTF-8 split mid-sequence.
        let body = "{\"name\":\"héllo wörld\",\"ok\":true}";
        let bytes = frame(body);
        for split in 1..bytes.len() {
            let (mut reader, task) = scripted_reader(vec![bytes.clone()], Some(split));
            let messages = read_all(reader, task).await;
            assert_eq!(messages, vec![body.as_bytes()], "split at {split}");
        }
    }

    #[tokio::test]
    async fn header_split_across_reads() {
        let body = "{\"ok\":true}";
        let mut bytes = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
        bytes.extend_from_slice(body.as_bytes());
        // Feed one byte at a time.
        let (mut reader, task) = scripted_reader(bytes.into_iter().map(|b| vec![b]).collect(), None);
        let messages = read_all(reader, task).await;
        assert_eq!(messages, vec![body.as_bytes()]);
    }

    #[tokio::test]
    async fn lf_only_terminator_accepted() {
        let body = "{\"ok\":true}";
        let bytes = format!("Content-Length: {}\n\n{}", body.len(), body).into_bytes();
        let (mut reader, task) = scripted_reader(vec![bytes], None);
        let messages = read_all(reader, task).await;
        assert_eq!(messages, vec![body.as_bytes()]);
    }

    #[tokio::test]
    async fn header_keys_are_case_insensitive() {
        let body = "{\"ok\":true}";
        let bytes = format!("cOnTeNt-LeNgTh: {}\r\nContent-Type: application/vscode-jsonrpc; charset=utf-8\r\n\r\n{}", body.len(), body).into_bytes();
        let (reader, task) = scripted_reader(vec![bytes], None);
        let messages = read_all(reader, task).await;
        assert_eq!(messages, vec![body.as_bytes()]);
    }

    #[tokio::test]
    async fn missing_content_length_is_an_error() {
        let (mut reader, task) = scripted_reader(vec![b"Content-Type: application/json\r\n\r\n{}".to_vec()], None);
        let err = reader.read_message().await.expect_err("must error");
        assert!(err.to_string().contains("missing Content-Length"), "got {err}");
        task.await.unwrap();
    }

    #[tokio::test]
    async fn invalid_content_length_is_an_error() {
        let (mut reader, task) = scripted_reader(vec![b"Content-Length: NaN\r\n\r\n".to_vec()], None);
        let err = reader.read_message().await.expect_err("must error");
        assert!(err.to_string().contains("invalid Content-Length"), "got {err}");
        task.await.unwrap();
    }

    #[tokio::test]
    async fn oversized_content_length_rejected() {
        let bytes = format!("Content-Length: {}\r\n\r\n", MAX_MESSAGE_BYTES as u64 + 1).into_bytes();
        let (mut reader, task) = scripted_reader(vec![bytes], None);
        let err = reader.read_message().await.expect_err("must error");
        assert!(err.to_string().contains("exceeds"), "got {err}");
        task.await.unwrap();
    }

    #[tokio::test]
    async fn unterminated_header_rejected() {
        let (mut reader, task) = scripted_reader(vec![vec![b'X'; MAX_HEADER_BYTES + 1]], None);
        let err = reader.read_message().await.expect_err("must error");
        assert!(err.to_string().contains("exceeds"), "got {err}");
        task.await.unwrap();
    }

    #[tokio::test]
    async fn eof_mid_message_is_an_error() {
        let body = "{\"ok\":true}";
        let mut bytes = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
        bytes.extend_from_slice(&body.as_bytes()[..5]);
        let (mut reader, task) = scripted_reader(vec![bytes], None);
        let err = reader.read_message().await.expect_err("must error");
        assert!(err.kind() == io::ErrorKind::UnexpectedEof, "got {err}");
        task.await.unwrap();
    }

    #[tokio::test]
    async fn clean_eof_between_messages_returns_none() {
        let (mut reader, task) = scripted_reader(vec![Vec::new()], None);
        assert_eq!(reader.read_message().await.unwrap(), None);
        task.await.unwrap();
    }

    #[tokio::test]
    async fn utf8_multibyte_body_survives_round_trip() {
        let (a, b) = tokio::io::duplex(64 * 1024);
        let mut write = a;
        let mut reader = FramedReader::new(b);
        tokio::spawn(async move {
            let body = "{\"doc\":\"日本語テスト\"}";
            write_message(&mut write, body.as_bytes()).await.unwrap();
            write.shutdown().await.unwrap();
        });
        let body = reader.read_message().await.unwrap().unwrap();
        assert_eq!(std::str::from_utf8(&body).unwrap(), "{\"doc\":\"日本語テスト\"}");
    }
}
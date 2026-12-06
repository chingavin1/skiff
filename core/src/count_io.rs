//! Byte-counting IO wrappers used by adapters to report transfer progress.
//!
//! `on_bytes` returns `false` to abort the transfer: the wrapper then answers
//! `ErrorKind::BrokenPipe` ("transfer cancelled"), which `tokio::io::copy`
//! propagates immediately. It must NOT be `ErrorKind::Interrupted`: tokio's
//! copy()/write_all() retry Interrupted forever (verified in tokio 1.54
//! source), which would silently swallow the abort. This is how cancellation
//! reaches a transfer mid-flight (pause = cancel + re-issue with resume,
//! which the adapters detect from the partial file).

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// Wraps a writer and invokes `on_bytes` with the number of bytes written on
/// each successful write. Returning `false` aborts with `BrokenPipe`.
pub struct CountingWriter<W, F> {
    inner: W,
    on_bytes: F,
}

impl<W, F> CountingWriter<W, F> {
    pub fn new(inner: W, on_bytes: F) -> Self {
        Self { inner, on_bytes }
    }
}

impl<W: AsyncWrite + Unpin, F: FnMut(u64) -> bool + Unpin> AsyncWrite for CountingWriter<W, F> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        match Pin::new(&mut this.inner).poll_write(cx, buf) {
            Poll::Ready(Ok(n)) => {
                if (this.on_bytes)(n as u64) {
                    Poll::Ready(Ok(n))
                } else {
                    Poll::Ready(Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "transfer cancelled",
                )))
                }
            }
            other => other,
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        Pin::new(&mut this.inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        Pin::new(&mut this.inner).poll_shutdown(cx)
    }
}

/// Wraps a reader and invokes `on_bytes` with the number of bytes read on
/// each successful read. Returning `false` aborts with `BrokenPipe`.
pub struct CountingReader<R, F> {
    inner: R,
    on_bytes: F,
}

impl<R, F> CountingReader<R, F> {
    pub fn new(inner: R, on_bytes: F) -> Self {
        Self { inner, on_bytes }
    }
}

impl<R: AsyncRead + Unpin, F: FnMut(u64) -> bool + Unpin> AsyncRead for CountingReader<R, F> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        match Pin::new(&mut this.inner).poll_read(cx, buf) {
            Poll::Ready(Ok(())) => {
                let read = buf.filled().len() - before;
                if (this.on_bytes)(read as u64) {
                    Poll::Ready(Ok(()))
                } else {
                    Poll::Ready(Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "transfer cancelled",
                )))
                }
            }
            other => other,
        }
    }
}

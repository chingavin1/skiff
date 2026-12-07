//! Outbound proxy tunnels (M3-5).
//!
//! SOCKS5 goes through `tokio-socks`; HTTP CONNECT is hand-rolled (a few
//! lines, no extra dependency). FTP is deliberately NOT tunneled: suppaftp
//! opens its data channels itself with no hook, so a control-only tunnel
//! would silently bypass the proxy for the actual transfer bytes.

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::proto::{ProtoError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyKind {
    Socks5,
    Http,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyConfig {
    pub kind: ProxyKind,
    pub host: String,
    pub port: u16,
}

impl ProxyConfig {
    /// Parse `socks5://host[:port]` or `http://host[:port]`; default ports
    /// 1080 (SOCKS5) / 8080 (HTTP CONNECT). `socks5h` is accepted as an
    /// alias (remote DNS is what we do anyway — the target is resolved by
    /// the proxy side of the tunnel).
    pub fn parse(s: &str) -> std::result::Result<Self, String> {
        let (scheme, rest) = s.split_once("://").ok_or(
            "proxy must look like socks5://host:port or http://host:port",
        )?;
        let (host, port) = match rest.rsplit_once(':') {
            Some((h, p)) => (
                h,
                p.parse::<u16>()
                    .map_err(|_| format!("bad proxy port: {p}"))?,
            ),
            None => (rest, 0),
        };
        if host.is_empty() {
            return Err("proxy host is empty".into());
        }
        let kind = match scheme.to_ascii_lowercase().as_str() {
            "socks5" | "socks5h" => ProxyKind::Socks5,
            "http" | "https" => ProxyKind::Http,
            other => return Err(format!("unsupported proxy scheme: {other}")),
        };
        let port = if port == 0 {
            match kind {
                ProxyKind::Socks5 => 1080,
                ProxyKind::Http => 8080,
            }
        } else {
            port
        };
        Ok(Self {
            kind,
            host: host.to_string(),
            port,
        })
    }

    /// reqwest proxy-URL form (used by the WebDAV adapter).
    pub fn reqwest_url(&self) -> String {
        let scheme = match self.kind {
            ProxyKind::Socks5 => "socks5",
            ProxyKind::Http => "http",
        };
        format!("{scheme}://{}:{}", self.host, self.port)
    }

    /// Open a TCP connection to `dest_host:dest_port` through the proxy,
    /// with a 15 s setup timeout.
    pub async fn tunnel(&self, dest_host: &str, dest_port: u16) -> Result<TcpStream> {
        let fut = async {
            match self.kind {
                ProxyKind::Socks5 => {
                    let sock = tokio_socks::tcp::Socks5Stream::connect(
                        (self.host.as_str(), self.port),
                        (dest_host, dest_port),
                    )
                    .await
                    .map_err(|e| ProtoError::Protocol(format!("socks5 proxy: {e}")))?;
                    Ok(sock.into_inner())
                }
                ProxyKind::Http => {
                    let mut stream = TcpStream::connect((self.host.as_str(), self.port))
                        .await
                        .map_err(|e| {
                            ProtoError::Protocol(format!("http proxy connect: {e}"))
                        })?;
                    let target = format!("{dest_host}:{dest_port}");
                    let req = format!(
                        "CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n"
                    );
                    stream.write_all(req.as_bytes()).await.map_err(|e| {
                        ProtoError::Protocol(format!("http proxy write: {e}"))
                    })?;
                    // Read the response head byte-wise up to the blank line.
                    let mut buf = Vec::new();
                    let mut byte = [0u8; 1];
                    while !buf.ends_with(b"\r\n\r\n") {
                        let n = stream.read(&mut byte).await.map_err(|e| {
                            ProtoError::Protocol(format!("http proxy read: {e}"))
                        })?;
                        if n == 0 {
                            return Err(ProtoError::Protocol(
                                "http proxy closed before CONNECT response".to_string(),
                            ));
                        }
                        buf.push(byte[0]);
                        if buf.len() > 8192 {
                            return Err(ProtoError::Protocol(
                                "http proxy response head too large".to_string(),
                            ));
                        }
                    }
                    let head = String::from_utf8_lossy(&buf);
                    let status: u16 = head
                        .split_whitespace()
                        .nth(1)
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                    if !(200..300).contains(&status) {
                        return Err(ProtoError::Protocol(format!(
                            "http proxy refused CONNECT: {status}"
                        )));
                    }
                    Ok(stream)
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(15), fut)
            .await
            .map_err(|_| {
                ProtoError::Protocol("proxy tunnel timed out after 15s".to_string())
            })?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_socks5_with_port() {
        let p = ProxyConfig::parse("socks5://127.0.0.1:1080").unwrap();
        assert_eq!(p.kind, ProxyKind::Socks5);
        assert_eq!((p.host.as_str(), p.port), ("127.0.0.1", 1080));
    }

    #[test]
    fn parse_defaults_and_aliases() {
        let p = ProxyConfig::parse("socks5://proxy.lan").unwrap();
        assert_eq!(p.port, 1080);
        let p = ProxyConfig::parse("socks5h://proxy.lan:1080").unwrap();
        assert_eq!(p.kind, ProxyKind::Socks5);
        let p = ProxyConfig::parse("http://proxy.lan").unwrap();
        assert_eq!(p.port, 8080);
        assert_eq!(p.kind, ProxyKind::Http);
    }

    #[test]
    fn parse_rejects_junk() {
        assert!(ProxyConfig::parse("nonsense").is_err());
        assert!(ProxyConfig::parse("ftp://h:21").is_err());
        assert!(ProxyConfig::parse("socks5://h:notaport").is_err());
        assert!(ProxyConfig::parse("socks5://:1080").is_err());
    }

    #[test]
    fn reqwest_url_form() {
        let p = ProxyConfig::parse("socks5h://10.0.0.1:1080").unwrap();
        assert_eq!(p.reqwest_url(), "socks5://10.0.0.1:1080");
    }
}

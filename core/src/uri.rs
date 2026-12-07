//! `skiff://` URI scheme — M7.1 OS integration (protocol activation + shell
//! context menus).
//!
//! Accepted forms (query values are percent-encoded):
//!
//! ```text
//! skiff://connect?proto=sftp&host=nas.example&port=22&user=alice&path=/data&label=Work
//! skiff://local?path=/home/alice/Downloads
//! ```
//!
//! `connect` pre-fills the connect dialog (secrets never travel in URIs —
//! there is no password parameter); `local` focuses the local pane on a path
//! (shell "Open with Skiff" actions). Parsing lives in core so the CLI and
//! tests can reuse it; the Tauri layer only forwards the parsed
//! [`SkiffIntent`] to the UI.

use std::collections::HashMap;

use serde::Serialize;

/// Protocols Skiff can activate (same set as the connect dialog).
pub const PROTOCOLS: [&str; 4] = ["ftp", "sftp", "webdav", "smb"];

/// A parsed `skiff://` activation request. Serde-tagged on `kind` so the
/// Tauri event/command payload is directly consumable by the Svelte UI.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum SkiffIntent {
    /// `skiff://connect?...` — open the connect dialog pre-filled.
    Connect {
        proto: String,
        host: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        port: Option<u16>,
        #[serde(skip_serializing_if = "Option::is_none")]
        user: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    /// `skiff://local?path=/abs` — focus the local pane on `path`.
    Local { path: String },
}

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum UriError {
    #[error("not a skiff:// URI")]
    BadScheme,
    #[error("unknown skiff action: {0}")]
    BadAction(String),
    #[error("missing required parameter: {0}")]
    Missing(&'static str),
    #[error("unknown protocol: {0}")]
    BadProto(String),
    #[error("invalid port: {0}")]
    BadPort(String),
    #[error("path must be absolute")]
    RelativePath,
}

/// Parse a `skiff://` URI. Unknown query parameters are ignored so the
/// scheme can grow without breaking older senders.
pub fn parse_uri(uri: &str) -> Result<SkiffIntent, UriError> {
    let rest = uri
        .strip_prefix("skiff://")
        .or_else(|| uri.strip_prefix("SKIFF://"))
        .ok_or(UriError::BadScheme)?;
    let (action, query) = match rest.find('?') {
        Some(i) => (&rest[..i], &rest[i + 1..]),
        None => (rest, ""),
    };
    let params = parse_query(query);
    match action {
        "connect" => {
            let proto = params.get("proto").ok_or(UriError::Missing("proto"))?;
            if !PROTOCOLS.contains(&proto.as_str()) {
                return Err(UriError::BadProto(proto.clone()));
            }
            let host = params
                .get("host")
                .filter(|h| !h.is_empty())
                .ok_or(UriError::Missing("host"))?;
            let port = match params.get("port") {
                None => None,
                Some(p) => Some(p.parse().map_err(|_| UriError::BadPort(p.clone()))?),
            };
            Ok(SkiffIntent::Connect {
                proto: proto.clone(),
                host: host.clone(),
                port,
                user: params.get("user").cloned(),
                path: params.get("path").cloned(),
                label: params.get("label").cloned(),
            })
        }
        "local" => {
            let path = params.get("path").ok_or(UriError::Missing("path"))?;
            if !path.starts_with('/') {
                return Err(UriError::RelativePath);
            }
            Ok(SkiffIntent::Local { path: path.clone() })
        }
        other => Err(UriError::BadAction(other.to_string())),
    }
}

fn parse_query(q: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for pair in q.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        m.insert(pct_decode(k), pct_decode(v));
    }
    m
}

/// Minimal percent-decoder (%XX only; `+` is NOT a space — URIs, not forms).
fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hi = (b[i + 1] as char).to_digit(16);
            let lo = (b[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connect_full_form() {
        let uri = "skiff://connect?proto=sftp&host=nas.example&port=2222&user=alice&path=%2Fdata%2Fincoming&label=Work%20NAS";
        assert_eq!(
            parse_uri(uri).unwrap(),
            SkiffIntent::Connect {
                proto: "sftp".into(),
                host: "nas.example".into(),
                port: Some(2222),
                user: Some("alice".into()),
                path: Some("/data/incoming".into()),
                label: Some("Work NAS".into()),
            }
        );
    }

    #[test]
    fn connect_minimal_form() {
        let uri = "skiff://connect?proto=ftp&host=192.168.1.10";
        assert_eq!(
            parse_uri(uri).unwrap(),
            SkiffIntent::Connect {
                proto: "ftp".into(),
                host: "192.168.1.10".into(),
                port: None,
                user: None,
                path: None,
                label: None,
            }
        );
    }

    #[test]
    fn scheme_is_case_insensitive() {
        assert!(parse_uri("SKIFF://connect?proto=webdav&host=h").is_ok());
    }

    #[test]
    fn all_protocols_accepted() {
        for p in PROTOCOLS {
            let uri = format!("skiff://connect?proto={p}&host=h");
            assert!(parse_uri(&uri).is_ok(), "{p}");
        }
    }

    #[test]
    fn rejects_bad_scheme_action_proto_port_host() {
        assert_eq!(parse_uri("https://connect?proto=sftp&host=h"), Err(UriError::BadScheme));
        assert_eq!(
            parse_uri("skiff://ftp?host=h"),
            Err(UriError::BadAction("ftp".into()))
        );
        assert_eq!(
            parse_uri("skiff://connect?proto=gopher&host=h"),
            Err(UriError::BadProto("gopher".into()))
        );
        assert_eq!(
            parse_uri("skiff://connect?proto=sftp&host=h&port=notaport"),
            Err(UriError::BadPort("notaport".into()))
        );
        assert_eq!(parse_uri("skiff://connect?proto=sftp"), Err(UriError::Missing("host")));
        assert_eq!(parse_uri("skiff://connect?proto=sftp&host="), Err(UriError::Missing("host")));
    }

    #[test]
    fn local_requires_absolute_path() {
        assert_eq!(
            parse_uri("skiff://local?path=%2Fhome%2Falice"),
            Ok(SkiffIntent::Local { path: "/home/alice".into() })
        );
        assert_eq!(
            parse_uri("skiff://local?path=relative/x"),
            Err(UriError::RelativePath)
        );
        assert_eq!(parse_uri("skiff://local"), Err(UriError::Missing("path")));
    }

    #[test]
    fn unknown_params_ignored() {
        let uri = "skiff://connect?proto=smb&host=h&future=1&also=2";
        assert!(parse_uri(uri).is_ok());
    }

    #[test]
    fn wire_shape_is_kind_tagged() {
        // The Svelte UI switches on `kind`; lock the serde shape.
        let v = serde_json::to_value(parse_uri("skiff://connect?proto=sftp&host=h").unwrap()).unwrap();
        assert_eq!(v["kind"], "connect");
        let v = serde_json::to_value(SkiffIntent::Local { path: "/x".into() }).unwrap();
        assert_eq!(v["kind"], "local");
        assert_eq!(v["path"], "/x");
    }
}
//! Sessions, bookmarks, credentials.
//!
//! Secrets never live in a [`SessionSpec`]: passwords and passphrases are
//! resolved at connect time from the OS keychain (Keychain on macOS,
//! Credential Manager on Windows, Secret Service/KWallet on Linux). A
//! [`SessionSpec`] only carries keychain *references*.

use std::path::PathBuf;

use crate::proto::ProtoKind;

/// How to authenticate.
#[derive(Debug, Clone)]
pub enum Auth {
    /// Password fetched from the keychain at connect time.
    Password,
    /// Public-key file (passphrase, if any, lives in the keychain).
    PublicKey { key_path: PathBuf },
    /// ssh-agent (SFTP only).
    Agent,
    /// FTP anonymous login.
    Anonymous,
    /// SMB guest / null session.
    Guest,
}

/// Everything needed to open a connection (no secrets).
#[derive(Debug, Clone)]
pub struct SessionSpec {
    /// Display name, e.g. "NAS backups".
    pub name: String,
    pub kind: ProtoKind,
    pub host: String,
    pub port: u16,
    pub auth: Auth,
    /// Optional start directory on the remote side.
    pub root: Option<PathBuf>,
}

impl SessionSpec {
    pub fn default_port(kind: ProtoKind) -> u16 {
        match kind {
            ProtoKind::Ftp => 21,
            ProtoKind::Ftps => 990, // implicit TLS; explicit TLS usually 21
            ProtoKind::Sftp => 22,
            ProtoKind::Webdav => 80, // 443 when the scheme is https
            ProtoKind::Smb => 445,
            ProtoKind::S3 => 443, // endpoint URL carries the real port
        }
    }
}

/// A saved session (bookmarks list + recents). Serialized to the app data dir;
/// `secret_refs` point into the OS keychain, never hold secrets.
#[derive(Debug, Clone)]
pub struct Bookmark {
    pub spec: SessionSpec,
    /// (service, account) identifiers for keychain lookups.
    pub secret_refs: Vec<(String, String)>,
}

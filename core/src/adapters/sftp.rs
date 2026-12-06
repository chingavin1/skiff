//! Sftp adapter — russh + russh-sftp (lands in M1).
use std::path::Path;

use async_trait::async_trait;

use crate::proto::{Capabilities, Entry, Proto, ProtoError, ProtoKind, Result, TransferOpts};

pub struct SftpProto;

fn unimpl(op: &str) -> ProtoError {
    ProtoError::Unsupported(format!("{op}: Sftp adapter lands in M1 (russh + russh-sftp)"))
}

#[async_trait]
impl Proto for SftpProto {
    fn kind(&self) -> ProtoKind {
        ProtoKind::Sftp
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    async fn list(&self, _: &Path) -> Result<Vec<Entry>> {
        Err(unimpl("list"))
    }

    async fn stat(&self, _: &Path) -> Result<Entry> {
        Err(unimpl("stat"))
    }

    async fn mkdir(&self, _: &Path) -> Result<()> {
        Err(unimpl("mkdir"))
    }

    async fn remove(&self, _: &Path) -> Result<()> {
        Err(unimpl("remove"))
    }

    async fn rename(&self, _: &Path, _: &Path) -> Result<()> {
        Err(unimpl("rename"))
    }

    async fn download(&self, _: &Path, _: &Path, _: &TransferOpts) -> Result<u64> {
        Err(unimpl("download"))
    }

    async fn upload(&self, _: &Path, _: &Path, _: &TransferOpts) -> Result<u64> {
        Err(unimpl("upload"))
    }
}

//! Webdav adapter — reqwest + hand-rolled PROPFIND/PUT (lands in M1).
use std::path::Path;

use async_trait::async_trait;

use crate::proto::{Capabilities, Entry, Proto, ProtoError, ProtoKind, Result, TransferOpts};

pub struct WebdavProto;

fn unimpl(op: &str) -> ProtoError {
    ProtoError::Unsupported(format!(
        "{op}: Webdav adapter lands in M1 (reqwest + hand-rolled PROPFIND/PUT)"
    ))
}

#[async_trait]
impl Proto for WebdavProto {
    fn kind(&self) -> ProtoKind {
        ProtoKind::Webdav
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

    async fn download_progress(
        &self,
        _: &Path,
        _: &Path,
        _: &TransferOpts,
        _: &mut (dyn FnMut(u64) -> bool + Send),
    ) -> Result<u64> {
        Err(unimpl("download"))
    }

    async fn upload_progress(
        &self,
        _: &Path,
        _: &Path,
        _: &TransferOpts,
        _: &mut (dyn FnMut(u64) -> bool + Send),
    ) -> Result<u64> {
        Err(unimpl("upload"))
    }
}

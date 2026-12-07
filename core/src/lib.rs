//! Skiff core: the protocol engine behind the dual-pane UI.
//!
//! Design rule: the UI and transfer engine only ever talk to [`proto::Proto`]
//! and [`proto::Capabilities`]. Protocol quirks live in adapters, nowhere else.

pub mod adapters;
pub mod count_io;
pub mod proto;
pub mod proxy;
pub mod sync;
pub mod backup;
pub mod mask;
pub mod throttle;
pub mod session;
pub mod transfer;
pub mod uri;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_ports_sane() {
        assert_eq!(
            session::SessionSpec::default_port(proto::ProtoKind::Ftp),
            21
        );
        assert_eq!(
            session::SessionSpec::default_port(proto::ProtoKind::Sftp),
            22
        );
        assert_eq!(
            session::SessionSpec::default_port(proto::ProtoKind::Smb),
            445
        );
    }

    #[test]
    fn capabilities_default_is_conservative() {
        let c = proto::Capabilities::default();
        assert!(!c.resume_download && !c.resume_upload && !c.locks);
    }
}

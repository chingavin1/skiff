//! Protocol adapters. M0: type shapes + stubs so the trait is real and
//! checkable. M1: actual engines behind each stub.

pub mod ftp;
pub mod s3;
pub mod sftp;
pub mod smb;
pub mod webdav;

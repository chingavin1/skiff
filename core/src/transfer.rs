//! Transfer queue. M0: data shapes only. M1: the engine (parallelism,
//! resume via [`crate::proto::Capabilities`], checksum verification, speed
//! caps, retry) built on top of [`crate::proto::Proto`].

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Download,
    Upload,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferState {
    Queued,
    Running,
    Paused,
    Done,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct TransferJob {
    pub id: u64,
    pub direction: Direction,
    pub src: String,
    pub dst: String,
    pub total: u64,
    pub done: u64,
    pub state: TransferState,
    pub error: Option<String>,
}

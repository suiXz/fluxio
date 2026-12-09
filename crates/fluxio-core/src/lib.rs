//! Domain types, display order and graph layout for Fluxio; no I/O.

mod commit;
mod conflict;
mod diff;
pub mod graph;
mod operation;
mod reader;
mod refs;

pub use commit::{Commit, CommitDetails, CommitId, Signature, Timestamp};
pub use conflict::{Chunk, ChunkKind, ConflictFile, ConflictShape, SideLabel, ThreeWay};
pub use diff::{
    BlameOrigin, BlamedLine, ChangeArea, ChangeStatus, DiffLine, FileBlame, FileChange, FileDiff,
    FileRevision, Hunk, LineEnding, LineKind, WorkingChanges,
};
pub use graph::{GraphBuilder, GraphRow, Segment, layout, order_commits, render_ascii};
pub use operation::{Operation, OperationKind};
pub use reader::{ReadError, RepositoryReader};
pub use refs::{GitRef, Head, PushTarget, RefKind, Tracking, Upstream};

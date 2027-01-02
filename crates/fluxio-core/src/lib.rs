//! Domain types, display order and graph layout for Fluxio; no I/O.

mod address;
mod commit;
mod conflict;
mod diff;
mod forge;
mod gitflow;
pub mod graph;
mod history;
mod hooks;
mod message_template;
mod operation;
mod reader;
mod rebase;
mod reflog;
mod refs;
mod sparse;
mod submodule;
mod tree;
mod versions;
mod word_merge;
mod worktree;

pub use address::{
    HIDDEN_SECRET, folder_of_address, has_password, is_token, safe_to_copy, without_secrets,
};
pub use commit::{Commit, CommitDetails, CommitId, Signature, SigningKind, Timestamp};
pub use conflict::{Chunk, ChunkKind, ConflictFile, ConflictShape, Conflicts, SideLabel, ThreeWay};
pub use diff::{
    BlameOrigin, BlamedLine, ChangeArea, ChangeStatus, DiffLine, FileBlame, FileChange, FileDiff,
    FileRevision, Gap, Hunk, LfsSizes, LineEnding, LineKind, RevertedLines, WithoutLines,
    WorkingChanges,
};
pub use forge::{
    Check, CheckState, Forge, ForgeError, HostedRepo, PullRequest, PullRequests, PullSource,
    Service,
};
pub use gitflow::{FlowKind, FlowProgress, FlowStep, GitFlow};
pub use graph::{Graph, GraphBuilder, GraphRow, Segment, Tips, layout, render_ascii};
pub use history::{History, Listing};
pub use hooks::{HOOK_NAMES, Hook, HookPlace, HookSet, HookSource};
pub use message_template::{MessageTemplate, TemplateScope, UsedTemplate};
pub use operation::{Operation, OperationKind, Series, Stop};
pub use reader::{CommitTexts, ReadError, RepositoryReader};
pub use rebase::{Outcome, PlanProblem, PlanSummary, RebaseAction, RebasePlan, RebaseStep};
pub use reflog::{
    GroupKind, RebaseEnd, ReflogAction, ReflogEntry, ReflogRow, group as group_reflog, last_branch,
    rebase_ends,
};
pub use refs::{
    Annotation, GitRef, Head, PushTarget, RefKind, Remote, TagInfo, Tracking, Upstream,
};
pub use sparse::{OnDisk, SparseTree};
pub use submodule::{Submodule, SubmoduleLog, SubmoduleState, newly_outdated};
pub use tree::{EntryKind, FileContent, TreeEntry};
pub use versions::{DiffSource, FileVersions, WholeFile};
pub use word_merge::{WordMerge, changed_words, merge_words};
pub use worktree::{Worktree, WorktreeHead};

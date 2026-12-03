//! The errors of the engine. Messages are written for the person at the command line.

use std::path::PathBuf;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },
    #[error("network error for {url}: {message}")]
    Network { url: String, message: String },
    #[error("the signature of the feed does not match any trusted key")]
    BadSignature,
    #[error("the signature file is not a valid Ed25519 signature: {0}")]
    BadSignatureFile(String),
    #[error("the release key of this build is a placeholder; pass --feed-key <hex public key>")]
    KeyNotSet,
    #[error("invalid public key: {0}")]
    BadKey(String),
    #[error("the feed expired on {expires}")]
    FeedExpired { expires: String },
    #[error("the feed is older than one already seen: published {published}, newest seen {seen} (channel {channel})")]
    FeedRollback { channel: String, published: String, seen: String },
    #[error("invalid feed: {0}")]
    Feed(String),
    #[error("checksum mismatch for {what}: expected {expected}, got {actual}")]
    Checksum { what: String, expected: String, actual: String },
    #[error("unsafe archive entry {0:?}")]
    UnsafeArchive(String),
    #[error("unsupported archive: {0}")]
    Archive(String),
    #[error("no package {0:?} in the feed")]
    UnknownPackage(String),
    #[error("no workload {0:?} in the feed")]
    UnknownWorkload(String),
    #[error("package {id} has no build for {triple}")]
    NoTarget { id: String, triple: String },
    #[error("package {package} needs {dependency}, which is not in the feed")]
    MissingDependency { package: String, dependency: String },
    #[error("dependency cycle through {0}")]
    DependencyCycle(String),
    #[error("{package} is needed by {by}")]
    Needed { package: String, by: String },
    #[error("{0} is not installed")]
    NotInstalled(String),
    #[error("{0} has no previous version to roll back to")]
    NoPrevious(String),
    #[error("invalid state file {path}: {message}")]
    State { path: PathBuf, message: String },
    #[error("another installer is working on {0}")]
    Locked(PathBuf),
    #[error("cancelled")]
    Cancelled,
    #[error("{package} is running ({pids}); close it and try again")]
    EditorRunning { package: String, pids: String },
    #[error(
        "agent-kilo needs the address of an OpenAI-compatible server and a model id (--kilo-url and --kilo-model, or the fields of the window)"
    )]
    KiloNeeded,
    #[error(
        "taco-agent needs the address of a model server and a model id (--taco-endpoint and --taco-model, or the fields of the window); provider anthropic needs neither"
    )]
    TacoNeeded,
    #[error("{0}")]
    Other(String),
}

impl Error {
    pub fn io(context: impl Into<String>, source: std::io::Error) -> Error {
        Error::Io { context: context.into(), source }
    }
}

/// Adds a context to an `io::Result`.
pub trait IoContext<T> {
    fn ctx(self, context: impl FnOnce() -> String) -> Result<T>;
}

impl<T> IoContext<T> for std::io::Result<T> {
    fn ctx(self, context: impl FnOnce() -> String) -> Result<T> {
        self.map_err(|e| Error::io(context(), e))
    }
}

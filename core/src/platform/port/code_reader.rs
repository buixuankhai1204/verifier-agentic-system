use async_trait::async_trait;
use secrecy::SecretString;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitId(String);

impl CommitId {
    pub fn parse(value: &str) -> Result<Self, CodeReaderError> {
        if matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            Ok(Self(value.to_ascii_lowercase()))
        } else {
            Err(CodeReaderError::InvalidInput(format!(
                "not a full commit id: {value:?}"
            )))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteRepository {
    owner: String,
    name: String,
}

impl RemoteRepository {
    pub fn new(owner: &str, name: &str) -> Result<Self, CodeReaderError> {
        for part in [owner, name] {
            let allowed = part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte));
            if !allowed || matches!(part, "" | "." | "..") || part.starts_with('-') {
                return Err(CodeReaderError::InvalidInput(format!(
                    "not a repository owner or name: {part:?}"
                )));
            }
        }
        Ok(Self {
            owner: owner.to_owned(),
            name: name.to_owned(),
        })
    }

    pub fn owner(&self) -> &str {
        &self.owner
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileContent {
    pub text: String,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchMatch {
    pub path: String,
    pub line: u64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResults {
    pub matches: Vec<SearchMatch>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Directory,
    Symlink,
    Submodule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub kind: EntryKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub entries: Vec<Entry>,
    pub note: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum CodeReaderError {
    #[error("{0}")]
    InvalidInput(String),
    #[error("commit {0} is not available")]
    MissingCommit(String),
    #[error("{0} does not exist at this commit")]
    NotFound(String),
    #[error("{0} is not a regular file")]
    NotAFile(String),
    #[error("{0} is a symbolic link and is not followed")]
    Symlink(String),
    #[error("{0} is a binary file")]
    Binary(String),
    #[error("GitHub refused the token for this repository")]
    Rejected,
    #[error("the repository could not be reached: {0}")]
    Unreachable(String),
    #[error("git failed: {0}")]
    Failed(String),
}

#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait CodeReader: Send + Sync {
    async fn fetch(
        &self,
        repository: &RemoteRepository,
        commits: &[CommitId],
        token: &SecretString,
    ) -> Result<(), CodeReaderError>;

    async fn read_file(
        &self,
        repository: &RemoteRepository,
        commit: &CommitId,
        path: &str,
        first_line: usize,
    ) -> Result<FileContent, CodeReaderError>;

    async fn search(
        &self,
        repository: &RemoteRepository,
        commit: &CommitId,
        text: &str,
    ) -> Result<SearchResults, CodeReaderError>;

    async fn list(
        &self,
        repository: &RemoteRepository,
        commit: &CommitId,
        directory: &str,
    ) -> Result<Listing, CodeReaderError>;
}

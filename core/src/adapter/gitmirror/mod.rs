mod command;
mod output;

use std::path::PathBuf;
use std::process::Stdio;

use async_trait::async_trait;
use secrecy::SecretString;
use tokio::io::{AsyncReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::Mutex;

use crate::platform::port::code_reader::{
    CodeReader, CodeReaderError, CommitId, Entry, EntryKind, FileContent, Listing,
    RemoteRepository, SearchMatch, SearchResults,
};

const GITHUB: &str = "https://github.com";
const SCAN_BYTES: u64 = 4 * 1024 * 1024;
const READ_BYTES: usize = 64 * 1024;
const READ_LINES: usize = 2000;
const MATCHES: usize = 200;
const MATCH_BYTES: usize = 500;
const PATH_BYTES: usize = 4096;
const ENTRIES: usize = 500;

pub struct GitMirror {
    root: PathBuf,
    remote_base: String,
    program: PathBuf,
    fetching: Mutex<()>,
}

struct TreeEntry {
    object: String,
    entry: Entry,
}

impl GitMirror {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            remote_base: GITHUB.to_owned(),
            program: PathBuf::from("git"),
            fetching: Mutex::new(()),
        }
    }

    pub fn with_remote_base(mut self, remote_base: &str) -> Self {
        self.remote_base = remote_base.trim_end_matches('/').to_owned();
        self
    }

    pub fn with_program(mut self, program: PathBuf) -> Self {
        self.program = program;
        self
    }

    fn directory(&self, repository: &RemoteRepository) -> PathBuf {
        self.root
            .join(repository.owner())
            .join(format!("{}.git", repository.name()))
    }

    fn git(&self, repository: &RemoteRepository) -> Command {
        command::git(&self.program, &self.directory(repository))
    }

    async fn has_commit(
        &self,
        repository: &RemoteRepository,
        commit: &CommitId,
    ) -> Result<bool, CodeReaderError> {
        let output = self
            .git(repository)
            .args(["cat-file", "-e"])
            .arg(format!("{}^{{commit}}", commit.as_str()))
            .output()
            .await
            .map_err(command::spawn_failure)?;
        Ok(output.status.success())
    }

    async fn require_commit(
        &self,
        repository: &RemoteRepository,
        commit: &CommitId,
    ) -> Result<(), CodeReaderError> {
        if self.has_commit(repository, commit).await? {
            Ok(())
        } else {
            Err(CodeReaderError::MissingCommit(commit.as_str().to_owned()))
        }
    }

    async fn missing(
        &self,
        repository: &RemoteRepository,
        commits: &[CommitId],
    ) -> Result<Vec<CommitId>, CodeReaderError> {
        let mut missing = Vec::new();
        for commit in commits {
            if !self.has_commit(repository, commit).await? {
                missing.push(commit.clone());
            }
        }
        Ok(missing)
    }

    async fn tree(
        &self,
        repository: &RemoteRepository,
        commit: &CommitId,
        pathspec: Option<&str>,
    ) -> Result<Vec<TreeEntry>, CodeReaderError> {
        self.require_commit(repository, commit).await?;
        let mut git = self.git(repository);
        git.args(["ls-tree", "-z", commit.as_str(), "--"])
            .args(pathspec);
        let output = git.output().await.map_err(command::spawn_failure)?;
        if !output.status.success() {
            return Err(CodeReaderError::Failed(
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            ));
        }
        Ok(output
            .stdout
            .split(|byte| *byte == 0)
            .filter_map(|record| tree_entry(&String::from_utf8_lossy(record)))
            .collect())
    }
}

fn tree_entry(record: &str) -> Option<TreeEntry> {
    let (header, path) = record.split_once('\t')?;
    let mut fields = header.split(' ');
    let kind = match fields.next()? {
        "040000" => EntryKind::Directory,
        "120000" => EntryKind::Symlink,
        "160000" => EntryKind::Submodule,
        _ => EntryKind::File,
    };
    Some(TreeEntry {
        object: fields.nth(1)?.to_owned(),
        entry: Entry {
            path: path.to_owned(),
            kind,
        },
    })
}

fn relative_path(path: &str) -> Result<String, CodeReaderError> {
    let parts: Vec<&str> = path
        .split('/')
        .filter(|part| !matches!(*part, "" | "."))
        .collect();
    if path.starts_with('/') || path.contains('\0') || parts.contains(&"..") {
        return Err(CodeReaderError::InvalidInput(format!(
            "not a path inside the repository: {path:?}"
        )));
    }
    Ok(parts.join("/"))
}

fn slice(bytes: &[u8], first_line: usize, scan_cut: bool) -> FileContent {
    let text = String::from_utf8_lossy(bytes);
    let first_line = first_line.max(1);
    let mut kept = String::new();
    let mut cut = None;
    for (lines, line) in text.split_inclusive('\n').skip(first_line - 1).enumerate() {
        if lines == READ_LINES || kept.len() + line.len() > READ_BYTES {
            if lines == 0 {
                kept.push_str(&line[..line.floor_char_boundary(READ_BYTES)]);
                cut = Some(format!("cut inside line {first_line}, which is too long"));
            } else {
                cut = Some(format!("cut before line {}", first_line + lines));
            }
            break;
        }
        kept.push_str(line);
    }
    if scan_cut && cut.is_none() {
        cut = Some(format!(
            "cut: only the first {SCAN_BYTES} bytes of the file can be read"
        ));
    }
    FileContent {
        text: kept,
        note: cut,
    }
}

#[async_trait]
impl CodeReader for GitMirror {
    async fn fetch(
        &self,
        repository: &RemoteRepository,
        commits: &[CommitId],
        token: &SecretString,
    ) -> Result<(), CodeReaderError> {
        let _fetching = self.fetching.lock().await;
        let directory = self.directory(repository);
        tokio::fs::create_dir_all(&directory)
            .await
            .map_err(command::spawn_failure)?;
        let init = self
            .git(repository)
            .args(["init", "--quiet", "--bare", "--template="])
            .output()
            .await
            .map_err(command::spawn_failure)?;
        if !init.status.success() {
            return Err(CodeReaderError::Failed(
                String::from_utf8_lossy(&init.stderr).trim().to_owned(),
            ));
        }
        let wanted = self.missing(repository, commits).await?;
        if wanted.is_empty() {
            return Ok(());
        }
        let mut git = self.git(repository);
        command::authorise(&mut git, &self.remote_base, token);
        let protocol = self.remote_base.split(':').next().unwrap_or_default();
        git.env("GIT_ALLOW_PROTOCOL", protocol)
            .args([
                "fetch",
                "--quiet",
                "--no-tags",
                "--no-recurse-submodules",
                "--no-write-fetch-head",
                "--no-auto-gc",
                "--end-of-options",
            ])
            .arg(format!(
                "{}/{}/{}.git",
                self.remote_base,
                repository.owner(),
                repository.name()
            ))
            .args(
                wanted
                    .iter()
                    .map(|commit| format!("+{0}:refs/pr-reviewer/{0}", commit.as_str())),
            );
        let output = git.output().await.map_err(command::spawn_failure)?;
        let still_missing = self.missing(repository, &wanted).await?;
        let Some(first) = still_missing.first() else {
            return Ok(());
        };
        if output.status.success() {
            Err(CodeReaderError::MissingCommit(first.as_str().to_owned()))
        } else {
            Err(command::fetch_failure(
                &String::from_utf8_lossy(&output.stderr),
                first.as_str(),
            ))
        }
    }

    async fn read_file(
        &self,
        repository: &RemoteRepository,
        commit: &CommitId,
        path: &str,
        first_line: usize,
    ) -> Result<FileContent, CodeReaderError> {
        let path = relative_path(path)?;
        if path.is_empty() {
            return Err(CodeReaderError::NotAFile("the repository root".to_owned()));
        }
        let found = self
            .tree(repository, commit, Some(&path))
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| CodeReaderError::NotFound(path.clone()))?;
        match found.entry.kind {
            EntryKind::File => {}
            EntryKind::Symlink => return Err(CodeReaderError::Symlink(path)),
            EntryKind::Directory | EntryKind::Submodule => {
                return Err(CodeReaderError::NotAFile(path));
            }
        }
        let mut child = self
            .git(repository)
            .args(["cat-file", "blob", &found.object])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(command::spawn_failure)?;
        let mut bytes = Vec::new();
        if let Some(stdout) = child.stdout.take() {
            stdout
                .take(SCAN_BYTES + 1)
                .read_to_end(&mut bytes)
                .await
                .map_err(command::spawn_failure)?;
        }
        let scan_cut = bytes.len() as u64 > SCAN_BYTES;
        if scan_cut {
            child.kill().await.map_err(command::spawn_failure)?;
            bytes.truncate(SCAN_BYTES as usize);
        } else if !child
            .wait()
            .await
            .map_err(command::spawn_failure)?
            .success()
        {
            return Err(CodeReaderError::Failed(format!("could not read {path}")));
        }
        if bytes.contains(&0) {
            return Err(CodeReaderError::Binary(path));
        }
        Ok(slice(&bytes, first_line, scan_cut))
    }

    async fn search(
        &self,
        repository: &RemoteRepository,
        commit: &CommitId,
        text: &str,
    ) -> Result<SearchResults, CodeReaderError> {
        if text.is_empty() || text.contains(['\0', '\n']) {
            return Err(CodeReaderError::InvalidInput(
                "search for one non-empty line of text".to_owned(),
            ));
        }
        self.require_commit(repository, commit).await?;
        let mut child = self
            .git(repository)
            .args(["grep", "-z", "-n", "-I", "-F", "--no-color", "-e", text])
            .args([commit.as_str(), "--"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(command::spawn_failure)?;
        let mut matches = Vec::new();
        let mut shortened = false;
        let mut full = false;
        if let Some(stdout) = child.stdout.take() {
            let mut reader = BufReader::new(stdout);
            while let Some(name) = output::field(&mut reader, 0, PATH_BYTES).await? {
                let Some(line) = output::field(&mut reader, 0, PATH_BYTES).await? else {
                    break;
                };
                let Some(found) = output::field(&mut reader, b'\n', MATCH_BYTES).await? else {
                    break;
                };
                if matches.len() == MATCHES {
                    full = true;
                    break;
                }
                shortened |= found.cut;
                let name = name.text();
                matches.push(SearchMatch {
                    path: name
                        .split_once(':')
                        .map_or_else(|| name.clone(), |(_, path)| path.to_owned()),
                    line: line.text().parse().unwrap_or_default(),
                    text: found.text(),
                });
            }
        }
        if full {
            child.kill().await.map_err(command::spawn_failure)?;
        } else {
            let status = child.wait().await.map_err(command::spawn_failure)?;
            if !matches!(status.code(), Some(0 | 1)) {
                return Err(CodeReaderError::Failed("search failed".to_owned()));
            }
        }
        let note = if full {
            Some(format!("cut: only the first {MATCHES} matches are shown"))
        } else {
            shortened.then(|| format!("long lines are cut at {MATCH_BYTES} bytes"))
        };
        Ok(SearchResults { matches, note })
    }

    async fn list(
        &self,
        repository: &RemoteRepository,
        commit: &CommitId,
        directory: &str,
    ) -> Result<Listing, CodeReaderError> {
        let directory = relative_path(directory)?;
        let pathspec = (!directory.is_empty()).then(|| format!("{directory}/"));
        let found = self.tree(repository, commit, pathspec.as_deref()).await?;
        if found.is_empty() && !directory.is_empty() {
            return Err(CodeReaderError::NotFound(format!("directory {directory}")));
        }
        let note = (found.len() > ENTRIES)
            .then(|| format!("cut: {ENTRIES} of {} entries are shown", found.len()));
        Ok(Listing {
            entries: found
                .into_iter()
                .take(ENTRIES)
                .map(|found| found.entry)
                .collect(),
            note,
        })
    }
}

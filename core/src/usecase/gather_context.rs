use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use secrecy::SecretString;

use crate::domain::checks::{CHECKS_PATH, Checks, matching_checks};
use crate::domain::related::{
    Patch, Term, excerpt_ranges, is_generated, is_test_of, parent_directory, search_terms,
    test_directories,
};
use crate::platform::port::code_host::ChangedFile;
use crate::platform::port::code_reader::{
    CodeReader, CodeReaderError, CommitId, EntryKind, RemoteRepository,
};

const MAX_TERMS: usize = 40;
const FILES_PER_TERM: usize = 8;
const SIBLINGS_PER_DIRECTORY: usize = 10;
const SNIPPET_BYTES: usize = 8 * 1024;
const NAME_BYTES: usize = 60 * 1024;
const LITERAL_BYTES: usize = 90 * 1024;
const TOTAL_BYTES: usize = 120 * 1024;

pub struct ContextRequest {
    pub repository: RemoteRepository,
    pub base: CommitId,
    pub head: CommitId,
    pub files: Vec<ChangedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snippet {
    pub path: String,
    pub first_line: u64,
    pub text: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RelatedCode {
    pub snippets: Vec<Snippet>,
    pub skipped: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReviewContext {
    pub checks: Checks,
    pub related: RelatedCode,
}

pub struct GatherContext {
    reader: Arc<dyn CodeReader>,
}

#[derive(Default)]
struct Collected {
    related: RelatedCode,
    bytes: usize,
    ranges: Vec<(String, u64, u64)>,
    full: bool,
}

impl Collected {
    fn skip(&mut self, what: String) {
        if !self.related.skipped.contains(&what) {
            self.related.skipped.push(what);
        }
    }

    fn has(&self, path: &str) -> bool {
        self.ranges.iter().any(|(kept, ..)| kept == path)
    }

    fn shows(&self, path: &str, line: u64) -> bool {
        self.ranges
            .iter()
            .any(|(kept, from, to)| kept == path && (*from..=*to).contains(&line))
    }

    fn add(&mut self, mut snippet: Snippet, limit: usize) {
        if snippet.text.len() > SNIPPET_BYTES {
            let end = snippet.text.floor_char_boundary(SNIPPET_BYTES);
            snippet.text.truncate(end);
            self.skip(format!(
                "{}: cut after {SNIPPET_BYTES} bytes from line {}",
                snippet.path, snippet.first_line
            ));
        }
        if self.bytes + snippet.text.len() > limit {
            self.full |= limit == TOTAL_BYTES;
            self.skip(format!(
                "{} from line {} ({}): over the size limit",
                snippet.path, snippet.first_line, snippet.reason
            ));
            return;
        }
        self.bytes += snippet.text.len();
        let last_line = snippet.first_line + snippet.text.lines().count() as u64 - 1;
        self.ranges
            .push((snippet.path.clone(), snippet.first_line, last_line));
        self.related.snippets.push(snippet);
    }
}

impl GatherContext {
    pub fn new(reader: Arc<dyn CodeReader>) -> Self {
        Self { reader }
    }

    pub async fn run(
        &self,
        request: &ContextRequest,
        token: &SecretString,
    ) -> Result<ReviewContext, CodeReaderError> {
        let commits = [request.base.clone(), request.head.clone()];
        self.reader
            .fetch(&request.repository, &commits, token)
            .await?;
        Ok(ReviewContext {
            checks: self.checks(request).await?,
            related: self.related(request).await?,
        })
    }

    async fn checks(&self, request: &ContextRequest) -> Result<Checks, CodeReaderError> {
        let file = self
            .reader
            .read_file(&request.repository, &request.base, CHECKS_PATH, 1)
            .await;
        let mut unreadable = Checks::default();
        match file {
            Ok(file) => {
                let paths: Vec<&str> = request.files.iter().flat_map(paths).collect();
                let mut checks = matching_checks(&file.text, &paths);
                if let Some(note) = file.note {
                    checks.note(&note);
                }
                return Ok(checks);
            }
            Err(CodeReaderError::NotFound(_)) => {
                unreadable.note("not in the base commit, so no rule applies");
            }
            Err(
                error @ (CodeReaderError::NotAFile(_)
                | CodeReaderError::Symlink(_)
                | CodeReaderError::Binary(_)),
            ) => unreadable.note(&error.to_string()),
            Err(error) => return Err(error),
        }
        Ok(unreadable)
    }

    async fn related(&self, request: &ContextRequest) -> Result<RelatedCode, CodeReaderError> {
        let mut collected = Collected::default();
        let mut patches = BTreeMap::new();
        for file in &request.files {
            match &file.patch {
                Some(patch) => {
                    patches.insert(file.path.as_str(), Patch::parse(patch));
                }
                None => collected.skip(format!(
                    "{}: no diff text, so its names and literals were not searched",
                    file.path
                )),
            }
        }
        let (paths_in_diff, parsed): (Vec<&str>, Vec<Patch<'_>>) = patches.into_iter().unzip();
        let mut terms = search_terms(&parsed);
        for term in terms.split_off(terms.len().min(MAX_TERMS)) {
            collected.skip(format!("`{}`: not searched, too many terms", term.text()));
        }
        for term in &terms {
            self.uses(request, term, (&paths_in_diff, &parsed), &mut collected)
                .await?;
        }
        self.neighbours(request, &mut collected).await?;
        Ok(collected.related)
    }

    async fn uses(
        &self,
        request: &ContextRequest,
        term: &Term,
        (paths, patches): (&[&str], &[Patch<'_>]),
        collected: &mut Collected,
    ) -> Result<(), CodeReaderError> {
        let text = term.text();
        let results = self
            .reader
            .search(&request.repository, &request.head, text)
            .await?;
        if let Some(note) = results.note {
            collected.skip(format!("search for `{text}`: {note}"));
        }
        let mut files: BTreeMap<String, Vec<u64>> = BTreeMap::new();
        for found in results.matches {
            let shown = paths
                .iter()
                .position(|path| *path == found.path)
                .is_some_and(|index| patches[index].shows(found.line));
            if !shown && is_related(&found.path) && term.is_used_in(&found.text) {
                files.entry(found.path).or_default().push(found.line);
            }
        }
        let (limit, reason) = match term {
            Term::Definition(_) => (NAME_BYTES, format!("uses `{text}`")),
            Term::Literal(_) => (LITERAL_BYTES, format!("also contains `{text}`")),
        };
        for (index, (path, lines)) in files.into_iter().enumerate() {
            if index >= FILES_PER_TERM {
                collected.skip(format!("{path} ({reason}): too many files for one term"));
                continue;
            }
            let unseen: Vec<u64> = lines
                .into_iter()
                .filter(|line| !collected.shows(&path, *line))
                .collect();
            for range in excerpt_ranges(&unseen) {
                self.excerpt(request, &path, range, &reason, limit, collected)
                    .await?;
            }
        }
        Ok(())
    }

    async fn excerpt(
        &self,
        request: &ContextRequest,
        path: &str,
        (first, last): (u64, u64),
        reason: &str,
        limit: usize,
        collected: &mut Collected,
    ) -> Result<(), CodeReaderError> {
        let from = usize::try_from(first).unwrap_or(usize::MAX);
        let file = self
            .reader
            .read_file(&request.repository, &request.head, path, from)
            .await;
        match file {
            Ok(file) => {
                let count = usize::try_from(last - first + 1).unwrap_or(usize::MAX);
                let text: String = file.text.split_inclusive('\n').take(count).collect();
                let cut = file.note.filter(|_| text.lines().count() < count);
                if let Some(note) = &cut {
                    collected.skip(format!("{path} from line {first}: {note}"));
                }
                if text.is_empty() {
                    if cut.is_none() {
                        collected.skip(format!("{path} from line {first}: could not be read"));
                    }
                } else {
                    let snippet = Snippet {
                        path: path.to_owned(),
                        first_line: first,
                        text,
                        reason: reason.to_owned(),
                    };
                    collected.add(snippet, limit);
                }
            }
            Err(error) => collected.skip(unreadable(path, error)?),
        }
        Ok(())
    }

    async fn neighbours(
        &self,
        request: &ContextRequest,
        collected: &mut Collected,
    ) -> Result<(), CodeReaderError> {
        let changed: BTreeSet<&str> = request.files.iter().flat_map(paths).collect();
        let mut listed = BTreeMap::new();
        let mut tests = BTreeMap::new();
        let mut siblings = BTreeMap::new();
        for path in &changed {
            let directory = parent_directory(path).to_owned();
            let mut directories = test_directories(path);
            directories.push(directory.clone());
            for candidate_directory in directories {
                if !listed.contains_key(&candidate_directory) {
                    let files = self
                        .files_in(request, &candidate_directory, collected)
                        .await?;
                    listed.insert(candidate_directory.clone(), files);
                }
                for found in &listed[&candidate_directory] {
                    if changed.contains(found.as_str()) || !is_related(found) {
                        continue;
                    }
                    if is_test_of(found, path) {
                        tests.insert(found.clone(), format!("test of {path}"));
                    } else if candidate_directory == directory {
                        siblings
                            .entry(found.clone())
                            .or_insert_with(|| (directory.clone(), format!("beside {path}")));
                    }
                }
            }
        }
        for (path, reason) in &tests {
            if collected.has(path) {
                continue;
            }
            self.whole_file(request, path, reason, collected).await?;
        }
        let mut taken: BTreeMap<String, usize> = BTreeMap::new();
        for (path, (directory, reason)) in &siblings {
            if tests.contains_key(path) || collected.has(path) {
                continue;
            }
            let count = taken.entry(directory.clone()).or_default();
            *count += 1;
            if *count > SIBLINGS_PER_DIRECTORY {
                collected.skip(format!("{path} ({reason}): too many files beside it"));
                continue;
            }
            self.whole_file(request, path, reason, collected).await?;
        }
        Ok(())
    }

    async fn files_in(
        &self,
        request: &ContextRequest,
        directory: &str,
        collected: &mut Collected,
    ) -> Result<Vec<String>, CodeReaderError> {
        let listing = self
            .reader
            .list(&request.repository, &request.head, directory)
            .await;
        match listing {
            Ok(listing) => {
                if let Some(note) = listing.note {
                    collected.skip(format!("directory `{directory}`: {note}"));
                }
                Ok(listing
                    .entries
                    .into_iter()
                    .filter(|entry| entry.kind == EntryKind::File)
                    .map(|entry| entry.path)
                    .collect())
            }
            Err(CodeReaderError::NotFound(_)) => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    async fn whole_file(
        &self,
        request: &ContextRequest,
        path: &str,
        reason: &str,
        collected: &mut Collected,
    ) -> Result<(), CodeReaderError> {
        if collected.full {
            collected.skip(format!("{path} ({reason}): over the size limit"));
            return Ok(());
        }
        let file = self
            .reader
            .read_file(&request.repository, &request.head, path, 1)
            .await;
        match file {
            Ok(file) => {
                if let Some(note) = file.note {
                    collected.skip(format!("{path}: {note}"));
                }
                let snippet = Snippet {
                    path: path.to_owned(),
                    first_line: 1,
                    text: file.text,
                    reason: reason.to_owned(),
                };
                collected.add(snippet, TOTAL_BYTES);
            }
            Err(error) => collected.skip(unreadable(path, error)?),
        }
        Ok(())
    }
}

fn paths(file: &ChangedFile) -> impl Iterator<Item = &str> {
    std::iter::once(file.path.as_str()).chain(file.previous_path.as_deref())
}

fn is_related(path: &str) -> bool {
    path != CHECKS_PATH && !is_generated(path)
}

fn unreadable(path: &str, error: CodeReaderError) -> Result<String, CodeReaderError> {
    match error {
        CodeReaderError::InvalidInput(_)
        | CodeReaderError::NotFound(_)
        | CodeReaderError::NotAFile(_)
        | CodeReaderError::Symlink(_)
        | CodeReaderError::Binary(_) => Ok(format!("{path}: {error}")),
        error => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::port::code_reader::{
        Entry, FileContent, Listing, MockCodeReader, SearchMatch, SearchResults,
    };

    fn request(files: Vec<ChangedFile>) -> ContextRequest {
        ContextRequest {
            repository: RemoteRepository::new("acme", "shop").unwrap(),
            base: CommitId::parse(&"a".repeat(40)).unwrap(),
            head: CommitId::parse(&"b".repeat(40)).unwrap(),
            files,
        }
    }

    fn changed(path: &str, patch: Option<&str>) -> ChangedFile {
        ChangedFile {
            path: path.to_owned(),
            previous_path: None,
            status: "modified".to_owned(),
            patch: patch.map(str::to_owned),
        }
    }

    fn reader() -> MockCodeReader {
        let mut reader = MockCodeReader::new();
        reader.expect_fetch().returning(|_, _, _| Ok(()));
        reader
    }

    fn found(matches: Vec<(String, u64)>, note: Option<&str>, line_text: &str) -> SearchResults {
        SearchResults {
            matches: matches
                .into_iter()
                .map(|(path, line)| SearchMatch {
                    path,
                    line,
                    text: line_text.to_owned(),
                })
                .collect(),
            note: note.map(str::to_owned),
        }
    }

    async fn gather(
        reader: MockCodeReader,
        files: Vec<ChangedFile>,
    ) -> Result<ReviewContext, CodeReaderError> {
        GatherContext::new(Arc::new(reader))
            .run(&request(files), &SecretString::from("x"))
            .await
    }

    fn empty_listing(reader: &mut MockCodeReader) {
        reader.expect_list().returning(|_, _, _| {
            Ok(Listing {
                entries: Vec::new(),
                note: None,
            })
        });
    }

    #[tokio::test]
    async fn everything_left_out_by_a_limit_or_a_cut_is_listed() {
        let mut reader = reader();
        reader.expect_search().returning(|_, _, text| {
            let matches = (0..12).map(|n| (format!("{text}/{n:02}.rs"), 1)).collect();
            Ok(found(matches, Some("cut: only the first 200"), text))
        });
        reader.expect_read_file().returning(|_, _, path, _| {
            if path == CHECKS_PATH {
                return Err(CodeReaderError::NotFound(path.to_owned()));
            }
            Ok(FileContent {
                text: "x".repeat(SNIPPET_BYTES + 1),
                note: None,
            })
        });
        empty_listing(&mut reader);
        let patch: String = (0..MAX_TERMS + 1)
            .map(|n| format!("+fn name_{n:02}() {{}}\n"))
            .collect();
        let reader_files = vec![changed("src/a.rs", Some(&patch)), changed("logo.png", None)];

        let context = gather(reader, reader_files).await.unwrap();

        let related = context.related;
        let size: usize = related.snippets.iter().map(|one| one.text.len()).sum();
        assert_eq!(size, NAME_BYTES / SNIPPET_BYTES * SNIPPET_BYTES);
        for expected in [
            "logo.png: no diff text",
            "`name_40`: not searched",
            "search for `name_00`: cut: only the first 200",
            "name_00/00.rs: cut after",
            "name_00/07.rs from line 1 (uses `name_00`): over the size limit",
            "name_00/08.rs (uses `name_00`): too many files",
        ] {
            assert!(
                related.skipped.iter().any(|one| one.contains(expected)),
                "{expected}"
            );
        }
        assert_eq!(context.checks.notes.len(), 1);
    }

    #[tokio::test]
    async fn siblings_are_capped_and_an_unreadable_one_is_listed() {
        let mut reader = reader();
        reader.expect_list().returning(|_, _, directory| {
            if directory != "src" {
                return Err(CodeReaderError::NotFound(directory.to_owned()));
            }
            let names = (0..12)
                .map(|n| format!("src/{n:02}.rs"))
                .chain(["src/Cargo.lock".to_owned()]);
            Ok(Listing {
                entries: names
                    .map(|path| Entry {
                        path,
                        kind: EntryKind::File,
                    })
                    .collect(),
                note: Some("cut: 500".to_owned()),
            })
        });
        reader.expect_read_file().returning(|_, _, path, _| {
            if path == "src/00.rs" || path == CHECKS_PATH {
                return Err(CodeReaderError::Binary(path.to_owned()));
            }
            Ok(FileContent {
                text: "fn a() {}\n".to_owned(),
                note: None,
            })
        });

        let context = gather(reader, vec![changed("src/a.rs", Some(""))])
            .await
            .unwrap();

        assert_eq!(context.related.snippets.len(), SIBLINGS_PER_DIRECTORY - 1);
        assert_eq!(
            context.related.skipped,
            [
                "directory `src`: cut: 500",
                "src/00.rs: src/00.rs is a binary file",
                "src/10.rs (beside src/a.rs): too many files beside it",
                "src/11.rs (beside src/a.rs): too many files beside it",
            ]
        );
        assert!(context.checks.notes[0].contains("binary"));
    }

    #[tokio::test]
    async fn a_reader_failure_fails_the_gathering() {
        for failing in ["fetch", "checks", "search", "list"] {
            let failure = || CodeReaderError::Unreachable("down".to_owned());
            let mut reader = MockCodeReader::new();
            reader.expect_fetch().returning(move |_, _, _| {
                if failing == "fetch" {
                    Err(failure())
                } else {
                    Ok(())
                }
            });
            reader.expect_read_file().returning(move |_, _, path, _| {
                if failing == "checks" {
                    Err(failure())
                } else {
                    Err(CodeReaderError::NotFound(path.to_owned()))
                }
            });
            reader.expect_search().returning(move |_, _, _| {
                if failing == "search" {
                    Err(failure())
                } else {
                    Ok(found(Vec::new(), None, ""))
                }
            });
            reader
                .expect_list()
                .returning(move |_, _, _| Err(failure()));

            let result = gather(reader, vec![changed("a.rs", Some("+fn total() {}"))]).await;

            assert!(
                matches!(result, Err(CodeReaderError::Unreachable(_))),
                "{failing}"
            );
        }
    }

    #[tokio::test]
    async fn a_renamed_file_keeps_its_old_rules_and_what_cannot_be_read_is_noted() {
        let mut reader = reader();
        reader
            .expect_search()
            .returning(|_, _, text| Ok(found(vec![("far.rs".to_owned(), 9)], None, text)));
        reader.expect_read_file().returning(|_, _, path, _| {
            Ok(FileContent {
                text: if path == CHECKS_PATH {
                    "## old/*.rs\n- keep".to_owned()
                } else {
                    String::new()
                },
                note: (path == CHECKS_PATH).then(|| "cut before line 3".to_owned()),
            })
        });
        empty_listing(&mut reader);
        let mut renamed = changed("new/a.rs", Some("+fn total() {}"));
        renamed.previous_path = Some("old/a.rs".to_owned());

        let context = gather(reader, vec![renamed]).await.unwrap();

        assert_eq!(context.checks.rules.len(), 1);
        assert!(context.checks.notes[0].contains("cut before line 3"));
        assert_eq!(
            context.related.skipped,
            ["far.rs from line 6: could not be read"]
        );
    }

    #[tokio::test]
    async fn an_excerpt_that_runs_past_a_read_cut_says_so() {
        let mut reader = reader();
        reader.expect_search().returning(|_, _, text| {
            let matches = vec![("cut.rs".to_owned(), 9), ("whole.rs".to_owned(), 9)];
            Ok(found(matches, None, text))
        });
        reader.expect_read_file().returning(|_, _, path, _| {
            if path == CHECKS_PATH {
                return Err(CodeReaderError::NotFound(path.to_owned()));
            }
            Ok(FileContent {
                text: "x\n".repeat(if path == "cut.rs" { 2 } else { 20 }),
                note: Some("cut before line 8".to_owned()),
            })
        });
        empty_listing(&mut reader);

        let context = gather(reader, vec![changed("a.rs", Some("+fn total() {}"))])
            .await
            .unwrap();

        assert_eq!(context.related.snippets.len(), 2);
        assert_eq!(
            context.related.skipped,
            ["cut.rs from line 6: cut before line 8"]
        );
    }

    #[tokio::test]
    async fn a_test_already_gathered_as_a_use_is_not_added_again() {
        let mut reader = reader();
        reader
            .expect_search()
            .returning(|_, _, text| Ok(found(vec![("tests/a.rs".to_owned(), 1)], None, text)));
        reader
            .expect_read_file()
            .times(2)
            .returning(|_, _, path, _| {
                if path == CHECKS_PATH {
                    return Err(CodeReaderError::NotFound(path.to_owned()));
                }
                Ok(FileContent {
                    text: "total();\n".to_owned(),
                    note: None,
                })
            });
        reader.expect_list().returning(|_, _, directory| {
            let entries = (directory == "tests").then(|| Entry {
                path: "tests/a.rs".to_owned(),
                kind: EntryKind::File,
            });
            Ok(Listing {
                entries: entries.into_iter().collect(),
                note: None,
            })
        });

        let context = gather(reader, vec![changed("a.rs", Some("+fn total() {}"))])
            .await
            .unwrap();

        assert_eq!(context.related.snippets.len(), 1);
        assert_eq!(context.related.snippets[0].reason, "uses `total`");
    }

    #[tokio::test]
    async fn no_more_files_are_read_once_the_budget_is_full() {
        let fitting = TOTAL_BYTES / SNIPPET_BYTES;
        let mut reader = reader();
        reader
            .expect_search()
            .returning(|_, _, text| Ok(found(Vec::new(), None, text)));
        reader
            .expect_read_file()
            .times(fitting + 2)
            .returning(|_, _, path, _| {
                if path == CHECKS_PATH {
                    return Err(CodeReaderError::NotFound(path.to_owned()));
                }
                Ok(FileContent {
                    text: "x".repeat(SNIPPET_BYTES),
                    note: None,
                })
            });
        reader.expect_list().returning(move |_, _, directory| {
            let count = if directory == "tests" { fitting + 5 } else { 0 };
            Ok(Listing {
                entries: (0..count)
                    .map(|n| Entry {
                        path: format!("tests/{n:02}_test.rs"),
                        kind: EntryKind::File,
                    })
                    .collect(),
                note: None,
            })
        });
        let files = (0..fitting + 5)
            .map(|n| changed(&format!("{n:02}.rs"), Some("")))
            .collect();

        let context = gather(reader, files).await.unwrap();

        assert_eq!(context.related.snippets.len(), fitting);
        assert_eq!(context.related.skipped.len(), 5);
    }
}

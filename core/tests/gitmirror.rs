use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

use pr_reviewer_core::adapter::gitmirror::GitMirror;
use pr_reviewer_core::platform::port::code_reader::{
    CodeReader, CodeReaderError, CommitId, EntryKind, RemoteRepository,
};
use reqwest::header::{AUTHORIZATION, HeaderValue};
use secrecy::SecretString;
use tempfile::TempDir;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "not-a-real-token";

struct Fixture {
    temp: TempDir,
    source: PathBuf,
    base: CommitId,
    head: CommitId,
}

fn run(directory: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(directory)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "a")
        .env("GIT_AUTHOR_EMAIL", "a@example.com")
        .env("GIT_COMMITTER_NAME", "a")
        .env("GIT_COMMITTER_EMAIL", "a@example.com")
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn commit(directory: &Path, message: &str) -> CommitId {
    run(directory, &["add", "-A"]);
    run(directory, &["commit", "--quiet", "-m", message]);
    CommitId::parse(&run(directory, &["rev-parse", "HEAD"])).unwrap()
}

fn script(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn fixture() -> Fixture {
    let temp = TempDir::new().unwrap();
    let source = temp.path().join("remote/acme/shop.git");
    std::fs::create_dir_all(source.join("src")).unwrap();
    run(&source, &["init", "--quiet"]);
    std::fs::write(source.join("src/lib.rs"), "fn total() {}\n").unwrap();
    let base = commit(&source, "base");
    std::fs::write(source.join("src/lib.rs"), "fn total() {}\nfn tax() {}\n").unwrap();
    std::fs::write(source.join("-n"), "dash\n").unwrap();
    std::fs::write(source.join("blob.bin"), b"total\0\x01").unwrap();
    symlink("/etc/hosts", source.join("escape")).unwrap();
    run(&source, &["add", "-A"]);
    let link = format!("160000,{},vendor", base.as_str());
    run(&source, &["update-index", "--add", "--cacheinfo", &link]);
    run(&source, &["commit", "--quiet", "-m", "head"]);
    let head = CommitId::parse(&run(&source, &["rev-parse", "HEAD"])).unwrap();
    Fixture {
        temp,
        source,
        base,
        head,
    }
}

impl Fixture {
    fn mirror(&self) -> GitMirror {
        let remote = format!("file://{}", self.temp.path().join("remote").display());
        GitMirror::new(self.temp.path().join("mirrors")).with_remote_base(&remote)
    }

    async fn fetched(&self) -> GitMirror {
        let mirror = self.mirror();
        mirror
            .fetch(&shop(), &[self.head.clone(), self.base.clone()], &token())
            .await
            .unwrap();
        mirror
    }
}

fn shop() -> RemoteRepository {
    RemoteRepository::new("acme", "shop").unwrap()
}

fn token() -> SecretString {
    SecretString::from(TOKEN)
}

fn basic_header() -> HeaderValue {
    reqwest::Client::new()
        .get("http://localhost")
        .basic_auth("x-access-token", Some(TOKEN))
        .build()
        .unwrap()
        .headers()[AUTHORIZATION]
        .clone()
}

fn files_under(directory: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .flat_map(|path| {
            if path.is_dir() {
                files_under(&path)
            } else {
                vec![path]
            }
        })
        .collect()
}

#[tokio::test]
async fn head_and_base_are_both_readable_after_a_fetch() {
    let repository = shop();
    let fixture = fixture();
    let mirror = fixture.fetched().await;

    let head = mirror.read_file(&repository, &fixture.head, "./src/lib.rs", 1);
    assert_eq!(head.await.unwrap().text, "fn total() {}\nfn tax() {}\n");
    let base = mirror.read_file(&repository, &fixture.base, "src/lib.rs", 1);
    assert_eq!(base.await.unwrap().text, "fn total() {}\n");
}

#[tokio::test]
async fn search_and_list_answer_from_the_given_commit() {
    let fixture = fixture();
    let mirror = fixture.fetched().await;

    let found = mirror.search(&shop(), &fixture.head, "tax").await.unwrap();
    assert_eq!(found.matches.len(), 1);
    assert_eq!(found.matches[0].path, "src/lib.rs");
    assert_eq!(found.matches[0].line, 2);
    assert_eq!(found.matches[0].text, "fn tax() {}");
    let before = mirror.search(&shop(), &fixture.base, "tax").await.unwrap();
    assert!(before.matches.is_empty());

    let root = mirror.list(&shop(), &fixture.head, "").await.unwrap();
    let kinds: Vec<(&str, EntryKind)> = root
        .entries
        .iter()
        .map(|entry| (entry.path.as_str(), entry.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            ("-n", EntryKind::File),
            ("blob.bin", EntryKind::File),
            ("escape", EntryKind::Symlink),
            ("src", EntryKind::Directory),
            ("vendor", EntryKind::Submodule),
        ]
    );
    let src = mirror.list(&shop(), &fixture.head, "src/").await.unwrap();
    assert_eq!(src.entries[0].path, "src/lib.rs");
}

#[tokio::test]
async fn nothing_outside_the_commit_can_be_read() {
    let fixture = fixture();
    let mirror = fixture.fetched().await;
    let read = async |path: &str| mirror.read_file(&shop(), &fixture.head, path, 1).await;

    for path in ["../secret", "src/../../secret", "/etc/hosts"] {
        assert!(
            matches!(read(path).await, Err(CodeReaderError::InvalidInput(_))),
            "{path}"
        );
        assert!(matches!(
            mirror.list(&shop(), &fixture.head, path).await,
            Err(CodeReaderError::InvalidInput(_))
        ));
    }
    assert!(matches!(
        read("escape").await,
        Err(CodeReaderError::Symlink(_))
    ));
    assert!(matches!(
        read("escape/x").await,
        Err(CodeReaderError::NotFound(_))
    ));
    assert!(matches!(
        read("vendor").await,
        Err(CodeReaderError::NotAFile(_))
    ));
    assert!(matches!(
        read("blob.bin").await,
        Err(CodeReaderError::Binary(_))
    ));
    assert!(matches!(
        read(":(top)src/lib.rs").await,
        Err(CodeReaderError::NotFound(_))
    ));
    assert_eq!(read("-n").await.unwrap().text, "dash\n");
    for text in ["--no-index", "--open-files-in-pager=id", "localhost"] {
        let found = mirror.search(&shop(), &fixture.head, text).await.unwrap();
        assert!(found.matches.is_empty(), "{text}");
    }
    assert!(CommitId::parse("--upload-pack=id").is_err());
    assert!(CommitId::parse("HEAD").is_err());
    assert!(RemoteRepository::new("..", "shop").is_err());
    assert!(RemoteRepository::new("acme", "a/b").is_err());
    assert!(RemoteRepository::new("-acme", "shop").is_err());
}

#[tokio::test]
async fn a_hook_in_the_mirror_does_not_run_and_submodules_are_not_fetched() {
    let repository = shop();
    let fixture = fixture();
    let mirror = fixture.mirror();
    mirror
        .fetch(&shop(), std::slice::from_ref(&fixture.base), &token())
        .await
        .unwrap();
    let marker = fixture.temp.path().join("ran");
    let hooks = fixture.temp.path().join("mirrors/acme/shop.git/hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    script(
        &hooks.join("reference-transaction"),
        &format!("touch '{}'", marker.display()),
    );

    mirror
        .fetch(&shop(), std::slice::from_ref(&fixture.head), &token())
        .await
        .unwrap();

    assert!(!marker.exists());
    let inside = mirror.read_file(&repository, &fixture.head, "vendor/src/lib.rs", 1);
    assert!(matches!(inside.await, Err(CodeReaderError::NotFound(_))));
    assert!(
        !fixture
            .temp
            .path()
            .join("mirrors/acme/shop.git/modules")
            .exists()
    );
}

#[tokio::test]
async fn large_results_are_cut_and_say_so() {
    let fixture = fixture();
    std::fs::write(fixture.source.join("long.txt"), "needle\n".repeat(2500)).unwrap();
    std::fs::write(fixture.source.join("wide.txt"), "é".repeat(100_000)).unwrap();
    std::fs::create_dir(fixture.source.join("many")).unwrap();
    for number in 0..501 {
        std::fs::write(fixture.source.join(format!("many/{number}")), "x").unwrap();
    }
    let head = commit(&fixture.source, "large");
    let mirror = fixture.mirror();
    mirror
        .fetch(&shop(), std::slice::from_ref(&head), &token())
        .await
        .unwrap();

    let long = mirror
        .read_file(&shop(), &head, "long.txt", 1)
        .await
        .unwrap();
    assert_eq!(long.text.lines().count(), 2000);
    assert_eq!(long.note.as_deref(), Some("cut before line 2001"));
    let rest = mirror.read_file(&shop(), &head, "long.txt", 2001).await;
    let rest = rest.unwrap();
    assert_eq!((rest.text.lines().count(), rest.note), (500, None));

    let wide = mirror
        .read_file(&shop(), &head, "wide.txt", 1)
        .await
        .unwrap();
    assert_eq!(wide.text.len(), 64 * 1024);
    assert!(wide.note.unwrap().contains("too long"));

    let found = mirror.search(&shop(), &head, "needle").await.unwrap();
    assert_eq!(found.matches.len(), 200);
    assert!(found.note.unwrap().contains("first 200 matches"));
    let found = mirror.search(&shop(), &head, "é").await.unwrap();
    assert!(found.matches[0].text.len() <= 502);
    assert!(found.note.unwrap().contains("long lines"));

    let many = mirror.list(&shop(), &head, "many").await.unwrap();
    assert_eq!(many.entries.len(), 500);
    assert!(many.note.unwrap().contains("500 of 501"));
}

#[tokio::test]
async fn a_commit_the_remote_does_not_have_is_reported_as_missing() {
    let fixture = fixture();
    let mirror = fixture.fetched().await;
    let unknown = CommitId::parse(&"1".repeat(40)).unwrap();

    let fetched = mirror
        .fetch(&shop(), std::slice::from_ref(&unknown), &token())
        .await;
    assert!(
        matches!(fetched, Err(CodeReaderError::MissingCommit(_))),
        "{fetched:?}"
    );
    assert!(matches!(
        mirror.search(&shop(), &unknown, "total").await,
        Err(CodeReaderError::MissingCommit(_))
    ));
}

#[tokio::test]
async fn fetched_commits_are_not_fetched_again() {
    let fixture = fixture();
    let mirror = fixture.fetched().await;
    std::fs::remove_dir_all(&fixture.source).unwrap();

    mirror
        .fetch(&shop(), std::slice::from_ref(&fixture.head), &token())
        .await
        .unwrap();
}

#[tokio::test]
async fn the_token_reaches_the_remote_but_not_arguments_or_the_mirror() {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(
            ResponseTemplate::new(401).insert_header("WWW-Authenticate", "Basic realm=\"x\""),
        )
        .mount(&server)
        .await;
    let temp = TempDir::new().unwrap();
    let log = temp.path().join("arguments");
    let program = temp.path().join("git-logging");
    script(
        &program,
        &format!(
            "printf '%s\\n' \"$@\" >> '{}'\nexec git \"$@\"",
            log.display()
        ),
    );
    let mirror = GitMirror::new(temp.path().join("mirrors"))
        .with_remote_base(&server.uri())
        .with_program(program);
    let head = CommitId::parse(&"2".repeat(40)).unwrap();

    let fetched = mirror.fetch(&shop(), &[head], &token()).await;

    assert!(
        matches!(fetched, Err(CodeReaderError::Rejected)),
        "{fetched:?}"
    );
    let expected = basic_header();
    let requests = server.received_requests().await.unwrap();
    assert!(requests.iter().any(|request| {
        request
            .headers
            .get("authorization")
            .is_some_and(|v| *v == expected)
    }));
    assert!(!std::fs::read_to_string(&log).unwrap().contains(TOKEN));
    for file in files_under(&temp.path().join("mirrors")) {
        let content = String::from_utf8_lossy(&std::fs::read(&file).unwrap()).into_owned();
        assert!(!content.contains(TOKEN), "{file:?}");
    }
}

#[tokio::test]
async fn the_token_is_not_sent_to_a_host_the_remote_redirects_to() {
    let other = MockServer::start().await;
    Mock::given(any())
        .respond_with(
            ResponseTemplate::new(401).insert_header("WWW-Authenticate", "Basic realm=\"x\""),
        )
        .mount(&other)
        .await;
    let server = MockServer::start().await;
    let target = format!(
        "{}/acme/shop.git/info/refs?service=git-upload-pack",
        other.uri()
    );
    Mock::given(any())
        .respond_with(ResponseTemplate::new(301).insert_header("Location", target.as_str()))
        .mount(&server)
        .await;
    let temp = TempDir::new().unwrap();
    let mirror = GitMirror::new(temp.path().to_owned()).with_remote_base(&server.uri());
    let head = CommitId::parse(&"3".repeat(40)).unwrap();

    assert!(mirror.fetch(&shop(), &[head], &token()).await.is_err());

    let requests = other.received_requests().await.unwrap();
    assert!(!requests.is_empty());
    assert!(
        requests
            .iter()
            .all(|request| !request.headers.contains_key("authorization"))
    );
}

#[tokio::test]
async fn a_server_error_is_reported_as_unreachable() {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let temp = TempDir::new().unwrap();
    let mirror = GitMirror::new(temp.path().to_owned()).with_remote_base(&server.uri());
    let head = CommitId::parse(&"4".repeat(40)).unwrap();

    let fetched = mirror.fetch(&shop(), &[head], &token()).await;

    assert!(
        matches!(fetched, Err(CodeReaderError::Unreachable(_))),
        "{fetched:?}"
    );
}

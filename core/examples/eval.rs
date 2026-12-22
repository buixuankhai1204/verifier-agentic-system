use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::Arc;

use pr_reviewer_core::adapter::anthropic::AnthropicProvider;
use pr_reviewer_core::adapter::gitmirror::GitMirror;
use pr_reviewer_core::adapter::keychain::Keychain;
use pr_reviewer_core::domain::budget::{TokenBudget, Usage};
use pr_reviewer_core::domain::finding::{DiffSide, Severity};
use pr_reviewer_core::domain::provider::ProviderKind;
use pr_reviewer_core::domain::repository::Settings;
use pr_reviewer_core::domain::scoring::{
    CaseScore, Expected, Place, Reported, TrailPlace, score, totals,
};
use pr_reviewer_core::platform::port::ai_provider::{AiError, AiProvider};
use pr_reviewer_core::platform::port::code_host::ChangedFile;
use pr_reviewer_core::platform::port::code_reader::{CodeReader, CommitId, RemoteRepository};
use pr_reviewer_core::platform::port::secret_store::{SecretKind, SecretStore};
use pr_reviewer_core::usecase::agent_loop::{AgentLoop, AgentLoopError, RunReport};
use pr_reviewer_core::usecase::gather_context::{ContextRequest, GatherContext};
use pr_reviewer_core::usecase::review_passes::{PassRequest, ReviewPassError, ReviewPasses};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use tempfile::TempDir;

const MAX_TURNS: u32 = 30;
const SPEND_FLAG: &str = "--spend-tokens";
const USAGE: &str = "\
usage: eval score [results directory]
       eval run --spend-tokens [--model <id>] [--case <name>] [--lessons <file>]";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    title: String,
    description: String,
    lens: Option<String>,
    #[serde(default)]
    unchanged_only: bool,
    #[serde(default)]
    missing_change: bool,
    #[serde(default)]
    planted: Vec<ListedPlace>,
    #[serde(default)]
    cause: Vec<ListedPlace>,
    #[serde(default)]
    fix: Vec<ListedPlace>,
    #[serde(default)]
    flow: Vec<ListedPlace>,
}

#[derive(Debug, Deserialize)]
struct ListedPlace {
    path: String,
    lines: [u32; 2],
}

fn places(listed: &[ListedPlace]) -> Vec<Place> {
    listed
        .iter()
        .map(|place| Place {
            path: place.path.clone(),
            first_line: place.lines[0],
            last_line: place.lines[1],
        })
        .collect()
}

struct Case {
    name: String,
    directory: PathBuf,
    manifest: Manifest,
}

impl Case {
    fn kind(&self) -> String {
        let manifest = &self.manifest;
        let mut kind = manifest
            .lens
            .clone()
            .unwrap_or_else(|| "no planted bug".to_owned());
        if manifest.unchanged_only {
            kind.push_str(", shows in an unchanged file");
        }
        if manifest.missing_change {
            kind.push_str(", a missing change");
        }
        let flow: BTreeSet<&str> = manifest
            .flow
            .iter()
            .map(|place| place.path.as_str())
            .collect();
        if !flow.is_empty() {
            let _ = write!(kind, ", flow across {} files", flow.len());
        }
        kind
    }

    fn expected(&self) -> Expected {
        Expected {
            planted: places(&self.manifest.planted),
            cause: places(&self.manifest.cause),
            fix: places(&self.manifest.fix),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Level {
    Blocker,
    ShouldFix,
    Nit,
    Question,
}

impl Level {
    fn label(self) -> &'static str {
        match self {
            Self::Blocker => "blocker",
            Self::ShouldFix => "should fix",
            Self::Nit => "nit",
            Self::Question => "question",
        }
    }
}

impl From<Severity> for Level {
    fn from(severity: Severity) -> Self {
        match severity {
            Severity::Blocker => Self::Blocker,
            Severity::ShouldFix => Self::ShouldFix,
            Severity::Nit => Self::Nit,
            Severity::Question => Self::Question,
        }
    }
}

impl From<Level> for Severity {
    fn from(level: Level) -> Self {
        match level {
            Level::Blocker => Self::Blocker,
            Level::ShouldFix => Self::ShouldFix,
            Level::Nit => Self::Nit,
            Level::Question => Self::Question,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RecordedSide {
    Left,
    Right,
}

impl From<RecordedSide> for DiffSide {
    fn from(side: RecordedSide) -> Self {
        match side {
            RecordedSide::Left => Self::Left,
            RecordedSide::Right => Self::Right,
        }
    }
}

impl From<DiffSide> for RecordedSide {
    fn from(side: DiffSide) -> Self {
        match side {
            DiffSide::Left => Self::Left,
            DiffSide::Right => Self::Right,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct RecordedPlace {
    path: String,
    line: u32,
    side: RecordedSide,
    checked: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct RecordedComment {
    severity: Level,
    path: String,
    line: u32,
    scenario: String,
    body: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    trail: Vec<RecordedPlace>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Tokens {
    input: u64,
    output: u64,
    cache_write: u64,
    cache_read: u64,
}

impl From<Usage> for Tokens {
    fn from(usage: Usage) -> Self {
        Self {
            input: usage.input_tokens,
            output: usage.output_tokens,
            cache_write: usage.cache_write_tokens,
            cache_read: usage.cache_read_tokens,
        }
    }
}

impl From<&Tokens> for Usage {
    fn from(tokens: &Tokens) -> Self {
        Self {
            input_tokens: tokens.input,
            output_tokens: tokens.output,
            cache_write_tokens: tokens.cache_write,
            cache_read_tokens: tokens.cache_read,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct Recorded {
    model: String,
    tokens: Tokens,
    #[serde(default)]
    comments: Vec<RecordedComment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    failed: Option<String>,
}

fn eval_directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../eval")
}

fn read_json<T: for<'a> Deserialize<'a>>(path: &Path) -> Result<T, String> {
    let text = fs::read_to_string(path).map_err(|error| failure(path, error))?;
    serde_json::from_str(&text).map_err(|error| failure(path, error))
}

fn failure(path: &Path, error: impl std::fmt::Display) -> String {
    format!("{}: {error}", path.display())
}

fn entries(directory: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = fs::read_dir(directory)
        .and_then(|entries| {
            entries
                .map(|entry| entry.map(|entry| entry.path()))
                .collect::<Result<Vec<_>, _>>()
        })
        .map_err(|error| failure(directory, error))?;
    found.sort();
    Ok(found)
}

fn load_cases(directory: &Path) -> Result<Vec<Case>, String> {
    entries(directory)?
        .into_iter()
        .filter(|path| path.is_dir())
        .map(|directory| {
            Ok(Case {
                name: directory
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                manifest: read_json(&directory.join("case.json"))?,
                directory,
            })
        })
        .collect()
}

fn load_results(directory: &Path, cases: &[Case]) -> Result<BTreeMap<String, Recorded>, String> {
    let mut results = BTreeMap::new();
    for path in entries(directory)? {
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        if !cases.iter().any(|case| case.name == name) {
            return Err(failure(&path, "no case has this name"));
        }
        results.insert(name.into_owned(), read_json(&path)?);
    }
    Ok(results)
}

fn score_of(case: &Case, recorded: &Recorded) -> CaseScore {
    let comments = recorded
        .comments
        .iter()
        .map(|comment| Reported {
            severity: comment.severity.into(),
            path: comment.path.clone(),
            line: comment.line,
            scenario: comment.scenario.clone(),
            body: comment.body.clone(),
            trail: comment
                .trail
                .iter()
                .map(|step| TrailPlace {
                    path: step.path.clone(),
                    line: step.line,
                    side: step.side.into(),
                    checked: step.checked,
                })
                .collect(),
        })
        .collect();
    score(&case.expected(), comments, Usage::from(&recorded.tokens))
}

fn printable(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

fn report(cases: &[Case], results: &BTreeMap<String, Recorded>) -> String {
    let mut text = String::new();
    let mut scores = Vec::new();
    let mut failed = Usage::default();
    for case in cases {
        let name = &case.name;
        let Some(recorded) = results.get(name) else {
            let _ = writeln!(text, "{name}: not recorded");
            continue;
        };
        let model = printable(&recorded.model);
        if let Some(reason) = &recorded.failed {
            let tokens = Usage::from(&recorded.tokens);
            failed += tokens;
            let _ = writeln!(
                text,
                "{name}: failed, tokens {}, model {model}: {}",
                tokens.total(),
                printable(reason)
            );
            continue;
        }
        let score = score_of(case, recorded);
        let verdict = match (score.planted, score.found()) {
            (false, _) => "clean",
            (true, true) => "found",
            (true, false) => "missed",
        };
        let _ = writeln!(
            text,
            "{name}: {verdict}, false alarms {}, tokens {}, model {model}",
            score.false_alarms(),
            score.tokens.total()
        );
        let _ = writeln!(text, "  case: {}", case.kind());
        let placement: Vec<String> = [
            ("on the cause", score.on_cause),
            ("names the fix", score.names_fix),
        ]
        .into_iter()
        .filter_map(|(label, outcome)| Some(format!("{label}: {}", yes_no(outcome?))))
        .collect();
        if !placement.is_empty() {
            let _ = writeln!(text, "  {}", placement.join(", "));
        }
        for judged in &score.comments {
            let comment = &judged.comment;
            let _ = writeln!(
                text,
                "  [{}] {}:{} trigger: {}, fix: {}, {}: {}",
                Level::from(comment.severity).label(),
                printable(&comment.path),
                comment.line,
                yes_no(judged.has_trigger),
                yes_no(judged.has_fix),
                if judged.found_the_bug {
                    "planted bug"
                } else {
                    "false alarm"
                },
                printable(comment.body.lines().next().unwrap_or_default()),
            );
        }
        scores.push(score);
    }
    let totals = totals(&scores);
    let mut tokens = totals.tokens;
    tokens += failed;
    let _ = writeln!(
        text,
        "total: scored {} of {} cases, found {} of {} planted bugs, on the cause {} of {}, names the fix {} of {}, missed {}, false alarms {}, tokens {}",
        scores.len(),
        cases.len(),
        totals.found,
        totals.planted,
        totals.on_cause.hit,
        totals.on_cause.of,
        totals.names_fix.hit,
        totals.names_fix.of,
        totals.missed,
        totals.false_alarms,
        tokens.total()
    );
    text
}

fn git(directory: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new("git");
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        command.env_remove(name);
    }
    let output = command
        .current_dir(directory)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "eval")
        .env("GIT_AUTHOR_EMAIL", "eval@invalid")
        .env("GIT_COMMITTER_NAME", "eval")
        .env("GIT_COMMITTER_EMAIL", "eval@invalid")
        .args(args)
        .output()
        .map_err(|error| failure(directory, error))?;
    if !output.status.success() {
        return Err(failure(directory, String::from_utf8_lossy(&output.stderr)));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .trim_end()
        .to_owned())
}

fn overlay(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|error| failure(to, error))?;
    for path in entries(from)? {
        let target = to.join(path.file_name().unwrap_or_default());
        if path.is_dir() {
            overlay(&path, &target)?;
        } else {
            fs::read(&path)
                .and_then(|bytes| fs::write(&target, bytes))
                .map_err(|error| failure(&path, error))?;
        }
    }
    Ok(())
}

struct Fixture {
    temp: TempDir,
    repository: RemoteRepository,
    base: CommitId,
    head: CommitId,
    files: Vec<ChangedFile>,
}

fn commit(directory: &Path, tree: &Path) -> Result<CommitId, String> {
    overlay(tree, directory)?;
    git(directory, &["add", "-A"])?;
    git(directory, &["commit", "--quiet", "-m", "step"])?;
    CommitId::parse(&git(directory, &["rev-parse", "HEAD"])?).map_err(|error| error.to_string())
}

fn changed_file(source: &Path, line: &str) -> Result<ChangedFile, String> {
    let (status, path) = line
        .split_once('\t')
        .ok_or_else(|| format!("unexpected diff line: {line}"))?;
    let diff = git(
        source,
        &["diff", "--no-ext-diff", "HEAD~1", "HEAD", "--", path],
    )?;
    Ok(ChangedFile {
        path: path.to_owned(),
        previous_path: None,
        status: if status == "A" { "added" } else { "modified" }.to_owned(),
        patch: diff.find("@@").map(|start| diff[start..].to_owned()),
    })
}

fn fixture(case: &Case) -> Result<Fixture, String> {
    let temp = TempDir::new().map_err(|error| error.to_string())?;
    let repository =
        RemoteRepository::new("eval", &case.name).map_err(|error| error.to_string())?;
    let source = temp.path().join(format!("remote/eval/{}.git", case.name));
    fs::create_dir_all(&source).map_err(|error| failure(&source, error))?;
    git(&source, &["init", "--quiet"])?;
    let base = commit(&source, &case.directory.join("base"))?;
    let head = commit(&source, &case.directory.join("head"))?;
    let files = git(
        &source,
        &["diff", "--no-renames", "--name-status", "HEAD~1", "HEAD"],
    )?
    .lines()
    .map(|line| changed_file(&source, line))
    .collect::<Result<_, _>>()?;
    Ok(Fixture {
        temp,
        repository,
        base,
        head,
        files,
    })
}

struct Reviewer {
    provider: Arc<dyn AiProvider>,
    key: SecretString,
    model: String,
    lessons: Vec<String>,
}

impl Reviewer {
    async fn review(&self, case: &Case) -> Result<Recorded, String> {
        let fixture = fixture(case)?;
        let remote = format!("file://{}", fixture.temp.path().join("remote").display());
        let reader: Arc<dyn CodeReader> =
            Arc::new(GitMirror::new(fixture.temp.path().join("mirrors")).with_remote_base(&remote));
        let context = GatherContext::new(Arc::clone(&reader))
            .run(
                &ContextRequest {
                    repository: fixture.repository.clone(),
                    base: fixture.base,
                    head: fixture.head.clone(),
                    files: fixture.files.clone(),
                },
                &SecretString::from("unused"),
            )
            .await
            .map_err(|error| error.to_string())?;
        let request = PassRequest {
            model: self.model.clone(),
            repository: fixture.repository,
            head: fixture.head,
            title: case.manifest.title.clone(),
            description: case.manifest.description.clone(),
            files: fixture.files,
            discussion: Vec::new(),
            context,
            lessons: self.lessons.clone(),
        };
        let mut budget = TokenBudget::new(Settings::default().token_budget);
        let mut run = RunReport::default();
        let outcome = ReviewPasses::new(
            AgentLoop::new(Arc::clone(&self.provider), MAX_TURNS),
            reader,
        )
        .run(&self.key, &request, &mut budget, &mut run)
        .await;
        let mut models: Vec<String> = run.models.into_iter().collect();
        if models.is_empty() {
            models.push(self.model.clone());
        }
        let mut recorded = Recorded {
            model: models.join(", "),
            tokens: budget.used().into(),
            comments: Vec::new(),
            failed: None,
        };
        match outcome {
            Ok(outcome) => {
                recorded.comments = outcome
                    .findings
                    .into_iter()
                    .map(|finding| RecordedComment {
                        severity: finding.severity.into(),
                        path: finding.location.path,
                        line: finding.location.line,
                        scenario: finding.scenario,
                        body: finding.body,
                        trail: finding
                            .trail
                            .into_iter()
                            .map(|step| RecordedPlace {
                                path: step.path,
                                line: step.line,
                                side: step.side.into(),
                                checked: step.checked,
                            })
                            .collect(),
                    })
                    .collect();
            }
            Err(ReviewPassError::Agent(AgentLoopError::Provider(AiError::Rejected))) => {
                return Err(AiError::Rejected.to_string());
            }
            Err(error) => recorded.failed = Some(error.to_string()),
        }
        Ok(recorded)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Request {
    Score(Option<PathBuf>),
    Run {
        model: String,
        case: Option<String>,
        lessons: Option<PathBuf>,
    },
}

fn parse(args: &[String]) -> Result<Request, String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["score"] => Ok(Request::Score(None)),
        ["score", directory] => Ok(Request::Score(Some(PathBuf::from(directory)))),
        ["run", options @ ..] => {
            let mut spend = false;
            let mut model = Settings::default().model;
            let mut case = None;
            let mut lessons = None;
            let mut options = options.iter();
            while let Some(option) = options.next() {
                let mut value = || options.next().ok_or(USAGE);
                match *option {
                    SPEND_FLAG => spend = true,
                    "--model" => model = (*value()?).to_owned(),
                    "--case" => case = Some((*value()?).to_owned()),
                    "--lessons" => lessons = Some(PathBuf::from(value()?)),
                    _ => return Err(USAGE.to_owned()),
                }
            }
            if !spend {
                return Err(format!(
                    "a run calls the AI provider and spends your tokens, pass {SPEND_FLAG}"
                ));
            }
            Ok(Request::Run {
                model,
                case,
                lessons,
            })
        }
        _ => Err(USAGE.to_owned()),
    }
}

async fn reviewer(model: String, lessons: Option<PathBuf>) -> Result<Reviewer, String> {
    let lessons = match lessons {
        Some(path) => fs::read_to_string(&path)
            .map_err(|error| failure(&path, error))?
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(str::to_owned)
            .collect(),
        None => Vec::new(),
    };
    let key = Keychain::platform()
        .map_err(|error| error.to_string())?
        .read(SecretKind::AiKey(ProviderKind::Anthropic))
        .await
        .map_err(|error| error.to_string())?
        .ok_or("no AI key in the keychain, save one in the app first")?;
    Ok(Reviewer {
        provider: Arc::new(AnthropicProvider::new().map_err(|error| error.to_string())?),
        key,
        model,
        lessons,
    })
}

async fn execute(request: Request) -> Result<(), String> {
    let cases = load_cases(&eval_directory().join("cases"))?;
    let recorded = eval_directory().join("recorded");
    match request {
        Request::Score(directory) => {
            let results = load_results(&directory.unwrap_or(recorded), &cases)?;
            print!("{}", report(&cases, &results));
        }
        Request::Run {
            model,
            case,
            lessons,
        } => {
            let chosen: Vec<&Case> = cases
                .iter()
                .filter(|known| case.as_ref().is_none_or(|name| *name == known.name))
                .collect();
            if chosen.is_empty() {
                return Err("no case has this name".to_owned());
            }
            let reviewer = reviewer(model, lessons).await?;
            for case in chosen {
                eprintln!("reviewing {}", case.name);
                let result = reviewer.review(case).await?;
                let path = recorded.join(format!("{}.json", case.name));
                let text =
                    serde_json::to_string_pretty(&result).map_err(|error| error.to_string())?;
                fs::write(&path, text + "\n").map_err(|error| failure(&path, error))?;
            }
            print!("{}", report(&cases, &load_results(&recorded, &cases)?));
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match parse(&args) {
        Ok(request) => execute(request).await,
        Err(error) => Err(error),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;
    use pr_reviewer_core::platform::port::ai_provider::{
        AssistantTurn, KeyCheck, Message, Prompt, Reply, ReplyFailure, StopReason,
    };
    use pr_reviewer_core::usecase::prompts::review::{DISPROVE, LENSES, MISSING, WRITE};
    use serde_json::json;

    use super::*;

    fn cases() -> Vec<Case> {
        load_cases(&eval_directory().join("cases")).unwrap()
    }

    fn case(name: &str) -> Case {
        cases().into_iter().find(|case| case.name == name).unwrap()
    }

    #[test]
    fn eleven_cases_plant_a_bug_across_every_lens_and_three_are_clean() {
        let cases = cases();
        let planted: Vec<&Case> = cases
            .iter()
            .filter(|case| !case.manifest.planted.is_empty())
            .collect();

        assert_eq!((planted.len(), cases.len() - planted.len()), (11, 3));
        let lenses: BTreeSet<&str> = planted
            .iter()
            .filter_map(|case| case.manifest.lens.as_deref())
            .collect();
        assert_eq!(lenses, LENSES.iter().map(|lens| lens.name).collect());
        assert!(planted.iter().all(|case| case.manifest.lens.is_some()));
        assert!(planted.iter().any(|case| case.manifest.missing_change));
        assert!(
            planted
                .iter()
                .filter(|case| case.manifest.unchanged_only)
                .count()
                >= 2
        );
    }

    #[test]
    fn every_case_has_a_diff_and_planted_places_that_exist_at_the_head() {
        for case in cases() {
            let fixture = fixture(&case).unwrap();
            let source = fixture
                .temp
                .path()
                .join(format!("remote/eval/{}.git", case.name));

            assert!(!fixture.files.is_empty(), "{}", case.name);
            assert!(
                fixture.files.iter().all(|file| file.patch.is_some()),
                "{}",
                case.name
            );
            let manifest = &case.manifest;
            let listed = [
                &manifest.planted,
                &manifest.cause,
                &manifest.fix,
                &manifest.flow,
            ];
            for place in listed.into_iter().flat_map(|listed| places(listed)) {
                let text = fs::read_to_string(source.join(&place.path)).unwrap();
                assert!(
                    place.first_line >= 1
                        && place.first_line <= place.last_line
                        && place.last_line as usize <= text.lines().count(),
                    "{} {}",
                    case.name,
                    place.path
                );
            }
            let outside = case
                .expected()
                .planted
                .iter()
                .any(|place| fixture.files.iter().all(|file| file.path != place.path));
            assert_eq!(outside, case.manifest.unchanged_only, "{}", case.name);
        }
    }

    #[test]
    fn three_bugs_and_a_clean_change_cross_four_or_more_files() {
        let cases = cases();
        let flows: Vec<&Case> = cases
            .iter()
            .filter(|case| {
                let files: BTreeSet<&str> = case
                    .manifest
                    .flow
                    .iter()
                    .map(|place| place.path.as_str())
                    .collect();
                !case.manifest.planted.is_empty() && files.len() >= 4
            })
            .collect();

        assert!(flows.len() >= 3);
        assert!(flows.iter().any(|case| case.manifest.missing_change));
        for case in flows {
            let expected = case.expected();
            let changed = fixture(case).unwrap().files;
            assert!(!expected.cause.is_empty(), "{}", case.name);
            assert!(!expected.fix.is_empty(), "{}", case.name);
            for cause in &expected.cause {
                assert!(
                    changed.iter().any(|file| file.path == cause.path),
                    "{}",
                    case.name
                );
                assert!(expected.planted.contains(cause), "{}", case.name);
            }
        }
        assert!(cases.iter().any(|case| {
            case.manifest.planted.is_empty() && fixture(case).unwrap().files.len() >= 4
        }));
    }

    #[test]
    fn an_edit_that_keeps_the_size_and_time_of_a_file_is_still_committed() {
        let temp = TempDir::new().unwrap();
        let [base, head, source] = ["base", "head", "source"].map(|name| temp.path().join(name));
        let written = std::time::SystemTime::UNIX_EPOCH;
        for (tree, text) in [(&base, "a = 1\n"), (&head, "a = 3\n")] {
            fs::create_dir_all(tree).unwrap();
            fs::write(tree.join("a.py"), text).unwrap();
            fs::File::options()
                .write(true)
                .open(tree.join("a.py"))
                .unwrap()
                .set_modified(written)
                .unwrap();
        }
        fs::create_dir_all(&source).unwrap();
        git(&source, &["init", "--quiet"]).unwrap();
        commit(&source, &base).unwrap();

        commit(&source, &head).unwrap();
    }

    #[test]
    fn the_sample_results_score_to_known_numbers() {
        let cases = cases();
        let results = load_results(&eval_directory().join("recorded/sample"), &cases).unwrap();

        let text = report(&cases, &results);

        for expected in [
            "empty-basket-average: found, false alarms 0, tokens 1320",
            "  [should fix] shop/basket.py:6 trigger: yes, fix: yes, planted bug: I think",
            "  on the cause: yes, names the fix: yes",
            "renamed-event: missed, false alarms 1, tokens 1490",
            "  [nit] orders/payments.py:2 trigger: yes, fix: yes, false alarm: I would",
            "clean-extract-helper: clean, false alarms 0, tokens 740",
            "  case: compatibility and contracts, shows in an unchanged file",
            "  case: no planted bug",
            "seat-double-booking: not recorded",
            "total: scored 3 of 14 cases, found 1 of 2 planted bugs, on the cause 1 of 1, names the fix 1 of 1, missed 1, false alarms 1, tokens 3550",
        ] {
            assert!(text.contains(expected), "{expected}\n{text}");
        }
    }

    #[test]
    fn a_case_may_list_cause_fix_and_flow_places_and_the_kind_counts_the_flow_files() {
        let listed = |path: &str| json!({ "path": path, "lines": [1, 2] });
        let manifest = serde_json::from_value(json!({
            "title": "t",
            "description": "d",
            "cause": [listed("a.py")],
            "fix": [listed("b.py")],
            "flow": [listed("a.py"), listed("b.py"), listed("b.py")],
        }))
        .unwrap();
        let case = Case {
            name: "flow".to_owned(),
            directory: PathBuf::new(),
            manifest,
        };

        let expected = case.expected();

        assert_eq!(expected.cause, places(&case.manifest.cause));
        assert_eq!(expected.fix, places(&case.manifest.fix));
        assert_eq!(expected.cause[0].path, "a.py");
        assert_eq!(expected.fix[0].path, "b.py");
        assert!(case.kind().ends_with(", flow across 2 files"));
    }

    #[test]
    fn the_committed_results_still_match_the_cases() {
        load_results(&eval_directory().join("recorded"), &cases()).unwrap();
    }

    #[test]
    fn a_result_for_an_unknown_case_is_refused() {
        let temp = TempDir::new().unwrap();
        fs::write(temp.path().join("gone.json"), "{}").unwrap();

        let error = load_results(temp.path(), &cases()).unwrap_err();

        assert!(error.contains("no case has this name"), "{error}");
    }

    #[test]
    fn a_failed_case_counts_its_tokens_but_neither_a_miss_nor_an_alarm() {
        let recorded = Recorded {
            model: "model".to_owned(),
            tokens: Tokens {
                input: 7,
                ..Tokens::default()
            },
            comments: Vec::new(),
            failed: Some("the token budget\u{1b} is spent".to_owned()),
        };
        let cases = [case("renamed-event")];
        let results = BTreeMap::from([("renamed-event".to_owned(), recorded)]);

        let text = report(&cases, &results);

        assert!(
            text.contains(
                "renamed-event: failed, tokens 7, model model: the token budget  is spent"
            )
        );
        assert!(text.contains(
            "scored 0 of 1 cases, found 0 of 0 planted bugs, on the cause 0 of 0, names the fix 0 of 0, missed 0, false alarms 0, tokens 7"
        ));
    }

    #[test]
    fn a_run_is_refused_without_the_spend_flag() {
        let args = |text: &str| -> Vec<String> { text.split(' ').map(str::to_owned).collect() };

        assert!(parse(&args("run")).unwrap_err().contains(SPEND_FLAG));
        assert!(parse(&args("run --spend-tokens --case")).is_err());
        assert_eq!(
            parse(&args("run --spend-tokens")).unwrap(),
            Request::Run {
                model: "claude-sonnet-5-5".to_owned(),
                case: None,
                lessons: None,
            }
        );
        assert_eq!(parse(&args("score")).unwrap(), Request::Score(None));
    }

    struct Scripted {
        refusal: Option<AiError>,
        asked: Mutex<Vec<String>>,
    }

    #[async_trait]
    impl AiProvider for Scripted {
        async fn check_key(&self, _: &SecretString) -> Result<KeyCheck, AiError> {
            Ok(KeyCheck::Accepted)
        }

        async fn reply(
            &self,
            _: &SecretString,
            _: &Prompt,
            history: &[Message],
        ) -> Result<Reply, ReplyFailure> {
            let Some(Message::User(asked)) = history.first() else {
                panic!("a pass starts with its instructions");
            };
            self.asked.lock().unwrap().push(asked.clone());
            let usage = Usage {
                input_tokens: 10,
                ..Usage::default()
            };
            if let Some(error) = &self.refusal {
                return Err(ReplyFailure {
                    error: error.clone(),
                    usage,
                });
            }
            let place = json!({ "path": "worker/receipts.py", "line": 2, "side": "right" });
            let answer = if asked.starts_with(MISSING) {
                json!({ "candidates": [{
                    "severity": "blocker", "location": place, "caused_by": null,
                    "scenario": "a payment settles", "body": "no receipt is sent"
                }] })
            } else if asked.starts_with(DISPROVE) {
                json!({ "verdicts": [{
                    "id": 1, "confirmed": true, "unclear_intent": false, "reason": "read it",
                    "trail": [{
                        "role": "cause", "path": "worker/receipts.py", "line": 2, "side": "right",
                        "text": "bus.subscribe(\"order.paid\", mailer.send_receipt)"
                    }],
                    "scenario": "a payment settles"
                }] })
            } else if asked.starts_with(WRITE) {
                json!({ "comments": [{
                    "id": 1, "severity": "blocker", "impact": "I see no receipt going out.",
                    "trigger": "A payment settles.", "fix": "Subscribe to the new name."
                }] })
            } else {
                json!({ "candidates": [] })
            };
            Ok(Reply {
                turn: AssistantTurn(json!([])),
                text: answer.to_string(),
                tool_calls: Vec::new(),
                stop: StopReason::EndTurn,
                usage,
                model: "scripted".to_owned(),
                fell_back: false,
            })
        }
    }

    fn scripted(refusal: Option<AiError>) -> (Reviewer, Arc<Scripted>) {
        let provider = Arc::new(Scripted {
            refusal,
            asked: Mutex::new(Vec::new()),
        });
        let reviewer = Reviewer {
            provider: provider.clone(),
            key: SecretString::from("unused"),
            model: "scripted".to_owned(),
            lessons: Vec::new(),
        };
        (reviewer, provider)
    }

    #[tokio::test]
    async fn a_run_reviews_the_fixture_with_the_app_passes_and_records_the_comments() {
        let case = case("renamed-event");
        let (reviewer, provider) = scripted(None);

        let recorded = reviewer.review(&case).await.unwrap();

        let asked = provider.asked.lock().unwrap();
        assert!(asked[0].contains("R3 +     bus.publish(\\\"order.settled\\\""));
        assert!(asked[0].contains("bus.subscribe(\\\"order.paid\\\""));
        assert_eq!(recorded.tokens.input, 10 * asked.len() as u64);
        let trail = &recorded.comments[0].trail;
        assert_eq!(trail.len(), 1);
        assert_eq!(
            (trail[0].path.as_str(), trail[0].line, trail[0].checked),
            ("worker/receipts.py", 2, true)
        );
        assert!(matches!(trail[0].side, RecordedSide::Right));
        let score = score_of(&case, &recorded);
        assert!(score.found() && score.false_alarms() == 0);
        assert!(score.comments[0].has_trigger && score.comments[0].has_fix);
    }

    #[tokio::test]
    async fn a_failed_review_is_recorded_with_its_tokens() {
        let (reviewer, _) = scripted(Some(AiError::InvalidRequest("too long".to_owned())));

        let recorded = reviewer.review(&case("renamed-event")).await.unwrap();

        assert!(recorded.failed.unwrap().contains("too long"));
        assert_eq!(recorded.tokens.input, 10);
    }

    #[tokio::test]
    async fn a_rejected_key_stops_the_run_instead_of_recording_it() {
        let (reviewer, _) = scripted(Some(AiError::Rejected));

        let error = reviewer.review(&case("renamed-event")).await.unwrap_err();

        assert_eq!(error, AiError::Rejected.to_string());
    }
}

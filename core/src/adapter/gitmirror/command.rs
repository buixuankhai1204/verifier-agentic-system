use std::ffi::OsStr;
use std::path::Path;
use std::process::Stdio;

use secrecy::{ExposeSecret, SecretString};
use tokio::process::Command;

use crate::platform::port::code_reader::CodeReaderError;

const TOKEN_VARIABLE: &str = "PR_REVIEWER_GIT_TOKEN";

const CREDENTIAL_HELPER: &str = "!f() { if test \"$1\" = get; then echo username=x-access-token; echo \"password=$PR_REVIEWER_GIT_TOKEN\"; fi; }; f";

const SETTINGS: [&str; 9] = [
    "core.hooksPath=/dev/null",
    "core.attributesFile=/dev/null",
    "core.askPass=",
    "credential.helper=",
    "fetch.recurseSubmodules=false",
    "fetch.unpackLimit=1",
    "gc.auto=0",
    "http.lowSpeedLimit=1",
    "http.lowSpeedTime=60",
];

pub(super) fn git(program: &Path, directory: &Path) -> Command {
    let mut command = Command::new(program);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    command
        .env_remove("SSH_ASKPASS")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .arg("--literal-pathspecs")
        .arg(argument_pair("--git-dir=", directory.as_os_str()));
    for setting in SETTINGS {
        command.arg("-c").arg(setting);
    }
    command.stdin(Stdio::null()).kill_on_drop(true);
    command
}

fn argument_pair(name: &str, value: &OsStr) -> std::ffi::OsString {
    let mut argument = std::ffi::OsString::from(name);
    argument.push(value);
    argument
}

pub(super) fn authorise(command: &mut Command, remote_base: &str, token: &SecretString) {
    command
        .env(TOKEN_VARIABLE, token.expose_secret())
        .arg("-c")
        .arg(format!(
            "credential.{remote_base}.helper={CREDENTIAL_HELPER}"
        ));
}

pub(super) fn spawn_failure(error: std::io::Error) -> CodeReaderError {
    CodeReaderError::Failed(error.to_string())
}

pub(super) fn fetch_failure(stderr: &str, commits: &str) -> CodeReaderError {
    let has = |needles: &[&str]| needles.iter().any(|needle| stderr.contains(needle));
    let summary = stderr.trim().to_owned();
    if has(&[
        "Authentication failed",
        "could not read Username",
        "returned error: 401",
        "returned error: 403",
        "' not found",
    ]) {
        CodeReaderError::Rejected
    } else if has(&["not our ref", "couldn't find remote ref"]) {
        CodeReaderError::MissingCommit(commits.to_owned())
    } else if has(&[
        "unable to access",
        "Could not read from remote repository",
        "RPC failed",
        "early EOF",
        "hung up unexpectedly",
        "returned error: 429",
        "returned error: 5",
    ]) {
        CodeReaderError::Unreachable(summary)
    } else {
        CodeReaderError::Failed(summary)
    }
}

#![cfg(target_os = "macos")]

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use pr_reviewer_lib::shell;
use tauri::test::{mock_builder, mock_context, noop_assets};
use tempfile::TempDir;
use uuid::Uuid;

const IDENTIFIER: &str = "PR_REVIEWER_TEST_IDENTIFIER";
const MARKERS: &str = "PR_REVIEWER_TEST_MARKERS";
const SECOND: &str = "a_second_instance_process";

fn launch(identifier: &str) {
    let mut context = mock_context(noop_assets());
    context.config_mut().identifier = identifier.to_owned();
    let app = shell(mock_builder()).build(context).unwrap();
    std::mem::forget(app);
}

#[test]
fn a_second_instance_process() {
    let (Ok(identifier), Ok(markers)) = (std::env::var(IDENTIFIER), std::env::var(MARKERS)) else {
        return;
    };
    let markers = PathBuf::from(markers);
    std::fs::write(markers.join("reached"), "").unwrap();
    launch(&identifier);
    std::fs::write(markers.join("started"), "").unwrap();
}

#[test]
fn a_second_app_instance_does_not_start() {
    let identifier = format!("test.{}", Uuid::new_v4().simple());
    let markers = TempDir::new().unwrap();
    let socket = PathBuf::from(format!("/tmp/{}_si.sock", identifier.replace('.', "_")));
    launch(&identifier);
    for _ in 0..500 {
        if socket.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(socket.exists(), "the first instance listens");

    let second = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", SECOND])
        .env(IDENTIFIER, &identifier)
        .env(MARKERS, markers.path())
        .status()
        .unwrap();
    std::fs::remove_file(&socket).unwrap();

    assert!(second.success());
    assert!(markers.path().join("reached").exists());
    assert!(!markers.path().join("started").exists());
}

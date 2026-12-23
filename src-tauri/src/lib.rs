mod commands;

use std::error::Error;
use std::path::Path;
use std::sync::Arc;

use pr_reviewer_core::adapter::anthropic::AnthropicProvider;
use pr_reviewer_core::adapter::gemini::GeminiProvider;
use pr_reviewer_core::adapter::github::GitHub;
use pr_reviewer_core::adapter::gitmirror::GitMirror;
use pr_reviewer_core::adapter::keychain::Keychain;
use pr_reviewer_core::adapter::openai::OpenAiProvider;
use pr_reviewer_core::adapter::sqlite::SqliteStore;
use pr_reviewer_core::platform::port::ai_providers::AiProviderSet;
use tauri::{App, Builder, Manager, Runtime};

pub use commands::handler;
pub use commands::knowledge::LessonFlows;
pub use commands::reviews::ReviewFlows;
pub use commands::scanner::{ScanFlows, ScanPorts, start as start_scanning};
pub use commands::settings::SettingsFlows;

const DATABASE: &str = "pr-reviewer.sqlite";
const MIRRORS: &str = "mirrors";

pub fn run() {
    shell(Builder::default())
        .setup(compose)
        .run(tauri::generate_context!())
        .expect("run the desktop shell");
}

pub fn shell<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    builder
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .invoke_handler(handler())
}

fn compose<R: Runtime>(app: &mut App<R>) -> Result<(), Box<dyn Error>> {
    let directory = app.path().app_data_dir()?;
    let (settings, reviews, lessons, scanner) =
        tauri::async_runtime::block_on(open_flows(&directory))?;
    app.manage(settings);
    app.manage(reviews);
    app.manage(lessons);
    app.manage(scanner);
    start_scanning(app.handle());
    Ok(())
}

pub async fn open_flows(
    directory: &Path,
) -> Result<(SettingsFlows, ReviewFlows, LessonFlows, ScanFlows), Box<dyn Error>> {
    std::fs::create_dir_all(directory)?;
    let store = Arc::new(SqliteStore::open(&directory.join(DATABASE)).await?);
    let host = Arc::new(GitHub::new()?);
    let secrets = Arc::new(Keychain::platform()?);
    let providers = Arc::new(AiProviderSet::new(
        Arc::new(AnthropicProvider::new()?),
        Arc::new(OpenAiProvider::new()?),
        Arc::new(GeminiProvider::new()?),
    ));
    let wake = Arc::new(tokio::sync::Notify::new());
    let settings = SettingsFlows::new(
        providers.clone(),
        host.clone(),
        secrets.clone(),
        store.clone(),
        store.clone(),
        wake.clone(),
    );
    let lessons = LessonFlows::new(store.clone(), store.clone());
    let reviews = ReviewFlows::new(
        host.clone(),
        secrets.clone(),
        store.clone(),
        store.clone(),
        store.clone(),
        store.clone(),
    );
    let scanner = ScanFlows::new(ScanPorts {
        providers,
        host,
        secrets,
        reader: Arc::new(GitMirror::new(directory.join(MIRRORS))),
        transactor: store.clone(),
        store: store.clone(),
        lessons: store.clone(),
        steps: store,
        wake,
    });
    scanner.recover().await?;
    Ok((settings, reviews, lessons, scanner))
}

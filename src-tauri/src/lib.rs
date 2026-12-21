mod commands;

use std::error::Error;
use std::path::Path;
use std::sync::Arc;

use pr_reviewer_core::adapter::anthropic::AnthropicProvider;
use pr_reviewer_core::adapter::github::GitHub;
use pr_reviewer_core::adapter::keychain::Keychain;
use pr_reviewer_core::adapter::sqlite::SqliteStore;
use tauri::{App, Manager, Runtime};

pub use commands::handler;
pub use commands::knowledge::LessonFlows;
pub use commands::reviews::ReviewFlows;
pub use commands::settings::SettingsFlows;

const DATABASE: &str = "pr-reviewer.sqlite";

pub fn run() {
    tauri::Builder::default()
        .invoke_handler(handler())
        .setup(compose)
        .run(tauri::generate_context!())
        .expect("run the desktop shell");
}

fn compose<R: Runtime>(app: &mut App<R>) -> Result<(), Box<dyn Error>> {
    let directory = app.path().app_data_dir()?;
    let (settings, reviews, lessons) = tauri::async_runtime::block_on(open_flows(&directory))?;
    app.manage(settings);
    app.manage(reviews);
    app.manage(lessons);
    Ok(())
}

pub async fn open_flows(
    directory: &Path,
) -> Result<(SettingsFlows, ReviewFlows, LessonFlows), Box<dyn Error>> {
    std::fs::create_dir_all(directory)?;
    let store = Arc::new(SqliteStore::open(&directory.join(DATABASE)).await?);
    let host = Arc::new(GitHub::new()?);
    let secrets = Arc::new(Keychain::platform()?);
    let settings = SettingsFlows::new(
        Arc::new(AnthropicProvider::new()?),
        host.clone(),
        secrets.clone(),
        store.clone(),
        store.clone(),
    );
    let lessons = LessonFlows::new(store.clone(), store.clone());
    let reviews = ReviewFlows::new(host, secrets, store.clone(), store);
    Ok((settings, reviews, lessons))
}

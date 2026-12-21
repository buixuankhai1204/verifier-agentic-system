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
    app.manage(tauri::async_runtime::block_on(open_flows(&directory))?);
    Ok(())
}

pub async fn open_flows(directory: &Path) -> Result<SettingsFlows, Box<dyn Error>> {
    std::fs::create_dir_all(directory)?;
    let store = Arc::new(SqliteStore::open(&directory.join(DATABASE)).await?);
    Ok(SettingsFlows::new(
        Arc::new(AnthropicProvider::new()?),
        Arc::new(GitHub::new()?),
        Arc::new(Keychain::platform()?),
        store.clone(),
        store,
    ))
}

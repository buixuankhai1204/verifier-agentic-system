pub mod knowledge;
mod response;
pub mod reviews;
pub mod scanner;
pub mod settings;

use tauri::Runtime;
use tauri::ipc::Invoke;

pub fn handler<R: Runtime>() -> impl Fn(Invoke<R>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        settings::ai_providers,
        settings::save_token,
        settings::delete_token,
        settings::saved_tokens,
        settings::preferences,
        settings::save_preferences,
        settings::list_repositories,
        settings::add_repository,
        settings::update_repository,
        reviews::list_reviews,
        reviews::list_findings,
        reviews::list_review_steps,
        reviews::edit_comment,
        reviews::remove_comment,
        reviews::post_review,
        knowledge::list_lessons,
        knowledge::comment_results,
        knowledge::accept_lesson,
        knowledge::retire_lesson,
        knowledge::edit_lesson,
        knowledge::delete_lesson,
        scanner::review_now,
        scanner::scan_now,
        scanner::scan_status,
    ]
}

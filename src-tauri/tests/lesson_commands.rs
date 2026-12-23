use std::sync::Arc;

use chrono::{Duration, Utc};
use pr_reviewer_core::adapter::sqlite::SqliteStore;
use pr_reviewer_core::domain::lesson::{Evidence, EvidenceSource, Lesson, LessonStatus};
use pr_reviewer_core::domain::repository::Repository;
use pr_reviewer_core::platform::port::lesson_store::LessonStore;
use pr_reviewer_core::platform::port::store::{Store, Transactor};
use pr_reviewer_lib::{LessonFlows, handler};
use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{
    INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets,
};
use tauri::webview::InvokeRequest;
use tauri::{Manager, WebviewWindow, WebviewWindowBuilder};
use tempfile::TempDir;
use uuid::Uuid;

struct Shell {
    window: WebviewWindow<MockRuntime>,
    repository: Uuid,
    lessons: Vec<Uuid>,
    _data: TempDir,
}

impl Shell {
    async fn with_proposed_lessons(count: u32) -> Self {
        let data = TempDir::new().unwrap();
        let store = Arc::new(
            SqliteStore::open(&data.path().join("test.sqlite"))
                .await
                .unwrap(),
        );
        let repository = Repository::watch(Uuid::new_v4(), "acme".to_owned(), "web".to_owned());
        let mut tx = store.begin().await.unwrap();
        store
            .insert_repository(&mut *tx, &repository)
            .await
            .unwrap();
        let mut lessons = Vec::new();
        for age in 0..count {
            let lesson = Lesson {
                id: Uuid::new_v4(),
                repository_id: repository.id,
                status: LessonStatus::Proposed,
                text: format!("lesson {age}"),
                path: None,
                evidence: vec![Evidence {
                    source: EvidenceSource::ReviewComment,
                    reference: "comment/9".to_owned(),
                    author: Some("maintainer".to_owned()),
                    excerpt: "Return early here.".to_owned(),
                }],
                origin: None,
                created_at: Utc::now() - Duration::minutes(age.into()),
            };
            store.insert_lesson(&mut *tx, &lesson).await.unwrap();
            lessons.push(lesson.id);
        }
        tx.commit().await.unwrap();

        let app = mock_builder()
            .invoke_handler(handler())
            .build(mock_context(noop_assets()))
            .unwrap();
        app.manage(LessonFlows::new(store.clone(), store));
        let window = WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        Self {
            window,
            repository: repository.id,
            lessons,
            _data: data,
        }
    }

    fn call(&self, command: &str, arguments: Value) -> Result<Value, Value> {
        let url = if cfg!(windows) {
            "http://tauri.localhost"
        } else {
            "tauri://localhost"
        };
        get_ipc_response(
            &self.window,
            InvokeRequest {
                cmd: command.to_owned(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: url.parse().unwrap(),
                body: InvokeBody::Json(arguments),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_owned(),
            },
        )
        .map(|body| body.deserialize::<Value>().unwrap())
    }

    fn list(&self, status: &str, page: u32) -> Value {
        self.call(
            "list_lessons",
            json!({"repositoryId": self.repository, "status": status, "page": page, "perPage": 2}),
        )
        .unwrap()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn lessons_are_listed_a_page_at_a_time_with_their_evidence() {
    let shell = Shell::with_proposed_lessons(3).await;

    let first = shell.list("proposed", 1);
    let second = shell.list("proposed", 2);

    assert_eq!(
        (&first["total"], &first["page"], &first["perPage"]),
        (&json!(3), &json!(1), &json!(2))
    );
    assert_eq!(first["items"][0]["text"], "lesson 0");
    assert_eq!(
        first["items"][0]["evidence"],
        json!([{
            "source": "reviewComment",
            "reference": "comment/9",
            "author": "maintainer",
            "excerpt": "Return early here."
        }])
    );
    assert_eq!(second["items"][0]["text"], "lesson 2");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lesson_is_accepted_edited_retired_and_deleted() {
    let shell = Shell::with_proposed_lessons(1).await;
    let id = shell.lessons[0];

    let accepted = shell.call("accept_lesson", json!({"id": id})).unwrap();
    assert_eq!(accepted["status"], "accepted");
    assert_eq!(shell.list("proposed", 1)["total"], 0);
    assert_eq!(shell.list("accepted", 1)["total"], 1);

    shell
        .call(
            "edit_lesson",
            json!({"id": id, "text": "Return early.", "path": "core/**"}),
        )
        .unwrap();
    let edited = &shell.list("accepted", 1)["items"][0];
    assert_eq!(
        (&edited["text"], &edited["path"]),
        (&json!("Return early."), &json!("core/**"))
    );

    shell.call("retire_lesson", json!({"id": id})).unwrap();
    assert_eq!(shell.list("retired", 1)["total"], 1);

    shell.call("delete_lesson", json!({"id": id})).unwrap();
    assert_eq!(shell.list("retired", 1)["total"], 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_action_says_why_and_changes_nothing() {
    let shell = Shell::with_proposed_lessons(1).await;
    let id = shell.lessons[0];

    let empty = shell.call("edit_lesson", json!({"id": id, "text": " ", "path": null}));
    let gone = shell.call("accept_lesson", json!({"id": Uuid::new_v4()}));
    let deleted_twice = shell.call("delete_lesson", json!({"id": Uuid::new_v4()}));

    assert_eq!(empty, Err(json!("a lesson needs some text")));
    assert_eq!(gone, Err(json!("there is no such lesson")));
    assert_eq!(deleted_twice, Err(json!("there is no such lesson")));
    assert_eq!(shell.list("proposed", 1)["items"][0]["text"], "lesson 0");
}

use std::sync::Arc;
use std::time::Duration;

use chrono::{TimeDelta, Utc};
use pr_reviewer_core::domain::pagination::{DEFAULT_PER_PAGE, PageRequest};
use pr_reviewer_core::platform::port::ai_providers::AiProviders;
use pr_reviewer_core::platform::port::code_host::CodeHost;
use pr_reviewer_core::platform::port::code_reader::CodeReader;
use pr_reviewer_core::platform::port::lesson_store::LessonStore;
use pr_reviewer_core::platform::port::secret_store::SecretStore;
use pr_reviewer_core::platform::port::step_log::StepLog;
use pr_reviewer_core::platform::port::store::{Store, StoreError, Transactor};
use pr_reviewer_core::usecase::learn::Learn;
use pr_reviewer_core::usecase::post_review::PostReview;
use pr_reviewer_core::usecase::run_review::RunReview;
use pr_reviewer_core::usecase::scan::{
    DrainQueue, Next, ReadScanStatus, Recover, ReviewNow, Scan, ScanError, ScanState, Schedule,
};
use tauri::{AppHandle, Manager, Runtime, State};
use tokio::sync::Notify;
use uuid::Uuid;

use super::response::{ReviewResponse, ScanStatusResponse};

pub struct ScanPorts {
    pub providers: Arc<dyn AiProviders>,
    pub host: Arc<dyn CodeHost>,
    pub secrets: Arc<dyn SecretStore>,
    pub reader: Arc<dyn CodeReader>,
    pub transactor: Arc<dyn Transactor>,
    pub store: Arc<dyn Store>,
    pub lessons: Arc<dyn LessonStore>,
    pub steps: Arc<dyn StepLog>,
    pub wake: Arc<Notify>,
}

pub struct ScanFlows {
    recover: Recover,
    scan: Scan,
    schedule: Schedule,
    state: Arc<ScanState>,
    drain_queue: DrainQueue,
    review_now: ReviewNow,
    read_status: ReadScanStatus,
    queued: Notify,
    wake: Arc<Notify>,
}

impl ScanFlows {
    pub fn new(ports: ScanPorts) -> Self {
        let ScanPorts {
            providers,
            host,
            secrets,
            reader,
            transactor,
            store,
            lessons,
            steps,
            wake,
        } = ports;
        let state = Arc::new(ScanState::default());
        Self {
            schedule: Schedule {
                transactor: transactor.clone(),
                store: store.clone(),
            },
            state: state.clone(),
            recover: Recover {
                transactor: transactor.clone(),
                store: store.clone(),
            },
            scan: Scan {
                transactor: transactor.clone(),
                store: store.clone(),
                secrets: secrets.clone(),
                host: host.clone(),
                learn: Learn {
                    transactor: transactor.clone(),
                    store: store.clone(),
                    lessons: lessons.clone(),
                    secrets: secrets.clone(),
                    host: host.clone(),
                    reader: reader.clone(),
                    providers: providers.clone(),
                },
                state: state.clone(),
            },
            drain_queue: DrainQueue {
                transactor: transactor.clone(),
                store: store.clone(),
                run_review: RunReview {
                    transactor: transactor.clone(),
                    store: store.clone(),
                    lessons,
                    secrets: secrets.clone(),
                    host: host.clone(),
                    reader,
                    providers,
                    steps,
                },
                post_review: PostReview {
                    transactor: transactor.clone(),
                    store: store.clone(),
                    secrets,
                    host,
                },
            },
            review_now: ReviewNow {
                transactor: transactor.clone(),
                store: store.clone(),
            },
            read_status: ReadScanStatus {
                transactor,
                store,
                state,
            },
            queued: Notify::new(),
            wake,
        }
    }

    async fn wait(&self, wait: TimeDelta) {
        let wait = wait.to_std().unwrap_or(Duration::ZERO);
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            () = self.wake.notified() => {}
        }
    }

    pub async fn recover(&self) -> Result<(), StoreError> {
        self.recover.run().await
    }
}

pub fn start<R: Runtime>(app: &AppHandle<R>) {
    let scanning = app.clone();
    tauri::async_runtime::spawn(async move {
        let flows = scanning.state::<ScanFlows>();
        loop {
            let now = Utc::now();
            match flows
                .schedule
                .next(now, flows.state.last_started_at())
                .await
            {
                Next::ScanNow => match flows.scan.run(now).await {
                    Ok(()) => flows.queued.notify_one(),
                    Err(ScanError::AlreadyScanning) => flows.wake.notified().await,
                    Err(error) => {
                        tracing::error!(%error, "the scan could not run");
                        flows.queued.notify_one();
                    }
                },
                Next::UntilWoken => flows.wake.notified().await,
                Next::RetryIn(wait) => flows.wait(wait).await,
                Next::At(due) => flows.wait(due - now).await,
            }
        }
    });
    let working = app.clone();
    tauri::async_runtime::spawn(async move {
        let flows = working.state::<ScanFlows>();
        loop {
            if let Err(error) = flows.drain_queue.run().await {
                tracing::error!(%error, "the queued reviews could not run");
            }
            flows.queued.notified().await;
        }
    });
}

type Reply<T> = Result<T, String>;

fn reason(error: impl std::error::Error) -> String {
    error.to_string()
}

#[tauri::command]
pub async fn review_now(flows: State<'_, ScanFlows>, review_id: Uuid) -> Reply<ReviewResponse> {
    let review = flows.review_now.run(review_id).await.map_err(reason)?;
    flows.queued.notify_one();
    Ok(review.into())
}

#[tauri::command]
pub async fn scan_status(
    flows: State<'_, ScanFlows>,
    page: u32,
    per_page: Option<u32>,
) -> Reply<ScanStatusResponse> {
    let request = PageRequest::new(page, per_page.unwrap_or(DEFAULT_PER_PAGE));
    let status = flows
        .read_status
        .run(Utc::now(), request)
        .await
        .map_err(reason)?;
    Ok(status.into())
}

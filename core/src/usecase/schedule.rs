use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use tokio::sync::Notify;

use crate::domain::repository::Settings;
use crate::platform::port::store::{Store, StoreError, Transactor};
use crate::usecase::scan::{Scan, ScanError, ScanState};

const RETRY_AFTER_UNREADABLE_SETTINGS: TimeDelta = TimeDelta::minutes(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    RetryIn(TimeDelta),
    UntilWoken,
    At(DateTime<Utc>),
    ScanNow,
}

pub struct Schedule {
    pub transactor: Arc<dyn Transactor>,
    pub store: Arc<dyn Store>,
}

impl Schedule {
    pub async fn next(&self, now: DateTime<Utc>, last_started_at: Option<DateTime<Utc>>) -> Next {
        match self.read().await {
            Ok(settings) => decide(&settings, now, last_started_at),
            Err(error) => {
                tracing::warn!(%error, "the scan settings could not be read");
                Next::RetryIn(RETRY_AFTER_UNREADABLE_SETTINGS)
            }
        }
    }

    async fn read(&self) -> Result<Settings, StoreError> {
        let mut tx = self.transactor.begin().await?;
        let settings = self.store.settings(&mut *tx).await?;
        tx.commit().await?;
        Ok(settings)
    }
}

fn decide(settings: &Settings, now: DateTime<Utc>, last_started_at: Option<DateTime<Utc>>) -> Next {
    if !settings.auto_scan {
        return Next::UntilWoken;
    }
    let Some(last) = last_started_at else {
        return Next::ScanNow;
    };
    let due = last + TimeDelta::minutes(i64::from(settings.scan_interval_minutes));
    if due <= now {
        Next::ScanNow
    } else {
        Next::At(due)
    }
}

pub struct ScanLoop {
    pub schedule: Schedule,
    pub scan: Scan,
    pub state: Arc<ScanState>,
    pub wake: Arc<Notify>,
    pub queued: Arc<Notify>,
}

impl ScanLoop {
    pub async fn step(&self, now: DateTime<Utc>) {
        match self.schedule.next(now, self.state.last_started_at()).await {
            Next::ScanNow => match self.scan.run(now).await {
                Ok(()) => self.queued.notify_one(),
                Err(ScanError::AlreadyScanning) => self.wake.notified().await,
                Err(error) => {
                    tracing::error!(%error, "the scan could not run");
                    self.queued.notify_one();
                }
            },
            Next::UntilWoken => self.wake.notified().await,
            Next::RetryIn(wait) => self.wait(wait).await,
            Next::At(due) => self.wait(due - now).await,
        }
    }

    async fn wait(&self, wait: TimeDelta) {
        let wait = wait.to_std().unwrap_or(Duration::ZERO);
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            () = self.wake.notified() => {}
        }
    }
}

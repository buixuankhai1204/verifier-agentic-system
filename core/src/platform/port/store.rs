use std::any::Any;

use async_trait::async_trait;
use uuid::Uuid;

use crate::domain::pagination::{Page, PageRequest};
use crate::domain::repository::{Repository, Settings};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    #[error("it already exists")]
    Conflict,
    #[error("it does not exist")]
    NotFound,
    #[error("the database failed: {0}")]
    Failed(String),
}

#[async_trait]
pub trait Transaction: Send {
    async fn commit(self: Box<Self>) -> Result<(), StoreError>;

    fn as_any_mut(&mut self) -> &mut dyn Any;
}

pub type Tx = dyn Transaction;

#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait Transactor: Send + Sync {
    async fn begin(&self) -> Result<Box<Tx>, StoreError>;
}

#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait Store: Send + Sync {
    async fn settings(&self, tx: &mut Tx) -> Result<Settings, StoreError>;

    async fn save_settings(&self, tx: &mut Tx, settings: &Settings) -> Result<(), StoreError>;

    async fn insert_repository(
        &self,
        tx: &mut Tx,
        repository: &Repository,
    ) -> Result<(), StoreError>;

    async fn update_repository(
        &self,
        tx: &mut Tx,
        repository: &Repository,
    ) -> Result<(), StoreError>;

    async fn repository(&self, tx: &mut Tx, id: Uuid) -> Result<Option<Repository>, StoreError>;

    async fn repositories(
        &self,
        tx: &mut Tx,
        page: PageRequest,
    ) -> Result<Page<Repository>, StoreError>;
}

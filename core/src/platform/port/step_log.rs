use async_trait::async_trait;
use uuid::Uuid;

use crate::domain::pagination::PageRequest;
use crate::domain::review_step::{NewStep, StepInsert, StepPage};
use crate::platform::port::store::{StoreError, Tx};

#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait StepLog: Send + Sync {
    async fn insert_step(&self, tx: &mut Tx, step: &NewStep) -> Result<StepInsert, StoreError>;

    async fn steps(
        &self,
        tx: &mut Tx,
        review_id: Uuid,
        page: PageRequest,
    ) -> Result<StepPage, StoreError>;

    async fn delete_steps(&self, tx: &mut Tx, review_id: Uuid) -> Result<(), StoreError>;
}

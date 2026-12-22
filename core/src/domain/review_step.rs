use uuid::Uuid;

use super::pagination::PageRequest;

pub const MAX_STEPS_PER_REVIEW: u32 = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewStep {
    pub id: Uuid,
    pub review_id: Uuid,
    pub position: u32,
    pub tool: String,
    pub target: String,
    pub outcome: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewStep {
    pub id: Uuid,
    pub review_id: Uuid,
    pub tool: String,
    pub target: String,
    pub outcome: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepInsert {
    Stored { position: u32 },
    Dropped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepPage {
    pub items: Vec<ReviewStep>,
    pub total: u64,
    pub request: PageRequest,
    pub truncated: bool,
}

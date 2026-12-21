use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Blocker,
    ShouldFix,
    Nit,
    Question,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Self::Blocker => "blocker",
            Self::ShouldFix => "should fix",
            Self::Nit => "nit",
            Self::Question => "question",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffSide {
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Confirmed,
    Rejected { reason: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Line,
    Summary,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub path: String,
    pub line: u32,
    pub side: DiffSide,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub id: Uuid,
    pub review_id: Uuid,
    pub severity: Severity,
    pub verdict: Verdict,
    pub location: Option<Location>,
    pub placement: Placement,
    pub scenario: Option<String>,
    pub body: String,
}

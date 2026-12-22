use chrono::{DateTime, Utc};
use globset::Glob;
use uuid::Uuid;

use super::complexity::Complexity;
use super::provider::ProviderKind;

pub const DEFAULT_BRANCH_PATTERN: &str = "task/*";

const OWNER_LENGTH: usize = 39;
const NAME_LENGTH: usize = 100;
const PATTERN_LENGTH: usize = 200;
const MODEL_LENGTH: usize = 100;
pub const MIN_SCAN_INTERVAL_MINUTES: u32 = 1;
pub const MAX_SCAN_INTERVAL_MINUTES: u32 = 1440;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InvalidInput {
    #[error("the owner is not a GitHub account name")]
    Owner,
    #[error("the repository is not a GitHub repository name")]
    Name,
    #[error("the branch pattern is not a branch glob such as task/*")]
    BranchPattern,
    #[error("the provider is not one of the supported AI providers")]
    Provider,
    #[error("the model must be a model name without spaces")]
    Model,
    #[error("the token budget must be at least 1")]
    TokenBudget,
    #[error("the daily review limit must be at least 1")]
    DailyReviewLimit,
    #[error("the scan interval must be between 1 and 1440 minutes")]
    ScanInterval,
    #[error("routing needs a model name without spaces for the low and the high level")]
    RoutingModel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    pub id: Uuid,
    pub owner: String,
    pub name: String,
    pub branch_pattern: String,
    pub auto_post: bool,
    pub feedback_mark: Option<DateTime<Utc>>,
}

impl Repository {
    pub fn watch(id: Uuid, owner: String, name: String) -> Self {
        Self {
            id,
            owner,
            name,
            branch_pattern: DEFAULT_BRANCH_PATTERN.to_owned(),
            auto_post: false,
            feedback_mark: None,
        }
    }

    pub fn check_names(owner: &str, name: &str) -> Result<(), InvalidInput> {
        if !is_github_name(owner, OWNER_LENGTH, "-_") {
            return Err(InvalidInput::Owner);
        }
        if !is_github_name(name, NAME_LENGTH, "-_.") || matches!(name, "." | "..") {
            return Err(InvalidInput::Name);
        }
        Ok(())
    }

    pub fn reviews_branch(&self, branch: &str) -> bool {
        Glob::new(&self.branch_pattern).is_ok_and(|glob| glob.compile_matcher().is_match(branch))
    }

    pub fn set_branch_pattern(&mut self, pattern: &str) -> Result<(), InvalidInput> {
        let pattern = pattern.trim();
        if pattern.is_empty() || pattern.len() > PATTERN_LENGTH || Glob::new(pattern).is_err() {
            return Err(InvalidInput::BranchPattern);
        }
        self.branch_pattern = pattern.to_owned();
        Ok(())
    }
}

fn is_github_name(text: &str, longest: usize, punctuation: &str) -> bool {
    (1..=longest).contains(&text.len())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || punctuation.contains(c))
}

pub const DEFAULT_SCAN_INTERVAL_MINUTES: u32 = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub provider: ProviderKind,
    pub model: String,
    pub token_budget: u64,
    pub daily_review_limit: u32,
    pub scan_interval_minutes: u32,
    pub auto_scan: bool,
    pub smart_routing: bool,
    pub model_low: String,
    pub model_high: String,
}

impl Settings {
    pub fn model_for(&self, complexity: Complexity) -> &str {
        let chosen = match complexity {
            Complexity::Low => &self.model_low,
            Complexity::Medium => &self.model,
            Complexity::High => &self.model_high,
        };
        if chosen.trim().is_empty() {
            &self.model
        } else {
            chosen
        }
    }

    pub fn new(
        model: &str,
        token_budget: u64,
        daily_review_limit: u32,
    ) -> Result<Self, InvalidInput> {
        let model = model.trim();
        if model.is_empty()
            || model.len() > MODEL_LENGTH
            || !model.chars().all(|c| c.is_ascii_graphic())
        {
            return Err(InvalidInput::Model);
        }
        if token_budget == 0 || i64::try_from(token_budget).is_err() {
            return Err(InvalidInput::TokenBudget);
        }
        if daily_review_limit == 0 {
            return Err(InvalidInput::DailyReviewLimit);
        }
        Ok(Self {
            provider: ProviderKind::default(),
            model: model.to_owned(),
            token_budget,
            daily_review_limit,
            scan_interval_minutes: DEFAULT_SCAN_INTERVAL_MINUTES,
            auto_scan: true,
            smart_routing: false,
            model_low: String::new(),
            model_high: String::new(),
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanPreferences {
    pub scan_interval_minutes: Option<u32>,
    pub auto_scan: Option<bool>,
    pub smart_routing: Option<bool>,
    pub model_low: Option<String>,
    pub model_high: Option<String>,
}

impl Settings {
    pub fn with_scan(mut self, scan: ScanPreferences) -> Result<Self, InvalidInput> {
        let interval = scan
            .scan_interval_minutes
            .unwrap_or(self.scan_interval_minutes);
        if !(MIN_SCAN_INTERVAL_MINUTES..=MAX_SCAN_INTERVAL_MINUTES).contains(&interval) {
            return Err(InvalidInput::ScanInterval);
        }
        let smart_routing = scan.smart_routing.unwrap_or(self.smart_routing);
        let model_low = scan.model_low.unwrap_or(self.model_low);
        let model_high = scan.model_high.unwrap_or(self.model_high);
        let model_low = model_low.trim().to_owned();
        let model_high = model_high.trim().to_owned();
        for model in [&model_low, &model_high] {
            let blank = model.is_empty();
            let malformed =
                model.len() > MODEL_LENGTH || !model.chars().all(|c| c.is_ascii_graphic());
            if (blank && smart_routing) || malformed {
                return Err(InvalidInput::RoutingModel);
            }
        }
        self.scan_interval_minutes = interval;
        self.auto_scan = scan.auto_scan.unwrap_or(self.auto_scan);
        self.smart_routing = smart_routing;
        self.model_low = model_low;
        self.model_high = model_high;
        Ok(self)
    }

    pub fn with_provider(mut self, provider: ProviderKind) -> Self {
        self.provider = provider;
        self
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            provider: ProviderKind::default(),
            model: ProviderKind::default().default_model().to_owned(),
            token_budget: 1_500_000,
            daily_review_limit: 20,
            scan_interval_minutes: DEFAULT_SCAN_INTERVAL_MINUTES,
            auto_scan: true,
            smart_routing: false,
            model_low: String::new(),
            model_high: String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_untouched_installation_reviews_with_sonnet() {
        assert_eq!(Settings::default().model, "claude-sonnet-5-5");
    }

    #[test]
    fn each_level_has_its_model_and_a_blank_one_falls_back_to_the_standard_model() {
        let settings = Settings {
            model: "mid".to_owned(),
            model_low: "small".to_owned(),
            model_high: "  ".to_owned(),
            ..Settings::default()
        };

        assert_eq!(settings.model_for(Complexity::Low), "small");
        assert_eq!(settings.model_for(Complexity::Medium), "mid");
        assert_eq!(settings.model_for(Complexity::High), "mid");
    }

    #[test]
    fn owners_and_names_that_could_leave_their_path_are_refused() {
        assert_eq!(Repository::check_names("acme-co", "web.app_2"), Ok(()));
        for owner in ["", "a/b", "..", "a b", &"a".repeat(40)] {
            assert_eq!(
                Repository::check_names(owner, "web"),
                Err(InvalidInput::Owner),
                "{owner}"
            );
        }
        for name in ["", ".", "..", "a/b", "a?b", &"a".repeat(101)] {
            assert_eq!(
                Repository::check_names("acme", name),
                Err(InvalidInput::Name),
                "{name}"
            );
        }
    }

    #[test]
    fn a_branch_pattern_that_is_blank_or_not_a_glob_leaves_the_old_one() {
        let mut repository = Repository::watch(Uuid::nil(), "acme".into(), "web".into());

        for pattern in ["  ", "task/[", &"a".repeat(201)] {
            assert_eq!(
                repository.set_branch_pattern(pattern),
                Err(InvalidInput::BranchPattern),
                "{pattern}"
            );
        }
        assert_eq!(repository.branch_pattern, DEFAULT_BRANCH_PATTERN);
        assert_eq!(repository.set_branch_pattern(" feature/** "), Ok(()));
        assert_eq!(repository.branch_pattern, "feature/**");
    }

    #[test]
    fn scan_preferences_default_to_the_saved_values_and_refuse_bad_ones() {
        let saved = Settings::default();
        assert_eq!(
            saved.clone().with_scan(ScanPreferences::default()),
            Ok(saved.clone())
        );
        for interval in [0, 1441] {
            let scan = ScanPreferences {
                scan_interval_minutes: Some(interval),
                ..Default::default()
            };
            assert_eq!(
                saved.clone().with_scan(scan),
                Err(InvalidInput::ScanInterval)
            );
        }
        for interval in [1, 1440] {
            let scan = ScanPreferences {
                scan_interval_minutes: Some(interval),
                ..Default::default()
            };
            assert!(saved.clone().with_scan(scan).is_ok());
        }
        let routing_without_models = ScanPreferences {
            smart_routing: Some(true),
            model_low: Some("small".into()),
            model_high: Some("  ".into()),
            ..Default::default()
        };
        assert_eq!(
            saved.clone().with_scan(routing_without_models),
            Err(InvalidInput::RoutingModel)
        );
        let spaced = ScanPreferences {
            model_low: Some("a b".into()),
            ..Default::default()
        };
        assert_eq!(
            saved.clone().with_scan(spaced),
            Err(InvalidInput::RoutingModel)
        );
        let blank_but_off = ScanPreferences {
            smart_routing: Some(false),
            model_low: Some("".into()),
            ..Default::default()
        };
        assert!(saved.with_scan(blank_but_off).is_ok());
    }

    #[test]
    fn preferences_outside_their_bounds_are_refused() {
        assert_eq!(Settings::new(" ", 1, 1), Err(InvalidInput::Model));
        assert_eq!(Settings::new("a b", 1, 1), Err(InvalidInput::Model));
        assert_eq!(Settings::new("m", 0, 1), Err(InvalidInput::TokenBudget));
        assert_eq!(
            Settings::new("m", u64::MAX, 1),
            Err(InvalidInput::TokenBudget)
        );
        assert_eq!(
            Settings::new("m", 1, 0),
            Err(InvalidInput::DailyReviewLimit)
        );
        assert_eq!(Settings::new(" m ", 1, 1).map(|s| s.model), Ok("m".into()));
    }
}

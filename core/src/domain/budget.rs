use std::ops::AddAssign;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_write_tokens: u64,
    pub cache_read_tokens: u64,
}

impl Usage {
    pub fn total(&self) -> u64 {
        [
            self.input_tokens,
            self.output_tokens,
            self.cache_write_tokens,
            self.cache_read_tokens,
        ]
        .into_iter()
        .fold(0, u64::saturating_add)
    }
}

impl AddAssign for Usage {
    fn add_assign(&mut self, other: Self) {
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.cache_write_tokens = self
            .cache_write_tokens
            .saturating_add(other.cache_write_tokens);
        self.cache_read_tokens = self
            .cache_read_tokens
            .saturating_add(other.cache_read_tokens);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenBudget {
    limit: u64,
    used: Usage,
}

impl TokenBudget {
    pub fn new(limit: u64) -> Self {
        Self {
            limit,
            used: Usage::default(),
        }
    }

    pub fn record(&mut self, usage: Usage) {
        self.used += usage;
    }

    pub fn used(&self) -> Usage {
        self.used
    }

    pub fn is_spent(&self) -> bool {
        self.used.total() >= self.limit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_tokens_count_against_the_budget() {
        let mut budget = TokenBudget::new(10);
        budget.record(Usage {
            cache_write_tokens: 4,
            ..Usage::default()
        });
        budget.record(Usage {
            cache_read_tokens: 5,
            ..Usage::default()
        });
        assert!(!budget.is_spent());

        budget.record(Usage {
            output_tokens: 1,
            ..Usage::default()
        });
        assert!(budget.is_spent());
        assert_eq!(budget.used().total(), 10);
    }

    #[test]
    fn huge_counts_saturate_instead_of_wrapping() {
        let mut budget = TokenBudget::new(10);
        let huge = Usage {
            input_tokens: u64::MAX,
            output_tokens: u64::MAX,
            ..Usage::default()
        };
        budget.record(huge);
        budget.record(huge);
        assert!(budget.is_spent());
    }
}

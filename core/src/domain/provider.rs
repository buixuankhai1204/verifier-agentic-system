#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ProviderKind {
    #[default]
    Anthropic,
    OpenAi,
    Gemini,
}

impl ProviderKind {
    pub const ALL: [ProviderKind; 3] = [Self::Anthropic, Self::OpenAi, Self::Gemini];

    pub fn id(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
            Self::Gemini => "gemini",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.id() == id)
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Anthropic => "Anthropic",
            Self::OpenAi => "OpenAI",
            Self::Gemini => "Google Gemini",
        }
    }

    pub fn keychain_entry(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic-api-key",
            Self::OpenAi => "openai-api-key",
            Self::Gemini => "gemini-api-key",
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            Self::Anthropic => "claude-sonnet-5-5",
            Self::OpenAi => "gpt-5",
            Self::Gemini => "gemini-2.5-pro",
        }
    }

    pub fn suggested_models(self) -> &'static [&'static str] {
        match self {
            Self::Anthropic => &["claude-sonnet-5-5", "claude-opus-4-5", "claude-haiku-4-5"],
            Self::OpenAi => &["gpt-5", "gpt-5-mini", "gpt-4.1"],
            Self::Gemini => &["gemini-2.5-pro", "gemini-2.5-flash"],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_anthropic_entry_keeps_its_name_and_the_others_get_their_own() {
        assert_eq!(
            ProviderKind::Anthropic.keychain_entry(),
            "anthropic-api-key"
        );
        assert_eq!(ProviderKind::OpenAi.keychain_entry(), "openai-api-key");
        assert_eq!(ProviderKind::Gemini.keychain_entry(), "gemini-api-key");
    }

    #[test]
    fn every_provider_round_trips_through_its_id_and_suggests_its_default() {
        for kind in ProviderKind::ALL {
            assert_eq!(ProviderKind::parse(kind.id()), Some(kind));
            assert!(kind.suggested_models().contains(&kind.default_model()));
            assert!(!kind.display_name().is_empty());
        }
        assert_eq!(ProviderKind::parse("mystery"), None);
    }
}

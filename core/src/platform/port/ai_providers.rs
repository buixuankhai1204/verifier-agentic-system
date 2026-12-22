use std::sync::Arc;

use crate::domain::provider::ProviderKind;
use crate::platform::port::ai_provider::AiProvider;

#[cfg_attr(test, mockall::automock)]
pub trait AiProviders: Send + Sync {
    fn for_kind(&self, kind: ProviderKind) -> Arc<dyn AiProvider>;
}

pub struct AiProviderSet {
    anthropic: Arc<dyn AiProvider>,
    openai: Arc<dyn AiProvider>,
    gemini: Arc<dyn AiProvider>,
}

impl AiProviderSet {
    pub fn new(
        anthropic: Arc<dyn AiProvider>,
        openai: Arc<dyn AiProvider>,
        gemini: Arc<dyn AiProvider>,
    ) -> Self {
        Self {
            anthropic,
            openai,
            gemini,
        }
    }
}

impl AiProviders for AiProviderSet {
    fn for_kind(&self, kind: ProviderKind) -> Arc<dyn AiProvider> {
        match kind {
            ProviderKind::Anthropic => self.anthropic.clone(),
            ProviderKind::OpenAi => self.openai.clone(),
            ProviderKind::Gemini => self.gemini.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::port::ai_provider::MockAiProvider;

    #[test]
    fn each_kind_gets_its_own_adapter() {
        let (a, o, g): (
            Arc<dyn AiProvider>,
            Arc<dyn AiProvider>,
            Arc<dyn AiProvider>,
        ) = (
            Arc::new(MockAiProvider::new()),
            Arc::new(MockAiProvider::new()),
            Arc::new(MockAiProvider::new()),
        );
        let set = AiProviderSet::new(a.clone(), o.clone(), g.clone());

        assert!(Arc::ptr_eq(&set.for_kind(ProviderKind::Anthropic), &a));
        assert!(Arc::ptr_eq(&set.for_kind(ProviderKind::OpenAi), &o));
        assert!(Arc::ptr_eq(&set.for_kind(ProviderKind::Gemini), &g));
    }
}

use std::collections::BTreeSet;
use std::sync::Arc;

use async_trait::async_trait;
use futures::future::join_all;
use secrecy::SecretString;
use serde_json::Value;

use crate::domain::budget::TokenBudget;
use crate::platform::port::ai_provider::{
    AiError, AiProvider, Message, Prompt, StopReason, ToolCall, ToolResult, ToolSpec,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    pub content: String,
    pub is_error: bool,
    pub files_read: Vec<String>,
}

#[async_trait]
pub trait Tools: Send + Sync {
    fn specs(&self) -> Vec<ToolSpec>;

    async fn run(&self, call: &ToolCall) -> ToolOutput;
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pass {
    pub model: String,
    pub system: String,
    pub instructions: String,
    pub output_schema: Option<Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunReport {
    pub turns: u32,
    pub models: BTreeSet<String>,
    pub fell_back: bool,
    pub files_read: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AgentLoopError {
    #[error(transparent)]
    Provider(#[from] AiError),
    #[error("the model refused to answer{}", .0.as_deref().map(|reason| format!(": {reason}")).unwrap_or_default())]
    Refused(Option<String>),
    #[error("the reply was cut off before it finished")]
    CutOff,
    #[error("the token budget is spent")]
    BudgetExhausted,
    #[error("the turn limit was reached")]
    TurnLimit,
    #[error("the model stopped unexpectedly: {0}")]
    UnexpectedStop(String),
}

pub struct AgentLoop {
    provider: Arc<dyn AiProvider>,
    max_turns: u32,
}

impl AgentLoop {
    pub fn new(provider: Arc<dyn AiProvider>, max_turns: u32) -> Self {
        Self {
            provider,
            max_turns,
        }
    }

    pub async fn run(
        &self,
        key: &SecretString,
        pass: Pass,
        tools: &dyn Tools,
        budget: &mut TokenBudget,
        report: &mut RunReport,
    ) -> Result<String, AgentLoopError> {
        let prompt = Prompt {
            model: pass.model,
            system: pass.system,
            tools: tools.specs(),
            output_schema: pass.output_schema,
        };
        let mut history = vec![Message::User(pass.instructions)];
        for turn in 1..=self.max_turns {
            if budget.is_spent() {
                return Err(AgentLoopError::BudgetExhausted);
            }
            let reply = match self.provider.reply(key, &prompt, &history).await {
                Ok(reply) => reply,
                Err(failure) => {
                    budget.record(failure.usage);
                    return Err(failure.error.into());
                }
            };
            budget.record(reply.usage);
            report.turns += 1;
            report.models.insert(reply.model);
            report.fell_back |= reply.fell_back;
            match reply.stop {
                StopReason::EndTurn => return Ok(reply.text),
                StopReason::ToolUse if !reply.tool_calls.is_empty() => {}
                StopReason::ToolUse => {
                    return Err(AgentLoopError::UnexpectedStop(
                        "tool use without a tool call".to_owned(),
                    ));
                }
                StopReason::Refusal(reason) => return Err(AgentLoopError::Refused(reason)),
                StopReason::CutOff => return Err(AgentLoopError::CutOff),
                StopReason::Other(reason) => return Err(AgentLoopError::UnexpectedStop(reason)),
            }
            if turn == self.max_turns {
                break;
            }
            if budget.is_spent() {
                return Err(AgentLoopError::BudgetExhausted);
            }
            let outputs = join_all(reply.tool_calls.iter().map(|call| tools.run(call))).await;
            let results = reply
                .tool_calls
                .into_iter()
                .zip(outputs)
                .map(|(call, output)| {
                    report.files_read.extend(output.files_read);
                    ToolResult {
                        call_id: call.id,
                        content: output.content,
                        is_error: output.is_error,
                    }
                })
                .collect();
            history.push(Message::Assistant(reply.turn));
            history.push(Message::ToolResults(results));
        }
        Err(AgentLoopError::TurnLimit)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use serde_json::json;
    use tokio::sync::Barrier;

    use super::*;
    use crate::domain::budget::Usage;
    use crate::platform::port::ai_provider::{AssistantTurn, KeyCheck, Reply, ReplyFailure};

    struct Scripted {
        replies: Mutex<Vec<Result<Reply, AiError>>>,
        seen: Mutex<Vec<(Prompt, Vec<Message>)>>,
    }

    impl Scripted {
        fn new(mut replies: Vec<Result<Reply, AiError>>) -> Arc<Self> {
            replies.reverse();
            Arc::new(Self {
                replies: Mutex::new(replies),
                seen: Mutex::new(Vec::new()),
            })
        }

        fn requests(&self) -> Vec<(Prompt, Vec<Message>)> {
            self.seen.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl AiProvider for Scripted {
        async fn check_key(&self, _key: &SecretString) -> Result<KeyCheck, AiError> {
            Ok(KeyCheck::Accepted)
        }

        async fn reply(
            &self,
            _key: &SecretString,
            prompt: &Prompt,
            history: &[Message],
        ) -> Result<Reply, ReplyFailure> {
            self.seen
                .lock()
                .unwrap()
                .push((prompt.clone(), history.to_vec()));
            let scripted = self
                .replies
                .lock()
                .unwrap()
                .pop()
                .expect("a scripted reply");
            scripted.map_err(|error| ReplyFailure {
                error,
                usage: Usage {
                    output_tokens: 3,
                    ..Usage::default()
                },
            })
        }
    }

    struct FakeTools {
        ran: Mutex<Vec<String>>,
        together: Barrier,
    }

    impl FakeTools {
        fn new(parallel: usize) -> Self {
            Self {
                ran: Mutex::new(Vec::new()),
                together: Barrier::new(parallel),
            }
        }

        fn ran(&self) -> Vec<String> {
            self.ran.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl Tools for FakeTools {
        fn specs(&self) -> Vec<ToolSpec> {
            vec![ToolSpec {
                name: "read_file".to_owned(),
                description: "Reads a file".to_owned(),
                input_schema: json!({"type": "object"}),
            }]
        }

        async fn run(&self, call: &ToolCall) -> ToolOutput {
            self.together.wait().await;
            self.ran.lock().unwrap().push(call.id.clone());
            let path = call.input["path"].as_str().unwrap_or_default().to_owned();
            ToolOutput {
                content: format!("content of {path}"),
                is_error: path.is_empty(),
                files_read: vec![path],
            }
        }
    }

    fn reply(stop: StopReason, calls: &[(&str, &str)]) -> Reply {
        Reply {
            turn: AssistantTurn(json!(calls)),
            text: "done".to_owned(),
            tool_calls: calls
                .iter()
                .map(|(id, path)| ToolCall {
                    id: (*id).to_owned(),
                    name: "read_file".to_owned(),
                    input: json!({ "path": path }),
                })
                .collect(),
            stop,
            usage: Usage {
                input_tokens: 10,
                ..Usage::default()
            },
            model: "primary".to_owned(),
            fell_back: false,
        }
    }

    fn tool_reply(calls: &[(&str, &str)]) -> Result<Reply, AiError> {
        Ok(reply(StopReason::ToolUse, calls))
    }

    fn final_reply() -> Result<Reply, AiError> {
        Ok(reply(StopReason::EndTurn, &[]))
    }

    struct Outcome {
        result: Result<String, AgentLoopError>,
        report: RunReport,
        budget: TokenBudget,
    }

    async fn run(
        provider: &Arc<Scripted>,
        tools: &FakeTools,
        max_turns: u32,
        budget_limit: u64,
    ) -> Outcome {
        let mut budget = TokenBudget::new(budget_limit);
        let mut report = RunReport::default();
        let pass = Pass {
            model: "primary".to_owned(),
            system: "rules".to_owned(),
            instructions: "hunt".to_owned(),
            output_schema: None,
        };
        let result = tokio::time::timeout(
            Duration::from_secs(5),
            AgentLoop::new(provider.clone(), max_turns).run(
                &SecretString::from("unused"),
                pass,
                tools,
                &mut budget,
                &mut report,
            ),
        )
        .await
        .expect("parallel tool calls run at the same time");
        Outcome {
            result,
            report,
            budget,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn parallel_calls_each_get_a_result_in_one_message() {
        let provider = Scripted::new(vec![
            tool_reply(&[("a", "one.rs"), ("b", ""), ("c", "one.rs")]),
            final_reply(),
        ]);
        let tools = FakeTools::new(3);

        let outcome = run(&provider, &tools, 5, 1_000).await;

        assert_eq!(outcome.result, Ok("done".to_owned()));
        let (_, history) = provider.requests().pop().unwrap();
        let Some(Message::ToolResults(results)) = history.last() else {
            panic!("expected tool results, got {history:?}");
        };
        let answered: Vec<_> = results
            .iter()
            .map(|result| (result.call_id.as_str(), result.is_error))
            .collect();
        assert_eq!(answered, [("a", false), ("b", true), ("c", false)]);
        assert_eq!(results[0].content, "content of one.rs");
    }

    #[tokio::test]
    async fn history_only_grows_and_the_prompt_stays_the_same() {
        let provider = Scripted::new(vec![
            tool_reply(&[("a", "one.rs")]),
            tool_reply(&[("b", "two.rs")]),
            final_reply(),
        ]);

        run(&provider, &FakeTools::new(1), 5, 1_000).await;

        let requests = provider.requests();
        assert_eq!(requests.len(), 3);
        for pair in requests.windows(2) {
            assert_eq!(pair[0].0, pair[1].0);
            assert_eq!(pair[1].1[..pair[0].1.len()], pair[0].1[..]);
            assert_eq!(pair[1].1.len(), pair[0].1.len() + 2);
        }
    }

    #[tokio::test]
    async fn a_reply_that_did_not_ask_for_tools_runs_none() {
        let stopped = [
            (
                StopReason::Refusal(Some("cyber".to_owned())),
                AgentLoopError::Refused(Some("cyber".to_owned())),
            ),
            (StopReason::CutOff, AgentLoopError::CutOff),
            (
                StopReason::Other("pause_turn".to_owned()),
                AgentLoopError::UnexpectedStop("pause_turn".to_owned()),
            ),
        ];
        for (stop, expected) in stopped {
            let provider = Scripted::new(vec![Ok(reply(stop, &[("a", "one.rs")]))]);
            let tools = FakeTools::new(1);

            let outcome = run(&provider, &tools, 5, 1_000).await;

            assert_eq!(outcome.result, Err(expected));
            assert!(tools.ran().is_empty());
            assert_eq!(outcome.budget.used().total(), 10);
        }
    }

    #[tokio::test]
    async fn a_tool_use_stop_without_a_call_is_an_error() {
        let provider = Scripted::new(vec![tool_reply(&[])]);

        let outcome = run(&provider, &FakeTools::new(1), 5, 1_000).await;

        assert!(matches!(
            outcome.result,
            Err(AgentLoopError::UnexpectedStop(_))
        ));
        assert_eq!(provider.requests().len(), 1);
    }

    #[tokio::test]
    async fn the_loop_stops_at_the_turn_limit() {
        let provider = Scripted::new(vec![
            tool_reply(&[("a", "one.rs")]),
            tool_reply(&[("b", "two.rs")]),
        ]);
        let tools = FakeTools::new(1);

        let outcome = run(&provider, &tools, 2, 1_000).await;

        assert_eq!(outcome.result, Err(AgentLoopError::TurnLimit));
        assert_eq!(provider.requests().len(), 2);
        assert_eq!(tools.ran(), ["a"]);
        assert_eq!(outcome.report.turns, 2);
    }

    #[tokio::test]
    async fn the_loop_stops_when_the_budget_is_spent() {
        let provider = Scripted::new(vec![tool_reply(&[("a", "one.rs")])]);
        let tools = FakeTools::new(1);

        let outcome = run(&provider, &tools, 5, 10).await;

        assert_eq!(outcome.result, Err(AgentLoopError::BudgetExhausted));
        assert_eq!(provider.requests().len(), 1);
        assert!(tools.ran().is_empty());
    }

    #[tokio::test]
    async fn a_budget_spent_by_an_earlier_pass_sends_nothing() {
        let provider = Scripted::new(Vec::new());

        let outcome = run(&provider, &FakeTools::new(1), 5, 0).await;

        assert_eq!(outcome.result, Err(AgentLoopError::BudgetExhausted));
        assert!(provider.requests().is_empty());
    }

    #[tokio::test]
    async fn a_final_answer_that_crosses_the_budget_is_kept() {
        let provider = Scripted::new(vec![final_reply()]);

        let outcome = run(&provider, &FakeTools::new(1), 1, 5).await;

        assert_eq!(outcome.result, Ok("done".to_owned()));
    }

    #[tokio::test]
    async fn served_models_fallbacks_and_read_files_are_reported() {
        let mut fallback = reply(StopReason::ToolUse, &[("b", "two.rs")]);
        fallback.model = "substitute".to_owned();
        fallback.fell_back = true;
        let provider = Scripted::new(vec![
            tool_reply(&[("a", "one.rs")]),
            Ok(fallback),
            final_reply(),
        ]);

        let outcome = run(&provider, &FakeTools::new(1), 5, 1_000).await;

        assert!(outcome.report.fell_back);
        assert_eq!(
            outcome.report.models,
            BTreeSet::from(["primary".to_owned(), "substitute".to_owned()])
        );
        assert_eq!(
            outcome.report.files_read,
            BTreeSet::from(["one.rs".to_owned(), "two.rs".to_owned()])
        );
    }

    #[tokio::test]
    async fn a_provider_error_ends_the_loop_and_keeps_what_was_spent() {
        let provider = Scripted::new(vec![tool_reply(&[("a", "one.rs")]), Err(AiError::Rejected)]);

        let outcome = run(&provider, &FakeTools::new(1), 5, 1_000).await;

        assert_eq!(
            outcome.result,
            Err(AgentLoopError::Provider(AiError::Rejected))
        );
        assert_eq!(outcome.budget.used().total(), 13);
        assert_eq!(outcome.report.turns, 1);
    }
}

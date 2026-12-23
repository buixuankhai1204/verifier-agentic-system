mod marker;
mod wire;

use std::time::Duration;

use async_trait::async_trait;
use chrono::DateTime;
use reqwest::header::{ACCEPT, AUTHORIZATION, HeaderMap, HeaderValue, LINK, RETRY_AFTER};
use reqwest::{Client, RequestBuilder, Response, StatusCode, Url, redirect};
use secrecy::{ExposeSecret, SecretString};
use serde::de::DeserializeOwned;

use crate::platform::port::code_host::{
    Account, ChangedFile, CodeHost, CodeHostError, CommentKind, Commit, IssueComment, NewReview,
    PullRequest, PullReview, Reaction, RepoName, ReviewComment, TokenCheck,
};

const API_URL: &str = "https://api.github.com";
const PAGE_SIZE: &str = "100";
const MESSAGE_LIMIT: usize = 500;
const MAX_REDIRECTS: usize = 5;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

pub struct GitHub {
    client: Client,
    base: Url,
}

impl GitHub {
    pub fn new() -> Result<Self, CodeHostError> {
        Self::with_base_url(API_URL)
    }

    pub fn with_base_url(base: &str) -> Result<Self, CodeHostError> {
        let base =
            Url::parse(base).map_err(|error| CodeHostError::InvalidRequest(error.to_string()))?;
        if base.cannot_be_a_base() {
            return Err(CodeHostError::InvalidRequest("bad base URL".to_owned()));
        }
        let client = Client::builder()
            .user_agent("pr-reviewer")
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .redirect(same_origin_redirects())
            .build()
            .map_err(|error| CodeHostError::Network(error.to_string()))?;
        Ok(Self { client, base })
    }

    fn url(&self, segments: &[&str]) -> Result<Url, CodeHostError> {
        if segments
            .iter()
            .any(|segment| matches!(*segment, "" | "." | ".."))
        {
            return Err(CodeHostError::InvalidRequest(
                "empty or relative name".to_owned(),
            ));
        }
        let mut url = self.base.clone();
        if let Ok(mut path) = url.path_segments_mut() {
            path.pop_if_empty().extend(segments);
        }
        Ok(url)
    }

    fn repo_url(&self, repo: &RepoName, tail: &[&str]) -> Result<Url, CodeHostError> {
        let mut segments = vec!["repos", repo.owner.as_str(), repo.name.as_str()];
        segments.extend_from_slice(tail);
        self.url(&segments)
    }

    async fn send(
        &self,
        token: &SecretString,
        request: RequestBuilder,
    ) -> Result<Response, CodeHostError> {
        let mut authorization = HeaderValue::from_str(&format!("Bearer {}", token.expose_secret()))
            .map_err(|_| CodeHostError::Unauthorized)?;
        authorization.set_sensitive(true);
        let response = request
            .header(AUTHORIZATION, authorization)
            .header(ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .send()
            .await
            .map_err(|error| unreachable_host(token, error))?;
        if response.status().is_success() {
            return Ok(response);
        }
        Err(failure(token, response).await)
    }

    async fn get<T: DeserializeOwned>(
        &self,
        token: &SecretString,
        url: Url,
    ) -> Result<T, CodeHostError> {
        let response = self.send(token, self.client.get(url)).await?;
        decode(token, response).await
    }

    async fn all<T, U>(&self, token: &SecretString, mut url: Url) -> Result<Vec<U>, CodeHostError>
    where
        T: DeserializeOwned,
        U: From<T>,
    {
        url.query_pairs_mut().append_pair("per_page", PAGE_SIZE);
        let mut items = Vec::new();
        let mut next = Some(url);
        while let Some(url) = next {
            let response = self.send(token, self.client.get(url)).await?;
            next = self.next_page(response.headers())?;
            let page: Vec<T> = decode(token, response).await?;
            items.extend(page.into_iter().map(U::from));
        }
        Ok(items)
    }

    fn next_page(&self, headers: &HeaderMap) -> Result<Option<Url>, CodeHostError> {
        let Some(link) = headers
            .get_all(LINK)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(','))
            .find(|link| link.contains("rel=\"next\""))
        else {
            return Ok(None);
        };
        link.split_once('<')
            .and_then(|(_, rest)| rest.split_once('>'))
            .and_then(|(target, _)| Url::parse(target).ok())
            .filter(|target| target.origin() == self.base.origin())
            .map(Some)
            .ok_or_else(|| {
                CodeHostError::UnexpectedResponse("next page is not on the API host".to_owned())
            })
    }
}

fn same_origin_redirects() -> redirect::Policy {
    redirect::Policy::custom(|attempt| {
        let same_origin = attempt
            .previous()
            .first()
            .is_some_and(|first| first.origin() == attempt.url().origin());
        if same_origin && attempt.previous().len() <= MAX_REDIRECTS {
            attempt.follow()
        } else {
            attempt.stop()
        }
    })
}

fn redacted(token: &SecretString, text: &str) -> String {
    let secret = token.expose_secret();
    let clean = if secret.is_empty() {
        text.to_owned()
    } else {
        text.replace(secret, "[redacted]")
    };
    clean.chars().take(MESSAGE_LIMIT).collect()
}

fn unreachable_host(token: &SecretString, error: reqwest::Error) -> CodeHostError {
    CodeHostError::Network(redacted(token, &error.without_url().to_string()))
}

async fn decode<T: DeserializeOwned>(
    token: &SecretString,
    response: Response,
) -> Result<T, CodeHostError> {
    let body = response
        .bytes()
        .await
        .map_err(|error| unreachable_host(token, error))?;
    serde_json::from_slice(&body)
        .map_err(|error| CodeHostError::UnexpectedResponse(redacted(token, &error.to_string())))
}

async fn failure(token: &SecretString, response: Response) -> CodeHostError {
    let status = response.status();
    let headers = response.headers().clone();
    let body = response.text().await.unwrap_or_default();
    let message = redacted(token, &error_message(&body));
    let header_number = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<i64>().ok())
    };
    let exhausted = header_number("x-ratelimit-remaining") == Some(0);
    let limited = status == StatusCode::TOO_MANY_REQUESTS
        || status == StatusCode::FORBIDDEN
            && (exhausted
                || headers.contains_key(RETRY_AFTER)
                || message.to_lowercase().contains("rate limit"));
    if limited {
        return CodeHostError::RateLimited {
            retry_after: header_number(RETRY_AFTER.as_str())
                .and_then(|seconds| u64::try_from(seconds).ok())
                .map(Duration::from_secs),
            reset_at: header_number("x-ratelimit-reset")
                .filter(|_| exhausted)
                .and_then(|seconds| DateTime::from_timestamp(seconds, 0)),
        };
    }
    match status {
        StatusCode::UNAUTHORIZED => CodeHostError::Unauthorized,
        StatusCode::FORBIDDEN => CodeHostError::Forbidden(message),
        StatusCode::NOT_FOUND => CodeHostError::NotFound(message),
        StatusCode::UNPROCESSABLE_ENTITY => CodeHostError::Unprocessable(message),
        _ if status.is_server_error() => CodeHostError::Unavailable(status.as_u16()),
        _ => CodeHostError::UnexpectedResponse(format!("status {}", status.as_u16())),
    }
}

fn error_message(body: &str) -> String {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return String::new();
    };
    let message = value["message"].as_str().unwrap_or_default();
    match value.get("errors") {
        Some(errors) => format!("{message} {errors}"),
        None => message.to_owned(),
    }
}

fn is_commit_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[async_trait]
impl CodeHost for GitHub {
    async fn check_token(&self, token: &SecretString) -> Result<TokenCheck, CodeHostError> {
        match self.get::<wire::User>(token, self.url(&["user"])?).await {
            Ok(user) => Ok(TokenCheck::Accepted(Account::from(user))),
            Err(error @ (CodeHostError::Unauthorized | CodeHostError::Forbidden(_))) => {
                Ok(TokenCheck::Rejected(error.to_string()))
            }
            Err(error) => Err(error),
        }
    }

    async fn head_commit(
        &self,
        token: &SecretString,
        repo: &RepoName,
    ) -> Result<String, CodeHostError> {
        let mut url = self.repo_url(repo, &["commits"])?;
        url.query_pairs_mut().append_pair("per_page", "1");
        let newest: Vec<wire::PullCommit> = self.get(token, url).await?;
        newest
            .into_iter()
            .next()
            .map(|commit| Commit::from(commit).sha)
            .ok_or_else(|| CodeHostError::NotFound("the repository has no commit".to_owned()))
    }

    async fn open_pull_requests(
        &self,
        token: &SecretString,
        repo: &RepoName,
    ) -> Result<Vec<PullRequest>, CodeHostError> {
        let mut url = self.repo_url(repo, &["pulls"])?;
        url.query_pairs_mut().append_pair("state", "open");
        self.all::<wire::Pull, _>(token, url).await
    }

    async fn closed_pull_requests(
        &self,
        token: &SecretString,
        repo: &RepoName,
    ) -> Result<Vec<PullRequest>, CodeHostError> {
        let mut url = self.repo_url(repo, &["pulls"])?;
        url.query_pairs_mut()
            .append_pair("state", "closed")
            .append_pair("sort", "updated")
            .append_pair("direction", "desc")
            .append_pair("per_page", PAGE_SIZE);
        let pulls: Vec<wire::Pull> = self.get(token, url).await?;
        Ok(pulls.into_iter().map(PullRequest::from).collect())
    }

    async fn pull_request(
        &self,
        token: &SecretString,
        repo: &RepoName,
        number: u64,
    ) -> Result<PullRequest, CodeHostError> {
        let url = self.repo_url(repo, &["pulls", &number.to_string()])?;
        let pull: wire::Pull = self.get(token, url).await?;
        Ok(pull.into())
    }

    async fn changed_files(
        &self,
        token: &SecretString,
        repo: &RepoName,
        number: u64,
    ) -> Result<Vec<ChangedFile>, CodeHostError> {
        let url = self.repo_url(repo, &["pulls", &number.to_string(), "files"])?;
        self.all::<wire::File, _>(token, url).await
    }

    async fn review_comments(
        &self,
        token: &SecretString,
        repo: &RepoName,
        number: u64,
    ) -> Result<Vec<ReviewComment>, CodeHostError> {
        let url = self.repo_url(repo, &["pulls", &number.to_string(), "comments"])?;
        self.all::<wire::LineComment, _>(token, url).await
    }

    async fn issue_comments(
        &self,
        token: &SecretString,
        repo: &RepoName,
        number: u64,
    ) -> Result<Vec<IssueComment>, CodeHostError> {
        let url = self.repo_url(repo, &["issues", &number.to_string(), "comments"])?;
        self.all::<wire::ThreadComment, _>(token, url).await
    }

    async fn reviews(
        &self,
        token: &SecretString,
        repo: &RepoName,
        number: u64,
    ) -> Result<Vec<PullReview>, CodeHostError> {
        let url = self.repo_url(repo, &["pulls", &number.to_string(), "reviews"])?;
        self.all::<wire::Review, _>(token, url).await
    }

    async fn commits(
        &self,
        token: &SecretString,
        repo: &RepoName,
        number: u64,
    ) -> Result<Vec<Commit>, CodeHostError> {
        let url = self.repo_url(repo, &["pulls", &number.to_string(), "commits"])?;
        self.all::<wire::PullCommit, _>(token, url).await
    }

    async fn reactions(
        &self,
        token: &SecretString,
        repo: &RepoName,
        kind: CommentKind,
        comment_id: u64,
    ) -> Result<Vec<Reaction>, CodeHostError> {
        let thread = match kind {
            CommentKind::Review => "pulls",
            CommentKind::Issue => "issues",
        };
        let id = comment_id.to_string();
        let url = self.repo_url(repo, &[thread, "comments", &id, "reactions"])?;
        self.all::<wire::Emoji, _>(token, url).await
    }

    async fn has_write_access(
        &self,
        token: &SecretString,
        repo: &RepoName,
        login: &str,
    ) -> Result<bool, CodeHostError> {
        let url = self.repo_url(repo, &["collaborators", login, "permission"])?;
        let granted: wire::Permission = self.get(token, url).await?;
        Ok(matches!(granted.permission.as_str(), "admin" | "write"))
    }

    async fn create_review(
        &self,
        token: &SecretString,
        repo: &RepoName,
        number: u64,
        review: &NewReview,
    ) -> Result<u64, CodeHostError> {
        if !is_commit_id(&review.commit_id) {
            return Err(CodeHostError::InvalidRequest(
                "commit id is not a full hex hash".to_owned(),
            ));
        }
        let url = self.repo_url(repo, &["pulls", &number.to_string(), "reviews"])?;
        let request = wire::ReviewRequest {
            commit_id: &review.commit_id,
            event: "COMMENT",
            body: marker::signed_body(&review.summary, &review.commit_id),
            comments: review
                .comments
                .iter()
                .map(wire::CommentRequest::from)
                .collect(),
        };
        let response = self
            .send(token, self.client.post(url).json(&request))
            .await?;
        let created: wire::Created = decode(token, response).await?;
        Ok(created.id)
    }
}

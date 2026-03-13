use std::time::Duration;

use reqwest::{Client, Method, StatusCode};
use secrecy::{ExposeSecret, SecretString};
use serde::{Serialize, de::DeserializeOwned};
use tracing::debug;

use crate::model::{
    CancelResponse, CloudflareEnvelope, CrawlJob, CrawlRequest, RecordStatusFilter, StartResponse,
};

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);
const DEFAULT_BASE_URL: &str = "https://api.cloudflare.com/client/v4";
const MAX_RETRY_ATTEMPTS: u32 = 4;

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("request failed with status {status}: {body}")]
    Http { status: StatusCode, body: String },
    #[error("Cloudflare API returned an unsuccessful envelope: {0}")]
    Envelope(String),
    #[error("transport error")]
    Transport(#[from] reqwest::Error),
    #[error("serialization error")]
    Serialization(#[from] serde_json::Error),
    #[error("pagination cursor did not advance after page {page}")]
    PaginationStalled { page: usize },
}

#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub account_id: String,
    pub api_token: SecretString,
    pub timeout: Duration,
    pub user_agent: String,
}

impl ClientConfig {
    pub fn new(account_id: impl Into<String>, api_token: SecretString) -> Self {
        Self {
            account_id: account_id.into(),
            api_token,
            timeout: DEFAULT_TIMEOUT,
            user_agent: format!("{}/{}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION")),
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn with_user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = user_agent.into();
        self
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct GetCrawlParams {
    pub limit: Option<u32>,
    pub status: Option<RecordStatusFilter>,
    pub cursor: Option<u64>,
}

impl GetCrawlParams {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_limit(mut self, limit: u32) -> Self {
        self.limit = Some(limit);
        self
    }

    pub fn with_status(mut self, status: RecordStatusFilter) -> Self {
        self.status = Some(status);
        self
    }

    pub fn with_cursor(mut self, cursor: u64) -> Self {
        self.cursor = Some(cursor);
        self
    }
}

pub struct CloudflareClient {
    http: Client,
    account_id: String,
    api_token: SecretString,
}

impl CloudflareClient {
    pub fn new(config: ClientConfig) -> Result<Self, ApiError> {
        let http = Client::builder()
            .timeout(config.timeout)
            .user_agent(config.user_agent)
            .build()?;

        Ok(Self {
            http,
            account_id: config.account_id,
            api_token: config.api_token,
        })
    }

    pub async fn start_crawl(&self, request: &CrawlRequest) -> Result<StartResponse, ApiError> {
        self.send_json(Method::POST, self.crawl_base_path(), Some(request))
            .await
    }

    pub async fn get_crawl(&self, job_id: &str) -> Result<CrawlJob, ApiError> {
        self.get_crawl_with(job_id, &GetCrawlParams::default())
            .await
    }

    pub async fn get_crawl_with(
        &self,
        job_id: &str,
        params: &GetCrawlParams,
    ) -> Result<CrawlJob, ApiError> {
        self.send_json_with_query(
            Method::GET,
            format!("{}/{}", self.crawl_base_path(), job_id),
            None::<&()>,
            Some(params),
        )
        .await
    }

    pub async fn collect_records(
        &self,
        job_id: &str,
        params: &GetCrawlParams,
    ) -> Result<CrawlJob, ApiError> {
        let mut aggregate: Option<CrawlJob> = None;

        self.walk_pages(job_id, params, |page| {
            if let Some(job) = &mut aggregate {
                job.records.extend(page.records.clone());
            } else {
                aggregate = Some(page.clone());
            }
            Ok(())
        })
        .await?;

        Ok(aggregate.expect("first page always initializes aggregate"))
    }

    pub async fn walk_pages<F>(
        &self,
        job_id: &str,
        params: &GetCrawlParams,
        mut on_page: F,
    ) -> Result<CrawlJob, ApiError>
    where
        F: FnMut(&CrawlJob) -> Result<(), ApiError>,
    {
        let mut snapshot: Option<CrawlJob> = None;
        let mut cursor = params.cursor;
        let mut page = 0_usize;

        loop {
            page += 1;
            let response = self
                .get_crawl_with(
                    job_id,
                    &GetCrawlParams {
                        limit: params.limit,
                        status: params.status,
                        cursor,
                    },
                )
                .await?;

            on_page(&response)?;
            merge_job_snapshot(&mut snapshot, response);

            let next_cursor = snapshot.as_ref().and_then(|job| job.cursor);
            match next_cursor {
                Some(next) if Some(next) == cursor => {
                    return Err(ApiError::PaginationStalled { page });
                }
                Some(next) => cursor = Some(next),
                None => break,
            }
        }

        Ok(snapshot.expect("first page always initializes snapshot"))
    }

    pub async fn cancel_crawl(&self, job_id: &str) -> Result<CancelResponse, ApiError> {
        self.send_json(
            Method::DELETE,
            format!("{}/{}", self.crawl_base_path(), job_id),
            None::<&()>,
        )
        .await
    }

    fn crawl_base_path(&self) -> String {
        format!(
            "{}/accounts/{}/browser-rendering/crawl",
            DEFAULT_BASE_URL, self.account_id
        )
    }

    async fn send_json<TBody, TResp>(
        &self,
        method: Method,
        url: String,
        body: Option<&TBody>,
    ) -> Result<TResp, ApiError>
    where
        TBody: serde::Serialize + ?Sized,
        TResp: DeserializeOwned,
    {
        self.send_json_with_query(method, url, body, None::<&()>)
            .await
    }

    async fn send_json_with_query<TBody, TQuery, TResp>(
        &self,
        method: Method,
        url: String,
        body: Option<&TBody>,
        query: Option<&TQuery>,
    ) -> Result<TResp, ApiError>
    where
        TBody: serde::Serialize + ?Sized,
        TQuery: Serialize + ?Sized,
        TResp: DeserializeOwned,
    {
        debug!(
            %method,
            %url,
            has_body = body.is_some(),
            has_query = query.is_some(),
            "sending request"
        );

        let mut attempt = 0_u32;
        let mut backoff = Duration::from_millis(250);

        loop {
            attempt += 1;

            let mut request = self
                .http
                .request(method.clone(), &url)
                .bearer_auth(self.api_token.expose_secret());

            if let Some(query) = query {
                request = request.query(query);
            }

            if let Some(payload) = body {
                request = request.json(payload);
            }

            let response = request.send().await;

            match response {
                Ok(resp) => {
                    let status = resp.status();
                    let text = resp.text().await?;

                    if should_retry_status(status) && attempt < MAX_RETRY_ATTEMPTS {
                        debug!(attempt, %status, backoff_ms = backoff.as_millis(), "retrying request after HTTP failure");
                        tokio::time::sleep(backoff).await;
                        backoff *= 2;
                        continue;
                    }

                    if !status.is_success() {
                        return Err(ApiError::Http { status, body: text });
                    }

                    let envelope: CloudflareEnvelope<TResp> = serde_json::from_str(&text)?;
                    if envelope.success {
                        return Ok(envelope.result);
                    }

                    let detail = envelope
                        .errors
                        .iter()
                        .map(|item| item.message.as_str())
                        .collect::<Vec<_>>()
                        .join("; ");
                    return Err(ApiError::Envelope(detail));
                }
                Err(err) => {
                    if should_retry_error(&err) && attempt < MAX_RETRY_ATTEMPTS {
                        debug!(attempt, error = %err, backoff_ms = backoff.as_millis(), "retrying request after transport failure");
                        tokio::time::sleep(backoff).await;
                        backoff *= 2;
                        continue;
                    }

                    return Err(ApiError::Transport(err));
                }
            }
        }
    }
}

fn merge_job_snapshot(snapshot: &mut Option<CrawlJob>, mut response: CrawlJob) {
    response.records.clear();

    if let Some(job) = snapshot {
        job.id = response.id;
        job.status = response.status;
        job.browser_seconds_used = response.browser_seconds_used;
        job.total = response.total;
        job.finished = response.finished;
        job.skipped = response.skipped;
        job.cursor = response.cursor;
    } else {
        *snapshot = Some(response);
    }
}

fn should_retry_status(status: StatusCode) -> bool {
    status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error()
}

fn should_retry_error(error: &reqwest::Error) -> bool {
    error.is_connect() || error.is_timeout() || error.is_request()
}

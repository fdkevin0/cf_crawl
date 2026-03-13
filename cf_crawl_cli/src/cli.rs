use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

use cf_crawl::RecordStatusFilter;

#[derive(Debug, Clone, Parser)]
#[command(
    name = "cf_crawl",
    version,
    about = "CLI for Cloudflare Browser Rendering crawl jobs"
)]
pub struct Cli {
    #[command(flatten)]
    pub global: GlobalArgs,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Clone, Args)]
pub struct GlobalArgs {
    #[arg(long, env = "CF_ACCOUNT_ID", global = true)]
    pub account_id: Option<String>,
    #[arg(long, env = "CF_API_TOKEN", global = true)]
    pub api_token: Option<String>,
    #[arg(long, env = "CF_CRAWL_CONFIG", global = true)]
    pub config: Option<PathBuf>,
    #[arg(long, global = true)]
    pub verbose: bool,
    #[arg(long, global = true, help = "Emit machine-readable JSON output")]
    pub json: bool,
}

#[derive(Debug, Clone, Subcommand)]
pub enum Command {
    Start(Box<StartArgs>),
    Status(Box<StatusArgs>),
    Results(Box<ResultsArgs>),
    Wait(Box<WaitArgs>),
    Cancel(Box<CancelArgs>),
    Completions(Box<CompletionsArgs>),
}

#[derive(Debug, Clone, Args)]
pub struct StartArgs {
    #[arg(help = "Starting URL for the crawl job")]
    pub url: Option<String>,
    #[arg(long, help = "Maximum number of pages to crawl")]
    pub limit: Option<u32>,
    #[arg(long, help = "Maximum crawl depth")]
    pub depth: Option<u32>,
    #[arg(long, overrides_with = "no_render", help = "Enable browser rendering")]
    pub render: bool,
    #[arg(long, overrides_with = "render", help = "Disable browser rendering")]
    pub no_render: bool,
    #[arg(long, value_enum, help = "Discovery source")]
    pub source: Option<SourceArg>,
    #[arg(long, value_enum, value_delimiter = ',', help = "Output formats")]
    pub formats: Vec<FormatArg>,
    #[arg(long, value_delimiter = ',', help = "Include URL patterns")]
    pub include_pattern: Vec<String>,
    #[arg(long, value_delimiter = ',', help = "Exclude URL patterns")]
    pub exclude_pattern: Vec<String>,
    #[arg(long, help = "Include subdomains in discovery")]
    pub include_subdomains: bool,
    #[arg(long, help = "Include external links in discovery")]
    pub include_external_links: bool,
    #[arg(long, help = "Cache lifetime in seconds")]
    pub max_age: Option<u64>,
    #[arg(long, help = "Only crawl pages modified since this UNIX timestamp")]
    pub modified_since: Option<u64>,
    #[arg(long, help = "Custom user agent")]
    pub user_agent: Option<String>,
    #[arg(long, help = "Wait until page readiness state")]
    pub wait_until: Option<WaitUntilArg>,
    #[arg(long, help = "Navigation timeout in milliseconds")]
    pub goto_timeout_ms: Option<u64>,
    #[arg(long, help = "Wait for selector before extraction")]
    pub wait_for_selector: Option<String>,
    #[arg(long, help = "Selector timeout in milliseconds")]
    pub wait_for_selector_timeout_ms: Option<u64>,
    #[arg(long, help = "Require selector to be visible")]
    pub wait_for_selector_visible: bool,
    #[arg(
        long,
        value_enum,
        value_delimiter = ',',
        help = "Resource types to block"
    )]
    pub reject_resource_type: Vec<ResourceTypeArg>,
    #[arg(long, help = "HTTP basic auth username")]
    pub basic_auth_user: Option<String>,
    #[arg(long, help = "HTTP basic auth password")]
    pub basic_auth_password: Option<String>,
    #[arg(long, help = "Extra headers as Key=Value pairs")]
    pub header: Vec<String>,
    #[arg(long, help = "Path to a JSON file merged into the request payload")]
    pub payload_file: Option<PathBuf>,
    #[arg(long, help = "Print the final request JSON without sending it")]
    pub dry_run: bool,
}

#[derive(Debug, Clone, Args)]
pub struct StatusArgs {
    #[arg(help = "Cloudflare crawl job ID; omit or pass `last` to use the saved previous job")]
    pub job_id: Option<String>,
    #[arg(long, help = "How many records to fetch with the status response")]
    pub limit: Option<u32>,
    #[arg(long, value_enum, help = "Filter records by status")]
    pub record_status: Option<RecordStatusArg>,
}

#[derive(Debug, Clone, Args)]
pub struct ResultsArgs {
    #[arg(help = "Cloudflare crawl job ID; omit or pass `last` to use the saved previous job")]
    pub job_id: Option<String>,
    #[arg(long, help = "Page size")]
    pub limit: Option<u32>,
    #[arg(long, value_enum, help = "Filter records by status")]
    pub status: Option<RecordStatusArg>,
    #[arg(long, help = "Pagination cursor")]
    pub cursor: Option<u64>,
    #[arg(long, help = "Fetch all pages")]
    pub all: bool,
    #[arg(long, help = "Write results to a file or bundle directory")]
    pub out: Option<PathBuf>,
}

#[derive(Debug, Clone, Args)]
pub struct WaitArgs {
    #[arg(help = "Cloudflare crawl job ID; omit or pass `last` to use the saved previous job")]
    pub job_id: Option<String>,
    #[arg(
        long,
        env = "CF_CRAWL_POLL_INTERVAL",
        help = "Polling interval like 5s"
    )]
    pub interval: Option<String>,
    #[arg(long, help = "How many records to fetch with each poll")]
    pub limit: Option<u32>,
    #[arg(long, help = "Print records after completion")]
    pub print_results: bool,
    #[arg(
        long,
        value_enum,
        requires = "print_results",
        help = "Filter printed records by status"
    )]
    pub status: Option<RecordStatusArg>,
    #[arg(
        long,
        requires = "print_results",
        help = "Write results to a file or bundle directory"
    )]
    pub out: Option<PathBuf>,
}

#[derive(Debug, Clone, Args)]
pub struct CancelArgs {
    #[arg(help = "Cloudflare crawl job ID, or `last` to cancel the saved previous job")]
    pub job_id: String,
}

#[derive(Debug, Clone, Args)]
pub struct CompletionsArgs {
    #[arg(value_enum, help = "Shell to generate completions for")]
    pub shell: ShellArg,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum SourceArg {
    All,
    Sitemaps,
    Links,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum FormatArg {
    Html,
    Markdown,
    Json,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum WaitUntilArg {
    Load,
    Domcontentloaded,
    Networkidle0,
    Networkidle2,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ResourceTypeArg {
    Document,
    Stylesheet,
    Image,
    Media,
    Font,
    Script,
    Texttrack,
    Xhr,
    Fetch,
    Eventsource,
    Websocket,
    Manifest,
    Other,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum RecordStatusArg {
    Queued,
    Completed,
    Disallowed,
    Skipped,
    Errored,
    Cancelled,
}

impl From<RecordStatusArg> for RecordStatusFilter {
    fn from(value: RecordStatusArg) -> Self {
        match value {
            RecordStatusArg::Queued => Self::Queued,
            RecordStatusArg::Completed => Self::Completed,
            RecordStatusArg::Disallowed => Self::Disallowed,
            RecordStatusArg::Skipped => Self::Skipped,
            RecordStatusArg::Errored => Self::Errored,
            RecordStatusArg::Cancelled => Self::Cancelled,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ShellArg {
    Bash,
    Elvish,
    Fish,
    PowerShell,
    Zsh,
}

impl From<ShellArg> for clap_complete::Shell {
    fn from(value: ShellArg) -> Self {
        match value {
            ShellArg::Bash => Self::Bash,
            ShellArg::Elvish => Self::Elvish,
            ShellArg::Fish => Self::Fish,
            ShellArg::PowerShell => Self::PowerShell,
            ShellArg::Zsh => Self::Zsh,
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::{Cli, Command};

    #[test]
    fn cancel_requires_explicit_job_id() {
        let error = Cli::try_parse_from(["cf_crawl", "cancel"]).expect_err("expected clap error");
        let rendered = error.to_string();
        assert!(rendered.contains("required arguments were not provided"));
        assert!(rendered.contains("<JOB_ID>"));
    }

    #[test]
    fn cancel_accepts_last_keyword() {
        let cli = Cli::parse_from(["cf_crawl", "cancel", "last"]);
        let Command::Cancel(args) = cli.command else {
            panic!("expected cancel");
        };
        assert_eq!(args.job_id, "last");
    }

    #[test]
    fn wait_out_requires_print_results() {
        let error = Cli::try_parse_from(["cf_crawl", "wait", "job_123", "--out", "records.ndjson"])
            .expect_err("expected clap error");
        assert!(error.to_string().contains("--print-results"));
    }

    #[test]
    fn wait_status_requires_print_results() {
        let error = Cli::try_parse_from(["cf_crawl", "wait", "job_123", "--status", "completed"])
            .expect_err("expected clap error");
        assert!(error.to_string().contains("--print-results"));
    }

    #[test]
    fn dry_run_still_parses_start_command() {
        let cli = Cli::parse_from(["cf_crawl", "start", "https://example.com", "--dry-run"]);
        let Command::Start(args) = cli.command else {
            panic!("expected start");
        };
        assert!(args.dry_run);
    }
}

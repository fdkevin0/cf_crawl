use std::{collections::BTreeMap, fs};

use miette::{Context, IntoDiagnostic};

use crate::{
    cli::{FormatArg, ResourceTypeArg, SourceArg, StartArgs, WaitUntilArg},
    config::CommandDefaults,
    history,
    output::{self, Exit, OutputMode},
};
use cf_crawl::{
    AuthenticateOptions, CloudflareClient, CrawlOptions, CrawlRequest, CrawlSource, GotoOptions,
    OutputFormat, ResourceType, WaitForSelector, WaitUntil,
};

const URL_SENTINEL: &str = "data:,cf_crawl-url-required";

pub async fn run(
    client: &CloudflareClient,
    args: StartArgs,
    mode: OutputMode,
    defaults: &CommandDefaults,
) -> miette::Result<Exit> {
    let request = build_request(&args, defaults)?;
    let response = client
        .start_crawl(&request)
        .await
        .map_err(crate::cmd::map_api_error)?;
    history::save_last_job_id(&response.id)?;
    output::print_start(&response, mode)?;
    Ok(Exit::Success)
}

pub fn run_dry(args: &StartArgs, defaults: &CommandDefaults) -> miette::Result<Exit> {
    let request = build_request(args, defaults)?;
    output::print_json(&request)?;
    Ok(Exit::Success)
}

pub fn build_request(args: &StartArgs, defaults: &CommandDefaults) -> miette::Result<CrawlRequest> {
    let mut request = CrawlRequest {
        url: parse_optional_url(args.url.as_deref())?,
        limit: args.limit,
        depth: args.depth,
        render: render_override(args),
        source: args.source.map(Into::into),
        formats: (!args.formats.is_empty())
            .then(|| args.formats.iter().copied().map(Into::into).collect()),
        options: if args.include_external_links
            || args.include_subdomains
            || !args.include_pattern.is_empty()
            || !args.exclude_pattern.is_empty()
        {
            Some(CrawlOptions {
                include_external_links: Some(args.include_external_links),
                include_subdomains: Some(args.include_subdomains),
                include_patterns: (!args.include_pattern.is_empty())
                    .then_some(args.include_pattern.clone()),
                exclude_patterns: (!args.exclude_pattern.is_empty())
                    .then_some(args.exclude_pattern.clone()),
            })
        } else {
            None
        },
        max_age: args.max_age,
        modified_since: args.modified_since,
        user_agent: args.user_agent.clone(),
        authenticate: match (&args.basic_auth_user, &args.basic_auth_password) {
            (Some(username), Some(password)) => Some(AuthenticateOptions {
                username: username.clone(),
                password: password.clone(),
            }),
            (None, None) => None,
            _ => {
                return Err(miette::miette!(
                    "both basic auth username and password must be provided"
                ));
            }
        },
        set_extra_http_headers: parse_headers(&args.header)?,
        goto_options: if args.wait_until.is_some() || args.goto_timeout_ms.is_some() {
            Some(GotoOptions {
                wait_until: args.wait_until.map(Into::into),
                timeout: args.goto_timeout_ms,
            })
        } else {
            None
        },
        wait_for_selector: args
            .wait_for_selector
            .clone()
            .map(|selector| WaitForSelector {
                selector,
                timeout: args.wait_for_selector_timeout_ms,
                visible: args.wait_for_selector_visible.then_some(true),
            }),
        reject_resource_types: (!args.reject_resource_type.is_empty()).then(|| {
            args.reject_resource_type
                .iter()
                .copied()
                .map(Into::into)
                .collect()
        }),
        json_options: None,
        extra: BTreeMap::new(),
    };

    if let Some(path) = &args.payload_file {
        let payload = fs::read_to_string(path)
            .into_diagnostic()
            .wrap_err_with(|| format!("failed to read {}", path.display()))?;
        let file_request: CrawlRequest = serde_json::from_str(&payload)
            .into_diagnostic()
            .wrap_err_with(|| format!("invalid JSON payload in {}", path.display()))?;
        request = merge_requests(file_request, request);
    }

    if request.url.as_str() == URL_SENTINEL {
        return Err(miette::miette!(
            "crawl URL must be provided either as a positional argument or in --payload-file"
        ));
    }

    if request.formats.is_none() {
        request.formats = defaults.preferred_format.clone().map(|format| vec![format]);
    }

    if request.limit.is_none() {
        request.limit = defaults.default_limit;
    }

    Ok(request)
}

fn merge_requests(file_request: CrawlRequest, cli_request: CrawlRequest) -> CrawlRequest {
    let url = if cli_request.url.as_str() == URL_SENTINEL {
        file_request.url
    } else {
        cli_request.url
    };

    CrawlRequest {
        url,
        limit: cli_request.limit.or(file_request.limit),
        depth: cli_request.depth.or(file_request.depth),
        render: cli_request.render.or(file_request.render),
        source: cli_request.source.or(file_request.source),
        formats: cli_request.formats.or(file_request.formats),
        options: merge_options(file_request.options, cli_request.options),
        max_age: cli_request.max_age.or(file_request.max_age),
        modified_since: cli_request.modified_since.or(file_request.modified_since),
        user_agent: cli_request.user_agent.or(file_request.user_agent),
        authenticate: cli_request.authenticate.or(file_request.authenticate),
        set_extra_http_headers: cli_request
            .set_extra_http_headers
            .or(file_request.set_extra_http_headers),
        goto_options: cli_request.goto_options.or(file_request.goto_options),
        wait_for_selector: cli_request
            .wait_for_selector
            .or(file_request.wait_for_selector),
        reject_resource_types: cli_request
            .reject_resource_types
            .or(file_request.reject_resource_types),
        json_options: cli_request.json_options.or(file_request.json_options),
        extra: merge_extra_fields(file_request.extra, cli_request.extra),
    }
}

fn merge_extra_fields(
    mut file: BTreeMap<String, serde_json::Value>,
    cli: BTreeMap<String, serde_json::Value>,
) -> BTreeMap<String, serde_json::Value> {
    file.extend(cli);
    file
}

fn merge_options(file: Option<CrawlOptions>, cli: Option<CrawlOptions>) -> Option<CrawlOptions> {
    match (file, cli) {
        (None, None) => None,
        (Some(options), None) => Some(options),
        (None, Some(options)) => Some(options),
        (Some(file), Some(cli)) => Some(CrawlOptions {
            include_external_links: cli.include_external_links.or(file.include_external_links),
            include_subdomains: cli.include_subdomains.or(file.include_subdomains),
            include_patterns: cli.include_patterns.or(file.include_patterns),
            exclude_patterns: cli.exclude_patterns.or(file.exclude_patterns),
        }),
    }
}

fn parse_headers(headers: &[String]) -> miette::Result<Option<BTreeMap<String, String>>> {
    if headers.is_empty() {
        return Ok(None);
    }

    let mut map = BTreeMap::new();
    for header in headers {
        let (key, value) = header
            .split_once('=')
            .ok_or_else(|| miette::miette!("invalid header `{header}`, expected Key=Value"))?;
        map.insert(key.to_string(), value.to_string());
    }

    Ok(Some(map))
}

fn parse_optional_url(value: Option<&str>) -> miette::Result<url::Url> {
    match value {
        Some(url) => url.parse().into_diagnostic().wrap_err("invalid crawl URL"),
        None => url::Url::parse(URL_SENTINEL).into_diagnostic(),
    }
}

fn render_override(args: &StartArgs) -> Option<bool> {
    if args.render {
        Some(true)
    } else if args.no_render {
        Some(false)
    } else {
        None
    }
}

impl From<SourceArg> for CrawlSource {
    fn from(value: SourceArg) -> Self {
        match value {
            SourceArg::All => Self::All,
            SourceArg::Sitemaps => Self::Sitemaps,
            SourceArg::Links => Self::Links,
        }
    }
}

impl From<FormatArg> for OutputFormat {
    fn from(value: FormatArg) -> Self {
        match value {
            FormatArg::Html => Self::Html,
            FormatArg::Markdown => Self::Markdown,
            FormatArg::Json => Self::Json,
        }
    }
}

impl From<WaitUntilArg> for WaitUntil {
    fn from(value: WaitUntilArg) -> Self {
        match value {
            WaitUntilArg::Load => Self::Load,
            WaitUntilArg::Domcontentloaded => Self::Domcontentloaded,
            WaitUntilArg::Networkidle0 => Self::Networkidle0,
            WaitUntilArg::Networkidle2 => Self::Networkidle2,
        }
    }
}

impl From<ResourceTypeArg> for ResourceType {
    fn from(value: ResourceTypeArg) -> Self {
        match value {
            ResourceTypeArg::Document => Self::Document,
            ResourceTypeArg::Stylesheet => Self::Stylesheet,
            ResourceTypeArg::Image => Self::Image,
            ResourceTypeArg::Media => Self::Media,
            ResourceTypeArg::Font => Self::Font,
            ResourceTypeArg::Script => Self::Script,
            ResourceTypeArg::Texttrack => Self::Texttrack,
            ResourceTypeArg::Xhr => Self::Xhr,
            ResourceTypeArg::Fetch => Self::Fetch,
            ResourceTypeArg::Eventsource => Self::Eventsource,
            ResourceTypeArg::Websocket => Self::Websocket,
            ResourceTypeArg::Manifest => Self::Manifest,
            ResourceTypeArg::Other => Self::Other,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use clap::Parser;
    use tempfile::tempdir;

    use super::build_request;
    use crate::{cli::Cli, config::CommandDefaults};
    use cf_crawl::OutputFormat;

    #[test]
    fn payload_file_can_supply_url_and_render() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("request.json");
        fs::write(
            &path,
            r#"{"url":"https://example.com/from-file","render":false}"#,
        )
        .expect("write payload");

        let cli = Cli::parse_from([
            "cf_crawl",
            "start",
            "--payload-file",
            path.to_str().expect("path"),
        ]);

        let crate::cli::Command::Start(args) = cli.command else {
            panic!("expected start");
        };

        let request = build_request(&args, &CommandDefaults::default()).expect("request");
        assert_eq!(request.url.as_str(), "https://example.com/from-file");
        assert_eq!(request.render, Some(false));
    }

    #[test]
    fn cli_render_flags_override_payload_file() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("request.json");
        fs::write(
            &path,
            r#"{"url":"https://example.com/from-file","render":true}"#,
        )
        .expect("write payload");

        let cli = Cli::parse_from([
            "cf_crawl",
            "start",
            "https://example.com/from-cli",
            "--payload-file",
            path.to_str().expect("path"),
            "--no-render",
        ]);

        let crate::cli::Command::Start(args) = cli.command else {
            panic!("expected start");
        };

        let request = build_request(&args, &CommandDefaults::default()).expect("request");
        assert_eq!(request.url.as_str(), "https://example.com/from-cli");
        assert_eq!(request.render, Some(false));
    }

    #[test]
    fn config_defaults_apply_when_cli_and_payload_omit_values() {
        let cli = Cli::parse_from(["cf_crawl", "start", "https://example.com"]);
        let crate::cli::Command::Start(args) = cli.command else {
            panic!("expected start");
        };

        let request = build_request(
            &args,
            &CommandDefaults {
                preferred_format: Some(OutputFormat::Markdown),
                default_limit: Some(25),
            },
        )
        .expect("request");

        assert_eq!(request.limit, Some(25));
        assert!(matches!(
            request.formats.as_deref(),
            Some([OutputFormat::Markdown])
        ));
    }

    #[test]
    fn explicit_values_override_config_defaults() {
        let cli = Cli::parse_from([
            "cf_crawl",
            "start",
            "https://example.com",
            "--limit",
            "10",
            "--formats",
            "json",
        ]);
        let crate::cli::Command::Start(args) = cli.command else {
            panic!("expected start");
        };

        let request = build_request(
            &args,
            &CommandDefaults {
                preferred_format: Some(OutputFormat::Markdown),
                default_limit: Some(25),
            },
        )
        .expect("request");

        assert_eq!(request.limit, Some(10));
        assert!(matches!(
            request.formats.as_deref(),
            Some([OutputFormat::Json])
        ));
    }
}

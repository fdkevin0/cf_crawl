use std::{env, path::PathBuf, time::Duration};

use miette::{Context, IntoDiagnostic};
use secrecy::SecretString;

use crate::{cli::Cli, error::AppError};
use cf_crawl::{ClientConfig, CloudflareClient, OutputFormat};

const DEFAULT_POLL_INTERVAL: &str = "5s";

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub account_id: Option<String>,
    pub api_token: Option<SecretString>,
    pub poll_interval: Duration,
    pub output_json: bool,
    pub defaults: CommandDefaults,
}

#[derive(Debug, Clone, Default)]
pub struct CommandDefaults {
    pub preferred_format: Option<OutputFormat>,
    pub default_limit: Option<u32>,
}

#[derive(Debug, Clone, serde::Deserialize, Default)]
struct FileConfig {
    account_id: Option<String>,
    api_token: Option<String>,
    poll_interval: Option<String>,
    preferred_format: Option<OutputFormat>,
    default_limit: Option<u32>,
}

impl AppConfig {
    pub fn load(cli: &Cli) -> miette::Result<Self> {
        let config_path = cli.global.config.clone().or_else(default_config_path);
        let file_cfg = load_file_config(config_path.as_ref())?;

        let account_id = cli
            .global
            .account_id
            .clone()
            .or_else(|| env::var("CF_ACCOUNT_ID").ok())
            .or(file_cfg.account_id);

        let api_token = cli
            .global
            .api_token
            .clone()
            .or_else(|| env::var("CF_API_TOKEN").ok())
            .or(file_cfg.api_token);

        let poll_interval_value = env::var("CF_CRAWL_POLL_INTERVAL")
            .ok()
            .or(file_cfg.poll_interval)
            .unwrap_or_else(|| DEFAULT_POLL_INTERVAL.to_string());
        let poll_interval = parse_duration(&poll_interval_value)?;
        let preferred_format = env::var("CF_CRAWL_PREFERRED_FORMAT")
            .ok()
            .map(|value| parse_output_format(&value))
            .transpose()?
            .or(file_cfg.preferred_format);
        let default_limit = env::var("CF_CRAWL_DEFAULT_LIMIT")
            .ok()
            .map(|value| parse_default_limit(&value))
            .transpose()?
            .or(file_cfg.default_limit);
        validate_default_limit(default_limit)?;

        if let Some(path) = config_path.filter(|path| !path.exists()) {
            tracing::debug!(path = %path.display(), "config file not found, using defaults");
        }

        Ok(Self {
            account_id,
            api_token: api_token.map(SecretString::from),
            poll_interval,
            output_json: cli.global.json,
            defaults: CommandDefaults {
                preferred_format,
                default_limit,
            },
        })
    }

    pub fn client(&self) -> miette::Result<CloudflareClient> {
        let account_id = self
            .account_id
            .clone()
            .ok_or(AppError::MissingAccountId)
            .into_diagnostic()?;
        let api_token = self
            .api_token
            .clone()
            .ok_or(AppError::MissingApiToken)
            .into_diagnostic()?;

        CloudflareClient::new(ClientConfig::new(account_id, api_token))
            .map_err(crate::cmd::map_api_error)
    }
}

pub fn parse_duration(value: &str) -> miette::Result<Duration> {
    humantime::parse_duration(value)
        .into_diagnostic()
        .wrap_err_with(|| format!("invalid duration `{value}`"))
}

fn parse_output_format(value: &str) -> miette::Result<OutputFormat> {
    let quoted = serde_json::to_string(value).into_diagnostic()?;
    serde_json::from_str(&quoted)
        .into_diagnostic()
        .wrap_err_with(|| {
            format!("invalid preferred format `{value}`; expected one of: html, markdown, json")
        })
}

fn parse_default_limit(value: &str) -> miette::Result<u32> {
    value
        .parse::<u32>()
        .into_diagnostic()
        .wrap_err_with(|| format!("invalid default limit `{value}`"))
}

fn validate_default_limit(value: Option<u32>) -> miette::Result<()> {
    if matches!(value, Some(0)) {
        return Err(miette::miette!("default limit must be greater than 0"));
    }
    Ok(())
}

fn default_config_path() -> Option<PathBuf> {
    env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(dirs::config_dir)
        .map(|path| path.join("cf_crawl").join("config.toml"))
}

fn load_file_config(path: Option<&PathBuf>) -> miette::Result<FileConfig> {
    let Some(path) = path else {
        return Ok(FileConfig::default());
    };

    if !path.exists() {
        return Ok(FileConfig::default());
    }

    let contents = std::fs::read_to_string(path)
        .into_diagnostic()
        .wrap_err_with(|| format!("failed to read {}", path.display()))?;
    toml::from_str(&contents)
        .into_diagnostic()
        .wrap_err_with(|| format!("failed to parse {}", path.display()))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use clap::Parser;
    use secrecy::ExposeSecret;
    use tempfile::tempdir;

    use super::AppConfig;
    use crate::cli::Cli;

    #[test]
    fn cli_overrides_env_and_file() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "account_id = 'file-account'\napi_token = 'file-token'\npoll_interval = '7s'\n",
        )
        .expect("write config");

        temp_env::with_vars(
            [
                ("CF_ACCOUNT_ID", Some("env-account")),
                ("CF_API_TOKEN", Some("env-token")),
                ("CF_CRAWL_POLL_INTERVAL", Some("9s")),
            ],
            || {
                let cli = Cli::parse_from([
                    "cf_crawl",
                    "--config",
                    path.to_str().expect("config path"),
                    "--account-id",
                    "cli-account",
                    "--api-token",
                    "cli-token",
                    "cancel",
                    "job_1",
                ]);

                let cfg = AppConfig::load(&cli).expect("config");
                assert_eq!(cfg.account_id.as_deref(), Some("cli-account"));
                assert_eq!(
                    cfg.api_token.as_ref().expect("api token").expose_secret(),
                    "cli-token"
                );
                assert_eq!(cfg.poll_interval.as_secs(), 9);
            },
        );
    }

    #[test]
    fn env_overrides_file() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "account_id = 'file-account'\napi_token = 'file-token'\npoll_interval = '7s'\n",
        )
        .expect("write config");

        temp_env::with_vars(
            [
                ("CF_ACCOUNT_ID", Some("env-account")),
                ("CF_API_TOKEN", Some("env-token")),
            ],
            || {
                let cli = Cli::parse_from([
                    "cf_crawl",
                    "--config",
                    path.to_str().expect("config path"),
                    "cancel",
                    "job_1",
                ]);

                let cfg = AppConfig::load(&cli).expect("config");
                assert_eq!(cfg.account_id.as_deref(), Some("env-account"));
                assert_eq!(
                    cfg.api_token.as_ref().expect("api token").expose_secret(),
                    "env-token"
                );
                assert_eq!(cfg.poll_interval.as_secs(), 7);
            },
        );
    }

    #[test]
    fn file_is_used_when_env_and_cli_are_missing() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "account_id = 'file-account'\napi_token = 'file-token'\npoll_interval = '7s'\n",
        )
        .expect("write config");

        temp_env::with_vars(
            [
                ("CF_ACCOUNT_ID", None::<&str>),
                ("CF_API_TOKEN", None::<&str>),
                ("CF_CRAWL_POLL_INTERVAL", None::<&str>),
            ],
            || {
                let cli = Cli::parse_from([
                    "cf_crawl",
                    "--config",
                    path.to_str().expect("config path"),
                    "cancel",
                    "job_1",
                ]);

                let cfg = AppConfig::load(&cli).expect("config");
                assert_eq!(cfg.account_id.as_deref(), Some("file-account"));
                assert_eq!(
                    cfg.api_token.as_ref().expect("api token").expose_secret(),
                    "file-token"
                );
                assert_eq!(cfg.poll_interval.as_secs(), 7);
            },
        );
    }

    #[test]
    fn file_defaults_are_loaded_for_format_and_limit() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("config.toml");
        fs::write(&path, "preferred_format = 'markdown'\ndefault_limit = 42\n")
            .expect("write config");

        temp_env::with_vars(
            [
                ("CF_CRAWL_PREFERRED_FORMAT", None::<&str>),
                ("CF_CRAWL_DEFAULT_LIMIT", None::<&str>),
            ],
            || {
                let cli = Cli::parse_from([
                    "cf_crawl",
                    "--config",
                    path.to_str().expect("config path"),
                    "results",
                    "job_1",
                ]);

                let cfg = AppConfig::load(&cli).expect("config");
                assert!(matches!(
                    cfg.defaults.preferred_format,
                    Some(cf_crawl::OutputFormat::Markdown)
                ));
                assert_eq!(cfg.defaults.default_limit, Some(42));
            },
        );
    }

    #[test]
    fn env_defaults_override_file_defaults() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("config.toml");
        fs::write(&path, "preferred_format = 'markdown'\ndefault_limit = 42\n")
            .expect("write config");

        temp_env::with_vars(
            [
                ("CF_CRAWL_PREFERRED_FORMAT", Some("json")),
                ("CF_CRAWL_DEFAULT_LIMIT", Some("5")),
            ],
            || {
                let cli = Cli::parse_from([
                    "cf_crawl",
                    "--config",
                    path.to_str().expect("config path"),
                    "results",
                    "job_1",
                ]);

                let cfg = AppConfig::load(&cli).expect("config");
                assert!(matches!(
                    cfg.defaults.preferred_format,
                    Some(cf_crawl::OutputFormat::Json)
                ));
                assert_eq!(cfg.defaults.default_limit, Some(5));
            },
        );
    }

    #[test]
    fn rejects_zero_default_limit() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("config.toml");
        fs::write(&path, "default_limit = 0\n").expect("write config");

        temp_env::with_vars(
            [
                ("CF_ACCOUNT_ID", None::<&str>),
                ("CF_API_TOKEN", None::<&str>),
                ("CF_CRAWL_POLL_INTERVAL", None::<&str>),
                ("CF_CRAWL_PREFERRED_FORMAT", None::<&str>),
                ("CF_CRAWL_DEFAULT_LIMIT", None::<&str>),
            ],
            || {
                let cli = Cli::parse_from([
                    "cf_crawl",
                    "--config",
                    path.to_str().expect("config path"),
                    "results",
                    "job_1",
                ]);

                let error = AppConfig::load(&cli).expect_err("expected invalid config");
                assert!(
                    error
                        .to_string()
                        .contains("default limit must be greater than 0")
                );
            },
        );
    }

    #[test]
    fn local_commands_can_load_without_credentials() {
        let dir = tempdir().expect("tempdir");
        let missing = dir.path().join("missing.toml");
        temp_env::with_vars(
            [
                ("CF_ACCOUNT_ID", None::<&str>),
                ("CF_API_TOKEN", None::<&str>),
                ("CF_CRAWL_CONFIG", None::<&str>),
                ("CF_CRAWL_POLL_INTERVAL", None::<&str>),
            ],
            || {
                let cli = Cli::parse_from([
                    "cf_crawl",
                    "--config",
                    missing.to_str().expect("config path"),
                    "completions",
                    "zsh",
                ]);

                let cfg = AppConfig::load(&cli).expect("config");
                assert_eq!(cfg.account_id, None);
                assert!(cfg.api_token.is_none());
                assert_eq!(cfg.poll_interval.as_secs(), 5);
            },
        );
    }
}

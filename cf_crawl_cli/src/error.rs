use miette::Diagnostic;
use thiserror::Error;

#[derive(Debug, Error, Diagnostic)]
pub enum AppError {
    #[error("missing Cloudflare account ID")]
    MissingAccountId,
    #[error("missing Cloudflare API token")]
    MissingApiToken,
}

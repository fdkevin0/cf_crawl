use tracing_subscriber::EnvFilter;

pub fn init(verbose: bool) -> miette::Result<()> {
    let default_filter = if verbose {
        "info,cf_crawl_cli=debug,cf_crawl=debug"
    } else {
        "warn,cf_crawl_cli=info,cf_crawl=info"
    };

    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default_filter));

    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init()
        .map_err(|e| miette::miette!("failed to initialize tracing subscriber: {e}"))?;

    Ok(())
}

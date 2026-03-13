use cf_crawl_cli::{cli::Cli, cmd, config::AppConfig, tracing_init};
use clap::Parser;

#[tokio::main]
async fn main() -> miette::Result<()> {
    let cli = Cli::parse();
    tracing_init::init(cli.global.verbose)?;
    let config = AppConfig::load(&cli)?;
    let exit = cmd::run(cli, config).await?;
    std::process::exit(exit.code());
}

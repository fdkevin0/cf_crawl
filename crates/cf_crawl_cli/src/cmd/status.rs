use crate::{
    cli::StatusArgs,
    config::CommandDefaults,
    history,
    output::{self, Exit, OutputMode},
};
use cf_crawl::{CloudflareClient, GetCrawlParams};

pub async fn run(
    client: &CloudflareClient,
    args: StatusArgs,
    mode: OutputMode,
    defaults: &CommandDefaults,
) -> miette::Result<Exit> {
    let resolved = history::resolve_job(args.job_id)?;
    if resolved.source == history::JobIdSource::Saved {
        output::print_note(
            &format!("using saved last job_id: {}", resolved.job_id),
            mode,
        )?;
    }
    let job = client
        .get_crawl_with(
            &resolved.job_id,
            &GetCrawlParams {
                limit: args.limit.or(defaults.default_limit),
                status: args.record_status.map(Into::into),
                cursor: None,
            },
        )
        .await
        .map_err(crate::cmd::map_api_error)?;
    output::print_job(&job, mode)?;
    Ok(Exit::Success)
}

use crate::{
    cli::CancelArgs,
    history,
    output::{self, Exit, OutputMode},
};
use cf_crawl::CloudflareClient;

pub async fn run(
    client: &CloudflareClient,
    args: CancelArgs,
    mode: OutputMode,
) -> miette::Result<Exit> {
    let resolved = history::resolve_job(Some(args.job_id))?;
    if resolved.source == history::JobIdSource::Saved {
        output::print_note(
            &format!("using saved last job_id: {}", resolved.job_id),
            mode,
        )?;
    }
    let response = client
        .cancel_crawl(&resolved.job_id)
        .await
        .map_err(crate::cmd::map_api_error)?;
    output::print_cancel(&response, mode)?;
    Ok(Exit::Success)
}

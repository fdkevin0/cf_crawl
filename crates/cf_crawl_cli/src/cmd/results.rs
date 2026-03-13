use crate::{
    cli::ResultsArgs,
    config::CommandDefaults,
    history,
    output::{self, Exit, OutputMode},
};
use cf_crawl::{CloudflareClient, GetCrawlParams};

pub async fn run(
    client: &CloudflareClient,
    args: ResultsArgs,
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
    let params = GetCrawlParams {
        limit: args.limit.or(defaults.default_limit),
        status: args.status.map(Into::into),
        cursor: args.cursor,
    };
    if args.all && matches!(mode, OutputMode::Text) {
        return run_all_text(client, &resolved.job_id, &params, args.out.as_deref()).await;
    }

    let job = if args.all {
        client.collect_records(&resolved.job_id, &params).await
    } else {
        client.get_crawl_with(&resolved.job_id, &params).await
    }
    .map_err(crate::cmd::map_api_error)?;
    let records = &job.records;

    if let Some(path) = &args.out {
        let target = output::write_records(records, path)?;
        if matches!(mode, OutputMode::Text) {
            output::print_job(&job, mode)?;
            output::print_write_summary(path, records, target)?;
        } else {
            output::print_job_records(&job, records, mode)?;
        }
    } else {
        output::print_job_records(&job, records, mode)?;
    }

    Ok(Exit::Success)
}

async fn run_all_text(
    client: &CloudflareClient,
    job_id: &str,
    params: &GetCrawlParams,
    out: Option<&std::path::Path>,
) -> miette::Result<Exit> {
    crate::cmd::print_results_text(client, job_id, params, out, Exit::Success).await
}

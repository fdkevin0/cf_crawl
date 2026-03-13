use std::io::IsTerminal;
use std::time::Duration;

use indicatif::{ProgressBar, ProgressStyle};

use crate::{
    cli::WaitArgs,
    cmd,
    config::CommandDefaults,
    config::parse_duration,
    history,
    output::{self, Exit, OutputMode},
};
use cf_crawl::{CloudflareClient, GetCrawlParams, JobStatus};

pub async fn run(
    client: &CloudflareClient,
    args: WaitArgs,
    mode: OutputMode,
    default_interval: Duration,
    defaults: &CommandDefaults,
) -> miette::Result<Exit> {
    let resolved = history::resolve_job(args.job_id)?;
    if resolved.source == history::JobIdSource::Saved {
        output::print_note(
            &format!("using saved last job_id: {}", resolved.job_id),
            mode,
        )?;
    }
    let interval = args
        .interval
        .as_deref()
        .map(parse_duration)
        .transpose()?
        .unwrap_or(default_interval);

    let spinner: Option<ProgressBar> = if std::io::stdout().is_terminal() {
        let spinner = ProgressBar::new_spinner();
        spinner
            .set_style(ProgressStyle::with_template("{spinner} {msg}").expect("spinner template"));
        spinner.enable_steady_tick(Duration::from_millis(100));
        spinner.set_message(format!("waiting for {}", resolved.job_id));
        Some(spinner)
    } else {
        None
    };

    let result_params = GetCrawlParams {
        limit: args.limit.or(defaults.default_limit),
        status: args.status.map(Into::into),
        cursor: None,
    };

    // Use a minimal page size for polling to reduce bandwidth
    let poll_params = GetCrawlParams {
        limit: Some(1),
        status: result_params.status,
        cursor: None,
    };

    loop {
        let job = client
            .get_crawl_with(&resolved.job_id, &poll_params)
            .await
            .map_err(crate::cmd::map_api_error)?;

        if let Some(pb) = &spinner {
            pb.set_message(format!(
                "status={} total={:?}",
                job.status.as_str(),
                job.total
            ));
        }

        if job.status.is_terminal() {
            if let Some(pb) = spinner {
                pb.finish_and_clear();
            }

            let exit = match job.status {
                JobStatus::Completed => Exit::Success,
                JobStatus::Errored
                | JobStatus::CancelledDueToLimits
                | JobStatus::CancelledDueToTimeout => Exit::RemoteError,
                JobStatus::CancelledByUser => Exit::Interrupted,
                JobStatus::Running | JobStatus::Unknown => Exit::Failure,
            };

            if args.print_results {
                if matches!(mode, OutputMode::Text) {
                    return cmd::print_results_text(
                        client,
                        &resolved.job_id,
                        &result_params,
                        args.out.as_deref(),
                        exit,
                    )
                    .await;
                }

                let records_job = client
                    .collect_records(&resolved.job_id, &result_params)
                    .await
                    .map_err(crate::cmd::map_api_error)?;

                if let Some(path) = &args.out {
                    let target = output::write_records(&records_job.records, path)?;
                    output::print_job_records(&records_job, &records_job.records, mode)?;
                    if matches!(mode, OutputMode::Text) {
                        output::print_write_summary(path, &records_job.records, target)?;
                    }
                } else {
                    output::print_job_records(&records_job, &records_job.records, mode)?;
                }
            } else {
                output::print_job(&job, mode)?;
            }

            return Ok(exit);
        }

        tokio::select! {
            _ = tokio::time::sleep(interval) => {}
            _ = tokio::signal::ctrl_c() => {
                if let Some(pb) = spinner {
                    pb.finish_and_clear();
                }
                return Ok(Exit::Interrupted);
            }
        }
    }
}

pub mod cancel;
pub mod results;
pub mod start;
pub mod status;
pub mod wait;

use clap::CommandFactory;
use clap_complete::{Generator, generate};
use miette::{Context, IntoDiagnostic};

use crate::{
    cli::{Cli, Command, CompletionsArgs},
    config::AppConfig,
    output::{self, Exit},
};
use cf_crawl::{ApiError, CloudflareClient, CrawlJob, GetCrawlParams};

pub async fn run(cli: Cli, config: AppConfig) -> miette::Result<Exit> {
    let output_mode = if config.output_json {
        crate::output::OutputMode::Json
    } else {
        crate::output::OutputMode::Text
    };
    let defaults = config.defaults.clone();

    match cli.command {
        Command::Completions(args) => run_completions(*args),
        Command::Start(args) if args.dry_run => start::run_dry(&args, &defaults),
        command => {
            let client = config.client()?;

            match command {
                Command::Start(args) => start::run(&client, *args, output_mode, &defaults).await,
                Command::Status(args) => status::run(&client, *args, output_mode, &defaults).await,
                Command::Results(args) => {
                    results::run(&client, *args, output_mode, &defaults).await
                }
                Command::Wait(args) => {
                    wait::run(&client, *args, output_mode, config.poll_interval, &defaults).await
                }
                Command::Cancel(args) => cancel::run(&client, *args, output_mode).await,
                Command::Completions(_) => unreachable!(),
            }
        }
    }
}

fn run_completions(args: CompletionsArgs) -> miette::Result<Exit> {
    let mut command = Cli::command();
    generate_to_stdout(clap_complete::Shell::from(args.shell), &mut command)?;
    Ok(Exit::Success)
}

fn generate_to_stdout(
    generator: impl Generator,
    command: &mut clap::Command,
) -> miette::Result<()> {
    let mut stdout = std::io::stdout();
    generate(
        generator,
        command,
        command.get_name().to_string(),
        &mut stdout,
    );
    std::io::Write::flush(&mut stdout)
        .into_diagnostic()
        .wrap_err("failed to flush completion script")?;
    Ok(())
}

pub fn map_api_error(error: ApiError) -> miette::Report {
    match error {
        ApiError::PaginationStalled { page } => {
            miette::miette!("pagination cursor did not advance after page {page}")
        }
        ApiError::Http { status, body } => {
            miette::miette!("HTTP error: status={status}, body={body}")
        }
        ApiError::Envelope(errors) => {
            miette::miette!("API error: {errors}")
        }
        ApiError::Transport(source) => {
            miette::miette!("transport error: {source}")
        }
        ApiError::Serialization(source) => {
            miette::miette!("serialization error: {source}")
        }
    }
}

pub(crate) async fn walk_result_pages<F>(
    client: &CloudflareClient,
    job_id: &str,
    params: &GetCrawlParams,
    mut on_page: F,
) -> miette::Result<CrawlJob>
where
    F: FnMut(&CrawlJob) -> miette::Result<()>,
{
    let mut snapshot: Option<CrawlJob> = None;
    let mut cursor = params.cursor;
    let mut page = 0_usize;

    loop {
        page += 1;
        let response = client
            .get_crawl_with(
                job_id,
                &GetCrawlParams {
                    limit: params.limit,
                    status: params.status,
                    cursor,
                },
            )
            .await
            .map_err(map_api_error)?;

        on_page(&response)?;

        // Update snapshot metadata (clear records to avoid double-counting)
        let mut metadata = response;
        metadata.records.clear();

        if let Some(job) = &mut snapshot {
            job.id = metadata.id;
            job.status = metadata.status;
            job.browser_seconds_used = metadata.browser_seconds_used;
            job.total = metadata.total;
            job.finished = metadata.finished;
            job.skipped = metadata.skipped;
            job.cursor = metadata.cursor;
        } else {
            snapshot = Some(metadata);
        }

        let next_cursor = snapshot.as_ref().and_then(|job| job.cursor);
        match next_cursor {
            Some(next) if Some(next) == cursor => {
                return Err(map_api_error(ApiError::PaginationStalled { page }));
            }
            Some(next) => cursor = Some(next),
            None => break,
        }
    }

    snapshot.ok_or_else(|| miette::miette!("Cloudflare returned no crawl pages"))
}

pub(crate) async fn print_results_text(
    client: &CloudflareClient,
    job_id: &str,
    params: &GetCrawlParams,
    out: Option<&std::path::Path>,
    exit: Exit,
) -> miette::Result<Exit> {
    let mut counts = output::RecordStats::default();

    if let Some(path) = out {
        let (mut writer, target) = output::create_record_writer(path)?;
        let job = walk_result_pages(client, job_id, params, |page| {
            counts.observe(&page.records);
            writer.write_page(&page.records)
        })
        .await?;
        writer.finish()?;
        output::print_job_summary(&job, Some(&counts))?;
        output::print_write_summary_count(path, counts.total(), target)?;
        return Ok(exit);
    }

    let mut lines = Vec::new();
    let job = walk_result_pages(client, job_id, params, |page| {
        counts.observe(&page.records);
        lines.extend(output::project_text_record_lines(&page.records));
        Ok(())
    })
    .await?;
    output::print_job_summary(&job, Some(&counts))?;
    output::print_text_record_lines(&lines)?;
    Ok(exit)
}

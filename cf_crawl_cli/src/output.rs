use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::Path,
};

use miette::{Context, IntoDiagnostic};
use serde::Serialize;

use cf_crawl::{CancelResponse, CrawlJob, CrawlRecord, StartResponse};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputMode {
    Text,
    Json,
}

/// Exit codes for the CLI.
///
/// Note: Exit code 2 is reserved by clap for invalid arguments/usage errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Success,
    RemoteError,
    Interrupted,
    Failure,
}

impl Exit {
    pub fn code(self) -> i32 {
        match self {
            Self::Success => 0,
            Self::RemoteError => 3,
            Self::Interrupted => 4,
            Self::Failure => 5,
        }
    }
}

pub fn print_job(job: &CrawlJob, mode: OutputMode) -> miette::Result<()> {
    match mode {
        OutputMode::Text => print_job_summary(job, Some(&RecordStats::from_records(&job.records))),
        OutputMode::Json => print_json(job),
    }
}

pub fn print_start(response: &StartResponse, mode: OutputMode) -> miette::Result<()> {
    match mode {
        OutputMode::Text => {
            let mut stdout = io::stdout().lock();
            writeln!(stdout, "job_id: {}", response.id).into_diagnostic()?;
            Ok(())
        }
        OutputMode::Json => print_json(response),
    }
}

pub fn print_cancel(response: &CancelResponse, mode: OutputMode) -> miette::Result<()> {
    match mode {
        OutputMode::Text => {
            let mut stdout = io::stdout().lock();
            writeln!(stdout, "job_id: {}", response.job_id).into_diagnostic()?;
            writeln!(stdout, "message: {}", response.message).into_diagnostic()?;
            Ok(())
        }
        OutputMode::Json => print_json(response),
    }
}

pub fn print_records(records: &[CrawlRecord], mode: OutputMode) -> miette::Result<()> {
    match mode {
        OutputMode::Text => {
            let mut stdout = io::stdout().lock();
            for record in records {
                writeln!(stdout, "{} {}", record.status.as_str(), record.url).into_diagnostic()?;
            }
            Ok(())
        }
        OutputMode::Json => print_json(records),
    }
}

pub fn write_records_ndjson(records: &[CrawlRecord], path: &Path) -> miette::Result<()> {
    let file = File::create(path)
        .into_diagnostic()
        .wrap_err_with(|| format!("failed to create {}", path.display()))?;
    let mut writer = BufWriter::new(file);
    for record in records {
        serde_json::to_writer(&mut writer, record).into_diagnostic()?;
        writer.write_all(b"\n").into_diagnostic()?;
    }
    writer.flush().into_diagnostic()?;
    Ok(())
}

pub fn write_json<T: serde::Serialize + ?Sized>(value: &T, path: &Path) -> miette::Result<()> {
    let file = File::create(path)
        .into_diagnostic()
        .wrap_err_with(|| format!("failed to create {}", path.display()))?;
    let mut writer = BufWriter::new(file);
    serde_json::to_writer_pretty(&mut writer, value).into_diagnostic()?;
    writer.write_all(b"\n").into_diagnostic()?;
    writer.flush().into_diagnostic()?;
    Ok(())
}

pub fn write_records(records: &[CrawlRecord], path: &Path) -> miette::Result<OutputTarget> {
    match inferred_output_target(path) {
        OutputTarget::JsonFile => {
            write_json(records, path)?;
            Ok(OutputTarget::JsonFile)
        }
        OutputTarget::NdjsonFile => {
            write_records_ndjson(records, path)?;
            Ok(OutputTarget::NdjsonFile)
        }
        OutputTarget::BundleDir => {
            write_record_bundle(records, path)?;
            Ok(OutputTarget::BundleDir)
        }
    }
}

pub fn print_json<T: serde::Serialize + ?Sized>(value: &T) -> miette::Result<()> {
    let mut stdout = io::stdout().lock();
    serde_json::to_writer_pretty(&mut stdout, value).into_diagnostic()?;
    stdout.write_all(b"\n").into_diagnostic()?;
    Ok(())
}

pub fn print_note(message: &str, mode: OutputMode) -> miette::Result<()> {
    if matches!(mode, OutputMode::Json) {
        return Ok(());
    }

    let mut stderr = io::stderr().lock();
    writeln!(stderr, "note: {message}").into_diagnostic()?;
    Ok(())
}

pub fn print_job_records(
    job: &CrawlJob,
    records: &[CrawlRecord],
    mode: OutputMode,
) -> miette::Result<()> {
    match mode {
        OutputMode::Text => {
            print_job(job, mode)?;
            print_records(records, mode)
        }
        OutputMode::Json => {
            let envelope = JobRecordsOutput { job, records };
            print_json(&envelope)
        }
    }
}

pub fn print_job_summary(job: &CrawlJob, counts: Option<&RecordStats>) -> miette::Result<()> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "job_id: {}", job.id).into_diagnostic()?;
    writeln!(stdout, "status: {}", job.status.as_str()).into_diagnostic()?;
    if let Some(total) = job.total {
        writeln!(stdout, "total: {total}").into_diagnostic()?;
    }
    if let Some(seconds) = job.browser_seconds_used {
        writeln!(stdout, "browser_seconds_used: {seconds:.3}").into_diagnostic()?;
    }
    if let Some(finished) = &job.finished {
        writeln!(stdout, "finished: {finished}").into_diagnostic()?;
    }
    if let Some(counts) = counts.filter(|counts| !counts.is_empty()) {
        writeln!(stdout, "record_counts:").into_diagnostic()?;
        for (status, count) in counts.iter() {
            writeln!(stdout, "  {status}: {count}").into_diagnostic()?;
        }
    }
    Ok(())
}

pub fn print_text_record_lines(lines: &[TextRecordLine]) -> miette::Result<()> {
    let mut stdout = io::stdout().lock();
    for line in lines {
        writeln!(stdout, "{} {}", line.status, line.url).into_diagnostic()?;
    }
    Ok(())
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecordStats {
    counts: BTreeMap<&'static str, usize>,
}

impl RecordStats {
    pub fn from_records(records: &[CrawlRecord]) -> Self {
        let mut stats = Self::default();
        stats.observe(records);
        stats
    }

    pub fn observe(&mut self, records: &[CrawlRecord]) {
        for record in records {
            *self.counts.entry(record.status.as_str()).or_insert(0) += 1;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.counts.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&'static str, usize)> + '_ {
        self.counts.iter().map(|(status, count)| (*status, *count))
    }

    pub fn total(&self) -> usize {
        self.counts.values().sum()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextRecordLine {
    pub status: &'static str,
    pub url: String,
}

pub fn project_text_record_lines(records: &[CrawlRecord]) -> Vec<TextRecordLine> {
    records
        .iter()
        .map(|record| TextRecordLine {
            status: record.status.as_str(),
            url: record.url.to_string(),
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputTarget {
    JsonFile,
    NdjsonFile,
    BundleDir,
}

fn inferred_output_target(path: &Path) -> OutputTarget {
    if path.exists() && path.is_dir() {
        return OutputTarget::BundleDir;
    }

    let extension = path.extension().and_then(|value| value.to_str());
    match extension {
        Some("json") => OutputTarget::JsonFile,
        Some("ndjson") | Some("jsonl") => OutputTarget::NdjsonFile,
        _ => OutputTarget::BundleDir,
    }
}

pub fn print_write_summary(
    path: &Path,
    records: &[CrawlRecord],
    target: OutputTarget,
) -> miette::Result<()> {
    print_write_summary_count(path, records.len(), target)
}

pub fn print_write_summary_count(
    path: &Path,
    saved_records: usize,
    target: OutputTarget,
) -> miette::Result<()> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "saved_records: {saved_records}").into_diagnostic()?;
    let label = output_target_label(target);
    writeln!(stdout, "{label}: {}", path.display()).into_diagnostic()?;
    Ok(())
}

pub fn create_record_writer(path: &Path) -> miette::Result<(RecordWriter, OutputTarget)> {
    let target = inferred_output_target(path);
    let writer = match target {
        OutputTarget::JsonFile => RecordWriter::Json(JsonRecordWriter::new(path)?),
        OutputTarget::NdjsonFile => RecordWriter::Ndjson(NdjsonRecordWriter::new(path)?),
        OutputTarget::BundleDir => RecordWriter::Bundle(BundleRecordWriter::new(path)?),
    };
    Ok((writer, target))
}

fn write_record_bundle(records: &[CrawlRecord], dir: &Path) -> miette::Result<()> {
    let mut writer = BundleRecordWriter::new(dir)?;
    writer.write_page(records)?;
    writer.finish()
}

fn write_record_files(
    dir: &Path,
    index: usize,
    record: &CrawlRecord,
) -> miette::Result<BundleEntry> {
    let base = format!("{:04}_{}", index + 1, sanitize_url(record.url.as_ref()));
    let metadata_file = format!("{base}.json");
    write_json(record, &dir.join(&metadata_file))?;

    let markdown_file = if let Some(markdown) = &record.markdown {
        let filename = format!("{base}.md");
        write_text_file(&dir.join(&filename), markdown)?;
        Some(filename)
    } else {
        None
    };

    let html_file = if let Some(html) = &record.html {
        let filename = format!("{base}.html");
        write_text_file(&dir.join(&filename), html)?;
        Some(filename)
    } else {
        None
    };

    let json_file = if let Some(json) = &record.json {
        let filename = format!("{base}.extracted.json");
        write_json(json, &dir.join(&filename))?;
        Some(filename)
    } else {
        None
    };

    Ok(BundleEntry {
        url: record.url.to_string(),
        status: record.status.as_str().to_string(),
        metadata_file,
        markdown_file,
        html_file,
        json_file,
    })
}

fn write_text_file(path: &Path, contents: &str) -> miette::Result<()> {
    let file = File::create(path)
        .into_diagnostic()
        .wrap_err_with(|| format!("failed to create {}", path.display()))?;
    let mut writer = BufWriter::new(file);
    writer.write_all(contents.as_bytes()).into_diagnostic()?;
    if !contents.ends_with('\n') {
        writer.write_all(b"\n").into_diagnostic()?;
    }
    writer.flush().into_diagnostic()?;
    Ok(())
}

fn sanitize_url(url: &str) -> String {
    let mut output = String::with_capacity(url.len());
    let mut prev_was_underscore = true; // Start true to trim leading underscores

    for ch in url.chars() {
        if ch.is_ascii_alphanumeric() {
            output.push(ch);
            prev_was_underscore = false;
        } else if !prev_was_underscore {
            output.push('_');
            prev_was_underscore = true;
        }
    }

    // Trim trailing underscores
    if prev_was_underscore && !output.is_empty() {
        output.truncate(output.len() - 1);
    }

    // Edge case: URL with no alphanumeric chars (e.g., "!@#$%") would produce empty string
    if output.is_empty() {
        output.push_str("unnamed");
    }

    output
}

#[derive(Debug, serde::Serialize)]
struct BundleManifest {
    records: Vec<BundleEntry>,
}

#[derive(Debug, serde::Serialize)]
struct BundleEntry {
    url: String,
    status: String,
    metadata_file: String,
    markdown_file: Option<String>,
    html_file: Option<String>,
    json_file: Option<String>,
}

#[derive(Serialize)]
struct JobRecordsOutput<'a> {
    job: &'a CrawlJob,
    records: &'a [CrawlRecord],
}

fn output_target_label(target: OutputTarget) -> &'static str {
    match target {
        OutputTarget::JsonFile | OutputTarget::NdjsonFile => "output_file",
        OutputTarget::BundleDir => "output_dir",
    }
}

pub enum RecordWriter {
    Json(JsonRecordWriter),
    Ndjson(NdjsonRecordWriter),
    Bundle(BundleRecordWriter),
}

impl RecordWriter {
    pub fn write_page(&mut self, records: &[CrawlRecord]) -> miette::Result<()> {
        match self {
            Self::Json(writer) => writer.write_page(records),
            Self::Ndjson(writer) => writer.write_page(records),
            Self::Bundle(writer) => writer.write_page(records),
        }
    }

    pub fn finish(self) -> miette::Result<()> {
        match self {
            Self::Json(writer) => writer.finish(),
            Self::Ndjson(writer) => writer.finish(),
            Self::Bundle(writer) => writer.finish(),
        }
    }
}

pub struct JsonRecordWriter {
    writer: BufWriter<File>,
    wrote_any: bool,
}

impl JsonRecordWriter {
    fn new(path: &Path) -> miette::Result<Self> {
        let file = File::create(path)
            .into_diagnostic()
            .wrap_err_with(|| format!("failed to create {}", path.display()))?;
        let mut writer = BufWriter::new(file);
        writer.write_all(b"[").into_diagnostic()?;
        Ok(Self {
            writer,
            wrote_any: false,
        })
    }

    fn write_page(&mut self, records: &[CrawlRecord]) -> miette::Result<()> {
        for record in records {
            if self.wrote_any {
                self.writer.write_all(b",\n").into_diagnostic()?;
            } else {
                self.writer.write_all(b"\n").into_diagnostic()?;
            }
            serde_json::to_writer_pretty(&mut self.writer, record).into_diagnostic()?;
            self.wrote_any = true;
        }
        Ok(())
    }

    fn finish(mut self) -> miette::Result<()> {
        if self.wrote_any {
            self.writer.write_all(b"\n]\n").into_diagnostic()?;
        } else {
            self.writer.write_all(b"]\n").into_diagnostic()?;
        }
        self.writer.flush().into_diagnostic()?;
        Ok(())
    }
}

pub struct NdjsonRecordWriter {
    writer: BufWriter<File>,
}

impl NdjsonRecordWriter {
    fn new(path: &Path) -> miette::Result<Self> {
        let file = File::create(path)
            .into_diagnostic()
            .wrap_err_with(|| format!("failed to create {}", path.display()))?;
        Ok(Self {
            writer: BufWriter::new(file),
        })
    }

    fn write_page(&mut self, records: &[CrawlRecord]) -> miette::Result<()> {
        for record in records {
            serde_json::to_writer(&mut self.writer, record).into_diagnostic()?;
            self.writer.write_all(b"\n").into_diagnostic()?;
        }
        Ok(())
    }

    fn finish(mut self) -> miette::Result<()> {
        self.writer.flush().into_diagnostic()?;
        Ok(())
    }
}

pub struct BundleRecordWriter {
    dir: Box<Path>,
    manifest_entries: Vec<BundleEntry>,
    next_index: usize,
}

impl BundleRecordWriter {
    fn new(dir: &Path) -> miette::Result<Self> {
        fs::create_dir_all(dir)
            .into_diagnostic()
            .wrap_err_with(|| format!("failed to create {}", dir.display()))?;
        Ok(Self {
            dir: dir.into(),
            manifest_entries: Vec::new(),
            next_index: 0,
        })
    }

    fn write_page(&mut self, records: &[CrawlRecord]) -> miette::Result<()> {
        for record in records {
            let entry = write_record_files(&self.dir, self.next_index, record)?;
            self.manifest_entries.push(entry);
            self.next_index += 1;
        }
        Ok(())
    }

    fn finish(self) -> miette::Result<()> {
        let manifest = BundleManifest {
            records: self.manifest_entries,
        };
        write_json(&manifest, &self.dir.join("index.json"))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{JobRecordsOutput, OutputTarget, output_target_label};
    use cf_crawl::{CrawlJob, CrawlRecord, JobStatus, RecordStatus};

    #[test]
    fn job_records_output_serializes_as_single_envelope() {
        let job = CrawlJob {
            id: "job_123".to_string(),
            status: JobStatus::Completed,
            browser_seconds_used: Some(1.5),
            total: Some(1),
            finished: Some(1),
            skipped: Some(0),
            records: Vec::new(),
            cursor: None,
        };
        let records = vec![CrawlRecord {
            url: "https://example.com".parse().expect("url"),
            status: RecordStatus::Completed,
            html: None,
            markdown: None,
            json: None,
            metadata: None,
        }];

        let value = serde_json::to_value(JobRecordsOutput {
            job: &job,
            records: &records,
        })
        .expect("serialize");

        assert_eq!(value["job"]["id"], json!("job_123"));
        assert_eq!(value["records"][0]["url"], json!("https://example.com/"));
    }

    #[test]
    fn write_summary_label_matches_target_kind() {
        assert_eq!(output_target_label(OutputTarget::JsonFile), "output_file");
        assert_eq!(output_target_label(OutputTarget::NdjsonFile), "output_file");
        assert_eq!(output_target_label(OutputTarget::BundleDir), "output_dir");
    }
}

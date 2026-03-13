use std::{env, fs, path::PathBuf};

use miette::{Context, IntoDiagnostic};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobIdSource {
    Explicit,
    Saved,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedJobId {
    pub job_id: String,
    pub source: JobIdSource,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JobState {
    last_job_id: String,
}

pub fn save_last_job_id(job_id: &str) -> miette::Result<()> {
    let path = state_file_path()?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .into_diagnostic()
            .wrap_err_with(|| format!("failed to create {}", parent.display()))?;
    }

    let state = JobState {
        last_job_id: job_id.to_string(),
    };
    let contents = toml::to_string(&state).into_diagnostic()?;
    fs::write(&path, contents)
        .into_diagnostic()
        .wrap_err_with(|| format!("failed to write {}", path.display()))?;
    Ok(())
}

pub fn load_last_job_id() -> miette::Result<String> {
    match load_last_job_id_state()? {
        Some(job_id) => Ok(job_id),
        None => Err(miette::miette!(
            "no last job recorded yet; pass <job_id> explicitly or run `cf_crawl start ...` first"
        )),
    }
}

fn load_last_job_id_state() -> miette::Result<Option<String>> {
    let path = state_file_path()?;
    if !path.exists() {
        return Ok(None);
    }
    let contents = fs::read_to_string(&path)
        .into_diagnostic()
        .wrap_err_with(|| format!("failed to read {}", path.display()))?;
    let state: JobState = toml::from_str(&contents)
        .into_diagnostic()
        .wrap_err_with(|| format!("failed to parse {}", path.display()))?;
    Ok(Some(state.last_job_id))
}

pub fn resolve_job_id(job_id: Option<String>) -> miette::Result<String> {
    Ok(resolve_job(job_id)?.job_id)
}

pub fn resolve_job(job_id: Option<String>) -> miette::Result<ResolvedJobId> {
    match job_id.as_deref() {
        Some("last") | None => match load_last_job_id_state()? {
            Some(job_id) => Ok(ResolvedJobId {
                job_id,
                source: JobIdSource::Saved,
            }),
            None => Err(miette::miette!(
                "no job ID provided; pass <job_id> explicitly or run `cf_crawl start ...` first"
            )),
        },
        Some(job_id) => Ok(ResolvedJobId {
            job_id: job_id.to_string(),
            source: JobIdSource::Explicit,
        }),
    }
}

fn state_file_path() -> miette::Result<PathBuf> {
    env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(dirs::data_dir)
        .map(|path| path.join("cf_crawl").join("state.toml"))
        .ok_or_else(|| miette::miette!("failed to resolve XDG data home"))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::{JobIdSource, load_last_job_id, resolve_job, resolve_job_id, save_last_job_id};

    #[test]
    fn saves_and_loads_last_job_id() {
        let dir = tempdir().expect("tempdir");
        temp_env::with_var("XDG_DATA_HOME", Some(dir.path()), || {
            save_last_job_id("job_123").expect("save");
            let loaded = load_last_job_id().expect("load");
            assert_eq!(loaded, "job_123");
        });
    }

    #[test]
    fn resolve_prefers_explicit_job_id() {
        let dir = tempdir().expect("tempdir");
        temp_env::with_var("XDG_DATA_HOME", Some(dir.path()), || {
            let resolved = resolve_job(Some("job_explicit".to_string())).expect("resolve");
            assert_eq!(resolved.job_id, "job_explicit");
            assert_eq!(resolved.source, JobIdSource::Explicit);
            let state_path = dir.path().join("cf_crawl").join("state.toml");
            assert!(!state_path.exists());
        });
    }

    #[test]
    fn resolve_uses_last_job_id_when_missing() {
        let dir = tempdir().expect("tempdir");
        temp_env::with_var("XDG_DATA_HOME", Some(dir.path()), || {
            fs::create_dir_all(dir.path().join("cf_crawl")).expect("mkdir");
            fs::write(
                dir.path().join("cf_crawl").join("state.toml"),
                "last_job_id = 'job_saved'\n",
            )
            .expect("write");
            let resolved = resolve_job(None).expect("resolve");
            assert_eq!(resolved.job_id, "job_saved");
            assert_eq!(resolved.source, JobIdSource::Saved);
        });
    }

    #[test]
    fn resolve_uses_last_keyword() {
        let dir = tempdir().expect("tempdir");
        temp_env::with_var("XDG_DATA_HOME", Some(dir.path()), || {
            save_last_job_id("job_saved").expect("save");
            let resolved = resolve_job(Some("last".to_string())).expect("resolve");
            assert_eq!(resolved.job_id, "job_saved");
            assert_eq!(resolved.source, JobIdSource::Saved);
        });
    }

    #[test]
    fn resolve_reports_actionable_message_when_no_state_exists() {
        let dir = tempdir().expect("tempdir");
        temp_env::with_var("XDG_DATA_HOME", Some(dir.path()), || {
            let error = resolve_job_id(None).expect_err("expected missing state");
            let rendered = error.to_string();
            assert!(rendered.contains("no job ID provided"));
            assert!(rendered.contains("pass <job_id> explicitly"));
            assert!(!rendered.contains("state.toml"));
        });
    }

    #[test]
    fn resolve_preserves_parse_errors_for_corrupt_state() {
        let dir = tempdir().expect("tempdir");
        temp_env::with_var("XDG_DATA_HOME", Some(dir.path()), || {
            fs::create_dir_all(dir.path().join("cf_crawl")).expect("mkdir");
            fs::write(
                dir.path().join("cf_crawl").join("state.toml"),
                "not = [valid",
            )
            .expect("write");

            let error = resolve_job(None).expect_err("expected parse failure");
            let rendered = error.to_string();
            assert!(rendered.contains("failed to parse"));
            assert!(rendered.contains("state.toml"));
            assert!(!rendered.contains("no job ID provided"));
        });
    }
}

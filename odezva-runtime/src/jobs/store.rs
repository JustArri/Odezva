//! Jobs and results on disk:
//!
//! ```text
//! <root>/<job id>/
//! ├── job.json        the Job, with its state
//! ├── spec.json       the JobSpec
//! ├── results.json    Results<ArrayRef>, the index
//! └── data/<output id>/<dataset>.npy
//! ```
//!
//! The store is synchronous: workers write results from their own thread.

use crate::{
    APP_ID,
    data::output::OutputId,
    jobs::{
        Job, JobId, JobSpec, JobState, npy,
        results::{Array, ArrayRef, Results},
    },
};
use chrono::Utc;
use directories::ProjectDirs;
use std::{
    fs::{self, File},
    io::{self, BufReader, BufWriter, Write},
    path::{Path, PathBuf},
};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("job {0} not found")]
    JobNotFound(JobId),

    #[error("job {0} has no results")]
    NoResults(JobId),

    #[error("output {output} of job {job} has no dataset '{dataset}'")]
    DatasetNotFound {
        job: JobId,
        output: OutputId,
        dataset: String,
    },

    #[error(transparent)]
    Json(#[from] serde_json::Error),

    #[error(transparent)]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone)]
pub struct JobStore {
    root: PathBuf,
}

impl JobStore {
    /// The store in the application data directory, next to the projects.
    pub fn open_default() -> io::Result<Self> {
        let dirs = ProjectDirs::from("", "", APP_ID).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "could not determine application data directory",
            )
        })?;
        Self::open(dirs.data_local_dir().join("jobs"))
    }

    pub fn open(root: impl Into<PathBuf>) -> io::Result<Self> {
        let root = root.into();
        fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    fn dir(&self, id: JobId) -> PathBuf {
        self.root.join(id.to_string())
    }

    /// Stores a new job with its spec.
    pub fn create(&self, job: &Job, spec: &JobSpec) -> Result<(), StoreError> {
        let dir = self.dir(job.id);
        fs::create_dir_all(&dir)?;
        write_json(&dir.join("spec.json"), spec)?;
        self.save(job)
    }

    /// Saves a job's new state.
    pub fn save(&self, job: &Job) -> Result<(), StoreError> {
        let dir = self.dir(job.id);
        if !dir.is_dir() {
            return Err(StoreError::JobNotFound(job.id));
        }
        write_json(&dir.join("job.json"), job)
    }

    pub fn job(&self, id: JobId) -> Result<Job, StoreError> {
        read_json(&self.dir(id).join("job.json")).map_err(|error| not_found(error, id))
    }

    pub fn spec(&self, id: JobId) -> Result<JobSpec, StoreError> {
        read_json(&self.dir(id).join("spec.json")).map_err(|error| not_found(error, id))
    }

    /// Every stored job, newest first. Directories that are not jobs are
    /// skipped.
    pub fn jobs(&self) -> Result<Vec<Job>, StoreError> {
        let mut jobs = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let Some(id) = entry.file_name().to_str().and_then(JobId::parse) else {
                continue;
            };
            match self.job(id) {
                Ok(job) => jobs.push(job),
                Err(error) => tracing::warn!("skipping job {id}: {error}"),
            }
        }
        jobs.sort_by_key(|job| std::cmp::Reverse(job.submitted_at));
        Ok(jobs)
    }

    /// Marks jobs left queued or running, by a stop or a crash, as failed.
    /// Returns them.
    pub fn recover_interrupted(&self) -> Result<Vec<Job>, StoreError> {
        let mut recovered = Vec::new();
        for mut job in self.jobs()? {
            if job.is_finished() {
                continue;
            }
            job.state = JobState::Failed {
                finished_at: Utc::now(),
                error: "interrupted: the application stopped before the job ended".into(),
            };
            self.save(&job)?;
            recovered.push(job);
        }
        Ok(recovered)
    }

    /// Writes a job's results: each array as an `.npy` file, then the
    /// index. Returns the index.
    pub fn save_results(
        &self,
        id: JobId,
        results: Results<Array>,
    ) -> Result<Results<ArrayRef>, StoreError> {
        let dir = self.dir(id);
        if !dir.is_dir() {
            return Err(StoreError::JobNotFound(id));
        }
        let data_dir = dir.join("data");
        if data_dir.exists() {
            fs::remove_dir_all(&data_dir)?;
        }

        let mut outputs = Vec::with_capacity(results.outputs.len());
        for result in results.outputs {
            let output_dir = data_dir.join(result.output.to_string());
            fs::create_dir_all(&output_dir)?;
            let datasets: Vec<String> = result
                .data
                .arrays()
                .into_iter()
                .map(|(name, _)| result.dataset(name))
                .collect();
            let mut datasets = datasets.into_iter();
            let data = result.data.map(|_, array: Array| {
                let dataset = datasets.next().expect("one dataset per array");
                let mut file =
                    BufWriter::new(File::create(output_dir.join(format!("{dataset}.npy")))?);
                npy::write(&mut file, &array.shape, &array.data)?;
                file.flush()?;
                Ok::<_, StoreError>(ArrayRef {
                    dataset,
                    dtype: array.data.dtype(),
                    shape: array.shape,
                    unit: array.unit,
                })
            })?;
            outputs.push(crate::jobs::results::OutputResult {
                output: result.output,
                name: result.name,
                excitation: result.excitation,
                data,
            });
        }

        let index = Results { outputs };
        write_json(&dir.join("results.json"), &index)?;
        Ok(index)
    }

    /// The results index of a job.
    pub fn results(&self, id: JobId) -> Result<Results<ArrayRef>, StoreError> {
        let path = self.dir(id).join("results.json");
        if !path.exists() {
            self.job(id)?;
            return Err(StoreError::NoResults(id));
        }
        read_json(&path)
    }

    /// A dataset's entry in the index. Names are only ever looked up here,
    /// never used as paths unchecked.
    pub fn dataset_ref(
        &self,
        id: JobId,
        output: OutputId,
        dataset: &str,
    ) -> Result<ArrayRef, StoreError> {
        self.results(id)?
            .outputs
            .into_iter()
            .filter(|result| result.output == output)
            .find_map(|result| {
                result
                    .data
                    .arrays()
                    .into_iter()
                    .find(|(_, array)| array.dataset == dataset)
                    .map(|(_, array)| array.clone())
            })
            .ok_or_else(|| StoreError::DatasetNotFound {
                job: id,
                output,
                dataset: dataset.to_owned(),
            })
    }

    /// One stored array.
    pub fn dataset(&self, id: JobId, output: OutputId, dataset: &str) -> Result<Array, StoreError> {
        let array = self.dataset_ref(id, output, dataset)?;
        let path = self.dataset_path(id, output, &array.dataset);
        let (shape, data) = npy::read(BufReader::new(File::open(path)?))?;
        Ok(Array {
            shape,
            unit: array.unit,
            data,
        })
    }

    /// The raw `.npy` file of a dataset, checked against the index.
    pub fn dataset_file(
        &self,
        id: JobId,
        output: OutputId,
        dataset: &str,
    ) -> Result<Vec<u8>, StoreError> {
        let array = self.dataset_ref(id, output, dataset)?;
        Ok(fs::read(self.dataset_path(id, output, &array.dataset))?)
    }

    fn dataset_path(&self, id: JobId, output: OutputId, dataset: &str) -> PathBuf {
        self.dir(id)
            .join("data")
            .join(output.to_string())
            .join(format!("{dataset}.npy"))
    }

    /// Deletes a job and its results.
    pub fn delete(&self, id: JobId) -> Result<(), StoreError> {
        let dir = self.dir(id);
        if !dir.is_dir() {
            return Err(StoreError::JobNotFound(id));
        }
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}

fn not_found(error: StoreError, id: JobId) -> StoreError {
    match error {
        StoreError::Io(error) if error.kind() == io::ErrorKind::NotFound => {
            StoreError::JobNotFound(id)
        }
        error => error,
    }
}

/// Writes through a temporary file, so a crash never leaves half a file.
fn write_json(path: &Path, value: &impl serde::Serialize) -> Result<(), StoreError> {
    let temporary = path.with_extension("json.tmp");
    let mut file = BufWriter::new(File::create(&temporary)?);
    serde_json::to_writer(&mut file, value)?;
    file.flush()?;
    drop(file);
    fs::rename(temporary, path)?;
    Ok(())
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, StoreError> {
    Ok(serde_json::from_reader(BufReader::new(File::open(path)?))?)
}

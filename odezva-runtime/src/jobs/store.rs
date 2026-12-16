//! Jobs and results on disk:
//!
//! ```text
//! <root>/<job id>/
//! ├── job.json        the Job, with its state
//! ├── spec.json       the JobSpec
//! ├── results.json    Results<ArrayRef>, the index
//! └── data/
//!     ├── <output id>/<dataset>.npy
//!     └── diagnostics/<diagnostic id>/<dataset>.npy
//! ```
//!
//! The store is synchronous: workers write results from their own thread.

use crate::{
    APP_ID,
    data::output::OutputId,
    jobs::{
        Job, JobId, JobSpec, JobState,
        network::{NetworkParameters, convert},
        npy,
        results::{Array, ArrayData, ArrayRef, OutputData, Results, dataset_name},
    },
};
use chrono::Utc;
use directories::ProjectDirs;
use std::{
    fmt,
    fs::{self, File},
    io::{self, BufReader, BufWriter, Write},
    path::{Path, PathBuf},
};

/// What a dataset belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Owner {
    Output(OutputId),
    Diagnostic(String),
}

impl fmt::Display for Owner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Owner::Output(id) => write!(f, "output {id}"),
            Owner::Diagnostic(id) => write!(f, "diagnostic '{id}'"),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("job {0} not found")]
    JobNotFound(JobId),

    #[error("job {0} has no results")]
    NoResults(JobId),

    #[error("{owner} of job {job} has no dataset '{dataset}'")]
    DatasetNotFound {
        job: JobId,
        owner: Owner,
        dataset: String,
    },

    #[error("output {output} of job {job} has no S-matrix")]
    NoSMatrix { job: JobId, output: OutputId },

    #[error("{0}")]
    InvalidImpedances(String),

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
                write_array(&output_dir, dataset, array)
            })?;
            outputs.push(crate::jobs::results::OutputResult {
                output: result.output,
                name: result.name,
                terminal: result.terminal,
                data,
            });
        }
        let mut diagnostics = Vec::with_capacity(results.diagnostics.len());
        for result in results.diagnostics {
            let diagnostic_dir = data_dir.join("diagnostics").join(&result.id);
            fs::create_dir_all(&diagnostic_dir)?;
            let terminal = result.terminal;
            diagnostics.push(result.map(|name, array| {
                write_array(&diagnostic_dir, dataset_name(terminal, name), array)
            })?);
        }

        let index = Results {
            outputs,
            diagnostics,
            warnings: results.warnings,
        };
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

    /// A job's output results with their arrays loaded.
    pub fn load_results(&self, id: JobId) -> Result<Results<Array>, StoreError> {
        let index = self.results(id)?;
        let mut outputs = Vec::with_capacity(index.outputs.len());
        for result in index.outputs {
            let owner = Owner::Output(result.output);
            let data = result
                .data
                .map(|_, array: ArrayRef| self.dataset(id, &owner, &array.dataset))?;
            outputs.push(crate::jobs::results::OutputResult {
                output: result.output,
                name: result.name,
                terminal: result.terminal,
                data,
            });
        }
        Ok(Results {
            outputs,
            diagnostics: Vec::new(),
            warnings: index.warnings,
        })
    }

    /// A dataset's entry in the index. Names are only ever looked up here,
    /// never used as paths unchecked.
    pub fn dataset_ref(
        &self,
        id: JobId,
        owner: &Owner,
        dataset: &str,
    ) -> Result<ArrayRef, StoreError> {
        let results = self.results(id)?;
        let found = match owner {
            Owner::Output(output) => results
                .outputs
                .into_iter()
                .filter(|result| result.output == *output)
                .find_map(|result| {
                    result
                        .data
                        .arrays()
                        .into_iter()
                        .find(|(_, array)| array.dataset == dataset)
                        .map(|(_, array)| array.clone())
                }),
            Owner::Diagnostic(diagnostic) => results
                .diagnostics
                .into_iter()
                .filter(|result| &result.id == diagnostic)
                .find_map(|result| {
                    result
                        .arrays
                        .into_values()
                        .map(|entry| entry.array)
                        .find(|array| array.dataset == dataset)
                }),
        };
        found.ok_or_else(|| StoreError::DatasetNotFound {
            job: id,
            owner: owner.clone(),
            dataset: dataset.to_owned(),
        })
    }

    /// One stored array.
    pub fn dataset(&self, id: JobId, owner: &Owner, dataset: &str) -> Result<Array, StoreError> {
        let array = self.dataset_ref(id, owner, dataset)?;
        let path = self.dataset_path(id, owner, &array.dataset);
        let (shape, data) = npy::read(BufReader::new(File::open(path)?))?;
        Ok(Array {
            shape,
            unit: array.unit,
            data,
        })
    }

    /// Output `output`'s S-matrix in the form `parameters`, `[frequencies,
    /// terminals, terminals]`; for S, renormalized to `reference_impedances`
    /// (Ω, one per terminal) when given.
    pub fn network(
        &self,
        id: JobId,
        output: OutputId,
        parameters: NetworkParameters,
        reference_impedances: Option<&[f64]>,
    ) -> Result<Array, StoreError> {
        let missing = StoreError::NoSMatrix { job: id, output };
        let index = self.results(id)?;
        let Some(matrix) = index
            .outputs
            .iter()
            .filter(|result| result.output == output)
            .find_map(|result| match &result.data {
                OutputData::SMatrix(matrix) => Some(matrix),
                _ => None,
            })
        else {
            return Err(missing);
        };
        if let Some(impedances) = reference_impedances {
            if parameters != NetworkParameters::S {
                return Err(StoreError::InvalidImpedances(
                    "reference impedances apply to S-parameters only; Z and Y do not depend \
                     on them"
                        .to_owned(),
                ));
            }
            let count = matrix.terminals.len();
            if impedances.len() != count {
                return Err(StoreError::InvalidImpedances(format!(
                    "{} reference impedances for {count} terminals",
                    impedances.len()
                )));
            }
            if let Some(bad) = impedances.iter().find(|r| !(r.is_finite() && **r > 0.0)) {
                return Err(StoreError::InvalidImpedances(format!(
                    "reference impedance {bad} is not a positive number"
                )));
            }
        }
        let owner = Owner::Output(output);
        let s = self.dataset(id, &owner, &matrix.values.dataset)?;
        let ArrayData::Complex(values) = &s.data else {
            return Err(missing);
        };
        let converted = convert(
            values,
            &matrix.reference_impedances,
            parameters,
            reference_impedances,
        );
        Ok(Array::new(
            s.shape,
            parameters.unit(),
            ArrayData::Complex(converted),
        ))
    }

    /// The raw `.npy` file of a dataset, checked against the index.
    pub fn dataset_file(
        &self,
        id: JobId,
        owner: &Owner,
        dataset: &str,
    ) -> Result<Vec<u8>, StoreError> {
        let array = self.dataset_ref(id, owner, dataset)?;
        Ok(fs::read(self.dataset_path(id, owner, &array.dataset))?)
    }

    /// Only for owners and datasets found in the index.
    fn dataset_path(&self, id: JobId, owner: &Owner, dataset: &str) -> PathBuf {
        let data = self.dir(id).join("data");
        let dir = match owner {
            Owner::Output(output) => data.join(output.to_string()),
            Owner::Diagnostic(diagnostic) => data.join("diagnostics").join(diagnostic),
        };
        dir.join(format!("{dataset}.npy"))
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

/// Writes `array` as `<dir>/<dataset>.npy` and returns its index entry.
fn write_array(dir: &Path, dataset: String, array: Array) -> Result<ArrayRef, StoreError> {
    let mut file = BufWriter::new(File::create(dir.join(format!("{dataset}.npy")))?);
    npy::write(&mut file, &array.shape, &array.data)?;
    file.flush()?;
    Ok(ArrayRef {
        dataset,
        dtype: array.data.dtype(),
        shape: array.shape,
        unit: array.unit,
    })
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

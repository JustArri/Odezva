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
    data::{excitation::ExcitationKind, output::OutputId, units::FrequencyUnit},
    jobs::{
        Job, JobId, JobSpec, JobState,
        network::{NetworkParameters, convert},
        npy,
        results::{
            Array, ArrayData, ArrayRef, Complex, OutputData, Results, SMatrix, dataset_name,
        },
        touchstone::{Touchstone, TouchstoneOptions, TouchstoneVersion},
    },
};
use chrono::Utc;
use directories::ProjectDirs;
use std::{
    fmt::{self, Write as _},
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

    /// A request the result cannot answer, such as reference impedances
    /// that do not fit it.
    #[error("{0}")]
    Invalid(String),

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

    /// Output `output`'s S-matrix with its arrays loaded.
    fn s_matrix(&self, id: JobId, output: OutputId) -> Result<StoredSMatrix, StoreError> {
        let missing = || StoreError::NoSMatrix { job: id, output };
        let index = self.results(id)?;
        let matrix = index
            .outputs
            .into_iter()
            .filter(|result| result.output == output)
            .find_map(|result| match result.data {
                OutputData::SMatrix(matrix) => Some(matrix),
                _ => None,
            })
            .ok_or_else(missing)?;
        let owner = Owner::Output(output);
        let values = self.dataset(id, &owner, &matrix.values.dataset)?;
        let frequencies = self.dataset(id, &owner, &matrix.frequencies.dataset)?;
        match (values.data, frequencies.data) {
            (ArrayData::Complex(values), ArrayData::Real(frequencies)) => Ok(StoredSMatrix {
                matrix,
                values,
                frequencies,
            }),
            _ => Err(missing()),
        }
    }

    /// Output `output`'s S-matrix in the form `parameters`, `[frequencies,
    /// terminals, terminals]`; for S, renormalized to `reference_impedances`
    /// (Ω, one per terminal or one for all) when given.
    pub fn network(
        &self,
        id: JobId,
        output: OutputId,
        parameters: NetworkParameters,
        reference_impedances: Option<&[f64]>,
    ) -> Result<Array, StoreError> {
        let StoredSMatrix {
            matrix,
            values,
            frequencies,
        } = self.s_matrix(id, output)?;
        let count = matrix.terminals.len();
        let to = impedances(reference_impedances, count)?;
        if to.is_some() && parameters != NetworkParameters::S {
            return Err(StoreError::Invalid(
                "reference impedances apply to S-parameters only; Z and Y do not depend on them"
                    .to_owned(),
            ));
        }
        let converted = convert(
            &values,
            &matrix.reference_impedances,
            parameters,
            to.as_deref(),
        );
        Ok(Array::new(
            vec![frequencies.len(), count, count],
            parameters.unit(),
            ArrayData::Complex(converted),
        ))
    }

    /// Output `output`'s S-matrix as a Touchstone file: its file name and
    /// its text. `program` heads the comments.
    pub fn touchstone(
        &self,
        id: JobId,
        output: OutputId,
        options: &TouchstoneOptions,
        program: &str,
    ) -> Result<(String, String), StoreError> {
        let StoredSMatrix {
            matrix,
            values,
            frequencies,
        } = self.s_matrix(id, output)?;
        let spec = self.spec(id)?;
        let count = matrix.terminals.len();
        let given = impedances(options.reference_impedances.as_deref(), count)?;
        let common = |references: &[f64]| references.windows(2).all(|pair| pair[0] == pair[1]);
        let parameters = options.parameters;
        let (version, references, values) = if parameters == NetworkParameters::S {
            let references = given.unwrap_or_else(|| matrix.reference_impedances.clone());
            let version = options.version.unwrap_or(if common(&references) {
                TouchstoneVersion::One
            } else {
                TouchstoneVersion::Two
            });
            if version == TouchstoneVersion::One && !common(&references) {
                return Err(StoreError::Invalid(
                    "a version 1 file has one reference impedance for every port; give one in \
                     reference_impedances, or ask for version 2"
                        .to_owned(),
                ));
            }
            let to = (references != matrix.reference_impedances).then_some(&references[..]);
            let values = convert(&values, &matrix.reference_impedances, parameters, to);
            (version, references, values)
        } else {
            let version = options.version.unwrap_or(TouchstoneVersion::Two);
            let references = match (version, given) {
                (TouchstoneVersion::Two, Some(_)) => {
                    return Err(StoreError::Invalid(
                        "version 2 stores Z and Y in Ω and S, without a reference impedance"
                            .to_owned(),
                    ));
                }
                (TouchstoneVersion::One, Some(given)) if !common(&given) => {
                    return Err(StoreError::Invalid(
                        "Z and Y in version 1 are normalized by one impedance for every port"
                            .to_owned(),
                    ));
                }
                (_, Some(given)) => given,
                (_, None) => vec![50.0; count],
            };
            let values = convert(&values, &matrix.reference_impedances, parameters, None);
            (version, references, values)
        };
        let project_unit = spec.project.units().frequency;
        let unit = match options.frequency_unit {
            Some(FrequencyUnit::Terahertz) => {
                return Err(StoreError::Invalid(
                    "Touchstone files have no THz; use Hz, kHz, MHz or GHz".to_owned(),
                ));
            }
            Some(unit) => unit,
            None if project_unit == FrequencyUnit::Terahertz => FrequencyUnit::Gigahertz,
            None => project_unit,
        };

        let outputs = spec.project.outputs();
        let name = outputs
            .iter()
            .find(|entry| entry.id == output)
            .map_or_else(|| format!("output {output}"), |entry| entry.name.clone());
        let mut comments = vec![
            program.to_owned(),
            format!("Project: {}", spec.project.name()),
            format!("Output: {name}, job {id}"),
        ];
        if parameters == NetworkParameters::S {
            let list: Vec<String> = references.iter().map(|r| format!("{r} Ω")).collect();
            comments.push(format!("Reference impedances: {}", list.join(", ")));
        }
        let excitations = spec.project.excitations();
        let length = spec.project.units().length.symbol();
        for (index, terminal) in matrix.terminals.iter().enumerate() {
            let excitation = excitations.iter().find(|e| e.id == terminal.excitation);
            let mut line = format!(
                "Port {}: {}",
                index + 1,
                excitation.map_or_else(
                    || format!("excitation {}", terminal.excitation.0),
                    |e| e.name.clone()
                )
            );
            let (modes, plane) = match excitation.map(|e| &e.kind) {
                Some(ExcitationKind::WaveguidePort {
                    modes,
                    reference_plane,
                    ..
                }) => (modes.len(), reference_plane.as_ref()),
                Some(ExcitationKind::DiscretePort { modes, .. }) => (modes.len(), None),
                _ => (1, None),
            };
            if modes > 1 {
                let _ = write!(line, " mode {}", terminal.mode + 1);
            }
            if let Some(plane) = plane {
                let _ = write!(line, ", reference plane {} {length}", plane.expression);
            }
            comments.push(line);
        }

        let touchstone = Touchstone {
            parameters,
            format: options.format,
            version,
            unit,
            frequencies: &frequencies,
            values: &values,
            references: &references,
            comments: &comments,
        };
        let stem: String = name
            .chars()
            .map(|c| match c {
                'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' | '.' => c,
                _ => '_',
            })
            .collect();
        let stem = if stem.is_empty() {
            "network".to_owned()
        } else {
            stem
        };
        Ok((
            format!("{stem}.{}", touchstone.extension()),
            touchstone.write(),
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

struct StoredSMatrix {
    matrix: SMatrix<ArrayRef>,
    values: Vec<Complex>,
    /// Hz.
    frequencies: Vec<f64>,
}

/// `given` checked against `count` terminals; one value stands for every
/// terminal.
fn impedances(given: Option<&[f64]>, count: usize) -> Result<Option<Vec<f64>>, StoreError> {
    let Some(given) = given else {
        return Ok(None);
    };
    let impedances = match given.len() {
        1 => vec![given[0]; count],
        n if n == count => given.to_vec(),
        n => {
            return Err(StoreError::Invalid(format!(
                "{n} reference impedances for {count} terminals; give one per terminal or one \
                 for all"
            )));
        }
    };
    if let Some(bad) = impedances.iter().find(|r| !(r.is_finite() && **r > 0.0)) {
        return Err(StoreError::Invalid(format!(
            "reference impedance {bad} is not a positive number"
        )));
    }
    Ok(Some(impedances))
}

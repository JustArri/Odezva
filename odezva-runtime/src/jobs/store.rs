//! Jobs and results on disk:
//!
//! ```text
//! <root>/<job id>/
//! ├── job.json        the Job, with its state
//! ├── spec.json       the JobSpec
//! ├── results.json    Results<ArrayRef>, the index
//! └── data/
//!     ├── <output id>/<dataset>.npy  (or .odz: packed, see `packed`)
//!     └── diagnostics/<diagnostic id>/<dataset>.npy
//! ```
//!
//! The store is synchronous: workers write results from their own thread.

use crate::{
    APP_ID,
    data::{
        excitation::ExcitationKind,
        output::{MonitorField, OutputId, OutputKind},
        units::FrequencyUnit,
    },
    jobs::{
        Job, JobId, JobSpec, JobState,
        adapt::{AdaptOutcome, Adaptation, PassState},
        network::{NetworkParameters, convert_each, power_waves},
        npy,
        packed::Footer,
        resonances::{Resonances, Span, fit_time_signal},
        results::{
            Array, ArrayData, ArrayRef, Complex, Dtype, Grid, Location, OutputData, Results,
            SMatrix,
        },
        study::{EvaluationState, Study},
        touchstone::{
            Mdif, Touchstone, TouchstoneFormat, TouchstoneOptions, TouchstoneVersion, VarValue,
        },
        vtk::{self, PointArray, PointValues, VtkGrid, VtkMesh, VtkSurface},
    },
    peers::Peers,
};
mod goals;

use chrono::Utc;
use directories::ProjectDirs;
use odezva_core::waveform::Waveform;
use std::{
    fmt::{self, Write as _},
    fs::{self, File},
    io::{self, BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

/// The smallest and largest value of a stored array.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, utoipa::ToSchema)]
pub struct Range {
    pub min: f64,
    pub max: f64,
    /// The 99th percentile of |value| (a complex one's modulus), to about
    /// 1 %, or the largest |value| where that is 0: a color scale's top that
    /// a few extreme points, such as those at a conductor's edge, do not set.
    pub p99: f64,
}

impl Range {
    fn empty() -> Self {
        Range {
            min: f64::INFINITY,
            max: f64::NEG_INFINITY,
            p99: 0.0,
        }
    }

    /// Includes `value`, its magnitude counted in `histogram`.
    fn include(&mut self, value: Complex, dtype: Dtype, histogram: &mut Histogram) {
        let value = match dtype {
            Dtype::Real => value.re,
            Dtype::Complex => value.re.hypot(value.im),
        };
        self.min = self.min.min(value);
        self.max = self.max.max(value);
        if dtype == Dtype::Complex {
            self.min = self.min.min(0.0);
        }
        histogram.include(value);
    }

    /// An empty array's range is 0 to 0.
    fn finish(self, histogram: &Histogram) -> Self {
        if self.min > self.max {
            return Range {
                min: 0.0,
                max: 0.0,
                p99: 0.0,
            };
        }
        let largest = self.min.abs().max(self.max.abs());
        Range {
            p99: histogram.p99(largest),
            ..self
        }
    }
}

/// How many magnitudes fall in each bin of their binary exponent and the
/// leading six bits of their mantissa: 64 bins an octave, about 1 % wide,
/// so a percentile needs one pass and no sort.
pub(crate) struct Histogram {
    bins: Vec<u64>,
    count: u64,
}

impl Histogram {
    /// The bits of an f64 under the bins' precision.
    const SHIFT: u32 = 52 - 6;

    pub(crate) fn new() -> Self {
        Histogram {
            bins: vec![0; 1 << (63 - Self::SHIFT)],
            count: 0,
        }
    }

    pub(crate) fn include(&mut self, value: f64) {
        if value.is_finite() {
            self.bins[(value.abs().to_bits() >> Self::SHIFT) as usize] += 1;
            self.count += 1;
        }
    }

    /// The 99th percentile, as the top of its bin and no more than
    /// `largest`; `largest` when that is 0, as in a mostly empty array.
    pub(crate) fn p99(&self, largest: f64) -> f64 {
        if self.count == 0 {
            return 0.0;
        }
        // The value at rank ⌈0.99 (n − 1)⌉ of the sorted magnitudes has
        // this many above it.
        let rank = (0.99 * (self.count - 1) as f64).ceil() as u64;
        let above = self.count - 1 - rank;
        let mut seen = 0;
        for (bin, &n) in self.bins.iter().enumerate().rev() {
            seen += n;
            if seen > above {
                let top = f64::from_bits((bin as u64 + 1) << Self::SHIFT).min(largest);
                return if top > 0.0 { top } else { largest };
            }
        }
        largest
    }
}

/// Stored arrays' ranges, and their largest magnitude as a vector.
#[derive(Debug, Clone, PartialEq, serde::Serialize, utoipa::ToSchema)]
pub struct Extent {
    /// Per array, in the order asked.
    pub datasets: Vec<Range>,
    /// The largest √(Σ |vᵢ|²) over the points; absent when the arrays'
    /// shapes differ.
    pub magnitude: Option<f64>,
    /// The 99th percentile of the magnitude, as each range's `p99`.
    pub magnitude_p99: Option<f64>,
}

fn finished(ranges: Vec<Range>, histograms: &[Histogram]) -> Vec<Range> {
    ranges
        .into_iter()
        .zip(histograms)
        .map(|(range, histogram)| range.finish(histogram))
        .collect()
}

/// Reads the next `count` values of `dtype` from `file` into `bytes`,
/// handing each to `each` with its place in the chunk.
fn read_values(
    file: &mut impl Read,
    dtype: Dtype,
    bytes: &mut [u8],
    count: usize,
    mut each: impl FnMut(usize, Complex),
) -> io::Result<()> {
    let width = match dtype {
        Dtype::Real => 8,
        Dtype::Complex => 16,
    };
    let bytes = &mut bytes[..count * width];
    file.read_exact(bytes)?;
    let number = |at: usize| f64::from_le_bytes(bytes[at..at + 8].try_into().expect("8 bytes"));
    for i in 0..count {
        let value = match dtype {
            Dtype::Real => Complex::new(number(8 * i), 0.0),
            Dtype::Complex => Complex::new(number(16 * i), number(16 * i + 8)),
        };
        each(i, value);
    }
    Ok(())
}

/// A stored array's values, read in order: from an `.npy` file or a packed
/// one, a frame at a time.
struct Source {
    file: BufReader<File>,
    dtype: Dtype,
    /// A packed file's footer, the chunk read next, and the values of the
    /// last one read not yet handed out.
    packed: Option<(Footer, usize, Vec<Complex>, usize)>,
}

impl Source {
    fn open(path: &Path, array: &ArrayRef) -> io::Result<Self> {
        let mut file = BufReader::new(File::open(path)?);
        let packed = match array.encoding {
            Some(_) => Some((Footer::read(&mut file)?, 0, Vec::new(), 0)),
            None => {
                npy::read_preamble(&mut file)?;
                None
            }
        };
        Ok(Self {
            file,
            dtype: array.dtype,
            packed,
        })
    }

    /// Hands the next `count` values to `each`, with their place among them.
    fn read(
        &mut self,
        count: usize,
        bytes: &mut Vec<u8>,
        mut each: impl FnMut(usize, Complex),
    ) -> io::Result<()> {
        let Some((footer, next, buffer, at)) = &mut self.packed else {
            let width = match self.dtype {
                Dtype::Real => 8,
                Dtype::Complex => 16,
            };
            if bytes.len() < count * width {
                bytes.resize(count * width, 0);
            }
            return read_values(&mut self.file, self.dtype, bytes, count, each);
        };
        let mut done = 0;
        while done < count {
            if *at == buffer.len() {
                if *next == footer.chunks() {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                *buffer = complex_values(footer.read_chunk(&mut self.file, *next)?);
                *next += 1;
                *at = 0;
            }
            let n = (count - done).min(buffer.len() - *at);
            for (i, &value) in buffer[*at..*at + n].iter().enumerate() {
                each(done + i, value);
            }
            *at += n;
            done += n;
        }
        Ok(())
    }

    /// Passes over the next `count` values.
    fn skip(&mut self, count: usize) -> io::Result<()> {
        let width = match self.dtype {
            Dtype::Real => 8,
            Dtype::Complex => 16,
        };
        let Some((footer, next, buffer, at)) = &mut self.packed else {
            self.file.seek_relative((count * width) as i64)?;
            return Ok(());
        };
        let target = (*next * footer.frame - (buffer.len() - *at)) + count;
        *next = target / footer.frame;
        buffer.clear();
        *at = 0;
        let within = target % footer.frame;
        if within > 0 {
            self.read(within, &mut Vec::new(), |_, _| {})?;
        }
        Ok(())
    }
}

fn complex_values(data: ArrayData) -> Vec<Complex> {
    match data {
        ArrayData::Real(values) => values.into_iter().map(|v| Complex::new(v, 0.0)).collect(),
        ArrayData::Complex(values) => values,
        ArrayData::Packed(packed) => complex_values(packed.unpack()),
    }
}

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

    /// An array kept by a part on another job service that could not be
    /// fetched.
    #[error("{0}")]
    Remote(String),

    /// A request the result cannot answer, such as reference impedances
    /// that do not fit it.
    #[error("{0}")]
    Invalid(String),

    #[error(transparent)]
    Json(#[from] serde_json::Error),

    #[error(transparent)]
    Io(#[from] io::Error),
}

#[derive(Clone)]
pub struct JobStore {
    root: PathBuf,
    /// For the arrays of parts on other job services.
    peers: Option<Arc<Peers>>,
}

impl fmt::Debug for JobStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JobStore")
            .field("root", &self.root)
            .finish()
    }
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
        Ok(Self { root, peers: None })
    }

    /// The store, fetching the arrays of parts on other job services
    /// through `peers`.
    pub fn with_peers(mut self, peers: Arc<Peers>) -> Self {
        self.peers = Some(peers);
        self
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

    /// Keeps the spec a study verifies its points on.
    pub fn save_verify_spec(&self, id: JobId, spec: &JobSpec) -> Result<(), StoreError> {
        write_json(&self.dir(id).join("verify-spec.json"), spec)
    }

    /// Keeps the job services a study runs its points on.
    pub fn save_services(&self, id: JobId, services: &[String]) -> Result<(), StoreError> {
        write_json(&self.dir(id).join("services.json"), &services)
    }

    /// The job services study `id` runs its points on, as it was asked.
    pub fn services(&self, id: JobId) -> Result<Vec<String>, StoreError> {
        let path = self.dir(id).join("services.json");
        if !path.exists() {
            return Ok(Vec::new());
        }
        read_json(&path)
    }

    /// The spec study `id` verifies its points on, if it does.
    pub fn verify_spec(&self, id: JobId) -> Result<Option<JobSpec>, StoreError> {
        let path = self.dir(id).join("verify-spec.json");
        if !path.exists() {
            return Ok(None);
        }
        read_json(&path).map(Some)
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
            if job.study {
                self.settle_study(job.id)?;
            }
            if job.adapt {
                self.settle_adaptation(job.id)?;
            }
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
        let index = crate::files::write_results(&self.data_dir(id)?, results)?;
        self.save_index(id, &index)?;
        Ok(index)
    }

    /// Where a job's arrays go, laid out as [`crate::files`] writes them.
    pub fn data_dir(&self, id: JobId) -> Result<PathBuf, StoreError> {
        let dir = self.dir(id);
        if !dir.is_dir() {
            return Err(StoreError::JobNotFound(id));
        }
        Ok(dir.join("data"))
    }

    /// Writes the index of results whose arrays are already in
    /// [`JobStore::data_dir`].
    /// Adds a warning for each S-parameter entry that jumps at a single
    /// frequency, as a resonance narrower than the step makes it.
    pub fn save_index(&self, id: JobId, index: &Results<ArrayRef>) -> Result<(), StoreError> {
        let path = self.dir(id).join("results.json");
        write_json(&path, index)?;
        let sharp: Vec<String> = self
            .sharp_warnings(id, index)
            .into_iter()
            .filter(|warning| !index.warnings.contains(warning))
            .collect();
        if sharp.is_empty() {
            return Ok(());
        }
        let mut index = index.clone();
        index.warnings.extend(sharp);
        write_json(&path, &index)
    }

    /// See [`odezva_core::jobs::resolution`]; an array that cannot be read
    /// gives none.
    fn sharp_warnings(&self, id: JobId, index: &Results<ArrayRef>) -> Vec<String> {
        let mut warnings = Vec::new();
        for result in &index.outputs {
            let OutputData::SMatrix(matrix) = &result.data else {
                continue;
            };
            let owner = Owner::Output(result.output);
            let read = |array: &ArrayRef| self.dataset(id, &owner, &array.dataset).ok();
            let (Some(frequencies), Some(values)) =
                (read(&matrix.frequencies), read(&matrix.values))
            else {
                continue;
            };
            let (ArrayData::Real(frequencies), ArrayData::Complex(values)) =
                (frequencies.data, values.data)
            else {
                continue;
            };
            let what = match result.point {
                Some(point) => format!("'{}' at point {point}", result.name),
                None => format!("'{}'", result.name),
            };
            let n = matrix.terminals.len();
            warnings.extend(odezva_core::jobs::resolution::sharp_warnings(
                &what,
                &frequencies,
                &values,
                n,
                |i, j| {
                    if n > 9 {
                        format!("S({},{})", i + 1, j + 1)
                    } else {
                        format!("S{}{}", i + 1, j + 1)
                    }
                },
            ));
        }
        warnings
    }

    /// Writes a study's record.
    pub fn save_study(&self, id: JobId, study: &Study) -> Result<(), StoreError> {
        let dir = self.dir(id);
        if !dir.is_dir() {
            return Err(StoreError::JobNotFound(id));
        }
        write_json(&dir.join("study.json"), study)
    }

    /// A study's record.
    /// Ends study `id`'s record as a stop left it: points that never ran
    /// failed with it, and a batch waiting for approval dropped. Points
    /// waiting for told values keep waiting.
    fn settle_study(&self, id: JobId) -> Result<(), StoreError> {
        let Ok(mut study) = self.study(id) else {
            return Ok(());
        };
        let unverified = |evaluation: &crate::jobs::study::Evaluation| {
            evaluation
                .verified
                .as_ref()
                .is_some_and(|verified| !verified.state.ran())
        };
        let unsettled = study.proposal.is_some()
            || study
                .evaluations
                .iter()
                .any(|evaluation| !evaluation.state.ran() || unverified(evaluation));
        if !unsettled {
            return Ok(());
        }
        for evaluation in &mut study.evaluations {
            if !evaluation.state.ran() {
                evaluation.state = EvaluationState::Failed;
                evaluation.error = Some("interrupted: the application stopped".into());
            }
            if let Some(verified) = &mut evaluation.verified
                && !verified.state.ran()
            {
                verified.state = EvaluationState::Failed;
                verified.error = Some("interrupted: the application stopped".into());
            }
        }
        study.proposal = None;
        study.closed = true;
        study
            .stopped
            .get_or_insert(odezva_core::jobs::study::Stop::Interrupted);
        self.save_study(id, &study)
    }

    /// Writes adaptive mesh passes' record.
    pub fn save_adaptation(&self, id: JobId, record: &Adaptation) -> Result<(), StoreError> {
        let dir = self.dir(id);
        if !dir.is_dir() {
            return Err(StoreError::JobNotFound(id));
        }
        write_json(&dir.join("adaptation.json"), record)
    }

    pub fn adaptation(&self, id: JobId) -> Result<Adaptation, StoreError> {
        read_json(&self.dir(id).join("adaptation.json")).map_err(|error| not_found(error, id))
    }

    /// Ends an adaptation's record as a stop left it: a pass that had not
    /// run failed with it.
    fn settle_adaptation(&self, id: JobId) -> Result<(), StoreError> {
        let Ok(mut record) = self.adaptation(id) else {
            return Ok(());
        };
        if record.outcome.is_some() {
            return Ok(());
        }
        for pass in &mut record.passes {
            if matches!(pass.state, PassState::Queued | PassState::Running) {
                pass.state = PassState::Failed;
                pass.error = Some("interrupted: the application stopped".into());
            }
        }
        record.outcome = Some(AdaptOutcome::Stopped);
        self.save_adaptation(id, &record)
    }

    pub fn study(&self, id: JobId) -> Result<Study, StoreError> {
        read_json(&self.dir(id).join("study.json")).map_err(|error| not_found(error, id))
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
                copy: result.copy,
                terminal: result.terminal,
                point: result.point,
                data,
            });
        }
        Ok(Results {
            outputs,
            diagnostics: Vec::new(),
            warnings: index.warnings,
            points: index.points,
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
        let path = self.local(id, owner, &array)?;
        let mut file = BufReader::new(File::open(path)?);
        let (shape, data) = match array.encoding {
            Some(_) => {
                let footer = Footer::read(&mut file)?;
                let data = footer.read_all(&mut file)?;
                (footer.shape, data)
            }
            None => npy::read(file)?,
        };
        Ok(Array {
            shape,
            unit: array.unit,
            data,
        })
    }

    /// Output `output`'s S-matrix with its arrays loaded; in a sweep job,
    /// point `point`'s.
    fn s_matrix(
        &self,
        id: JobId,
        output: OutputId,
        point: Option<usize>,
    ) -> Result<StoredSMatrix, StoreError> {
        let missing = || StoreError::NoSMatrix { job: id, output };
        let index = self.results(id)?;
        check_point(&index, point)?;
        let matrix = index
            .outputs
            .into_iter()
            .filter(|result| result.output == output && result.point == point)
            .find_map(|result| match result.data {
                OutputData::SMatrix(matrix) => Some(matrix),
                _ => None,
            })
            .ok_or_else(missing)?;
        if !matrix.driven.is_empty() {
            return Err(StoreError::Invalid(format!(
                "job {id} is a part of a split job and ran only some of the S-matrix's columns; \
                 its parts must be joined first"
            )));
        }
        let owner = Owner::Output(output);
        let values = self.dataset(id, &owner, &matrix.values.dataset)?;
        let frequencies = self.dataset(id, &owner, &matrix.frequencies.dataset)?;
        let n = matrix.terminals.len();
        let spectrum = match &matrix.reference_impedance_spectrum {
            Some(array) => match self.dataset(id, &owner, &array.dataset)?.data {
                ArrayData::Real(values) => Some(values),
                _ => return Err(missing()),
            },
            None => None,
        };
        match (values.data, frequencies.data) {
            (ArrayData::Complex(values), ArrayData::Real(frequencies)) => {
                let references = match spectrum {
                    Some(spectrum) => spectrum.chunks(n.max(1)).map(<[f64]>::to_vec).collect(),
                    None => vec![matrix.reference_impedances.clone(); frequencies.len()],
                };
                Ok(StoredSMatrix {
                    matrix,
                    values,
                    frequencies,
                    references,
                })
            }
            _ => Err(missing()),
        }
    }

    /// Output `output`'s S-matrix in the form `parameters`, `[frequencies,
    /// terminals, terminals]`; for S, renormalized to `reference_impedances`
    /// (Ω, one per terminal or one for all) when given.
    /// The ports' load impedances of an S-matrix result, `[frequency,
    /// terminal]`, NaN for a port without one; `None` when none has one.
    pub(crate) fn load_impedances(
        &self,
        id: JobId,
        output: OutputId,
        matrix: &SMatrix<ArrayRef>,
    ) -> Result<Option<Vec<Complex>>, StoreError> {
        let Some(array) = &matrix.load_impedances else {
            return Ok(None);
        };
        match self
            .dataset(id, &Owner::Output(output), &array.dataset)?
            .data
        {
            ArrayData::Complex(loads) => Ok(Some(loads)),
            _ => Err(StoreError::NoSMatrix { job: id, output }),
        }
    }

    pub fn network(
        &self,
        id: JobId,
        output: OutputId,
        point: Option<usize>,
        parameters: NetworkParameters,
        reference_impedances: Option<&[Complex]>,
    ) -> Result<Array, StoreError> {
        let StoredSMatrix {
            matrix,
            values,
            frequencies,
            references,
        } = self.s_matrix(id, output, point)?;
        let count = matrix.terminals.len();
        let to = complex_impedances(reference_impedances, count)?;
        if to.is_some() && parameters != NetworkParameters::S {
            return Err(StoreError::Invalid(
                "reference impedances apply to S-parameters only; Z and Y do not depend on them"
                    .to_owned(),
            ));
        }
        let loads = match (&to, parameters) {
            (None, NetworkParameters::S) => self.load_impedances(id, output, &matrix)?,
            _ => None,
        };
        let converted = match to {
            // By default S is referred to the ports' loads, each at its
            // frequency; a port without one keeps its reference.
            None if loads.is_some() => {
                to_loads(&values, &references, &loads.expect("checked"), count)
            }
            // Complex ones refer S as power waves: a chip's match.
            Some(load) if load.iter().any(|z| z.im != 0.0) => values
                .chunks(count * count)
                .zip(&references)
                .flat_map(|(s, reference)| power_waves(s, reference, &load))
                .collect(),
            to => {
                let to: Option<Vec<f64>> = to.map(|to| to.iter().map(|z| z.re).collect());
                convert_each(&values, &references, parameters, to.as_deref())
            }
        };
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
        point: Option<usize>,
        options: &TouchstoneOptions,
        program: &str,
    ) -> Result<(String, String), StoreError> {
        let file = self.network_file(id, output, point, options, program)?;
        let touchstone = file.touchstone();
        Ok((
            format!("{}.{}", file.stem, touchstone.extension()),
            touchstone.write(),
        ))
    }

    /// A sweep job's S-matrices of output `output` as one MDIF file: its
    /// file name and its text. Each finished point is a block after its
    /// parameters' values in project units; a point that did not finish is
    /// named in a comment. The blocks are version 1 data, so S has one
    /// reference impedance for every port.
    pub fn mdif(
        &self,
        id: JobId,
        output: OutputId,
        options: &TouchstoneOptions,
        program: &str,
    ) -> Result<(String, String), StoreError> {
        if options.version == Some(TouchstoneVersion::Two) {
            return Err(StoreError::Invalid(
                "MDIF blocks are version 1 data; leave out version".to_owned(),
            ));
        }
        let options = TouchstoneOptions {
            version: Some(TouchstoneVersion::One),
            ..options.clone()
        };
        let index = self.results(id)?;
        if index.points.is_empty() {
            return Err(StoreError::Invalid(format!(
                "job {id} is not a sweep: MDIF holds a sweep's points; export Touchstone instead"
            )));
        }
        let spec = self.spec(id)?;
        let mut files = Vec::new();
        let mut missing = Vec::new();
        for (point, values) in index.points.iter().enumerate() {
            match self.network_file(id, output, Some(point), &options, program) {
                Ok(file) => {
                    if file.references.len() > 9 {
                        return Err(StoreError::Invalid(
                            "MDIF names its columns by port digits, so it holds at most 9 ports"
                                .to_owned(),
                        ));
                    }
                    files.push((point_vars(&spec, values), file));
                }
                Err(StoreError::NoSMatrix { .. }) => missing.push(point),
                Err(error) => return Err(error),
            }
        }
        let Some((_, first)) = files.first() else {
            return Err(StoreError::NoSMatrix { job: id, output });
        };
        let mut comments: Vec<String> = first
            .comments
            .iter()
            .filter(|line| !line.starts_with("Sweep point"))
            .cloned()
            .collect();
        for point in missing {
            comments.push(format!("Point {point} did not finish and has no block"));
        }
        let suffix = format!("_p{}", first.point.unwrap_or_default());
        let stem = first.stem.strip_suffix(&suffix).unwrap_or(&first.stem);
        let text = Mdif {
            comments: &comments,
            blocks: files
                .iter()
                .map(|(vars, file)| (vars.clone(), file.touchstone()))
                .collect(),
        }
        .write();
        Ok((format!("{stem}.mdf"), text))
    }

    /// What a Touchstone file of output `output`'s S-matrix holds.
    fn network_file(
        &self,
        id: JobId,
        output: OutputId,
        point: Option<usize>,
        options: &TouchstoneOptions,
        program: &str,
    ) -> Result<NetworkFile, StoreError> {
        let StoredSMatrix {
            matrix,
            values,
            frequencies,
            references: own,
        } = self.s_matrix(id, output, point)?;
        let values_at = point.map(|point| {
            let index = self
                .results(id)
                .map(|index| index.points)
                .unwrap_or_default();
            index.get(point).map_or_else(String::new, |values| {
                values
                    .iter()
                    .map(|value| format!("{} = {}", value.parameter, value.value))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
        });
        let spec = self.spec(id)?;
        // A reference that follows its line's impedance over frequency is
        // fixed at its value at the mode frequency: a file has one per port.
        let follows = matrix.reference_impedance_spectrum.is_some();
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
            let to =
                (follows || references != matrix.reference_impedances).then_some(&references[..]);
            let values = convert_each(&values, &own, parameters, to);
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
            let values = convert_each(&values, &own, parameters, None);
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
        if let (Some(point), Some(values)) = (point, &values_at) {
            comments.push(format!("Sweep point {point}: {values}"));
        }
        if parameters == NetworkParameters::S {
            let list: Vec<String> = references.iter().map(|r| format!("{r} Ω")).collect();
            comments.push(format!("Reference impedances: {}", list.join(", ")));
            if follows && options.reference_impedances.is_none() {
                comments.push(
                    "Ports whose reference follows their line impedance over frequency are \
                     renormalized to its value at the mode frequency"
                        .to_owned(),
                );
            }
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
                    |e| match terminal.copy {
                        0 => e.name.clone(),
                        copy => format!("{}, copy {copy}", e.name),
                    }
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
        // A reader can tell a result of a truncated signal by this line.
        let warnings = self
            .results(id)
            .map(|index| index.warnings)
            .unwrap_or_default();
        for warning in warnings
            .iter()
            .filter(|warning| warning.contains(odezva_core::data::part_model::TRUNCATED_RUN))
        {
            comments.push(format!("Warning: {warning}"));
        }

        let stem = match point {
            Some(point) => format!("{}_p{point}", file_stem(&name, "network")),
            None => file_stem(&name, "network"),
        };
        Ok(NetworkFile {
            parameters,
            format: options.format,
            version,
            unit,
            frequencies: frequencies.to_vec(),
            values,
            references,
            comments,
            stem,
            point,
        })
    }

    /// Output `output`'s field or scalar map, in its copy `copy`, as VTK:
    /// its file name, its content type and its bytes. A snapshot is one
    /// file with the phasor's real and imaginary parts; a series a zip of a
    /// `.pvd` and a file per frame. A grid's files are `.vtr`, with the points'
    /// materials when the result has them (−1 where none); a surface's are
    /// `.vtp`, triangles with their values and conductors as cell data.
    pub fn vtk(
        &self,
        id: JobId,
        output: OutputId,
        copy: u32,
        point: Option<usize>,
    ) -> Result<(String, &'static str, Vec<u8>), StoreError> {
        let index = self.results(id)?;
        check_point(&index, point)?;
        let result = index
            .outputs
            .into_iter()
            .find(|result| result.output == output && result.copy == copy && result.point == point)
            .ok_or_else(|| StoreError::Invalid(format!("job {id} has no output {output}")))?;
        let spec = self.spec(id)?;
        let field = spec
            .project
            .outputs()
            .into_iter()
            .find(|entry| entry.id == output)
            .and_then(|entry| match entry.kind {
                OutputKind::FieldMonitor { field, .. } => Some(field),
                _ => None,
            });
        let symbol = match field {
            Some(MonitorField::E) => "E",
            Some(MonitorField::H) => "H",
            Some(MonitorField::PowerFlow) => "S",
            Some(MonitorField::CurrentDensity) => "J",
            Some(MonitorField::ElectricEnergyDensity) => "w_e",
            Some(MonitorField::MagneticEnergyDensity) => "w_m",
            Some(MonitorField::PowerLossDensity) => "p_loss",
            Some(MonitorField::SurfaceCurrent) => "J_s",
            Some(MonitorField::SurfaceCharge) => "rho_s",
            None => "values",
        };
        let owner = Owner::Output(output);
        let load = |array: &ArrayRef| self.dataset(id, &owner, &array.dataset);
        let not_map = || {
            StoreError::Invalid(format!(
                "output {output} of job {id} is no field or scalar map; VTK export takes those"
            ))
        };
        let grid = match &result.data {
            OutputData::FieldSnapshot(data) => &data.grid,
            OutputData::FieldSeries(data) => &data.grid,
            OutputData::ScalarSnapshot(data) => &data.grid,
            OutputData::ScalarSeries(data) => &data.grid,
            _ => return Err(not_map()),
        };
        let reals = |array: &ArrayRef| -> Result<Vec<f64>, StoreError> {
            Ok(load(array)?
                .data
                .real_values()
                .ok_or_else(not_map)?
                .into_owned())
        };
        // A rectilinear grid's axes, or a surface's vertices and cells.
        let (axes, surface, materials) = match grid {
            Grid::Rectilinear { x, y, z, materials } => {
                let axis = |array: &Option<ArrayRef>| match array {
                    Some(array) => reals(array),
                    None => Ok(vec![0.0]),
                };
                (
                    Some([axis(x)?, axis(y)?, axis(z)?]),
                    None,
                    materials.as_ref(),
                )
            }
            Grid::Surface {
                vertices,
                cells,
                materials,
                ..
            } => {
                let corners = load(cells)?.shape.get(1).copied().unwrap_or(3);
                let cells: Vec<usize> = reals(cells)?.iter().map(|&i| i as usize).collect();
                (
                    None,
                    Some((reals(vertices)?, cells, corners)),
                    Some(materials),
                )
            }
            Grid::Points { .. } => {
                return Err(StoreError::Invalid(
                    "VTK export takes grids and surfaces, not scattered points".to_owned(),
                ));
            }
        };
        let points: usize = match (&axes, &surface) {
            (Some(axes), _) => axes.iter().map(Vec::len).product(),
            (None, Some((_, cells, corners))) => cells.len() / corners.max(&1),
            _ => 0,
        };
        let materials: Option<Vec<i32>> = materials
            .map(|array| -> Result<Vec<i32>, StoreError> {
                let values = load(array)?
                    .data
                    .real_values()
                    .ok_or_else(not_map)?
                    .into_owned();
                Ok(values
                    .iter()
                    .map(|&m| if m.is_finite() { m as i32 } else { -1 })
                    .collect())
            })
            .transpose()?;
        let grid = match (&axes, &surface) {
            (Some(axes), _) => VtkMesh::Grid(VtkGrid {
                axes: [&axes[0], &axes[1], &axes[2]],
            }),
            (None, Some((vertices, cells, corners))) => VtkMesh::Surface(VtkSurface {
                vertices,
                cells,
                corners: *corners,
            }),
            _ => return Err(not_map()),
        };
        let extension = grid.extension();
        let with_materials = |mut arrays: Vec<PointArray>| {
            if let Some(materials) = &materials {
                arrays.push(PointArray {
                    name: "material".to_owned(),
                    components: 1,
                    values: PointValues::Int(materials.clone()),
                });
            }
            arrays
        };
        // Real values of `[frames, points]` or `[points]`, of every component given.
        let real = |array: &ArrayRef| -> Result<Vec<f64>, StoreError> {
            Ok(load(array)?
                .data
                .real_values()
                .ok_or_else(not_map)?
                .into_owned())
        };
        let interleave = |components: &[Vec<f64>], frame: usize| {
            let mut out = Vec::with_capacity(points * 3);
            for point in 0..points {
                for component in components {
                    out.push(
                        component
                            .get(frame * points + point)
                            .copied()
                            .unwrap_or(0.0),
                    );
                }
            }
            out
        };
        let stem = file_stem(&result.name, "field");
        match &result.data {
            OutputData::FieldSnapshot(data) => {
                let mut parts = [Vec::new(), Vec::new()];
                for array in [&data.x, &data.y, &data.z] {
                    let values = load(array)?.data;
                    let complex = values.complex_values();
                    let (re, im): (Vec<f64>, Vec<f64>) = match complex {
                        Some(values) => values.iter().map(|c| (c.re, c.im)).unzip(),
                        None => (
                            values.real_values().ok_or_else(not_map)?.into_owned(),
                            vec![0.0; points],
                        ),
                    };
                    parts[0].push(re);
                    parts[1].push(im);
                }
                let (re_name, im_name) = (format!("{symbol}_re"), format!("{symbol}_im"));
                let arrays = with_materials(vec![
                    PointArray {
                        name: re_name.clone(),
                        components: 3,
                        values: PointValues::Float(interleave(&parts[0], 0)),
                    },
                    PointArray {
                        name: im_name,
                        components: 3,
                        values: PointValues::Float(interleave(&parts[1], 0)),
                    },
                ]);
                Ok((
                    format!("{stem}.{extension}"),
                    "application/xml",
                    grid.write(&arrays, Some(&re_name), None),
                ))
            }
            OutputData::ScalarSnapshot(data) => {
                let values = load(&data.values)?.data;
                // A phasor, such as surface charge, in its two parts.
                let arrays = match values.complex_values() {
                    Some(values) => {
                        let (re, im): (Vec<f64>, Vec<f64>) =
                            values.iter().map(|c| (c.re, c.im)).unzip();
                        vec![
                            PointArray {
                                name: format!("{symbol}_re"),
                                components: 1,
                                values: PointValues::Float(re),
                            },
                            PointArray {
                                name: format!("{symbol}_im"),
                                components: 1,
                                values: PointValues::Float(im),
                            },
                        ]
                    }
                    None => vec![PointArray {
                        name: symbol.to_owned(),
                        components: 1,
                        values: PointValues::Float(
                            values.real_values().ok_or_else(not_map)?.into_owned(),
                        ),
                    }],
                };
                Ok((
                    format!("{stem}.{extension}"),
                    "application/xml",
                    grid.write(&with_materials(arrays), None, None),
                ))
            }
            OutputData::FieldSeries(data) => {
                let components = [real(&data.x)?, real(&data.y)?, real(&data.z)?];
                series_zip(
                    &grid,
                    &stem,
                    &real(&data.times)?,
                    |frame| {
                        with_materials(vec![PointArray {
                            name: symbol.to_owned(),
                            components: 3,
                            values: PointValues::Float(interleave(&components, frame)),
                        }])
                    },
                    Some(symbol),
                )
            }
            OutputData::ScalarSeries(data) => {
                let values = real(&data.values)?;
                series_zip(
                    &grid,
                    &stem,
                    &real(&data.times)?,
                    |frame| {
                        with_materials(vec![PointArray {
                            name: symbol.to_owned(),
                            components: 1,
                            values: PointValues::Float(
                                values[frame * points..(frame + 1) * points].to_vec(),
                            ),
                        }])
                    },
                    None,
                )
            }
            _ => Err(not_map()),
        }
    }

    /// Resonances fitted to one of output `output`'s time signals: `dataset`
    /// names it (absent: the output's single time signal), `column` picks a
    /// column of a `[time, terminal]` array. The band defaults to the
    /// frequencies of interest, the window's start to when the last drive
    /// has ended.
    pub fn resonances(
        &self,
        id: JobId,
        output: OutputId,
        request: &ResonanceRequest,
    ) -> Result<Resonances, StoreError> {
        let owner = Owner::Output(output);
        let index = self.results(id)?;
        check_point(&index, request.point)?;
        let point_values = request.point.map(|point| index.points[point].clone());
        let signals: Vec<(ArrayRef, f64, f64, usize)> = index
            .outputs
            .into_iter()
            .filter(|result| result.output == output && result.point == request.point)
            .flat_map(|result| match result.data {
                OutputData::TimeSignal(signal) => {
                    vec![(signal.values, signal.start, signal.step, 1)]
                }
                OutputData::PortSignals(signals) => {
                    let n = signals.terminals.len();
                    vec![
                        (signals.incident, signals.start, signals.step, n),
                        (signals.outgoing, signals.start, signals.step, n),
                    ]
                }
                _ => Vec::new(),
            })
            .collect();
        let missing = |dataset: &str| StoreError::DatasetNotFound {
            job: id,
            owner: owner.clone(),
            dataset: dataset.to_owned(),
        };
        let (array, start, step, columns) = match &request.dataset {
            Some(name) => signals
                .into_iter()
                .find(|(array, ..)| &array.dataset == name)
                .ok_or_else(|| missing(name))?,
            None => {
                let names: Vec<String> = signals
                    .iter()
                    .map(|(array, ..)| format!("'{}'", array.dataset))
                    .collect();
                match signals.as_slice() {
                    [] => {
                        return Err(StoreError::Invalid(format!(
                            "output {output} has no time signal to fit"
                        )));
                    }
                    [single] if single.3 == 1 => single.clone(),
                    _ => {
                        return Err(StoreError::Invalid(format!(
                            "output {output} has several time signals: name one as `dataset`, \
                             of {}",
                            names.join(", ")
                        )));
                    }
                }
            }
        };
        if request.column >= columns {
            return Err(StoreError::Invalid(format!(
                "column {} is out of range: the dataset has {columns}",
                request.column
            )));
        }
        let ArrayData::Real(data) = self.dataset(id, &owner, &array.dataset)?.data else {
            return Err(StoreError::Invalid(format!(
                "'{}' is not a real time signal",
                array.dataset
            )));
        };
        let values: Vec<f64> = data
            .iter()
            .skip(request.column)
            .step_by(columns)
            .copied()
            .collect();

        let mut spec = self.spec(id)?;
        // A point's drives are its own values'.
        if point_values.is_some() {
            spec.values = point_values;
        }
        let model = spec.build_model();
        let project = spec
            .project()
            .map_err(|error| StoreError::Invalid(error.to_string()))?;
        let interest = &model.frequencies_of_interest;
        let band = Span {
            start: request
                .band_start
                .or_else(|| interest.start.constant())
                .unwrap_or(f64::NAN),
            end: request
                .band_end
                .or_else(|| interest.end.constant())
                .unwrap_or(f64::NAN),
        };
        let window_start = request.window_start.unwrap_or_else(|| {
            let longest = model
                .excitations
                .iter()
                .filter_map(|excitation| {
                    Some(
                        Waveform::of_model(&project, &model, excitation.signal)
                            .ok()?
                            .end(),
                    )
                })
                .fold(0.0, f64::max);
            let delay = model
                .setups
                .iter()
                .flat_map(|setup| model.drive_delays(&setup.setup).unwrap_or_default())
                .fold(0.0, f64::max);
            longest + delay
        });
        fit_time_signal(&values, start, step, band, window_start).map_err(StoreError::Invalid)
    }

    /// A dataset as an `.npy` file in f64, checked against the index: the
    /// stored file, or a packed one unpacked.
    pub fn dataset_file(
        &self,
        id: JobId,
        owner: &Owner,
        dataset: &str,
    ) -> Result<Vec<u8>, StoreError> {
        let array = self.dataset_ref(id, owner, dataset)?;
        if array.encoding.is_none() {
            return Ok(fs::read(self.local(id, owner, &array)?)?);
        }
        let stored = self.dataset(id, owner, dataset)?;
        let mut bytes = Vec::new();
        npy::write(&mut bytes, &stored.shape, &stored.data)?;
        Ok(bytes)
    }

    /// Frames `start` to `start + count` of a stored array along its first
    /// axis, as an `.npy` file of their own.
    pub fn dataset_frames(
        &self,
        id: JobId,
        owner: &Owner,
        dataset: &str,
        start: usize,
        count: usize,
    ) -> Result<Vec<u8>, StoreError> {
        let array = self.dataset_ref(id, owner, dataset)?;
        let Some((&frames, frame_shape)) = array.shape.split_first() else {
            return Err(StoreError::Invalid(format!(
                "dataset '{dataset}' has no frames: it is a single value"
            )));
        };
        let end = start.checked_add(count).filter(|&end| end <= frames);
        let Some(end) = end.filter(|_| count > 0) else {
            return Err(StoreError::Invalid(format!(
                "frames {start} to {} are not within the {frames} of dataset '{dataset}'",
                start.saturating_add(count)
            )));
        };
        let width = match array.dtype {
            Dtype::Real => 8,
            Dtype::Complex => 16,
        };
        let frame = frame_shape.iter().product::<usize>();
        let mut source = Source::open(&self.local(id, owner, &array)?, &array)?;
        source.skip(start * frame)?;
        let shape: Vec<usize> = std::iter::once(end - start)
            .chain(frame_shape.iter().copied())
            .collect();
        let mut bytes = npy::preamble(array.dtype, &shape)?;
        bytes.reserve((end - start) * frame * width);
        let mut scratch = Vec::new();
        source.read((end - start) * frame, &mut scratch, |_, value| {
            bytes.extend_from_slice(&value.re.to_le_bytes());
            if array.dtype == Dtype::Complex {
                bytes.extend_from_slice(&value.im.to_le_bytes());
            }
        })?;
        Ok(bytes)
    }

    /// Each stored array's smallest and largest value (a complex one's
    /// largest modulus, with 0 as its smallest), and the largest magnitude
    /// of the vector they form point by point, when they share a shape.
    pub fn extent(
        &self,
        id: JobId,
        owner: &Owner,
        datasets: &[String],
    ) -> Result<Extent, StoreError> {
        const CHUNK: usize = 1 << 16;
        let arrays = datasets
            .iter()
            .map(|dataset| self.dataset_ref(id, owner, dataset))
            .collect::<Result<Vec<_>, _>>()?;
        let shared = arrays.windows(2).all(|pair| pair[0].shape == pair[1].shape);
        let mut files = Vec::with_capacity(arrays.len());
        for array in &arrays {
            files.push(Source::open(&self.local(id, owner, array)?, array)?);
        }
        let mut ranges = vec![Range::empty(); arrays.len()];
        let mut histograms: Vec<Histogram> = arrays.iter().map(|_| Histogram::new()).collect();
        let mut magnitudes = Histogram::new();
        let mut magnitude: f64 = 0.0;
        let mut bytes = vec![0u8; CHUNK * 16];
        let mut squares = vec![0.0; CHUNK];
        let mut remaining = arrays
            .first()
            .map_or(0, |array| array.shape.iter().product());
        if !shared {
            // Each array on its own, with no magnitude.
            for (((array, file), range), histogram) in arrays
                .iter()
                .zip(&mut files)
                .zip(&mut ranges)
                .zip(&mut histograms)
            {
                let mut left: usize = array.shape.iter().product();
                while left > 0 {
                    let n = left.min(CHUNK);
                    file.read(n, &mut bytes, |_, value| {
                        range.include(value, array.dtype, histogram)
                    })?;
                    left -= n;
                }
            }
            return Ok(Extent {
                datasets: finished(ranges, &histograms),
                magnitude: None,
                magnitude_p99: None,
            });
        }
        while remaining > 0 {
            let n = remaining.min(CHUNK);
            squares[..n].fill(0.0);
            for (((array, file), range), histogram) in arrays
                .iter()
                .zip(&mut files)
                .zip(&mut ranges)
                .zip(&mut histograms)
            {
                file.read(n, &mut bytes, |i, value| {
                    range.include(value, array.dtype, histogram);
                    squares[i] += value.re * value.re + value.im * value.im;
                })?;
            }
            for &square in &squares[..n] {
                magnitude = magnitude.max(square);
                magnitudes.include(square.sqrt());
            }
            remaining -= n;
        }
        let magnitude = magnitude.sqrt();
        Ok(Extent {
            datasets: finished(ranges, &histograms),
            magnitude: Some(magnitude),
            magnitude_p99: Some(magnitudes.p99(magnitude)),
        })
    }

    /// Only for owners and datasets found in the index.
    /// Where an array's file is here: with its job, with the part that
    /// keeps it, or, for a part on another job service, a copy fetched from
    /// there when first read.
    fn local(&self, id: JobId, owner: &Owner, array: &ArrayRef) -> Result<PathBuf, StoreError> {
        let Some(Location {
            job,
            service: Some(service),
            dataset,
        }) = &array.location
        else {
            return Ok(self.dataset_path(id, owner, array));
        };
        let here = ArrayRef {
            location: None,
            ..array.clone()
        };
        let path = self.dataset_path(id, owner, &here);
        if path.is_file() {
            return Ok(path);
        }
        let peers = self.peers.as_ref().ok_or_else(|| {
            StoreError::Remote(format!("dataset '{}' is kept by {service}", array.dataset))
        })?;
        let bytes = peers
            .npy(&dataset_url(
                service,
                *job,
                owner,
                dataset.as_deref().unwrap_or(&array.dataset),
            ))
            .map_err(StoreError::Remote)?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let temporary = path.with_extension("part");
        fs::write(&temporary, &bytes)?;
        fs::rename(&temporary, &path)?;
        Ok(path)
    }

    /// Where an array is, with its job or with the part on this service
    /// that keeps it.
    pub(crate) fn dataset_path(&self, id: JobId, owner: &Owner, array: &ArrayRef) -> PathBuf {
        let (id, name) = match &array.location {
            Some(Location {
                job,
                service: None,
                dataset,
            }) => (*job, dataset.as_ref()),
            _ => (id, None),
        };
        let data = self.dir(id).join("data");
        let dir = match owner {
            Owner::Output(output) => data.join(output.to_string()),
            Owner::Diagnostic(diagnostic) => data.join("diagnostics").join(diagnostic),
        };
        match name {
            // Kept by a part under its own name.
            Some(name) => dir.join(
                ArrayRef {
                    dataset: name.clone(),
                    ..array.clone()
                }
                .file_name(),
            ),
            None => dir.join(array.file_name()),
        }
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

/// That a sweep job's result is asked for by its point, and only a sweep
/// job's.
fn check_point(index: &Results<ArrayRef>, point: Option<usize>) -> Result<(), StoreError> {
    match (index.points.len(), point) {
        (0, None) => Ok(()),
        (0, Some(_)) => Err(StoreError::Invalid(
            "only a sweep job's results have points".into(),
        )),
        (_, None) => Err(StoreError::Invalid(
            "a sweep job has one result per point; name the point".into(),
        )),
        (count, Some(point)) if point >= count => {
            Err(StoreError::Invalid(format!("the sweep has {count} points")))
        }
        _ => Ok(()),
    }
}

/// Where a job service serves a dataset as an `.npy` file.
pub fn dataset_url(service: &str, job: JobId, owner: &Owner, dataset: &str) -> String {
    match owner {
        Owner::Output(output) => format!("{service}/api/jobs/{job}/results/{output}/{dataset}"),
        Owner::Diagnostic(diagnostic) => {
            format!("{service}/api/jobs/{job}/diagnostics/{diagnostic}/{dataset}")
        }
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
/// Writes `value` to `path` through a temporary file of its own, so that
/// threads writing one file at once each replace it whole.
fn write_json(path: &Path, value: &impl serde::Serialize) -> Result<(), StoreError> {
    let temporary = path.with_extension(format!("{}.json.tmp", uuid::Uuid::new_v4().simple()));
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

/// What to fit resonances to; see [`JobStore::resonances`].
#[derive(Debug, Clone, Default)]
pub struct ResonanceRequest {
    pub dataset: Option<String>,
    pub column: usize,
    /// Hz.
    pub band_start: Option<f64>,
    /// Hz.
    pub band_end: Option<f64>,
    /// s.
    pub window_start: Option<f64>,
    /// In a sweep job, the point whose signal is fitted.
    pub point: Option<usize>,
}

/// S-matrices (`[frequency, n, n]`) referred to `references` as power waves
/// referred to `loads` (`[frequency, n]`); a NaN load keeps its reference.
pub(crate) fn to_loads(
    values: &[Complex],
    references: &[Vec<f64>],
    loads: &[Complex],
    n: usize,
) -> Vec<Complex> {
    values
        .chunks(n * n)
        .zip(references)
        .zip(loads.chunks(n.max(1)))
        .flat_map(|((s, reference), load)| {
            let load: Vec<Complex> = load
                .iter()
                .zip(reference)
                .map(|(z, &r)| {
                    if z.re.is_finite() {
                        *z
                    } else {
                        Complex::new(r, 0.0)
                    }
                })
                .collect();
            power_waves(s, reference, &load)
        })
        .collect()
}

struct StoredSMatrix {
    matrix: SMatrix<ArrayRef>,
    values: Vec<Complex>,
    /// Hz.
    frequencies: Vec<f64>,
    /// Ω, per frequency the reference impedances its values are referred
    /// to: the matrix's own, or its spectrum where one follows its line.
    references: Vec<Vec<f64>>,
}

/// `given` checked against `count` terminals; one value stands for every
/// terminal.
/// As [`impedances`], for complex ones: real parts above 0.
fn complex_impedances(
    given: Option<&[Complex]>,
    count: usize,
) -> Result<Option<Vec<Complex>>, StoreError> {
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
    if let Some(bad) = impedances
        .iter()
        .find(|z| !(z.re.is_finite() && z.im.is_finite() && z.re > 0.0))
    {
        return Err(StoreError::Invalid(format!(
            "reference impedance {} {:+} j Ω needs a positive real part",
            bad.re, bad.im
        )));
    }
    Ok(Some(impedances))
}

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

/// `name` as a file name's stem, characters other systems may refuse made
/// `_`; `fallback` when nothing is left.
/// What a Touchstone file or an MDIF block of one S-matrix holds.
struct NetworkFile {
    parameters: NetworkParameters,
    format: TouchstoneFormat,
    version: TouchstoneVersion,
    unit: FrequencyUnit,
    frequencies: Vec<f64>,
    values: Vec<Complex>,
    references: Vec<f64>,
    comments: Vec<String>,
    /// The file name without its extension, `S_p3` for a sweep's point 3.
    stem: String,
    point: Option<usize>,
}

impl NetworkFile {
    fn touchstone(&self) -> Touchstone<'_> {
        Touchstone {
            parameters: self.parameters,
            format: self.format,
            version: self.version,
            unit: self.unit,
            frequencies: &self.frequencies,
            values: &self.values,
            references: &self.references,
            comments: &self.comments,
        }
    }
}

/// A sweep point's parameter values for MDIF: each as the point's project
/// evaluates it, in project units, else as written.
fn point_vars(spec: &JobSpec, values: &[crate::jobs::ParameterValue]) -> Vec<(String, VarValue)> {
    let mut point = spec.clone_spec();
    point.values = Some(values.to_vec());
    let project = point.project().ok();
    values
        .iter()
        .map(|value| {
            let evaluated = project.as_ref().and_then(|project| {
                let engine = project.expressions();
                let parameter = engine.parameter(engine.parameter_id(&value.parameter)?)?;
                engine
                    .expression(parameter.expression_id())?
                    .evaluation()?
                    .ok()
            });
            let var = match evaluated {
                Some(number) => VarValue::Number(number),
                None => VarValue::Text(value.value.clone()),
            };
            (value.parameter.clone(), var)
        })
        .collect()
}

fn file_stem(name: &str, fallback: &str) -> String {
    let stem: String = name
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' | '.' => c,
            _ => '_',
        })
        .collect();
    if stem.is_empty() {
        fallback.to_owned()
    } else {
        stem
    }
}

/// A series as a zip of a `.vtr` per frame, `frames` giving each one's
/// arrays, and a `.pvd` collection of them at `times`, s.
fn series_zip(
    grid: &VtkMesh,
    stem: &str,
    times: &[f64],
    frames: impl Fn(usize) -> Vec<PointArray>,
    vectors: Option<&str>,
) -> Result<(String, &'static str, Vec<u8>), StoreError> {
    let mut files = Vec::with_capacity(times.len() + 1);
    let mut listed = Vec::with_capacity(times.len());
    for (frame, &time) in times.iter().enumerate() {
        let name = format!("{stem}_{frame:05}.{}", grid.extension());
        files.push((
            name.clone(),
            grid.write(&frames(frame), vectors, Some(time)),
        ));
        listed.push((time, name));
    }
    files.push((format!("{stem}.pvd"), vtk::collection(&listed).into_bytes()));
    let zip = vtk::zip(&files).map_err(|why| StoreError::Invalid(why.to_owned()))?;
    Ok((format!("{stem}.zip"), "application/zip", zip))
}

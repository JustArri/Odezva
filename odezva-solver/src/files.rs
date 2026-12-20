//! Results as files: each array as `<dataset>.npy`, laid out as the job
//! store keeps them, so a solver process can write a job's arrays where the
//! store reads them and send back only the index.
//!
//! ```text
//! <dir>/
//! ├── <output id>/<dataset>.npy
//! └── diagnostics/<diagnostic id>/<dataset>.npy
//! ```

use crate::jobs::{
    npy,
    results::{Array, ArrayData, ArrayRef, OutputResult, Results, dataset_name},
};
use std::{
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::Path,
};

/// Writes every array of `results` under `dir`, which it empties first, and
/// returns the index.
pub fn write_results(dir: &Path, results: Results<Array>) -> io::Result<Results<ArrayRef>> {
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    fs::create_dir_all(dir)?;
    let mut outputs = Vec::with_capacity(results.outputs.len());
    for result in results.outputs {
        let output_dir = dir.join(result.output.to_string());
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
        outputs.push(OutputResult {
            output: result.output,
            name: result.name,
            copy: result.copy,
            terminal: result.terminal,
            point: result.point,
            data,
        });
    }
    let mut diagnostics = Vec::with_capacity(results.diagnostics.len());
    for result in results.diagnostics {
        let diagnostic_dir = dir.join("diagnostics").join(&result.id);
        fs::create_dir_all(&diagnostic_dir)?;
        let terminal = result.terminal;
        diagnostics.push(result.map(|name, array| {
            write_array(&diagnostic_dir, dataset_name(terminal, name), array)
        })?);
    }
    Ok(Results {
        outputs,
        diagnostics,
        warnings: results.warnings,
        points: results.points,
    })
}

/// Writes `array` as `<dir>/<dataset>.npy`, or `.odz` when packed, and
/// returns its index entry.
fn write_array(dir: &Path, dataset: String, array: Array) -> io::Result<ArrayRef> {
    let entry = ArrayRef {
        dataset,
        dtype: array.data.dtype(),
        encoding: match &array.data {
            ArrayData::Packed(packed) => Some(packed.encoding),
            _ => None,
        },
        shape: array.shape,
        unit: array.unit,
        location: None,
    };
    let path = dir.join(entry.file_name());
    match array.data {
        // A spilled one's file moves here.
        ArrayData::Packed(packed) => packed.save(&path, &entry.shape)?,
        data => {
            let mut file = BufWriter::new(File::create(path)?);
            npy::write(&mut file, &entry.shape, &data)?;
            file.flush()?;
        }
    }
    Ok(entry)
}

//! Joining the parts of a job split by band: each part solved a slice of
//! the frequencies, and every spectrum of the whole job is theirs one after
//! another. See `book/src/design/split-jobs.md`, "Band parts".

use super::results::{
    ActiveSParameters, Array, ArrayData, EnergyBalance, OutputData, SMatrix, Spectrum,
};

/// Whether an output's results are spectra over the frequencies, which
/// [`join_bands`] joins.
pub fn joins_by_band<A>(data: &OutputData<A>) -> bool {
    matches!(
        data,
        OutputData::SMatrix(_)
            | OutputData::Spectrum(_)
            | OutputData::ActiveSParameters(_)
            | OutputData::EnergyBalance(_)
    )
}

/// The frequency an output's results hold, for those taken at one: the
/// part whose slice holds it gives them.
pub fn single_frequency<A>(data: &OutputData<A>) -> Option<f64> {
    match data {
        OutputData::FieldSnapshot(data) => Some(data.frequency),
        OutputData::ScalarSnapshot(data) => Some(data.frequency),
        OutputData::FarField(data) => Some(data.frequency),
        _ => None,
    }
}

/// One output's spectra from every part, in the order of their slices,
/// joined into the whole job's; and what was left out, if anything. The
/// parts must agree on everything but their frequencies.
pub fn join_bands(
    parts: &[OutputData<Array>],
) -> Result<(OutputData<Array>, Option<String>), String> {
    let mut note = None;
    let data = match &parts[0] {
        OutputData::Spectrum(_) => {
            let all: Vec<&Spectrum<Array>> = each(parts, |data| match data {
                OutputData::Spectrum(data) => Some(data),
                _ => None,
            })?;
            OutputData::Spectrum(Spectrum {
                frequencies: join(all.iter().map(|data| &data.frequencies), 0)?,
                values: join(all.iter().map(|data| &data.values), 0)?,
            })
        }
        OutputData::ActiveSParameters(first) => {
            let all: Vec<&ActiveSParameters<Array>> = each(parts, |data| match data {
                OutputData::ActiveSParameters(data) => Some(data),
                _ => None,
            })?;
            OutputData::ActiveSParameters(ActiveSParameters {
                terminals: first.terminals.clone(),
                reference_impedances: first.reference_impedances.clone(),
                frequencies: join(all.iter().map(|data| &data.frequencies), 0)?,
                incident: join(all.iter().map(|data| &data.incident), 0)?,
                outgoing: join(all.iter().map(|data| &data.outgoing), 0)?,
                driven: first.driven.clone(),
                values: join(all.iter().map(|data| &data.values), 0)?,
                impedances: join(all.iter().map(|data| &data.impedances), 0)?,
            })
        }
        OutputData::SMatrix(first) => {
            let all: Vec<&SMatrix<Array>> = each(parts, |data| match data {
                OutputData::SMatrix(data) => Some(data),
                _ => None,
            })?;
            if first.conversion.is_some() {
                note = Some("its conversion is left out: each part has its own".to_owned());
            }
            OutputData::SMatrix(SMatrix {
                terminals: first.terminals.clone(),
                reference_impedances: first.reference_impedances.clone(),
                frequencies: join(all.iter().map(|data| &data.frequencies), 0)?,
                values: join(all.iter().map(|data| &data.values), 0)?,
                conversion: None,
                wave_impedances: first.wave_impedances.clone(),
                reference_phases: optional(
                    all.iter().map(|data| data.reference_phases.as_ref()),
                    0,
                )?,
                cutoff_frequencies: first.cutoff_frequencies.clone(),
                line_impedances: optional(all.iter().map(|data| data.line_impedances.as_ref()), 0)?,
                reference_impedance_spectrum: optional(
                    all.iter()
                        .map(|data| data.reference_impedance_spectrum.as_ref()),
                    0,
                )?,
                load_impedances: optional(all.iter().map(|data| data.load_impedances.as_ref()), 0)?,
                driven: first.driven.clone(),
            })
        }
        OutputData::EnergyBalance(first) => {
            let all: Vec<&EnergyBalance<Array>> = each(parts, |data| match data {
                OutputData::EnergyBalance(data) => Some(data),
                _ => None,
            })?;
            if first.totals.is_some() {
                note = Some(
                    "its totals over the run are left out: each part ran its own pulse".to_owned(),
                );
            }
            let along = |pick: fn(&EnergyBalance<Array>) -> &Array, axis: usize| {
                join(all.iter().map(|data| pick(data)), axis)
            };
            let maybe = |pick: fn(&EnergyBalance<Array>) -> Option<&Array>, axis: usize| {
                optional(all.iter().map(|data| pick(data)), axis)
            };
            OutputData::EnergyBalance(EnergyBalance {
                frequencies: along(|data| &data.frequencies, 0)?,
                incident: along(|data| &data.incident, 0)?,
                port_terminals: first.port_terminals.clone(),
                ports: along(|data| &data.ports, 1)?,
                face_names: first.face_names.clone(),
                faces: along(|data| &data.faces, 1)?,
                material_ids: first.material_ids.clone(),
                materials: along(|data| &data.materials, 1)?,
                element_ids: first.element_ids.clone(),
                elements: maybe(|data| data.elements.as_ref(), 1)?,
                other_mode_ports: first.other_mode_ports.clone(),
                other_modes: maybe(|data| data.other_modes.as_ref(), 1)?,
                scattered: maybe(|data| data.scattered.as_ref(), 0)?,
                intensity: maybe(|data| data.intensity.as_ref(), 0)?,
                residual: along(|data| &data.residual, 0)?,
                radiation_efficiency: maybe(|data| data.radiation_efficiency.as_ref(), 0)?,
                total_efficiency: maybe(|data| data.total_efficiency.as_ref(), 0)?,
                totals: None,
            })
        }
        _ => return Err("only spectra are joined by band".into()),
    };
    Ok((data, note))
}

/// Every part's data of one kind.
fn each<'a, T>(
    parts: &'a [OutputData<Array>],
    pick: impl Fn(&'a OutputData<Array>) -> Option<&'a T>,
) -> Result<Vec<&'a T>, String> {
    parts
        .iter()
        .map(|data| pick(data).ok_or_else(|| "the parts' results differ in kind".to_owned()))
        .collect()
}

/// Arrays present in every part or in none.
fn optional<'a>(
    arrays: impl Iterator<Item = Option<&'a Array>>,
    axis: usize,
) -> Result<Option<Array>, String> {
    let arrays: Vec<Option<&Array>> = arrays.collect();
    if arrays.iter().all(Option::is_none) {
        return Ok(None);
    }
    let all: Option<Vec<&Array>> = arrays.into_iter().collect();
    let all = all.ok_or("an array is in some parts' results and not others")?;
    join(all.into_iter(), axis).map(Some)
}

/// Arrays joined along `axis`, the frequencies', their other axes alike.
fn join<'a>(arrays: impl Iterator<Item = &'a Array>, axis: usize) -> Result<Array, String> {
    let arrays: Vec<&Array> = arrays.collect();
    let first = arrays[0];
    let shape = &first.shape;
    if axis >= shape.len() {
        return Err(format!("an array of shape {shape:?} has no axis {axis}"));
    }
    for array in &arrays {
        let alike = array.shape.len() == shape.len()
            && (0..shape.len()).all(|a| a == axis || array.shape[a] == shape[a]);
        if !alike || array.unit != first.unit {
            return Err(format!(
                "the parts' arrays differ beyond their frequencies: {:?} and {:?}",
                shape, array.shape
            ));
        }
    }
    let outer: usize = shape[..axis].iter().product();
    let inner: usize = shape[axis + 1..].iter().product();
    let mut joined = shape.clone();
    joined[axis] = arrays.iter().map(|array| array.shape[axis]).sum();
    fn blocks<T: Copy>(
        parts: &[(std::borrow::Cow<'_, [T]>, usize)],
        outer: usize,
        inner: usize,
    ) -> Vec<T> {
        let mut values = Vec::new();
        for o in 0..outer {
            for (part, length) in parts {
                let block = length * inner;
                values.extend_from_slice(&part[o * block..(o + 1) * block]);
            }
        }
        values
    }
    let data = if first.data.complex_values().is_some() {
        let parts = arrays
            .iter()
            .map(|array| {
                let values = array
                    .data
                    .complex_values()
                    .ok_or("the parts' arrays differ in kind")?;
                Ok((values, array.shape[axis]))
            })
            .collect::<Result<Vec<_>, String>>()?;
        ArrayData::Complex(blocks(&parts, outer, inner))
    } else {
        let parts = arrays
            .iter()
            .map(|array| {
                let values = array
                    .data
                    .real_values()
                    .ok_or("the parts' arrays differ in kind")?;
                Ok((values, array.shape[axis]))
            })
            .collect::<Result<Vec<_>, String>>()?;
        ArrayData::Real(blocks(&parts, outer, inner))
    };
    Ok(Array {
        shape: joined,
        unit: first.unit.clone(),
        data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::results::Complex;

    fn real(shape: &[usize], values: &[f64]) -> Array {
        Array {
            shape: shape.to_vec(),
            unit: "W".into(),
            data: ArrayData::Real(values.to_vec()),
        }
    }

    #[test]
    fn arrays_join_along_their_frequencies_axis() {
        // [rows, frequencies]: two rows, 2 then 1 frequencies.
        let a = real(&[2, 2], &[1.0, 2.0, 10.0, 20.0]);
        let b = real(&[2, 1], &[3.0, 30.0]);
        let joined = join([&a, &b].into_iter(), 1).unwrap();
        assert_eq!(joined.shape, vec![2, 3]);
        assert_eq!(
            joined.data.real_values().unwrap().to_vec(),
            vec![1.0, 2.0, 3.0, 10.0, 20.0, 30.0]
        );
        let complex = |values: &[f64]| Array {
            shape: vec![values.len(), 1],
            unit: String::new(),
            data: ArrayData::Complex(values.iter().map(|&v| Complex::new(v, -v)).collect()),
        };
        let joined = join([&complex(&[1.0]), &complex(&[2.0, 3.0])].into_iter(), 0).unwrap();
        assert_eq!(joined.shape, vec![3, 1]);
        assert_eq!(
            joined.data.complex_values().unwrap()[2],
            Complex::new(3.0, -3.0)
        );
        assert!(join([&a, &real(&[3, 1], &[0.0; 3])].into_iter(), 1).is_err());
    }
}

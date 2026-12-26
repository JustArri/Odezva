//! The material map: what the solver will see, colored. For each point of a
//! uniform grid over the domain, the material there and its color, at each
//! preview time when a color depends on `$t`. Views draw it behind the
//! geometry, so a varying color shows how its material varies.

use crate::{
    Real,
    api_error::ErrorCode,
    data::{
        domain::Dimension,
        field::{FieldSet, Quantity},
        geometry::Point,
        material::{MaterialColor, MaterialId, wraps},
        model::{IssueCode, IssueTarget, Model, ModelIssue},
        project::Project,
    },
    expressions::{
        engine::ExpressionValue,
        runtime::{Coordinate, ExpressionRuntime},
    },
    jobs::results::{Array, Grid},
    waveform::Waveform,
};
use serde::{Deserialize, Serialize};

/// Sample points along z in 1D.
pub const POINTS_1D: usize = 512;
/// Frames when a color depends on `$t`, unless asked for others.
pub const FRAMES: usize = 100;
/// The most frames a map may have.
pub const MAX_FRAMES: usize = 1000;

const C_0: Real = 299_792_458.0;

/// A sampled material map of the model.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialMap {
    /// The model revision it was sampled from.
    pub revision: u64,
    /// The sample points: cell centers of a uniform grid over the domain's
    /// extent, padding included, m.
    pub grid: Grid<Array>,
    /// The material at each point, in the grid's shape.
    pub materials: Vec<MaterialId>,
    /// The frames' times, s; absent when no color depends on `$t`.
    pub times: Option<Vec<Real>>,
    /// RGBA bytes, base64: `[times?, …the grid's shape, 4]`.
    pub colors: String,
    /// Color channels that left 0 to 1 somewhere, drawn clamped.
    pub warnings: Vec<ModelIssue>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MapError {
    #[error("the model has not been built yet")]
    NoModel,
    #[error("the domain has no extent; see the model's issues")]
    NoExtent,
    #[error("material maps are 1D only for now")]
    Dimension,
    #[error("the preview span must be finite with its start below its end")]
    Span,
    #[error("a map has 2 to {MAX_FRAMES} frames")]
    Frames,
}

impl MapError {
    pub fn code(&self) -> ErrorCode {
        match self {
            MapError::NoModel | MapError::NoExtent => ErrorCode::NoModel,
            MapError::Dimension => ErrorCode::Unsupported,
            MapError::Span | MapError::Frames => ErrorCode::InvalidRequest,
        }
    }
}

/// What a client asks of a map, as a query.
#[cfg_attr(feature = "openapi", derive(utoipa::IntoParams))]
#[cfg_attr(feature = "openapi", into_params(parameter_in = Query))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MapQuery {
    /// Start of the preview span, in the project's time unit; 0 by default.
    pub start: Option<Real>,
    /// End of the preview span, in the project's time unit; by default when
    /// the longest signal ends plus one transit of the domain at c.
    pub end: Option<Real>,
    /// Frames over the span, 2 to 1000; 100 by default.
    pub frames: Option<usize>,
}

/// Samples the project's model as `query` asks, in the project's units.
pub fn query_map(project: &Project, query: &MapQuery) -> Result<MaterialMap, MapError> {
    let span = match (query.start, query.end) {
        (None, None) => None,
        (start, end) => {
            let scale = project.units().si_factor(Quantity::Time);
            let default = project
                .model()
                .map(|model| default_span(project, model))
                .unwrap_or((0.0, 0.0));
            Some((
                start.map_or(default.0, |start| start * scale),
                end.map_or(default.1, |end| end * scale),
            ))
        }
    };
    material_map(project, span, query.frames)
}

/// The default preview span, s: from 0 until the longest signal ends plus
/// one transit of the domain at c, about as long as a run with it lasts.
pub fn default_span(project: &Project, model: &Model) -> (Real, Real) {
    let signal_end = model
        .excitations
        .iter()
        .filter_map(|excitation| Waveform::of_model(project, model, excitation.signal).ok())
        .map(|waveform| waveform.end())
        .fold(0.0, Real::max);
    let transit = model
        .domain
        .extent
        .as_ref()
        .and_then(|extent| Some(extent.max.z? - extent.min.z?))
        .unwrap_or(0.0)
        / C_0;
    let end = signal_end + transit;
    (0.0, if end > 0.0 { end } else { 1e-9 })
}

/// Samples the project's model. `span` is the preview span in SI, by default
/// [`default_span`], and `frames` how many times it is sampled at, by
/// default [`FRAMES`]; both matter only when a color depends on `$t`.
pub fn material_map(
    project: &Project,
    span: Option<(Real, Real)>,
    frames: Option<usize>,
) -> Result<MaterialMap, MapError> {
    let frames = frames.unwrap_or(FRAMES);
    if !(2..=MAX_FRAMES).contains(&frames) {
        return Err(MapError::Frames);
    }
    let model = project.model().ok_or(MapError::NoModel)?;
    if model.domain.dimension != Dimension::One {
        return Err(MapError::Dimension);
    }
    let extent = model.domain.extent.as_ref().ok_or(MapError::NoExtent)?;
    let (Some(start), Some(end)) = (extent.min.z, extent.max.z) else {
        return Err(MapError::NoExtent);
    };
    let (from, to) = span.unwrap_or_else(|| default_span(project, model));
    if !(from.is_finite() && to.is_finite() && from < to) {
        return Err(MapError::Span);
    }

    let step = (end - start) / POINTS_1D as Real;
    let z: Vec<Real> = (0..POINTS_1D)
        .map(|i| start + (i as Real + 0.5) * step)
        .collect();
    let materials: Vec<MaterialId> = z.iter().map(|&z| material_at(model, z)).collect();

    let colors = Colors::new(project, model, &materials, &z);
    let times = colors.timed.then(|| {
        (0..frames)
            .map(|frame| from + (to - from) * frame as Real / (frames - 1) as Real)
            .collect::<Vec<_>>()
    });
    let mut sampler = colors;
    let mut bytes = Vec::with_capacity(z.len() * 4 * times.as_ref().map_or(1, Vec::len));
    for &time in times.as_deref().unwrap_or(&[0.0]) {
        sampler.frame(time, &materials, &mut bytes);
    }

    Ok(MaterialMap {
        revision: model.revision,
        grid: Grid::Rectilinear {
            x: None,
            y: None,
            z: Some(Array::real("m", z)),
            materials: None,
        },
        materials,
        times,
        colors: base64(&bytes),
        warnings: sampler.warnings(),
    })
}

/// The material the solvers see at `z`: the last enabled object there in
/// the model's order (the tree's), else the background.
fn material_at(model: &Model, z: Real) -> MaterialId {
    let point = Point::z(z);
    model
        .geometry
        .iter()
        .rev()
        .find(|object| {
            object
                .outline(Dimension::One)
                .is_some_and(|outline| outline.contains(&point))
        })
        .map_or(model.domain.background, |object| object.material)
}

/// One material's color channels: constant SI values, or the runtime
/// output that gives them per point.
enum Channel {
    Constant(Real),
    Varying { output: usize, scale: Real },
}

struct MaterialColors {
    id: MaterialId,
    name: String,
    color: MaterialColor<ExpressionValue>,
    channels: Vec<Channel>,
}

/// How far a clamped channel strayed, for the warnings.
struct Stray {
    material: usize,
    channel: usize,
    min: Real,
    max: Real,
}

struct Colors {
    materials: Vec<MaterialColors>,
    runtime: Option<ExpressionRuntime>,
    /// Runtime outputs, per output per point, for the current frame.
    values: Vec<Vec<Real>>,
    time_scale: Real,
    timed: bool,
    strays: Vec<Stray>,
}

impl Colors {
    fn new(project: &Project, model: &Model, used: &[MaterialId], z: &[Real]) -> Self {
        let units = project.units();
        let definition = project.definition();
        let mut ids = Vec::new();
        let mut timed = false;
        let mut materials = Vec::new();
        for material in &model.materials {
            if !used.contains(&material.id) {
                continue;
            }
            let Some(stored) = definition.materials().get(material.id) else {
                continue;
            };
            let stored = stored.preview_color().fields();
            let channels = material
                .preview_color
                .fields()
                .into_iter()
                .zip(stored)
                .map(|((_, spec, value), (_, _, field))| match value {
                    ExpressionValue::Varying { variables, .. } => {
                        timed |= variables.time;
                        ids.push(field.expression_id());
                        Channel::Varying {
                            output: ids.len() - 1,
                            scale: units.si_factor(spec.quantity),
                        }
                    }
                    ExpressionValue::Value { value } => Channel::Constant(*value),
                    // No value: drawn as the preview draws it.
                    _ if spec.name == "a" => Channel::Constant(1.0),
                    _ => Channel::Constant(0.0),
                })
                .collect();
            materials.push(MaterialColors {
                id: material.id,
                name: material.name.clone(),
                color: material.preview_color.clone(),
                channels,
            });
        }

        // The runtime takes coordinates in project units.
        let length = units.si_factor(Quantity::Length);
        let coordinates = z.iter().map(|&z| Coordinate::new(0.0, 0.0, z / length));
        let runtime = (!ids.is_empty())
            .then(|| {
                let colors = definition.materials().color_engine(project.expressions());
                ExpressionRuntime::new(&colors, ids.clone(), coordinates).ok()
            })
            .flatten();
        Self {
            values: vec![vec![0.0; z.len()]; ids.len()],
            materials,
            runtime,
            time_scale: 1.0 / units.si_factor(Quantity::Time),
            timed,
            strays: Vec::new(),
        }
    }

    /// Appends the RGBA bytes of every point at `time`, s.
    fn frame(&mut self, time: Real, at: &[MaterialId], bytes: &mut Vec<u8>) {
        let evaluated = match &mut self.runtime {
            Some(runtime) => runtime.evaluate_all(time * self.time_scale).is_ok(),
            None => false,
        };
        if let Some(runtime) = &self.runtime {
            for (output, values) in self.values.iter_mut().enumerate() {
                if !evaluated || runtime.fill_output(output, values).is_err() {
                    values.fill(Real::NAN);
                }
            }
        }

        for (point, id) in at.iter().enumerate() {
            let Some(index) = self
                .materials
                .iter()
                .position(|material| material.id == *id)
            else {
                bytes.extend([0, 0, 0, 0]);
                continue;
            };
            let material = &self.materials[index];
            let mut channels = material.channels.iter().map(|channel| match channel {
                Channel::Constant(value) => *value,
                Channel::Varying { output, scale } => self.values[*output][point] * scale,
            });
            let color = material
                .color
                .clone()
                .map(&mut |_, _| channels.next().unwrap_or(0.0));

            for (channel, (_, spec, value)) in color.fields().into_iter().enumerate() {
                let varying = matches!(material.channels[channel], Channel::Varying { .. });
                if !varying || wraps(spec) || (0.0..=1.0).contains(value) || value.is_nan() {
                    continue;
                }
                match self
                    .strays
                    .iter_mut()
                    .find(|stray| stray.material == index && stray.channel == channel)
                {
                    Some(stray) => {
                        stray.min = stray.min.min(*value);
                        stray.max = stray.max.max(*value);
                    }
                    None => self.strays.push(Stray {
                        material: index,
                        channel,
                        min: *value,
                        max: *value,
                    }),
                }
            }

            let rgba = color.rgba();
            bytes.extend([rgba.r, rgba.g, rgba.b, rgba.a]);
        }
    }

    fn warnings(&self) -> Vec<ModelIssue> {
        self.strays
            .iter()
            .map(|stray| {
                let material = &self.materials[stray.material];
                let (path, _, _) = &material.color.fields()[stray.channel];
                ModelIssue {
                    target: IssueTarget::Material { id: material.id },
                    field: Some(format!("preview_color.{path}")),
                    code: IssueCode::ColorOutOfRange,
                    message: format!(
                        "color channel {path} of '{}' ranges from {:.3} to {:.3}, outside 0 to 1, \
                         and is drawn clamped",
                        material.name, stray.min, stray.max
                    ),
                }
            })
            .collect()
    }
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let value = chunk.iter().enumerate().fold(0u32, |value, (i, &byte)| {
            value | u32::from(byte) << (16 - 8 * i)
        });
        for i in 0..4 {
            text.push(match i <= chunk.len() {
                true => ALPHABET[(value >> (18 - 6 * i) & 63) as usize] as char,
                false => '=',
            });
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{
        material::{
            ColorInput, ColorScale, MaterialColor as ColorInfo, MaterialInput, MaterialKind,
            NormalMaterial, PreviewColorInput,
        },
        object::{ObjectInput, Shape},
        units::{Interval, Units},
    };

    /// Vacuum from 0 to 10 mm and a slab from 10 to 20 mm colored `color`.
    fn project(color: ColorInput) -> Project {
        project_with(color, "2")
    }

    fn project_with(color: ColorInput, epsilon_r: &str) -> Project {
        let mut project = Project::new(
            "map".into(),
            Dimension::One,
            Units::default(),
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::One,
                    "0".to_owned(),
                )),
                ..Default::default()
            })
            .unwrap();
        let slab = project
            .create_material(MaterialInput {
                name: "slab".into(),
                preview_color: Some(PreviewColorInput {
                    parametrized: true,
                    color,
                }),
                kind: MaterialKind::Normal(NormalMaterial {
                    epsilon_r: epsilon_r.into(),
                    mu_r: "1".into(),
                    sigma: "0".into(),
                    sigma_m: "0".into(),
                    electric_dispersion: Vec::new(),
                    magnetic_dispersion: Vec::new(),
                    loss_tangent: None,
                    magnetic_loss_tangent: None,
                    dispersion_table: None,
                    magnetic_dispersion_table: None,
                    anisotropy: None,
                    nonlinear: None,
                    ferrite: None,
                }),
            })
            .unwrap();
        for (name, material, start, end) in [
            ("air", MaterialId(0), "0", "10"),
            ("slab", slab, "10", "20"),
        ] {
            project
                .create_object(ObjectInput::new(
                    name,
                    material,
                    Shape::interval(start, end),
                ))
                .unwrap();
        }
        project.update_model();
        project
    }

    fn decode(text: &str) -> Vec<u8> {
        let value = |c: u8| match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            _ => 63,
        };
        let mut bytes = Vec::new();
        for chunk in text.as_bytes().chunks(4) {
            let data: Vec<u8> = chunk.iter().copied().filter(|&c| c != b'=').collect();
            let word = data.iter().enumerate().fold(0u32, |word, (i, &c)| {
                word | u32::from(value(c)) << (18 - 6 * i)
            });
            bytes.extend((0..data.len() - 1).map(|i| (word >> (16 - 8 * i)) as u8));
        }
        bytes
    }

    #[test]
    fn a_graded_color_varies_along_z_inside_its_material_only() {
        let project = project(ColorInput::Scale {
            value: "($z - 10) / 10".into(),
            scale: ColorScale::Gray,
            a: "1".into(),
        });
        let map = material_map(&project, None, None).unwrap();
        assert!(map.times.is_none());
        assert!(map.warnings.is_empty(), "{:?}", map.warnings);
        let Grid::Rectilinear { z: Some(z), .. } = &map.grid else {
            panic!("a z grid expected");
        };
        assert_eq!(z.shape, [POINTS_1D]);
        let colors = decode(&map.colors);
        assert_eq!(colors.len(), POINTS_1D * 4);

        // The first point is vacuum, with its constant color; the slab's
        // gray rises from black at 10 mm to white at 20 mm.
        let vacuum = project.material(MaterialId(0)).unwrap().rgba;
        assert_eq!(colors[..4], [vacuum.r, vacuum.g, vacuum.b, vacuum.a]);
        let slab: Vec<u8> = (0..POINTS_1D)
            .filter(|&i| map.materials[i] != MaterialId(0))
            .map(|i| colors[4 * i])
            .collect();
        assert_eq!(slab.len(), POINTS_1D / 2);
        assert!(slab[0] <= 1 && slab[slab.len() - 1] >= 254, "{slab:?}");
        assert!(slab.windows(2).all(|pair| pair[0] <= pair[1]));
    }

    #[test]
    fn a_color_may_follow_its_materials_permittivity() {
        let project = project_with(
            ColorInput::Scale {
                value: "$eps_r - 1".into(),
                scale: ColorScale::Gray,
                a: "1".into(),
            },
            "1 + ($z - 10) / 10",
        );
        let model = project.model().unwrap();
        assert!(model.warnings.is_empty(), "{:?}", model.warnings);
        let info = project.material(MaterialId(2)).unwrap();
        let ColorInfo::Scale { value, .. } = &info.preview_color.color else {
            panic!("a scale expected");
        };
        assert_eq!(value.expression, "$eps_r - 1");
        assert!(matches!(value.value, ExpressionValue::Varying { .. }));

        let map = material_map(&project, None, None).unwrap();
        assert!(map.warnings.is_empty(), "{:?}", map.warnings);
        let colors = decode(&map.colors);
        let slab: Vec<u8> = (0..POINTS_1D)
            .filter(|&i| map.materials[i] != MaterialId(0))
            .map(|i| colors[4 * i])
            .collect();
        assert!(slab[0] <= 1 && slab[slab.len() - 1] >= 254, "{slab:?}");
    }

    #[test]
    fn a_timed_color_has_frames_and_strays_are_warned() {
        let project = project(ColorInput::Hsv {
            h: "120 * $t".into(),
            s: "1".into(),
            v: "1 + $t".into(),
            a: "1".into(),
        });
        // Hue turns 120° per ns: red at 0, green at 1 ns, blue at 2 ns.
        let map = material_map(&project, Some((0.0, 2e-9)), None).unwrap();
        let times = map.times.as_ref().unwrap();
        assert_eq!(times.len(), FRAMES);
        assert_eq!((times[0], times[FRAMES - 1]), (0.0, 2e-9));

        let colors = decode(&map.colors);
        let slab = map
            .materials
            .iter()
            .position(|&id| id != MaterialId(0))
            .unwrap();
        let at = |frame: usize| &colors[4 * (frame * POINTS_1D + slab)..][..3];
        assert_eq!(at(0), [255, 0, 0]);
        assert_eq!(at(FRAMES - 1), [0, 0, 255]);

        // Value climbs past 1 after t = 0; hue wraps and is never warned.
        let fields: Vec<_> = map.warnings.iter().map(|w| w.field.as_deref()).collect();
        assert_eq!(fields, [Some("preview_color.v")]);
        assert!(material_map(&project, Some((1.0, 1.0)), None).is_err());
        let map = material_map(&project, Some((0.0, 2e-9)), Some(3)).unwrap();
        assert_eq!(map.times, Some(vec![0.0, 1e-9, 2e-9]));
        assert!(material_map(&project, None, Some(1)).is_err());
    }

    #[test]
    fn base64_pads_like_the_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(&[255, 0, 128, 7]), "/wCABw==");
    }
}

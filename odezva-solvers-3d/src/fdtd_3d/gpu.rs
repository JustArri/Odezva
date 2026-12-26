//! The 3D FDTD's field update on a GPU, through wgpu.
//!
//! The fields, ψ and the plane waves' and ports' 1D grids stay on the GPU
//! in f32, so that a step crosses the bus only for the sources' drives and
//! the values the recording reads, the ports' measuring planes among them. Steps run in batches: the GPU steps a batch and
//! gathers, step by step, what the recording will read, while the CPU
//! records the batch before, in f64.

use super::{
    Slot,
    bloch::{Bloch, BlochWave, Part},
    edges::GpuSheet,
    general::{General, coefficient_words},
    port::PortIncident,
    sampling::GridMesh,
    source::{Correction, Corrections, Incident},
    space::{Component, Lattice, NONE, Space, plane_indices},
    subgrid::coupling::GpuLists,
    symmetry::Mirror,
};
use crate::recording::Needs;
use bytemuck::{Pod, Zeroable};
use odezva_fdtd::{bloch::Field, elements::Affine, point::Coefficients};
use std::collections::{HashMap, VecDeque};

/// The most steps one batch takes.
pub(super) const BATCH: usize = 64;

/// Words per term in the general buffer.
const TERM_WORDS: usize = 8;
/// Uniform buffers' offsets align to this.
const STEP_STRIDE: u64 = 256;
/// The energy kernel's most workgroups; each sums many points beyond.
const ENERGY_GROUPS: usize = 1024;
/// The fewest values the gather holds per batch, f32s.
const GATHER_FLOOR: usize = 1 << 22;
/// The update's workgroup: along x, y and z.
const WORKGROUP: [usize; 3] = [64, 4, 1];
/// A copy's target with this bit negates its source.
const NEGATE: u32 = 1 << 31;
/// A 1D grid point held where it is.
const HELD: u32 = u32::MAX - 1;
/// Words per conductor's wall: target, first term, terms, factor, its
/// surface's place in `lumped` (NONE for a perfect conductor's), unused.
const WALL_WORDS: usize = 6;
/// Words per sheet: its E's place, g, cb, state size, where its map's
/// coefficients lie in `lumped` and in a step's drives (NONE where they
/// do not vary), where its state lies, and whether it is pinned.
const SHEET_WORDS: usize = 8;
/// The longest sheet state the GPU steps.
pub(super) const SHEET_STATE: usize = 32;

/// Elements, discrete ports and sources as a GPU steps them; the CPU
/// replays their steps in the elements' engine, from the E the GPU
/// gathers, for their books.
pub(super) struct Lumped {
    pub sheets: Vec<GpuSheet>,
    /// Each sheet's first step, whose map every step takes where the
    /// sheet's values do not vary in time; `None` for a diode or a
    /// circuit, whose step the CPU solves between the GPU's.
    pub first: Vec<Option<Affine>>,
    pub varies: Vec<bool>,
}

/// A sheet's flag: stepped by its map, held at its drive (a voltage
/// source), or set by the CPU before each step (a diode or a circuit).
const MAPPED: u32 = 0;
const PINNED: u32 = 1;
const SOLVED: u32 = 2;

/// A sheet's map's coefficients: α, c, A and a, as the shader reads them.
fn affine_words(affine: &Affine) -> impl Iterator<Item = f32> + '_ {
    std::iter::once(affine.alpha)
        .chain(affine.c.iter().copied())
        .chain(affine.a.iter().copied())
        .chain(affine.a_e.iter().copied())
        .map(|value| value as f32)
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Axis {
    inv_node: f32,
    inv_cell: f32,
    b_node: f32,
    c_node: f32,
    b_cell: f32,
    c_cell: f32,
    slab_node: u32,
    slab_cell: u32,
    len_node: f32,
    len_cell: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Step {
    k: u32,
    gather_offset: u32,
    gather_count: u32,
    energy_slot: u32,
    /// The field set it steps: 1 for a Bloch-periodic run's imaginary
    /// part.
    part: u32,
    pad: [u32; 3],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Term {
    index: u32,
    weight: f32,
    factor: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Record {
    a: f32,
    b: f32,
    index: u32,
    drive: u32,
}

/// The GPU the solver steps on: the one `choice` names among those of
/// its backend (see [`odezva_solver::gpu::choose`]), else a discrete one
/// first; never a CPU's software one.
fn adapter(instance: &wgpu::Instance, choice: Option<&str>) -> Result<wgpu::Adapter, String> {
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))
    .map_err(|error| format!("no GPU found: {error}"))?;
    if adapter.get_info().device_type == wgpu::DeviceType::Cpu {
        return Err(format!(
            "no GPU found, only the software renderer {}; run the setup with the 3D FDTD",
            adapter.get_info().name
        ));
    }
    let Some(choice) = choice else {
        return Ok(adapter);
    };
    let backend = wgpu::Backends::from(adapter.get_info().backend);
    let gpus: Vec<wgpu::Adapter> = pollster::block_on(instance.enumerate_adapters(backend))
        .into_iter()
        .filter(|gpu| gpu.get_info().device_type != wgpu::DeviceType::Cpu)
        .collect();
    let names: Vec<String> = gpus.iter().map(|gpu| gpu.get_info().name).collect();
    let index = odezva_solver::gpu::choose(&names, choice)?;
    Ok(gpus.into_iter().nth(index).expect("chosen among them"))
}

/// A GPU opened for a solve, which its runs share: opening one takes
/// about a second (most of it finding the adapter), which the solve
/// spends meshing meanwhile.
#[derive(Clone)]
pub(super) struct Opened {
    device: wgpu::Device,
    queue: wgpu::Queue,
    name: String,
}

/// Our shader, compiled without wgpu's checks of every index into a
/// buffer, which took a fifth of the 3D update's time: every index the
/// kernels form is in range by construction, as a run with the checks,
/// `ODEZVA_GPU_CHECKED` set, shows when one is suspected.
/// Whether each of `bindings` (label, bytes) fits the GPU `name`'s `most`
/// bytes in one binding: wgpu aborts the process on one that does not.
pub(super) fn bindings_fit(bindings: &[(&str, u64)], most: u64, name: &str) -> Result<(), String> {
    match bindings.iter().find(|&&(_, bytes)| bytes > most) {
        Some(&(label, bytes)) => Err(format!(
            "the grid needs {} MB for its {label} in one buffer, more than the GPU {name} \
             takes ({} MB); run the setup with the 3D FDTD",
            bytes >> 20,
            most >> 20
        )),
        None => Ok(()),
    }
}

fn shader_module(device: &wgpu::Device, label: &str, source: String) -> wgpu::ShaderModule {
    let descriptor = wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    };
    if std::env::var_os("ODEZVA_GPU_CHECKED").is_some() {
        return device.create_shader_module(descriptor);
    }
    // SAFETY: the kernels index only within their buffers, and their
    // loops are bounded.
    unsafe {
        device.create_shader_module_trusted(descriptor, wgpu::ShaderRuntimeChecks::unchecked())
    }
}

/// Whether `ODEZVA_GPU_PROFILE` asks for each kernel's time on the GPU,
/// logged when the run ends.
fn profiling() -> bool {
    std::env::var_os("ODEZVA_GPU_PROFILE").is_some()
}

/// Timestamps around every dispatch of one batch in [`Profile::EVERY`],
/// summed per kernel.
struct Profile {
    queries: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    read: wgpu::Buffer,
    period: f64,
    batches: usize,
    /// Per kernel, its nanoseconds and dispatches.
    totals: Vec<(&'static str, f64, usize)>,
    steps: usize,
}

impl Profile {
    const EVERY: usize = 50;
    const QUERIES: u32 = 4096;

    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        let wanted =
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_PASSES;
        if !profiling() || !device.features().contains(wanted) {
            return None;
        }
        let size = 8 * Self::QUERIES as u64;
        Some(Self {
            queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: None,
                ty: wgpu::QueryType::Timestamp,
                count: Self::QUERIES,
            }),
            resolved: device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            read: device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            period: queue.get_timestamp_period() as f64,
            batches: 0,
            totals: Vec::new(),
            steps: 0,
        })
    }
}

/// The GPU the solver steps on, the one `choice` names if any: opened
/// once per process, so that a solver program serving job after job does
/// not wait for it again.
pub(super) fn open(choice: Option<&str>) -> Result<Opened, String> {
    static OPENED: std::sync::Mutex<Vec<(Option<String>, Opened)>> =
        std::sync::Mutex::new(Vec::new());
    let mut opened = OPENED.lock().map_err(|_| "opening the GPU failed")?;
    if let Some((_, gpu)) = opened.iter().find(|(named, _)| named.as_deref() == choice) {
        return Ok(gpu.clone());
    }
    let gpu = open_new(choice)?;
    opened.push((choice.map(str::to_owned), gpu.clone()));
    Ok(gpu)
}

fn open_new(choice: Option<&str>) -> Result<Opened, String> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = adapter(&instance, choice)?;
    let name = adapter.get_info().name;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("fdtd_3d_gpu"),
        required_features: if profiling() {
            adapter.features()
                & (wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_PASSES)
        } else {
            wgpu::Features::empty()
        },
        required_limits: adapter.limits(),
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
        memory_hints: wgpu::MemoryHints::Performance,
        trace: wgpu::Trace::Off,
    }))
    .map_err(|error| format!("could not open the GPU {name}: {error}"))?;
    Ok(Opened {
        device,
        queue,
        name,
    })
}

/// The adapter's name, or why there is none, without opening a device.
#[cfg(test)]
pub(super) fn probe() -> Result<String, String> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    adapter(&instance, None).map(|adapter| adapter.get_info().name)
}

/// The name of the adapter `choice` picks, without opening a device.
#[cfg(test)]
pub(super) fn probe_choice(choice: &str) -> Result<String, String> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    adapter(&instance, Some(choice)).map(|adapter| adapter.get_info().name)
}

/// What a batch brought back: per step, its gathered values, and its
/// energy where asked for.
struct Gathered {
    values: Vec<f32>,
    offsets: Vec<usize>,
    energy: Vec<Option<f64>>,
}

/// The buffers one batch writes and reads back.
struct Set {
    drives: wgpu::Buffer,
    gather_index: wgpu::Buffer,
    gathered: wgpu::Buffer,
    partials: wgpu::Buffer,
    staging: wgpu::Buffer,
    steps: wgpu::Buffer,
    /// Per field set, its buffers bound.
    bind_groups: Vec<wgpu::BindGroup>,
}

/// A batch encoded, its drives not yet written.
pub(super) struct Prepared {
    /// The kernels timed, in order, after a first stamp; empty if none.
    stamps: Vec<&'static str>,
    steps: usize,
    commands: wgpu::CommandBuffer,
    first: usize,
    reads: Vec<Vec<u32>>,
    set: usize,
    offsets: Vec<usize>,
    slots: Vec<Option<usize>>,
    gathered: u64,
    partials: u64,
    /// The coarse grid's partial sums, after the fine box's.
    coarse_partials: u64,
}

/// A batch on its way.
struct Pending {
    first: usize,
    reads: Vec<Vec<u32>>,
    set: usize,
    index: wgpu::SubmissionIndex,
    offsets: Vec<usize>,
    slots: Vec<Option<usize>>,
    gathered: u64,
    partials: u64,
    coarse_partials: u64,
}

/// The batch whose results the recording is taking.
struct Current {
    first: usize,
    count: usize,
    reads: Vec<Vec<u32>>,
    gathered: Gathered,
}

struct Pipelines {
    update_h: wgpu::ComputePipeline,
    update_e: wgpu::ComputePipeline,
    correct_h: Option<wgpu::ComputePipeline>,
    correct_e: Option<wgpu::ComputePipeline>,
    /// Conductors' walls, with their count; and the E points borrowing
    /// faces add to.
    walls_h: Option<(wgpu::ComputePipeline, usize)>,
    walls_e: Option<(wgpu::ComputePipeline, usize)>,
    /// Lossy metals' surfaces' state after H's corrections, and the
    /// sheets after E's update, with their counts.
    surfaces_h: Option<(wgpu::ComputePipeline, usize)>,
    sheets_e: Option<(wgpu::ComputePipeline, usize)>,
    /// Diodes' and circuits' E as the CPU solved it, put back before a
    /// step.
    solved_e: Option<(wgpu::ComputePipeline, usize)>,
    /// The general points' keeping before the step, with their count,
    /// and their step after each update, E's and H's with their counts.
    keep: Option<(wgpu::ComputePipeline, usize)>,
    general_e: Option<(wgpu::ComputePipeline, usize)>,
    general_h: Option<(wgpu::ComputePipeline, usize)>,
    /// Per axis, H's ghosts' copies and E's periodic ones, with their count.
    copies_h: Vec<(wgpu::ComputePipeline, usize)>,
    copies_e: Vec<(wgpu::ComputePipeline, usize)>,
    /// A half run's values above its planes taken from their images after
    /// H's and E's update, with their count.
    mirror_h: Option<(wgpu::ComputePipeline, usize)>,
    mirror_e: Option<(wgpu::ComputePipeline, usize)>,
    /// Per periodic axis of a Bloch-periodic run, H's ghosts and E's last
    /// nodes turned by the phase across the period, with their count.
    wraps_h: Vec<(wgpu::ComputePipeline, usize)>,
    wraps_e: Vec<(wgpu::ComputePipeline, usize)>,
    /// The straight wires' currents before E's update, with the segments'
    /// count; and their currents given to E and their charges after it,
    /// with the E edges' and nodes' count.
    wire_current: Option<(wgpu::ComputePipeline, usize)>,
    wire_inject: Option<(wgpu::ComputePipeline, usize)>,
    record: wgpu::ComputePipeline,
}

/// Words per straight wire's segment, node and E edge in `lumped`.
const SEGMENT_WORDS: usize = 12;
const WIRE_NODE_WORDS: usize = 4;
const EDGE_WORDS: usize = 4;

/// Where the straight wires lie in `lumped`, and their counts.
#[derive(Debug, Clone, Copy, Default)]
struct WireLayout {
    segments: usize,
    nodes: usize,
    edges: usize,
    segment_at: usize,
    node_at: usize,
    edge_at: usize,
    current_at: usize,
    charge_at: usize,
    middle_at: usize,
    field_at: usize,
}

/// Appends the straight wires to `words`: per segment its nodes, its taps'
/// first and count, the current's own share from step to step and what
/// the push on it adds, L' length/2, 1/length, its impedance's terms'
/// first and count and where their inductor currents lie; per node 1/(C' dual),
/// 0 where it is grounded, and its segments' first and count, each a
/// segment ORed with NEGATE where it leaves the node; per E edge they give
/// to its place and its entries' first and count; the taps (E's place,
/// κ ℓ/Δs), entries (segment, −b κ/A) and terms (R, α, β); then the
/// currents, the charges, each segment's current at the step's middle and
/// its impedance's voltage per length, and the inductor currents, as the
/// CPU's `Oblique` steps them.
fn wire_words(space: &Space, words: &mut Vec<u32>) -> WireLayout {
    let oblique = &space.oblique;
    let size = space.layout.size();
    let float = |value: f64| (value as f32).to_bits();
    let (segments, nodes) = (oblique.segments.len(), oblique.nodes.len());
    let mut ends: Vec<Vec<u32>> = vec![Vec::new(); nodes];
    let mut edges: std::collections::BTreeMap<u32, Vec<(u32, f64)>> = Default::default();
    for (s, segment) in oblique.segments.iter().enumerate() {
        ends[segment.from].push(s as u32 | NEGATE);
        ends[segment.to].push(s as u32);
        for &(component, index, _, density) in &segment.taps {
            let b = space.entry(component, index).b;
            if b != 0.0 {
                edges
                    .entry((component.index() * size + index) as u32)
                    .or_default()
                    .push((s as u32, -b * density));
            }
        }
    }
    let mut layout = WireLayout {
        segments,
        nodes,
        edges: edges.len(),
        segment_at: words.len(),
        ..Default::default()
    };
    words.extend(std::iter::repeat_n(0, SEGMENT_WORDS * segments));
    layout.node_at = words.len();
    words.extend(std::iter::repeat_n(0, WIRE_NODE_WORDS * nodes));
    layout.edge_at = words.len();
    words.extend(std::iter::repeat_n(0, EDGE_WORDS * edges.len()));
    let mut inductors = 0;
    for (s, segment) in oblique.segments.iter().enumerate() {
        let first = words.len() as u32;
        for &(component, index, weight, _) in &segment.taps {
            words.extend([(component.index() * size + index) as u32, float(weight)]);
        }
        let terms = words.len() as u32;
        for term in &segment.terms {
            words.extend([term.resistance, term.alpha, term.beta].map(float));
        }
        let resistance: f64 = segment.terms.iter().map(|term| term.resistance).sum();
        let g = resistance * space.dt / (2.0 * segment.inductance);
        let at = layout.segment_at + SEGMENT_WORDS * s;
        words[at..at + SEGMENT_WORDS].copy_from_slice(&[
            segment.from as u32,
            segment.to as u32,
            first,
            segment.taps.len() as u32,
            float((1.0 - g) / (1.0 + g)),
            float(space.dt / segment.inductance / (1.0 + g)),
            float(segment.inductance * segment.length / 2.0),
            float(1.0 / segment.length),
            terms,
            segment.terms.len() as u32,
            inductors as u32,
            0,
        ]);
        inductors += segment.terms.len();
    }
    for (k, (node, list)) in oblique.nodes.iter().zip(&ends).enumerate() {
        let first = words.len() as u32;
        words.extend(list);
        let factor = if node.grounded {
            0.0
        } else {
            1.0 / (node.capacitance * node.dual)
        };
        let at = layout.node_at + WIRE_NODE_WORDS * k;
        words[at..at + WIRE_NODE_WORDS].copy_from_slice(&[
            float(factor),
            first,
            list.len() as u32,
            0,
        ]);
    }
    for (k, (&place, entries)) in edges.iter().enumerate() {
        let first = words.len() as u32;
        for &(s, coefficient) in entries {
            words.extend([s, float(coefficient)]);
        }
        let at = layout.edge_at + EDGE_WORDS * k;
        words[at..at + EDGE_WORDS].copy_from_slice(&[place, first, entries.len() as u32, 0]);
    }
    layout.current_at = words.len();
    words.extend(std::iter::repeat_n(0, segments));
    layout.charge_at = words.len();
    words.extend(std::iter::repeat_n(0, nodes));
    layout.middle_at = words.len();
    words.extend(std::iter::repeat_n(0, segments));
    layout.field_at = words.len();
    words.extend(std::iter::repeat_n(0, segments));
    // The inductor currents, each segment's from where its header says.
    let inductor_at = words.len() as u32;
    for s in 0..segments {
        words[layout.segment_at + SEGMENT_WORDS * s + 10] += inductor_at;
    }
    words.extend(std::iter::repeat_n(0, inductors));
    layout
}

/// A run's GPU: the fields and the 1D grids on it, what the recording
/// reads, and the batches on their way.
pub(super) struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// The adapter's name, for the job's log.
    pub adapter: String,
    s: [usize; 3],
    targets: (usize, usize),
    waves: usize,
    /// The general points' values per step that change in time, after the
    /// waves' drives.
    values: usize,
    /// The sheets, and the varying ones' coefficients per step.
    sheets: usize,
    varying: Vec<Option<usize>>,
    /// What every step gathers first beyond the fields: the sheets' E,
    /// then the surfaces' middle H and wall's E, then the lossy straight
    /// wires' middle current and impedance's voltage.
    extras: usize,
    /// The surfaces' share of them, after the sheets'.
    wall_extras: usize,
    /// Whether a diode's or a circuit's step is solved on the CPU between
    /// the GPU's, so that a batch takes one step; and those sheets.
    sync: bool,
    solved: Vec<usize>,
    /// The field sets: 2 for a Bloch-periodic run, its real and imaginary
    /// parts, each in its own range of the buffers that hold state.
    parts: usize,
    /// A Bloch-periodic run's feed samples that its H corrections read,
    /// then its E corrections: per sample its wave, field and place.
    samples: [Vec<(usize, Field, f64)>; 2],
    aux: (usize, usize),
    gather_capacity: usize,
    groups: usize,
    /// Two of everything a batch writes, so that one batch steps while
    /// the last one's results are read.
    sets: [Set; 2],
    next_set: usize,
    pipelines: Pipelines,
    /// Per tap and what it needs, the array values it reads.
    taps: HashMap<(usize, Needs), Vec<u32>>,
    /// What every step reads: the ports' measuring planes, and for an
    /// energy balance its flux surfaces and lossy points.
    every_step: Vec<u32>,
    pending: VecDeque<Pending>,
    current: Option<Current>,
    profile: Option<Profile>,
    /// The fields, every set's.
    fields: wgpu::Buffer,
    /// With subgridding, the coarse grid around these fields, the fine
    /// box, and their coupling.
    coarse: Option<Coarse>,
}

/// The coarse grid of a subgridded run on the GPU: a grid of its own,
/// stepped in the fine box's batches, and the coupling's kernels.
struct Coarse {
    gpu: Box<Gpu>,
    bind_group: wgpu::BindGroup,
    /// after_h, sums, surface and set_fine, with their counts.
    kernels: Vec<(wgpu::ComputePipeline, usize)>,
}

impl Gpu {
    /// The fields of `space` at 0 on a GPU, with the plane waves
    /// `incident` and the ports' modes `launched` as they are now and their
    /// corrections, driven as `slots` say, and the taps and exits of
    /// `mesh`.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        opened: &Opened,
        space: &Space,
        corrections: &Corrections,
        incident: &[Incident],
        launched: &[PortIncident],
        slots: &[Slot],
        mesh: Option<&GridMesh>,
        general: &General,
        lumped: &Lumped,
        bloch: Option<(&Bloch, &[BlochWave])>,
        mirror: Option<&Mirror>,
    ) -> Result<Self, String> {
        let parts = if bloch.is_some() { 2 } else { 1 };
        let Opened {
            device,
            queue,
            name,
        } = opened.clone();
        let limits = device.limits();

        let layout = space.layout;
        let s = layout.s;
        let size = layout.size();
        // A half run's update ends at its planes' nodes.
        let half = |axis: usize| mirror.and_then(|mirror| mirror.end(axis, Lattice::Node));
        let n: [usize; 3] =
            std::array::from_fn(|axis| half(axis).map_or(space.lines[axis].len(), |end| end - 1));
        let stepped: [usize; 3] = std::array::from_fn(|axis| half(axis).unwrap_or(s[axis]));
        if 6 * size >= NEGATE as usize {
            return Err("the grid has too many points for the GPU's indices".into());
        }

        let table: Vec<[f32; 4]> = space
            .table
            .iter()
            .map(|entry| [entry.a as f32, entry.b as f32, entry.value as f32, 0.0])
            .collect();
        let mut axes = Vec::with_capacity(s.iter().sum());
        for (axis, pml) in space.pml.iter().enumerate() {
            let (node, cell) = (Lattice::Node.index(), Lattice::Cell.index());
            // A half run's points weigh their images in the energy.
            let weight = |lattice: Lattice, p: usize| {
                mirror.map_or(1.0, |mirror| mirror.axis_weight(axis, lattice, p))
            };
            for p in 0..s[axis] {
                axes.push(Axis {
                    inv_node: space.inverse[axis][node][p] as f32,
                    inv_cell: space.inverse[axis][cell][p] as f32,
                    b_node: pml.b[node][p] as f32,
                    c_node: pml.c[node][p] as f32,
                    b_cell: pml.b[cell][p] as f32,
                    c_cell: pml.c[cell][p] as f32,
                    slab_node: pml.slab[node][p],
                    slab_cell: pml.slab[cell][p],
                    len_node: (space.length[axis][node][p] * weight(Lattice::Node, p)) as f32,
                    len_cell: (space.length[axis][cell][p] * weight(Lattice::Cell, p)) as f32,
                });
            }
        }

        // ψ as the CPU keeps it, one list after another.
        let mut psi_base = [[0usize; 3]; 6];
        let mut psi_count = [[0usize; 3]; 6];
        let mut psi_len = 0;
        for component in Component::ALL {
            let c = component.index();
            for axis in 0..3 {
                if axis == component.axis() {
                    continue;
                }
                let count = space.pml[axis].count[component.lattice()[axis].index()];
                let others: usize = (0..3).filter(|&a| a != axis).map(|a| s[a]).product();
                psi_base[c][axis] = psi_len;
                psi_count[c][axis] = count;
                psi_len += count * others;
            }
        }

        // The 1D grids, the plane waves' then the ports': every grid's E,
        // then every H, each grid driven by its driver's value.
        let grids: Vec<(&odezva_fdtd::plane::Aux, usize)> = incident
            .iter()
            .enumerate()
            .map(|(k, wave)| (&wave.aux, Slot::Wave(k)))
            .chain(
                launched
                    .iter()
                    .enumerate()
                    .map(|(k, port)| (&port.aux, Slot::Port(k))),
            )
            .map(|(aux, slot)| {
                let drive = slots
                    .iter()
                    .position(|&s| s == slot)
                    .expect("a driver per grid");
                (aux, drive)
            })
            .collect();
        let lengths: Vec<(usize, usize)> = grids
            .iter()
            .map(|(aux, _)| {
                let (e, h) = aux.values();
                (e.len(), h.len())
            })
            .collect();
        let ae: usize = lengths.iter().map(|l| l.0).sum();
        let ah: usize = lengths.iter().map(|l| l.1).sum();
        let mut aux_values = vec![0f32; ae + ah];
        let mut records = vec![Record::zeroed(); ae + ah];
        let mut offsets = Vec::with_capacity(grids.len());
        let (mut e_at, mut h_at) = (0, ae);
        for &(aux, drive) in &grids {
            let (e, h) = aux.values();
            let [ca, cb, da, db] = aux.coefficients();
            for (m, &value) in e.iter().enumerate() {
                aux_values[e_at + m] = value as f32;
                records[e_at + m] = if m == 0 {
                    Record {
                        drive: drive as u32,
                        ..Record::zeroed()
                    }
                } else if m + 1 == e.len() {
                    Record {
                        drive: HELD,
                        ..Record::zeroed()
                    }
                } else {
                    Record {
                        a: ca[m] as f32,
                        b: cb[m] as f32,
                        index: (h_at + m - 1) as u32,
                        drive: NONE,
                    }
                };
            }
            for (m, &value) in h.iter().enumerate() {
                aux_values[h_at + m] = value as f32;
                records[h_at + m] = Record {
                    a: da[m] as f32,
                    b: db[m] as f32,
                    index: (e_at + m) as u32,
                    drive: NONE,
                };
            }
            offsets.push((e_at, h_at));
            e_at += e.len();
            h_at += h.len();
        }

        // The corrections, gathered per target.
        let mut targets: Vec<[u32; 4]> = Vec::new();
        let mut terms: Vec<Term> = Vec::new();
        let mut gather_terms = |list: &[Correction], electric_update: bool| {
            let mut by_target: Vec<(usize, Term)> = Vec::new();
            for (port, &(e_at, h_at)) in launched.iter().zip(&offsets[incident.len()..]) {
                for &(target, factor, distance, electric) in port.corrections(electric_update) {
                    let Some((m, weight)) = port.aux.stencil(distance, electric) else {
                        continue;
                    };
                    by_target.push((
                        target,
                        Term {
                            index: (if electric { e_at } else { h_at } + m) as u32,
                            weight: weight as f32,
                            factor: (factor * port.scale) as f32,
                        },
                    ));
                }
            }
            for correction in list {
                let source = correction.source;
                let electric = source.electric();
                for (wave, &(e_at, h_at)) in incident.iter().zip(&offsets) {
                    let share = if electric { wave.wave.e } else { wave.wave.h }[source.axis()];
                    if share == 0.0 {
                        continue;
                    }
                    let distance = wave.wave.distance(correction.at);
                    let Some((m, weight)) = wave.aux.stencil(distance, electric) else {
                        continue;
                    };
                    by_target.push((
                        correction.target,
                        Term {
                            index: (if electric { e_at } else { h_at } + m) as u32,
                            weight: weight as f32,
                            factor: (correction.factor * wave.scale * share) as f32,
                        },
                    ));
                }
            }
            by_target.sort_by_key(|&(target, _)| target);
            let first = targets.len();
            for (target, term) in by_target {
                if targets.last().is_none_or(|last| last[0] as usize != target)
                    || targets.len() == first
                {
                    targets.push([target as u32, terms.len() as u32, 0, 0]);
                }
                targets.last_mut().expect("a target")[2] += 1;
                terms.push(term);
            }
            targets.len() - first
        };
        let (jh, je, samples) = match bloch {
            None => {
                let jh = gather_terms(&corrections.h, false);
                let je = gather_terms(&corrections.e, true);
                (jh, je, Default::default())
            }
            Some((_, waves)) => {
                let (list, sums, (jh, je), samples) = bloch_corrections(corrections, waves);
                (targets, terms) = (list, sums);
                (jh, je, samples)
            }
        };
        // The 1D grids step with the grid's updates, between the
        // corrections: the H corrections read only their E, the E
        // corrections only their H.
        debug_assert!(
            bloch.is_some()
                || targets.iter().enumerate().all(|(t, place)| {
                    (place[1]..place[1] + place[2])
                        .all(|k| ((terms[k as usize].index as usize) < ae) == (t < jh))
                })
        );

        // H's ghosts and E's last nodes on periodic axes, per axis in
        // order, as the CPU makes them; a magnetic wall's ghosts stay 0.
        let mut copies: Vec<[u32; 2]> = Vec::new();
        let mut ranges_h = Vec::new();
        let mut ranges_e = Vec::new();
        for axis in 0..3 {
            let line = &space.lines[axis];
            let count = line.len();
            let stride = layout.strides()[axis];
            let add = |copies: &mut Vec<[u32; 2]>, component: Component, to: usize, from: usize| {
                let base = component.index() * size;
                for index in plane_indices(&layout, axis, to) {
                    let source = index - to * stride + from * stride;
                    copies.push([(base + index) as u32, (base + source) as u32]);
                }
            };
            let start = copies.len();
            for component in Component::H {
                if component.lattice()[axis] != Lattice::Cell {
                    continue;
                }
                if line.periodic() {
                    add(&mut copies, component, 0, count - 1);
                }
            }
            // A half run's first cells above its plane take their images.
            if let Some(mirror) = mirror
                && let Some(end) = mirror.end(axis, Lattice::Cell)
            {
                for component in Component::H {
                    if component.lattice()[axis] == Lattice::Cell {
                        let base = component.index() * size;
                        for index in plane_indices(&layout, axis, end) {
                            copies.push(mirror.copy(component, base, index));
                        }
                    }
                }
            }
            ranges_h.push(start..copies.len());
            let start = copies.len();
            for component in Component::E {
                if component.lattice()[axis] == Lattice::Node && line.periodic() {
                    add(&mut copies, component, count, 1);
                }
            }
            ranges_e.push(start..copies.len());
        }
        // A Bloch-periodic run's periodic axes, after the copies: H's
        // ghosts take the last cell a period back turned by e^{jφ}, E's last
        // nodes the first a period on turned by e^{−jφ}, as `Bloch` makes
        // them; each as (cos φ, ∓ sin φ).
        let mut wraps_h = Vec::new();
        let mut wraps_e = Vec::new();
        if let Some((bloch, _)) = bloch {
            for (axis, turn) in bloch.turns().into_iter().enumerate() {
                let Some((cos, sin)) = turn else {
                    continue;
                };
                let count = space.lines[axis].len();
                let stride = layout.strides()[axis];
                for (list, components, lattice, (from, to), ahead) in [
                    (
                        &mut wraps_h,
                        Component::H,
                        Lattice::Cell,
                        (count - 1, 0),
                        -1.0,
                    ),
                    (&mut wraps_e, Component::E, Lattice::Node, (1, count), 1.0),
                ] {
                    let start = copies.len();
                    for component in components {
                        if component.lattice()[axis] != lattice {
                            continue;
                        }
                        let base = component.index() * size;
                        for index in plane_indices(&layout, axis, to) {
                            let source = index - to * stride + from * stride;
                            copies.push([(base + index) as u32, (base + source) as u32]);
                        }
                    }
                    list.push((axis, start..copies.len(), cos, ahead * sin));
                }
            }
        }

        // A half run's values above its planes that walls, general points,
        // sheets and wires read or write, from their images after each
        // update, H's then E's: each steps there as its partner below.
        let mut mirrored = (0..0, 0..0);
        if let Some(mirror) = mirror {
            let mut points: Vec<(Component, usize)> = Vec::new();
            for wall in &space.walls.list {
                points.push((wall.component, wall.index));
                points.extend(wall.terms.iter().map(|&(c, i, _)| (c, i)));
            }
            for lent in &space.walls.electric {
                points.push((lent.component, lent.index));
                points.extend(lent.terms.iter().map(|&(c, i, _)| (c, i)));
            }
            for component in Component::ALL {
                points.extend(
                    space.sites[component.index()]
                        .iter()
                        .map(|site| (component, site.index)),
                );
            }
            for sheet in &lumped.sheets {
                points.push((Component::ALL[sheet.place / size], sheet.place % size));
            }
            for segment in &space.oblique.segments {
                points.extend(segment.taps.iter().map(|&(c, i, ..)| (c, i)));
            }
            points.sort_by_key(|&(c, i)| (c.index(), i));
            points.dedup_by_key(|&mut (c, i)| (c.index(), i));
            for electric in [false, true] {
                let start = copies.len();
                for &(component, index) in points.iter().filter(|(c, _)| c.electric() == electric) {
                    if mirror.fold(component, index).0 != index {
                        copies.push(mirror.copy(component, component.index() * size, index));
                    }
                }
                if electric {
                    mirrored.1 = start..copies.len();
                } else {
                    mirrored.0 = start..copies.len();
                }
            }
        }
        // What the recording reads above a half run's planes it reads at
        // their images, as the CPU's fields do.
        let fold_reads = |reads: Vec<u32>| -> Vec<u32> {
            match mirror {
                None => reads,
                Some(mirror) => reads
                    .into_iter()
                    .map(|index| {
                        let index = index as usize;
                        if index >= 6 * size {
                            return index as u32;
                        }
                        let component = Component::ALL[index / size];
                        (component.index() * size + mirror.fold(component, index % size).0) as u32
                    })
                    .collect(),
            }
        };

        // The recording's reads, per tap.
        let mut taps = HashMap::new();
        let mut largest = 0;
        let tap_count = mesh.map_or(0, GridMesh::tap_count);
        for tap in 0..tap_count {
            let mesh = mesh.expect("taps come from a mesh");
            for needs in [Needs::Both, Needs::Electric, Needs::Magnetic] {
                let reads = fold_reads(mesh.tap_reads(tap, needs));
                if needs == Needs::Both {
                    largest += reads.len();
                }
                taps.insert((tap, needs), reads);
            }
        }
        if mesh.is_some_and(GridMesh::dispersive_losses) {
            return Err(
                "the energy balance of dispersive materials is not taken on the GPU yet; run \
                 the setup with fdtd_3d"
                    .into(),
            );
        }
        let mut every_step = fold_reads(mesh.map(GridMesh::step_reads).unwrap_or_default());
        let wall_losses = mesh.map(GridMesh::wall_losses).unwrap_or_default();
        // A batch takes at least one step, whatever it reads.
        let extra_reads = lumped.sheets.len()
            + 2 * wall_losses.len()
            + 2 * mesh.map_or(0, |mesh| mesh.wire_losses().len());
        let gather_capacity =
            (4 * parts * (largest + every_step.len() + extra_reads)).max(GATHER_FLOOR);
        let groups = size.div_ceil(256).clamp(1, ENERGY_GROUPS);
        let waves = slots.len();

        let largest_binding = [4 * 6 * size, 4 * psi_len, 4 * gather_capacity]
            .into_iter()
            .max()
            .unwrap_or(0) as u64;
        let most = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size);
        // Each field set's range of a buffer starts where a binding may.
        let align = limits.min_storage_buffer_offset_alignment as usize;
        let stride = |bytes: usize| bytes.max(16).next_multiple_of(align);
        if largest_binding > most
            || (parts * stride(4 * 6 * size.max(psi_len))) as u64 > limits.max_buffer_size
        {
            return Err(format!(
                "the grid needs {} MB in one buffer, more than the GPU {name} takes ({} MB); \
                 run the setup with the 3D FDTD",
                largest_binding >> 20,
                most >> 20
            ));
        }

        let storage = |label: &str, contents: &[u8]| {
            use wgpu::util::DeviceExt;
            // A binding may not be empty.
            let mut bytes = contents.to_vec();
            bytes.resize(bytes.len().max(16), 0);
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: &bytes,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            })
        };
        let empty = |label: &str, bytes: usize, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: bytes.max(16) as u64,
                usage,
                mapped_at_creation: false,
            })
        };
        let storage_usage = wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC;
        let fields_buffer = empty("fields", parts * stride(4 * 6 * size), storage_usage);
        let psi = empty("psi", parts * stride(4 * psi_len), storage_usage);
        // Two places to a word where they fit in 16 bits, which saves a
        // quarter of what the update reads and writes.
        let narrow = space.table.len() <= 1 << 16;
        let places: Vec<u32> = if narrow {
            space
                .places
                .chunks(2)
                .map(|pair| pair[0] | pair.get(1).map_or(0, |high| high << 16))
                .collect()
        } else {
            space.places.clone()
        };
        let coef = storage("coefficients", bytemuck::cast_slice(&places));
        let table = storage("table", bytemuck::cast_slice(&table));
        let axes = storage("axes", bytemuck::cast_slice(&axes));
        let targets_buffer = storage("targets", bytemuck::cast_slice(&targets));
        let terms = storage("terms", bytemuck::cast_slice(&terms));
        let copies_buffer = storage("copies", bytemuck::cast_slice(&copies));
        let aux = storage("aux", bytemuck::cast_slice(&aux_values));
        let records = storage("records", bytemuck::cast_slice(&records));
        // `lumped`: the sheets' headers, then per sheet its map's
        // coefficients where they do not vary and its state, then every
        // sheet's E as the update left it, for the CPU's books; then per
        // lossy metal's surface its target, weight, term count and terms
        // (R, its current's own share, the H values'), then its state (H
        // after the last step, H at the step's middle, the wall's E, and
        // the terms' currents); last, the surfaces' places.
        let sheet_count = lumped.sheets.len();
        let mut lumped_words: Vec<u32> = vec![0; SHEET_WORDS * sheet_count];
        let mut varying_words = 0;
        let float = |value: f64| (value as f32).to_bits();
        for (k, ((sheet, first), &varies)) in lumped
            .sheets
            .iter()
            .zip(&lumped.first)
            .zip(&lumped.varies)
            .enumerate()
        {
            let Some(first) = first else {
                lumped_words[SHEET_WORDS * k..SHEET_WORDS * (k + 1)].copy_from_slice(&[
                    sheet.place as u32,
                    float(sheet.g),
                    float(sheet.cb),
                    0,
                    NONE,
                    NONE,
                    0,
                    SOLVED,
                ]);
                continue;
            };
            let n = first.c.len();
            if n > SHEET_STATE {
                return Err(format!(
                    "an element's state has {n} values, more than the GPU steps ({SHEET_STATE}): \
                     fit its block with fewer poles, or run the setup with the 3D FDTD"
                ));
            }
            let block = 1 + n * (n + 2);
            let (coef, varying) = if varies {
                varying_words += block;
                (NONE, (varying_words - block) as u32)
            } else {
                let at = lumped_words.len() as u32;
                lumped_words.extend(affine_words(first).map(f32::to_bits));
                (at, NONE)
            };
            let state = lumped_words.len() as u32;
            lumped_words.extend(std::iter::repeat_n(0, n));
            lumped_words[SHEET_WORDS * k..SHEET_WORDS * (k + 1)].copy_from_slice(&[
                sheet.place as u32,
                float(sheet.g),
                float(sheet.cb),
                n as u32,
                coef,
                varying,
                state,
                if first.pinned { PINNED } else { MAPPED },
            ]);
        }
        let free_at = lumped_words.len();
        lumped_words.extend(std::iter::repeat_n(0, sheet_count));
        // Conductors' walls: a header each, then the terms (E, weight).
        let walls = &space.walls.list;
        let mut words: Vec<u32> = Vec::new();
        let mut wall_terms: Vec<u32> = Vec::new();
        let mut surfaces: Vec<u32> = Vec::new();
        for wall in walls {
            let surface = match &wall.surface {
                Some(surface) => {
                    let (weight, list) = surface.terms();
                    let at = lumped_words.len() as u32;
                    lumped_words.extend([
                        (wall.component.index() * size + wall.index) as u32,
                        float(weight),
                        list.len() as u32,
                    ]);
                    lumped_words.extend(list.iter().flatten().map(|&value| float(value)));
                    lumped_words.extend(std::iter::repeat_n(0, 3 + list.len()));
                    surfaces.push(at);
                    at
                }
                None => NONE,
            };
            let header: [u32; WALL_WORDS] = [
                (wall.component.index() * size + wall.index) as u32,
                (wall_terms.len() / 2) as u32,
                wall.terms.len() as u32,
                (wall.b as f32).to_bits(),
                surface,
                0,
            ];
            words.extend(header);
            for &(component, index, weight) in &wall.terms {
                wall_terms.extend([
                    (component.index() * size + index) as u32,
                    (weight as f32).to_bits(),
                ]);
            }
        }
        // The borrowing faces' E points after them, alike without a
        // surface, each with its medium's b as the run has it.
        for lent in &space.walls.electric {
            words.extend([
                (lent.component.index() * size + lent.index) as u32,
                (wall_terms.len() / 2) as u32,
                lent.terms.len() as u32,
                (space.entry(lent.component, lent.index).b as f32).to_bits(),
                NONE,
                0,
            ]);
            for &(component, index, weight) in &lent.terms {
                wall_terms.extend([
                    (component.index() * size + index) as u32,
                    (weight as f32).to_bits(),
                ]);
            }
        }
        words.extend(wall_terms);
        let surfaces_at = lumped_words.len();
        lumped_words.extend(&surfaces);
        let wires = wire_words(space, &mut lumped_words);
        // What every step gathers beyond the fields, first: the sheets' E,
        // then the middle H and the wall's E of each surface the energy
        // balance takes.
        let beyond = |at: usize| (6 * size + at) as u32;
        let mut extras: Vec<u32> = (0..sheet_count).map(|k| beyond(free_at + k)).collect();
        for &k in &wall_losses {
            let at = surfaces[k] as usize;
            let state = at + 3 + 3 * lumped_words[at + 2] as usize;
            extras.extend([beyond(state + 1), beyond(state + 2)]);
        }
        // Then each lossy straight wire's segment's current at the step's
        // middle and its impedance's voltage.
        let wire_losses = mesh.map(GridMesh::wire_losses).unwrap_or_default();
        for &k in &wire_losses {
            extras.extend([beyond(wires.middle_at + k), beyond(wires.field_at + k)]);
        }
        if 6 * size + lumped_words.len() >= NEGATE as usize {
            return Err("the grid has too many points for the GPU's indices".into());
        }
        let extra_count = extras.len();
        extras.extend(every_step);
        every_step = extras;
        let walls_buffer = storage("walls", bytemuck::cast_slice(&words));
        // The general points, E's then H's: POINT_WORDS each (target,
        // first term, term count, nonlinear, ε or μ, dt σ/2, ε₀χ⁽²⁾,
        // ε₀χ⁽³⁾, and the place of its values in each step's drives where
        // they change in time), then their terms, TERM_WORDS each (kind
        // and four coefficients). Their state: per point the flux, the
        // field before the update and E⊥², then per term its two values.
        let mut points: Vec<u32> = Vec::new();
        let mut point_terms: Vec<u32> = Vec::new();
        let mut counts = [0usize; 2];
        let mut values = 0usize;
        let dt = space.dt;
        for component in Component::E.into_iter().chain(Component::H) {
            for point in general.points(component) {
                counts[usize::from(!component.electric())] += 1;
                let coefficients = point.coefficients();
                let float = |value: f64| (value as f32).to_bits();
                let slot = if general.changing(component) {
                    values += 2 + 4 * coefficients.len();
                    (values - 2 - 4 * coefficients.len()) as u32
                } else {
                    NONE
                };
                points.extend([
                    (component.index() * size + point.index) as u32,
                    (point_terms.len() / TERM_WORDS) as u32,
                    coefficients.len() as u32,
                    u32::from(point.nonlinear != (0.0, 0.0)),
                    float(point.vacuum * point.relative),
                    float(dt * point.conductivity() / 2.0),
                    float(point.vacuum * point.nonlinear.0),
                    float(point.vacuum * point.nonlinear.1),
                    slot,
                    0,
                    0,
                    0,
                ]);
                for term in coefficients {
                    let kind = match term {
                        Coefficients::Debye { .. } => 0,
                        Coefficients::Pair { .. } => 1,
                        Coefficients::Oscillator { .. } => 2,
                    };
                    point_terms.push(kind);
                    point_terms.extend(coefficient_words(term).map(f32::to_bits));
                    point_terms.extend([0; TERM_WORDS - 5]);
                }
            }
        }
        let general_points = counts[0] + counts[1];
        let general_terms = point_terms.len() / TERM_WORDS;
        points.extend(point_terms);
        let general_buffer = storage("general", bytemuck::cast_slice(&points));
        // A step's drives: the waves', the general points' values, each
        // sheet's drive, then the varying sheets' maps.
        // A step's drives: the waves', the general points' values, each
        // sheet's drive, the varying sheets' maps, then a Bloch-periodic
        // run's feed samples.
        let sample_count = samples[0].len() + samples[1].len();
        let row = waves + values + sheet_count + varying_words + sample_count;
        // Each field set's `lumped` starts as the first's.
        let lumped_bytes = 4 * lumped_words.len();
        let mut lumped_parts = vec![0u8; parts * stride(lumped_bytes)];
        for part in 0..parts {
            let at = part * stride(lumped_bytes);
            lumped_parts[at..at + lumped_bytes]
                .copy_from_slice(bytemuck::cast_slice(&lumped_words));
        }
        let lumped_buffer = storage("lumped", &lumped_parts);
        let state_bytes = 4 * (4 * general_points + 2 * general_terms);
        let general_state = empty("general state", parts * stride(state_bytes), storage_usage);
        let set = || {
            (
                empty("drives", 4 * BATCH * row, storage_usage),
                empty("gather index", 4 * gather_capacity, storage_usage),
                empty("gathered", 4 * gather_capacity, storage_usage),
                empty("partials", 4 * parts * BATCH * groups, storage_usage),
                empty(
                    "staging",
                    4 * (gather_capacity + parts * BATCH * groups),
                    wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                ),
                empty(
                    "steps",
                    STEP_STRIDE as usize * parts * BATCH,
                    wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                ),
            )
        };
        let buffers = [set(), set()];

        let source = shader(ShaderSpec {
            n,
            s,
            grid: grid(stepped),
            mirrored: (mirrored.0.clone(), mirrored.1.clone()),
            size,
            targets: (jh, je),
            aux: (ae, ah),
            waves,
            groups,
            psi_base,
            psi_count,
            copies: (&ranges_h, &ranges_e),
            wraps: (&wraps_h, &wraps_e),
            bloch: bloch.is_some(),
            samples_at: row - sample_count,
            walls: (walls.len(), space.walls.electric.len()),
            general: (counts[0], counts[1]),
            values,
            sheets: sheet_count,
            row,
            free_at,
            surfaces: (surfaces.len(), surfaces_at),
            dt,
            narrow,
            wires,
        });
        let module = shader_module(&device, "fdtd_3d", source);

        let entry = |binding: u32, kind: wgpu::BufferBindingType, dynamic: bool| {
            wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: kind,
                    has_dynamic_offset: dynamic,
                    min_binding_size: None,
                },
                count: None,
            }
        };
        bindings_fit(
            &[
                ("coefficients", coef.size()),
                ("table", table.size()),
                ("axes", axes.size()),
                ("targets", targets_buffer.size()),
                ("terms", terms.size()),
                ("copies", copies_buffer.size()),
                ("aux", aux.size()),
                ("records", records.size()),
                ("walls", walls_buffer.size()),
                ("general points", general_buffer.size()),
                ("general state", state_bytes as u64),
                ("lumped elements", lumped_bytes as u64),
            ],
            most,
            &name,
        )?;
        let read = wgpu::BufferBindingType::Storage { read_only: true };
        let write = wgpu::BufferBindingType::Storage { read_only: false };
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fdtd_3d"),
            entries: &[
                entry(0, write, false),
                entry(1, write, false),
                entry(2, read, false),
                entry(3, read, false),
                entry(4, read, false),
                entry(5, read, false),
                entry(6, read, false),
                entry(7, read, false),
                entry(8, write, false),
                entry(9, read, false),
                entry(10, read, false),
                entry(11, read, false),
                entry(12, write, false),
                entry(13, write, false),
                entry(14, wgpu::BufferBindingType::Uniform, true),
                entry(15, read, false),
                entry(16, read, false),
                entry(17, write, false),
                entry(18, write, false),
                entry(19, write, false),
            ],
        });
        fn whole(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry {
                binding,
                resource: buffer.as_entire_binding(),
            }
        }
        // Field set `part`'s range of a buffer of `bytes` per set, where
        // there are two.
        fn ranged(
            binding: u32,
            buffer: &wgpu::Buffer,
            span: Option<(u64, u64)>,
        ) -> wgpu::BindGroupEntry<'_> {
            let Some((offset, size)) = span else {
                return whole(binding, buffer);
            };
            wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer,
                    offset,
                    size: wgpu::BufferSize::new(size),
                }),
            }
        }
        let span = |bytes: usize, part: usize| {
            (parts > 1).then(|| ((part * stride(bytes)) as u64, bytes.max(16) as u64))
        };
        // `other`, the other set's fields where the wraps read them.
        let unused = empty("unused", 16, storage_usage);
        let sets = buffers.map(
            |(drives, gather_index, gathered, partials, staging, steps)| {
                let bind_groups = (0..parts)
                    .map(|part| {
                        let other = match parts {
                            1 => whole(19, &unused),
                            _ => ranged(19, &fields_buffer, span(4 * 6 * size, 1 - part)),
                        };
                        device.create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some("fdtd_3d"),
                            layout: &bind_layout,
                            entries: &[
                                ranged(0, &fields_buffer, span(4 * 6 * size, part)),
                                ranged(1, &psi, span(4 * psi_len, part)),
                                whole(2, &coef),
                                whole(3, &table),
                                whole(4, &axes),
                                whole(5, &targets_buffer),
                                whole(6, &terms),
                                whole(7, &copies_buffer),
                                whole(8, &aux),
                                whole(9, &records),
                                whole(10, &drives),
                                whole(11, &gather_index),
                                whole(12, &gathered),
                                whole(13, &partials),
                                wgpu::BindGroupEntry {
                                    binding: 14,
                                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                        buffer: &steps,
                                        offset: 0,
                                        size: wgpu::BufferSize::new(
                                            std::mem::size_of::<Step>() as u64
                                        ),
                                    }),
                                },
                                whole(15, &walls_buffer),
                                whole(16, &general_buffer),
                                ranged(17, &general_state, span(state_bytes, part)),
                                ranged(18, &lumped_buffer, span(lumped_bytes, part)),
                                other,
                            ],
                        })
                    })
                    .collect();
                Set {
                    drives,
                    gather_index,
                    gathered,
                    partials,
                    staging,
                    steps,
                    bind_groups,
                }
            },
        );
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fdtd_3d"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
        let pipeline = |name: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let some = |count: usize, name: &str| (count > 0).then(|| pipeline(name));
        let copy_pipelines = |ranges: &[std::ops::Range<usize>], field: &str| {
            ranges
                .iter()
                .enumerate()
                .filter(|(_, range)| !range.is_empty())
                .map(|(axis, range)| (pipeline(&format!("copy_{field}{axis}")), range.len()))
                .collect()
        };
        let pipelines = Pipelines {
            update_h: pipeline("update_h"),
            update_e: pipeline("update_e"),
            correct_h: some(jh, "correct_h"),
            correct_e: some(je, "correct_e"),
            walls_h: some(walls.len(), "walls_h").map(|pipeline| (pipeline, walls.len())),
            walls_e: some(space.walls.electric.len(), "walls_e")
                .map(|pipeline| (pipeline, space.walls.electric.len())),
            surfaces_h: some(surfaces.len(), "surfaces_h")
                .map(|pipeline| (pipeline, surfaces.len())),
            sheets_e: some(sheet_count, "sheets_e").map(|pipeline| (pipeline, sheet_count)),
            solved_e: lumped
                .first
                .iter()
                .any(Option::is_none)
                .then(|| (pipeline("solved_e"), sheet_count)),
            keep: some(counts[0] + counts[1], "keep_all")
                .map(|pipeline| (pipeline, counts[0] + counts[1])),
            general_e: some(counts[0], "general_e").map(|pipeline| (pipeline, counts[0])),
            general_h: some(counts[1], "general_h").map(|pipeline| (pipeline, counts[1])),
            copies_h: copy_pipelines(&ranges_h, "h"),
            copies_e: copy_pipelines(&ranges_e, "e"),
            mirror_h: some(mirrored.0.len(), "mirror_h")
                .map(|pipeline| (pipeline, mirrored.0.len())),
            mirror_e: some(mirrored.1.len(), "mirror_e")
                .map(|pipeline| (pipeline, mirrored.1.len())),
            wraps_h: wraps_h
                .iter()
                .map(|(axis, range, ..)| (pipeline(&format!("wrap_h{axis}")), range.len()))
                .collect(),
            wraps_e: wraps_e
                .iter()
                .map(|(axis, range, ..)| (pipeline(&format!("wrap_e{axis}")), range.len()))
                .collect(),
            wire_current: some(wires.segments, "wire_current")
                .map(|pipeline| (pipeline, wires.segments)),
            wire_inject: some(wires.edges + wires.nodes, "wire_inject")
                .map(|pipeline| (pipeline, wires.edges + wires.nodes)),
            record: pipeline("record"),
        };
        Ok(Self {
            adapter: name,
            s: stepped,
            targets: (jh, je),
            waves,
            values,
            sheets: sheet_count,
            varying: lumped
                .varies
                .iter()
                .zip(&lumped.first)
                .map(|(&varies, first)| {
                    let first = first.as_ref().filter(|_| varies)?;
                    Some(1 + first.c.len() * (first.c.len() + 2))
                })
                .collect(),
            sync: lumped.first.iter().any(Option::is_none),
            solved: (0..sheet_count)
                .filter(|&k| lumped.first[k].is_none())
                .collect(),
            parts,
            samples,
            extras: extra_count,
            wall_extras: 2 * wall_losses.len(),
            aux: (ae, ah),
            gather_capacity,
            groups,
            sets,
            next_set: 0,
            pipelines,
            taps,
            every_step,
            pending: VecDeque::new(),
            profile: Profile::new(&device, &queue),
            device,
            queue,
            current: None,
            fields: fields_buffer,
            coarse: None,
        })
    }

    /// Steps `coarse`, the coarse grid around this one, in this one's
    /// batches, coupled to it by `lists`.
    pub fn attach(&mut self, coarse: Gpu, lists: GpuLists) -> Result<(), String> {
        if self.parts != 1 || coarse.parts != 1 {
            return Err("subgridding takes one field set on the GPU".into());
        }
        if coarse.values > 0
            || coarse.pipelines.keep.is_some()
            || coarse.pipelines.walls_h.is_some()
        {
            return Err("subgridding on the GPU takes a background without dispersion".into());
        }
        // The fine box holds every wire, and the coarse grid none, whose
        // wires the coupling would not step.
        if coarse.pipelines.wire_current.is_some() {
            return Err("the coarse grid around a subgrid holds straight thin wires".into());
        }
        let device = &self.device;
        let constants: String = lists
            .constants
            .iter()
            .map(|(name, value)| format!("const {name}: u32 = {value}u;\n"))
            .collect();
        let source = include_str!("subgrid/coupling.wgsl").replace("{CONSTANTS}", &constants);
        let module = shader_module(device, "subgrid", source);
        let storage = |label: &str, contents: &[u8]| {
            use wgpu::util::DeviceExt;
            let mut bytes = contents.to_vec();
            bytes.resize(bytes.len().max(16), 0);
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: &bytes,
                usage: wgpu::BufferUsages::STORAGE,
            })
        };
        let count = |name: &str| {
            lists
                .constants
                .iter()
                .find(|(n, _)| *n == name)
                .map_or(0, |&(_, value)| value)
        };
        let (ch, ns, nh) = (count("CH"), count("NS"), count("NH"));
        let list = storage("subgrid list", bytemuck::cast_slice(&lists.words));
        let weight = storage("subgrid weights", bytemuck::cast_slice(&lists.weights));
        let before = storage("subgrid before", &vec![0u8; 4 * ns]);
        let pull = storage("subgrid pull", &vec![0u8; 4 * nh]);
        let psi = storage("subgrid psi", &vec![0u8; 4 * (count("NGS") + count("NGH"))]);
        let entry = |binding: u32, read_only: bool| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("subgrid"),
            entries: &[
                entry(0, false),
                entry(1, false),
                entry(2, true),
                entry(3, true),
                entry(4, false),
                entry(5, false),
                entry(6, false),
            ],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("subgrid"),
            layout: &layout,
            entries: &[
                &self.fields,
                &coarse.fields,
                &list,
                &weight,
                &before,
                &pull,
                &psi,
            ]
            .iter()
            .enumerate()
            .map(|(binding, buffer)| wgpu::BindGroupEntry {
                binding: binding as u32,
                resource: buffer.as_entire_binding(),
            })
            .collect::<Vec<_>>(),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("subgrid"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let kernels = [
            ("after_h", ch + ns),
            ("sums", nh),
            ("surface", ns),
            ("set_fine", nh),
        ]
        .into_iter()
        .map(|(name, count)| {
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            });
            (pipeline, count)
        })
        .collect();
        // The staging buffers take the coarse grid's partial sums after the
        // fine box's.
        let bytes = self.partials_at() + 4 * (BATCH * (self.groups + coarse.groups)) as u64;
        for set in &mut self.sets {
            set.staging = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("staging"),
                size: bytes,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        self.coarse = Some(Coarse {
            gpu: Box::new(coarse),
            bind_group,
            kernels,
        });
        Ok(())
    }

    /// What one step's recording reads, given the taps it samples.
    pub fn reads(&self, taps: &[(usize, Needs)]) -> Vec<u32> {
        let mut reads = self.every_step.clone();
        for key in taps {
            if let Some(tap) = self.taps.get(key) {
                reads.extend_from_slice(tap);
            }
        }
        reads
    }

    /// How many values one batch may gather in all.
    pub fn capacity(&self) -> usize {
        self.gather_capacity
    }

    pub fn waves(&self) -> usize {
        self.waves
    }

    /// The general points' values per step that change in time.
    pub fn values(&self) -> usize {
        self.values
    }

    /// Whether each batch takes one step, a diode's or a circuit's being
    /// solved on the CPU between.
    pub fn sync(&self) -> bool {
        self.sync
    }

    /// Appends a step's sheets' part of its drives, from their maps for
    /// the step: each sheet's drive, or for a diode or a circuit its
    /// sheet's E as the CPU solved it, `solved`; then the varying ones'
    /// coefficients.
    pub fn sheet_drives(&self, affines: &[Option<Affine>], solved: &[f64], drives: &mut Vec<f32>) {
        drives.extend((0..self.sheets).map(|k| match &affines[k] {
            Some(affine) => affine.drive as f32,
            None => solved[k] as f32,
        }));
        for (k, varying) in self.varying.iter().enumerate() {
            if varying.is_some() {
                drives.extend(affine_words(affines[k].as_ref().expect("a varying map")));
            }
        }
    }

    /// The field sets: 2 for a Bloch-periodic run.
    pub fn parts(&self) -> usize {
        self.parts
    }

    /// Appends a Bloch-periodic run's feed samples that a step's H
    /// corrections read, or its E corrections (`electric`), from the feeds
    /// as they are then.
    pub fn bloch_samples(&self, feeds: &[BlochWave], electric: bool, drives: &mut Vec<f32>) {
        drives.extend(
            self.samples[usize::from(electric)]
                .iter()
                .map(|&(wave, field, n)| feeds[wave].feed.value(field, n) as f32),
        );
    }

    /// The sheets' E as step `n`'s update left it, before their own step.
    pub fn sheet_free(&self, n: usize) -> &[f32] {
        &self.step_extras(n, 0)[..self.sheets]
    }

    /// Step `n`'s middle H and wall's E of each surface the energy balance
    /// takes, in pairs, in field set `part`.
    pub fn surface_losses(&self, n: usize, part: usize) -> &[f32] {
        &self.step_extras(n, part)[self.sheets..self.sheets + self.wall_extras]
    }

    /// Step `n`'s current at the step's middle and impedance's voltage per
    /// length of each lossy straight wire's segment the energy balance
    /// takes, in pairs, in field set `part`.
    pub fn wire_losses(&self, n: usize, part: usize) -> &[f32] {
        &self.step_extras(n, part)[self.sheets + self.wall_extras..]
    }

    fn step_extras(&self, n: usize, part: usize) -> &[f32] {
        let current = self.current.as_ref().expect("a batch");
        let at = current.gathered.offsets[(n - current.first) * self.parts + part];
        &current.gathered.values[at..at + self.extras]
    }

    /// Encodes stepping the fields from step `first`, one step per entry
    /// of `reads` and field set, which says what to gather after it (step
    /// by step, each set's in turn), and `energy` whether to sum the
    /// energy after it. [`Gpu::send`] submits it with its drives, so that
    /// a batch is encoded while the GPU steps the one before and only the
    /// drives wait for what the CPU solves between steps.
    pub fn prepare(
        &mut self,
        first: usize,
        reads: Vec<Vec<u32>>,
        energy: &[bool],
    ) -> Result<Prepared, String> {
        let parts = self.parts;
        let steps = reads.len() / parts;
        assert!(steps <= BATCH);
        let set = self.next_set;
        self.next_set = 1 - set;
        let buffers = &self.sets[set];
        let mut offsets = Vec::with_capacity(reads.len() + 1);
        let mut indices: Vec<u32> = Vec::new();
        let mut uniforms = vec![0u8; STEP_STRIDE as usize * reads.len()];
        let mut slot = 0;
        let mut slots = Vec::with_capacity(reads.len());
        for (entry, step_reads) in reads.iter().enumerate() {
            let k = entry / parts;
            offsets.push(indices.len());
            let info = Step {
                k: k as u32,
                gather_offset: indices.len() as u32,
                gather_count: step_reads.len() as u32,
                energy_slot: if energy[k] { slot as u32 } else { NONE },
                part: (entry % parts) as u32,
                pad: [0; 3],
            };
            indices.extend_from_slice(step_reads);
            slots.push(energy[k].then(|| {
                slot += 1;
                slot - 1
            }));
            let at = entry * STEP_STRIDE as usize;
            uniforms[at..at + std::mem::size_of::<Step>()]
                .copy_from_slice(bytemuck::bytes_of(&info));
        }
        offsets.push(indices.len());
        if indices.len() > self.gather_capacity {
            return Err("a batch gathers more than the GPU's buffer holds".into());
        }
        self.queue.write_buffer(&buffers.steps, 0, &uniforms);
        if let Some(coarse) = &self.coarse {
            let mut uniforms = vec![0u8; STEP_STRIDE as usize * steps];
            for (k, slot) in slots.iter().enumerate() {
                let info = Step {
                    k: k as u32,
                    gather_offset: 0,
                    gather_count: 0,
                    energy_slot: slot.map_or(NONE, |slot| slot as u32),
                    part: 0,
                    pad: [0; 3],
                };
                let at = k * STEP_STRIDE as usize;
                uniforms[at..at + std::mem::size_of::<Step>()]
                    .copy_from_slice(bytemuck::bytes_of(&info));
            }
            self.queue
                .write_buffer(&coarse.gpu.sets[set].steps, 0, &uniforms);
        }
        if !indices.is_empty() {
            self.queue
                .write_buffer(&buffers.gather_index, 0, bytemuck::cast_slice(&indices));
        }

        let timed = self.profile.as_mut().is_some_and(|profile| {
            profile.batches += 1;
            profile.batches % Profile::EVERY == 2 && steps == BATCH
        });
        let mut stamps: Vec<&'static str> = Vec::new();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: None,
                timestamp_writes: None,
            });
            let grid = grid(self.s);
            // The 1D grids' points take workgroups past the grid's along z.
            let layer = (grid[0] * grid[1]) as usize * WORKGROUP.iter().product::<usize>();
            let (ae, ah) = self.aux;
            let (z_h, z_e) = (
                grid[2] + ah.div_ceil(layer) as u32,
                grid[2] + ae.div_ceil(layer) as u32,
            );
            let linear = |count: usize| count.div_ceil(64) as u32;
            let p = &self.pipelines;
            let (jh, je) = self.targets;
            let queries = timed.then(|| self.profile.as_ref().map(|profile| &profile.queries));
            let mut stamp = |pass: &mut wgpu::ComputePass<'_>, label: &'static str| {
                if let Some(Some(queries)) = queries
                    && (stamps.len() as u32) < Profile::QUERIES
                {
                    pass.write_timestamp(queries, stamps.len() as u32);
                    stamps.push(label);
                }
            };
            stamp(&mut pass, "start");
            for k in 0..steps {
                // Each field set takes its range of the buffers and its
                // entry of the steps' uniforms.
                let bound = std::cell::Cell::new(None);
                let bind = |pass: &mut wgpu::ComputePass<'_>, part: usize| {
                    if bound.get() != Some(part) {
                        let offset = [((k * parts + part) as u64 * STEP_STRIDE) as u32];
                        pass.set_bind_group(0, &buffers.bind_groups[part], &offset);
                        bound.set(Some(part));
                    }
                };
                // The coarse grid's update of `field` and the coupling's
                // kernels `kernels` around it, which bind their own groups.
                let coarse_step =
                    |pass: &mut wgpu::ComputePass<'_>,
                     stamp: &mut dyn FnMut(&mut wgpu::ComputePass<'_>, &'static str),
                     electric: bool| {
                        let Some(coarse) = &self.coarse else {
                            return;
                        };
                        bound.set(None);
                        let kernels =
                            |pass: &mut wgpu::ComputePass<'_>, range: std::ops::Range<usize>| {
                                pass.set_bind_group(0, &coarse.bind_group, &[]);
                                for (pipeline, count) in &coarse.kernels[range] {
                                    if *count > 0 {
                                        pass.set_pipeline(pipeline);
                                        pass.dispatch_workgroups(linear(*count), 1, 1);
                                    }
                                }
                            };
                        let c = &coarse.gpu;
                        let offset = [(k as u64 * STEP_STRIDE) as u32];
                        pass.set_bind_group(0, &c.sets[set].bind_groups[0], &offset);
                        let cp = &c.pipelines;
                        pass.set_pipeline(if electric { &cp.update_e } else { &cp.update_h });
                        let cg = self::grid(c.s);
                        pass.dispatch_workgroups(cg[0], cg[1], cg[2]);
                        for (pipeline, count) in if electric { &cp.copies_e } else { &cp.copies_h }
                        {
                            pass.set_pipeline(pipeline);
                            pass.dispatch_workgroups(linear(*count), 1, 1);
                        }
                        if electric {
                            kernels(pass, 1..4);
                        } else {
                            kernels(pass, 0..1);
                        }
                        stamp(pass, if electric { "coarse_e" } else { "coarse_h" });
                    };
                for part in 0..parts {
                    bind(&mut pass, part);
                    if let Some((pipeline, count)) = &p.solved_e {
                        pass.set_pipeline(pipeline);
                        pass.dispatch_workgroups(linear(*count), 1, 1);
                        stamp(&mut pass, "solved_e");
                    }
                    if let Some((pipeline, count)) = &p.keep {
                        pass.set_pipeline(pipeline);
                        pass.dispatch_workgroups(linear(*count), 1, 1);
                        stamp(&mut pass, "keep");
                    }
                    pass.set_pipeline(&p.update_h);
                    pass.dispatch_workgroups(grid[0], grid[1], z_h);
                    stamp(&mut pass, "update_h");
                    if let Some((pipeline, count)) = &p.mirror_h {
                        pass.set_pipeline(pipeline);
                        pass.dispatch_workgroups(linear(*count), 1, 1);
                        stamp(&mut pass, "mirror_h");
                    }
                    if let Some((pipeline, count)) = &p.walls_h {
                        pass.set_pipeline(pipeline);
                        pass.dispatch_workgroups(linear(*count), 1, 1);
                        stamp(&mut pass, "walls_h");
                    }
                    if let Some(pipeline) = &p.correct_h {
                        pass.set_pipeline(pipeline);
                        pass.dispatch_workgroups(linear(jh), 1, 1);
                        stamp(&mut pass, "correct_h");
                    }
                    if let Some((pipeline, count)) = &p.surfaces_h {
                        pass.set_pipeline(pipeline);
                        pass.dispatch_workgroups(linear(*count), 1, 1);
                        stamp(&mut pass, "surfaces_h");
                    }
                    if let Some((pipeline, count)) = &p.general_h {
                        pass.set_pipeline(pipeline);
                        pass.dispatch_workgroups(linear(*count), 1, 1);
                        stamp(&mut pass, "general_h");
                    }
                    for (pipeline, count) in &p.copies_h {
                        pass.set_pipeline(pipeline);
                        pass.dispatch_workgroups(linear(*count), 1, 1);
                        stamp(&mut pass, "copies_h");
                    }
                }
                // The wraps read and write both sets, the real part as `f`.
                for (pipeline, count) in &p.wraps_h {
                    bind(&mut pass, 0);
                    pass.set_pipeline(pipeline);
                    pass.dispatch_workgroups(linear(*count), 1, 1);
                    stamp(&mut pass, "wraps_h");
                }
                coarse_step(&mut pass, &mut stamp, false);
                for part in 0..parts {
                    bind(&mut pass, part);
                    if let Some((pipeline, count)) = &p.wire_current {
                        pass.set_pipeline(pipeline);
                        pass.dispatch_workgroups(linear(*count), 1, 1);
                        stamp(&mut pass, "wire_current");
                    }
                    pass.set_pipeline(&p.update_e);
                    pass.dispatch_workgroups(grid[0], grid[1], z_e);
                    stamp(&mut pass, "update_e");
                    if let Some((pipeline, count)) = &p.mirror_e {
                        pass.set_pipeline(pipeline);
                        pass.dispatch_workgroups(linear(*count), 1, 1);
                        stamp(&mut pass, "mirror_e");
                    }
                    // Before the walls, which read E, as on the CPU.
                    if let Some((pipeline, count)) = &p.wire_inject {
                        pass.set_pipeline(pipeline);
                        pass.dispatch_workgroups(linear(*count), 1, 1);
                        stamp(&mut pass, "wire_inject");
                    }
                    if let Some((pipeline, count)) = &p.walls_e {
                        pass.set_pipeline(pipeline);
                        pass.dispatch_workgroups(linear(*count), 1, 1);
                        stamp(&mut pass, "walls_e");
                    }
                    if let Some(pipeline) = &p.correct_e {
                        pass.set_pipeline(pipeline);
                        pass.dispatch_workgroups(linear(je), 1, 1);
                        stamp(&mut pass, "correct_e");
                    }
                    if let Some((pipeline, count)) = &p.general_e {
                        pass.set_pipeline(pipeline);
                        pass.dispatch_workgroups(linear(*count), 1, 1);
                        stamp(&mut pass, "general_e");
                    }
                    for (pipeline, count) in &p.copies_e {
                        pass.set_pipeline(pipeline);
                        pass.dispatch_workgroups(linear(*count), 1, 1);
                        stamp(&mut pass, "copies_e");
                    }
                    if let Some((pipeline, count)) = &p.sheets_e {
                        pass.set_pipeline(pipeline);
                        pass.dispatch_workgroups(linear(*count), 1, 1);
                        stamp(&mut pass, "sheets_e");
                    }
                }
                for (pipeline, count) in &p.wraps_e {
                    bind(&mut pass, 0);
                    pass.set_pipeline(pipeline);
                    pass.dispatch_workgroups(linear(*count), 1, 1);
                    stamp(&mut pass, "wraps_e");
                }
                coarse_step(&mut pass, &mut stamp, true);
                if let (Some(coarse), Some(_)) = (&self.coarse, slots[k * parts]) {
                    let c = &coarse.gpu;
                    let offset = [(k as u64 * STEP_STRIDE) as u32];
                    pass.set_bind_group(0, &c.sets[set].bind_groups[0], &offset);
                    pass.set_pipeline(&c.pipelines.record);
                    pass.dispatch_workgroups(c.groups as u32, 1, 1);
                    bound.set(None);
                    stamp(&mut pass, "coarse_energy");
                }
                for part in 0..parts {
                    let entry = k * parts + part;
                    let groups = if slots[entry].is_some() {
                        self.groups
                    } else {
                        0
                    } + reads[entry].len().div_ceil(256);
                    if groups > 0 {
                        bind(&mut pass, part);
                        pass.set_pipeline(&p.record);
                        pass.dispatch_workgroups(groups as u32, 1, 1);
                        stamp(&mut pass, "record");
                    }
                }
            }
        }
        if let (Some(profile), false) = (&self.profile, stamps.is_empty()) {
            let count = stamps.len() as u32;
            encoder.resolve_query_set(&profile.queries, 0..count, &profile.resolved, 0);
            encoder.copy_buffer_to_buffer(&profile.resolved, 0, &profile.read, 0, 8 * count as u64);
        }
        let gathered = 4 * indices.len() as u64;
        let partials = 4 * (slot * self.groups) as u64;
        let coarse_partials = self
            .coarse
            .as_ref()
            .map_or(0, |coarse| 4 * (slot * coarse.gpu.groups) as u64);
        if let Some(coarse) = &self.coarse
            && coarse_partials > 0
        {
            encoder.copy_buffer_to_buffer(
                &coarse.gpu.sets[set].partials,
                0,
                &buffers.staging,
                self.partials_at() + partials,
                coarse_partials,
            );
        }
        if gathered > 0 {
            encoder.copy_buffer_to_buffer(&buffers.gathered, 0, &buffers.staging, 0, gathered);
        }
        if partials > 0 {
            encoder.copy_buffer_to_buffer(
                &buffers.partials,
                0,
                &buffers.staging,
                self.partials_at(),
                partials,
            );
        }
        Ok(Prepared {
            stamps,
            steps,
            commands: encoder.finish(),
            first,
            reads,
            set,
            offsets,
            slots,
            gathered,
            partials,
            coarse_partials,
        })
    }

    /// Writes a prepared batch's drives and submits it.
    pub fn send(&mut self, batch: Prepared, drives: &[f32]) {
        assert!(self.pending.len() < 2, "two batches at most are pending");
        if !drives.is_empty() {
            self.queue.write_buffer(
                &self.sets[batch.set].drives,
                0,
                bytemuck::cast_slice(drives),
            );
        }
        let index = self.queue.submit([batch.commands]);
        if !batch.stamps.is_empty() {
            self.read_stamps(&batch.stamps, batch.steps, &index);
        }
        self.pending.push_back(Pending {
            first: batch.first,
            reads: batch.reads,
            set: batch.set,
            index,
            offsets: batch.offsets,
            slots: batch.slots,
            gathered: batch.gathered,
            partials: batch.partials,
            coarse_partials: batch.coarse_partials,
        });
    }

    /// Waits for a timed batch and adds its kernels' times to the profile.
    fn read_stamps(
        &mut self,
        stamps: &[&'static str],
        steps: usize,
        index: &wgpu::SubmissionIndex,
    ) {
        let Some(profile) = &mut self.profile else {
            return;
        };
        let slice = profile.read.slice(0..8 * stamps.len() as u64);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let waited = self.device.poll(wgpu::PollType::Wait {
            submission_index: Some(index.clone()),
            timeout: None,
        });
        if waited.is_err() {
            return;
        }
        let times: Vec<u64> = match slice.get_mapped_range() {
            Ok(view) => bytemuck::cast_slice::<u8, u64>(&view).to_vec(),
            Err(_) => return,
        };
        profile.read.unmap();
        for (pair, label) in times.windows(2).zip(&stamps[1..]) {
            let ns = pair[1].saturating_sub(pair[0]) as f64 * profile.period;
            match profile.totals.iter_mut().find(|(name, ..)| name == label) {
                Some(total) => {
                    total.1 += ns;
                    total.2 += 1;
                }
                None => profile.totals.push((label, ns, 1)),
            }
        }
        profile.steps += steps;
    }

    /// Each timed kernel's GPU time per step, if the run was profiled.
    pub fn profile_report(&self) -> Option<String> {
        let profile = self.profile.as_ref().filter(|profile| profile.steps > 0)?;
        let all: f64 = profile.totals.iter().map(|(_, ns, _)| ns).sum();
        let per_step = |ns: f64| ns / profile.steps as f64 / 1e3;
        let mut text = format!(
            "GPU time per step over {} timed steps: {:.1} µs",
            profile.steps,
            per_step(all)
        );
        for (label, ns, count) in &profile.totals {
            text += &format!(
                "\n  {label}: {:.1} µs ({:.0} %), {} dispatches per step",
                per_step(*ns),
                100.0 * ns / all,
                count / profile.steps.max(1)
            );
        }
        Some(text)
    }

    /// Puts each diode's and circuit's sheet E as the CPU solved it,
    /// `solved`, into a prepared one-step batch's `drives`.
    pub fn put_solved(&self, drives: &mut [f32], solved: &[f64]) {
        for &k in &self.solved {
            drives[self.waves + self.values + k] = solved[k] as f32;
        }
    }

    /// Where the partial sums sit in the staging buffer, bytes.
    fn partials_at(&self) -> u64 {
        4 * self.gather_capacity as u64
    }

    /// Whether a batch is pending.
    pub fn pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// The step the next batch starts at: after the last one submitted.
    pub fn next_start(&self) -> usize {
        match (self.pending.back(), &self.current) {
            (Some(pending), _) => pending.first + pending.reads.len() / self.parts,
            (None, Some(current)) => current.first + current.count,
            (None, None) => 0,
        }
    }

    /// Whether the current batch holds step `n`.
    pub fn holds(&self, n: usize) -> bool {
        self.current
            .as_ref()
            .is_some_and(|current| (current.first..current.first + current.count).contains(&n))
    }

    /// Waits for the oldest pending batch, which the recording then takes.
    pub fn collect(&mut self) -> Result<(), String> {
        let pending = self.pending.pop_front().expect("a pending batch");
        let wait = wgpu::PollType::Wait {
            submission_index: Some(pending.index.clone()),
            timeout: None,
        };
        let failed = |error: wgpu::PollError| format!("the GPU failed: {error}");
        let staging = &self.sets[pending.set].staging;
        let end = if pending.partials > 0 {
            self.partials_at() + pending.partials + pending.coarse_partials
        } else {
            pending.gathered
        };
        let (mut values, mut sums) = (Vec::new(), Vec::new());
        if end > 0 {
            let slice = staging.slice(0..end);
            slice.map_async(wgpu::MapMode::Read, |_| {});
            self.device.poll(wait).map_err(failed)?;
            {
                let view = slice
                    .get_mapped_range()
                    .map_err(|error| format!("could not read the GPU's results: {error}"))?;
                values =
                    bytemuck::cast_slice::<u8, f32>(&view[..pending.gathered as usize]).to_vec();
                if pending.partials > 0 {
                    let at = self.partials_at() as usize;
                    let all = (pending.partials + pending.coarse_partials) as usize;
                    sums = bytemuck::cast_slice::<u8, f32>(&view[at..at + all]).to_vec();
                }
            }
            staging.unmap();
        } else {
            self.device.poll(wait).map_err(failed)?;
        }
        let groups = self.groups;
        let coarse_groups = self.coarse.as_ref().map_or(0, |coarse| coarse.gpu.groups);
        let coarse_at = pending.partials as usize / 4;
        let energy = pending
            .slots
            .iter()
            .map(|slot| {
                slot.map(|slot| {
                    let fine: f64 = sums[slot * groups..(slot + 1) * groups]
                        .iter()
                        .map(|&value| value as f64)
                        .sum();
                    let at = coarse_at + slot * coarse_groups;
                    let coarse: f64 = sums[at..at + coarse_groups]
                        .iter()
                        .map(|&value| value as f64)
                        .sum();
                    fine + coarse
                })
            })
            .collect();
        self.current = Some(Current {
            first: pending.first,
            count: pending.reads.len() / self.parts,
            reads: pending.reads,
            gathered: Gathered {
                values,
                offsets: pending.offsets,
                energy,
            },
        });
        Ok(())
    }

    /// Puts what step `n` gathered of field set `part` into its `f`, where
    /// the recording reads.
    pub fn refresh(&self, n: usize, part: usize, f: &mut [f64]) {
        let current = self.current.as_ref().expect("a batch");
        let k = (n - current.first) * self.parts + part;
        let at = current.gathered.offsets[k];
        for (&index, &value) in current.reads[k]
            .iter()
            .zip(&current.gathered.values[at..])
            .skip(self.extras)
        {
            f[index as usize] = value as f64;
        }
    }

    /// The energy after step `n`, every field set's, if its batch summed
    /// it.
    pub fn energy(&self, n: usize) -> Option<f64> {
        let current = self.current.as_ref()?;
        let k = n.checked_sub(current.first)?;
        (0..self.parts)
            .map(|part| {
                current
                    .gathered
                    .energy
                    .get(k * self.parts + part)
                    .copied()
                    .flatten()
            })
            .sum()
    }
}

/// What the shader is compiled for.
struct ShaderSpec<'a> {
    n: [usize; 3],
    s: [usize; 3],
    /// The update's workgroups along each axis.
    grid: [u32; 3],
    /// A half run's copies from images after H's and E's update.
    mirrored: (std::ops::Range<usize>, std::ops::Range<usize>),
    size: usize,
    targets: (usize, usize),
    aux: (usize, usize),
    waves: usize,
    groups: usize,
    psi_base: [[usize; 3]; 6],
    psi_count: [[usize; 3]; 6],
    copies: (&'a [std::ops::Range<usize>], &'a [std::ops::Range<usize>]),
    /// A Bloch-periodic run's wraps, H's and E's: per periodic axis its
    /// range in `copies` and its turn.
    wraps: (&'a [Wrap], &'a [Wrap]),
    /// Whether the corrections read a Bloch-periodic run's feed samples,
    /// which lie from `samples_at` in a step's drives.
    bloch: bool,
    samples_at: usize,
    /// The walls of H, then the E points borrowing faces add to.
    walls: (usize, usize),
    /// The general points of E and of H.
    general: (usize, usize),
    /// The values per step that change in time.
    values: usize,
    sheets: usize,
    /// A step's drives.
    row: usize,
    /// Where the sheets' E lie in `lumped`.
    free_at: usize,
    /// The surfaces, and where their places lie in `lumped`.
    surfaces: (usize, usize),
    dt: f64,
    /// Whether `coef` holds two places to a word.
    narrow: bool,
    wires: WireLayout,
}

/// A periodic axis' wrap: the axis, its pairs' range in `copies`, and the
/// turn (cos φ, ∓ sin φ).
type Wrap = (usize, std::ops::Range<usize>, f64, f64);

/// A Bloch-periodic run's corrections: the targets, the real part's H's
/// and E's, then the imaginary part's; their terms, each a feed sample's
/// place among a step's samples and its factor; the H and E targets' count
/// per part; and the samples, H's then E's.
#[allow(clippy::type_complexity)]
fn bloch_corrections(
    corrections: &Corrections,
    waves: &[BlochWave],
) -> (
    Vec<[u32; 4]>,
    Vec<Term>,
    (usize, usize),
    [Vec<(usize, Field, f64)>; 2],
) {
    let lists = [&corrections.h, &corrections.e];
    // The samples, which are the same in both parts: H's, then E's.
    let mut samples: [Vec<(usize, Field, f64)>; 2] = Default::default();
    let mut places: HashMap<(bool, usize, u8, u64), usize> = HashMap::new();
    for (electric, list) in [false, true].into_iter().zip(lists) {
        for correction in list {
            for (w, wave) in waves.iter().enumerate() {
                for (field, n, _) in wave.terms(correction.source, correction.at, Part::Real) {
                    let list = &mut samples[usize::from(electric)];
                    places
                        .entry((electric, w, field as u8, n.to_bits()))
                        .or_insert_with(|| {
                            list.push((w, field, n));
                            list.len() - 1
                        });
                }
            }
        }
    }
    let h_count = samples[0].len();
    let mut targets: Vec<[u32; 4]> = Vec::new();
    let mut terms: Vec<Term> = Vec::new();
    let mut counts = [0; 2];
    for part in [Part::Real, Part::Imaginary] {
        for (electric, list) in [false, true].into_iter().zip(lists) {
            // Per target, so that no two invocations add to one point.
            let mut by_target: Vec<(usize, Term)> = Vec::new();
            for correction in list {
                for (w, wave) in waves.iter().enumerate() {
                    for (field, n, weight) in wave.terms(correction.source, correction.at, part) {
                        let place = places[&(electric, w, field as u8, n.to_bits())];
                        by_target.push((
                            correction.target,
                            Term {
                                index: (place + if electric { h_count } else { 0 }) as u32,
                                weight: 0.0,
                                factor: (correction.factor * weight) as f32,
                            },
                        ));
                    }
                }
            }
            by_target.sort_by_key(|&(target, _)| target);
            let first = targets.len();
            for (target, term) in by_target {
                if targets.len() == first
                    || targets
                        .last()
                        .is_some_and(|last| last[0] as usize != target)
                {
                    targets.push([target as u32, terms.len() as u32, 0, 0]);
                }
                targets.last_mut().expect("a target")[2] += 1;
                terms.push(term);
            }
            counts[usize::from(electric)] = targets.len() - first;
        }
    }
    (targets, terms, (counts[0], counts[1]), samples)
}

/// The update's workgroups along each axis, for arrays of `s` points.
fn grid(s: [usize; 3]) -> [u32; 3] {
    std::array::from_fn(|a| s[a].div_ceil(WORKGROUP[a]) as u32)
}

/// The shader's source: the template with its constants, and each
/// component's update written out for its axes.
fn shader(spec: ShaderSpec) -> String {
    let axis_names = ["x", "y", "z"];
    let stride = ["1u", "SX", "(SX * SY)"];
    let update = |component: Component| {
        let electric = component.electric();
        let c = component.index();
        let u = component.axis();
        let (v, w) = ((u + 1) % 3, (u + 2) % 3);
        let lattice = if electric { "node" } else { "cell" };
        // The span: E on cells along its own axis, H on cells along the
        // other two.
        let checks: Vec<String> = (0..3)
            .filter(|&axis| (axis == u) == electric)
            .map(|axis| {
                format!(
                    "p.{0} < N{1}",
                    axis_names[axis],
                    axis_names[axis].to_uppercase()
                )
            })
            .collect();
        let other = |axis: usize| Component::along(!electric, axis).index();
        let derivative = |name: &str, field: usize, axis: usize| {
            let r = format!("r{}", axis_names[axis]);
            let difference = if electric {
                format!(
                    "f[{field}u * SIZE + i] - f[{field}u * SIZE + i - {}]",
                    stride[axis]
                )
            } else {
                format!(
                    "f[{field}u * SIZE + i + {}] - f[{field}u * SIZE + i]",
                    stride[axis]
                )
            };
            let mut code = format!("        var {name} = ({difference}) * {r}.inv_{lattice};\n");
            let count = spec.psi_count[c][axis];
            if count > 0 {
                let slab = format!("{r}.slab_{lattice}");
                let place = match axis {
                    0 => format!("{slab} + {count}u * (p.y + SY * p.z)"),
                    // Along x within a slab's layer, as the threads run.
                    1 => format!("p.x + SX * ({slab} + {count}u * p.z)"),
                    _ => format!("p.x + SX * (p.y + SY * {slab})"),
                };
                code += &format!(
                    "        if {slab} != NONE {{
            let k = {base}u + {place};
            let s = {r}.b_{lattice} * psi[k] + {r}.c_{lattice} * {name};
            psi[k] = s;
            {name} += s;
        }}
",
                    base = spec.psi_base[c][axis],
                );
            }
            code
        };
        let sign = if electric { "+" } else { "-" };
        format!(
            "    if {checks} {{
        let t = {c}u * SIZE + i;
        let place = place_of(t);
        if place != 0u || {held} {{
            let ab = table[place];
{dv}{dw}            f[t] = ab.x * f[t] {sign} ab.y * (dv - dw);
        }}
    }}
",
            checks = if checks.is_empty() {
                "true".to_owned()
            } else {
                checks.join(" && ")
            },
            held = !electric,
            dv = derivative("dv", other(w), v),
            dw = derivative("dw", other(v), w),
        )
    };
    let updates = |components: [Component; 3]| components.map(update).concat();
    let mut copies = String::new();
    for (field, ranges) in [("h", spec.copies.0), ("e", spec.copies.1)] {
        for (axis, range) in ranges.iter().enumerate() {
            copies += &format!(
                "@compute @workgroup_size(64)
fn copy_{field}{axis}(@builtin(global_invocation_id) id: vec3<u32>) {{
    if id.x < {count}u {{
        copy({start}u + id.x);
    }}
}}

",
                count = range.len(),
                start = range.start,
            );
        }
    }
    for (field, range) in [("h", &spec.mirrored.0), ("e", &spec.mirrored.1)] {
        if !range.is_empty() {
            copies += &format!(
                "@compute @workgroup_size(64)
fn mirror_{field}(@builtin(global_invocation_id) id: vec3<u32>) {{
    if id.x < {count}u {{
        copy({start}u + id.x);
    }}
}}

",
                count = range.len(),
                start = range.start,
            );
        }
    }
    for (field, wraps) in [("h", spec.wraps.0), ("e", spec.wraps.1)] {
        for (axis, range, cos, sin) in wraps {
            copies += &format!(
                "@compute @workgroup_size(64)
fn wrap_{field}{axis}(@builtin(global_invocation_id) id: vec3<u32>) {{
    if id.x < {count}u {{
        wrap({start}u + id.x, {cos:e}, {sin:e});
    }}
}}

",
                count = range.len(),
                start = range.start,
                cos = *cos as f32,
                sin = *sin as f32,
            );
        }
    }
    include_str!("gpu.wgsl")
        .replace("{BLOCH}", &spec.bloch.to_string())
        .replace("{SAMPLES_AT}", &spec.samples_at.to_string())
        .replace("{NX}", &spec.n[0].to_string())
        .replace("{NY}", &spec.n[1].to_string())
        .replace("{NZ}", &spec.n[2].to_string())
        .replace("{SX}", &spec.s[0].to_string())
        .replace("{SY}", &spec.s[1].to_string())
        .replace("{SIZE}", &spec.size.to_string())
        .replace("{JH}", &spec.targets.0.to_string())
        .replace("{JE}", &spec.targets.1.to_string())
        .replace("{AE}", &spec.aux.0.to_string())
        .replace("{AH}", &spec.aux.1.to_string())
        .replace("{WAVES}", &spec.waves.to_string())
        .replace("{EW}", &spec.groups.to_string())
        .replace("{WALLS}", &(spec.walls.0 + spec.walls.1).to_string())
        .replace("{WALLS_H}", &spec.walls.0.to_string())
        .replace("{GE}", &spec.general.0.to_string())
        .replace("{GV}", &spec.values.to_string())
        .replace("{GH}", &spec.general.1.to_string())
        .replace("{SHEETS}", &spec.sheets.to_string())
        .replace("{ROW}", &spec.row.to_string())
        .replace("{FREE}", &spec.free_at.to_string())
        .replace("{SURFACES}", &spec.surfaces.0.to_string())
        .replace("{SURFACE_LIST}", &spec.surfaces.1.to_string())
        .replace("{DT}", &format!("{:e}", spec.dt as f32))
        .replace("{NARROW}", &spec.narrow.to_string())
        .replace("{WIRE_SEGMENTS}", &spec.wires.segments.to_string())
        .replace("{WIRE_NODES}", &spec.wires.nodes.to_string())
        .replace("{WIRE_EDGES}", &spec.wires.edges.to_string())
        .replace("{SEGMENT_AT}", &spec.wires.segment_at.to_string())
        .replace("{WIRE_NODE_AT}", &spec.wires.node_at.to_string())
        .replace("{EDGE_AT}", &spec.wires.edge_at.to_string())
        .replace("{CURRENT_AT}", &spec.wires.current_at.to_string())
        .replace("{CHARGE_AT}", &spec.wires.charge_at.to_string())
        .replace("{MIDDLE_AT}", &spec.wires.middle_at.to_string())
        .replace("{FIELD_AT}", &spec.wires.field_at.to_string())
        .replace("{WG}", &WORKGROUP.map(|size| size.to_string()).join(", "))
        .replace(
            "{WG_SIZE}",
            &WORKGROUP.iter().product::<usize>().to_string(),
        )
        .replace("{GX}", &spec.grid[0].to_string())
        .replace("{GY}", &spec.grid[1].to_string())
        .replace("{GZ}", &spec.grid[2].to_string())
        .replace("{UPDATE_H}", &updates(Component::H))
        .replace("{UPDATE_E}", &updates(Component::E))
        .replace("{COPIES}", &copies)
}

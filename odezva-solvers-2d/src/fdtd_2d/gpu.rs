//! The 2D FDTD's field update on a GPU, through wgpu
//! ([design](../../../book/src/design/fdtd-2d-gpu.md)).
//!
//! The fields stay on the GPU in f32. Steps run in batches: the CPU first
//! steps the plane waves' and ports' 1D grids through the batch for what
//! their corrections add, the GPU then steps the fields and gathers, step
//! by step, the values the recording will read, and the CPU records each
//! step from those, in f64.

use super::{
    fields::Fields,
    port::PortIncident,
    sampling::GridMesh,
    source::{Corrections, Incident, Part},
    space::{Component, Space, span},
};
use crate::recording::Needs;
use bytemuck::{Pod, Zeroable};
use std::collections::HashMap;

/// The most steps one batch takes.
pub(super) const BATCH: usize = 64;
/// Uniform buffers' offsets align to this.
const STEP_STRIDE: u64 = 256;
/// The energy kernel's most workgroups; each sums many points beyond.
const ENERGY_GROUPS: usize = 1024;
/// The fewest values the gather holds per batch, f32s.
const GATHER_FLOOR: usize = 1 << 22;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Axis {
    inv_node: f32,
    inv_cell: f32,
    node_b: f32,
    node_a: f32,
    cell_b: f32,
    cell_a: f32,
    flags: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Step {
    k: u32,
    gather_offset: u32,
    gather_count: u32,
    energy_slot: u32,
}

const NODE: u32 = 1;
const CELL: u32 = 2;

/// The array values one step's recording reads: their place on the GPU,
/// and their component and index on the CPU.
#[derive(Debug, Clone, Default)]
pub(super) struct Reads {
    pub global: Vec<u32>,
    pub local: Vec<(Component, usize)>,
}

impl Reads {
    pub fn extend(&mut self, other: &Reads) {
        self.global.extend_from_slice(&other.global);
        self.local.extend_from_slice(&other.local);
    }

    pub fn len(&self) -> usize {
        self.global.len()
    }
}

/// What one batch asks of the GPU.
pub(super) struct Batch<'a> {
    /// Steps in it, at most [`BATCH`].
    pub steps: usize,
    /// Per step, H's corrections then E's: `steps` rows of each, in the
    /// order of [`Engine::targets`].
    pub deltas_h: &'a [f32],
    pub deltas_e: &'a [f32],
    /// Per step, what to gather after it.
    pub reads: &'a [Reads],
    /// Per step, whether to sum the energy after it.
    pub energy: &'a [bool],
}

/// What a batch brought back: per step, its gathered values, and its
/// energy where asked for.
pub(super) struct Gathered {
    pub values: Vec<f32>,
    pub offsets: Vec<usize>,
    pub energy: Vec<Option<f64>>,
}

pub(super) struct Engine {
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// The adapter's name, for the job's notes.
    pub adapter: String,
    sx: usize,
    sz: usize,
    periodic: (bool, bool),
    walls: usize,
    /// Each correction target's global index, H's then E's.
    targets_h: usize,
    targets_e: usize,
    gather_capacity: usize,
    /// Two of everything a batch writes, so that one batch steps while
    /// the last one's results are read.
    sets: [Set; 2],
    pipelines: Pipelines,
    groups: usize,
}

/// The buffers one batch writes and reads back.
struct Set {
    deltas: wgpu::Buffer,
    gather_index: wgpu::Buffer,
    gathered: wgpu::Buffer,
    partials: wgpu::Buffer,
    staging: wgpu::Buffer,
    steps: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

/// A batch on its way.
pub(super) struct Pending {
    set: usize,
    index: wgpu::SubmissionIndex,
    offsets: Vec<usize>,
    slots: Vec<Option<usize>>,
    gathered: u64,
    partials: u64,
}

struct Pipelines {
    update_h: wgpu::ComputePipeline,
    update_e: wgpu::ComputePipeline,
    walls_h: wgpu::ComputePipeline,
    correct_h: wgpu::ComputePipeline,
    correct_e: wgpu::ComputePipeline,
    wrap_h_x: wgpu::ComputePipeline,
    wrap_h_z: wgpu::ComputePipeline,
    wrap_e_x: wgpu::ComputePipeline,
    wrap_e_z: wgpu::ComputePipeline,
    gather: wgpu::ComputePipeline,
    energy: wgpu::ComputePipeline,
}

/// The global index of a component's value at `index`.
pub(super) fn global(size: usize, component: Component, index: usize) -> u32 {
    (component.index() * size + index) as u32
}

/// Our shader, compiled without wgpu's checks of every index into a
/// buffer, which took a fifth of the 3D update's time: every index the
/// kernels form is in range by construction, as a run with the checks,
/// `ODEZVA_GPU_CHECKED` set, shows when one is suspected.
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
            "no GPU found, only the software renderer {}; run the setup with the 2D FDTD",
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

/// The adapter's name, or why there is none, without opening a device.
#[cfg(test)]
pub(super) fn probe() -> Result<String, String> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    adapter(&instance, None).map(|adapter| adapter.get_info().name)
}

/// An opened GPU and its name.
#[derive(Clone)]
struct Opened {
    device: wgpu::Device,
    queue: wgpu::Queue,
    name: String,
}

/// The GPU the solver steps on, the one `choice` names if any: opened
/// once per process, so that a solver program serving job after job does
/// not wait for it again.
fn open(choice: Option<&str>) -> Result<Opened, String> {
    static OPENED: std::sync::Mutex<Vec<(Option<String>, Opened)>> =
        std::sync::Mutex::new(Vec::new());
    let mut opened = OPENED.lock().map_err(|_| "opening the GPU failed")?;
    if let Some((_, gpu)) = opened.iter().find(|(named, _)| named.as_deref() == choice) {
        return Ok(gpu.clone());
    }
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = adapter(&instance, choice)?;
    let name = adapter.get_info().name;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("fdtd_2d_gpu"),
        required_features: wgpu::Features::empty(),
        required_limits: adapter.limits(),
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
        memory_hints: wgpu::MemoryHints::Performance,
        trace: wgpu::Trace::Off,
    }))
    .map_err(|error| format!("could not open the GPU {name}: {error}"))?;
    let gpu = Opened {
        device,
        queue,
        name,
    };
    opened.push((choice.map(str::to_owned), gpu.clone()));
    Ok(gpu)
}

impl Engine {
    /// The fields of `space` for the systems `fields` steps, at 0, with
    /// the corrections' targets `targets_h` and `targets_e` (global
    /// indices), and room to gather `largest` values in one step, on the
    /// GPU `gpu` names if any.
    pub fn new(
        space: &Space,
        fields: &Fields,
        (targets_h, targets_e): (&[u32], &[u32]),
        largest: usize,
        gpu: Option<&str>,
    ) -> Result<Self, String> {
        let Opened {
            device,
            queue,
            name,
        } = open(gpu)?;

        let (nx, nz) = (space.x.len(), space.z.len());
        let (sx, sz) = (space.layout.sx, space.layout.sz);
        let size = sx * sz;
        let used = |component: Component| fields.has(component.system());

        // Few points differ in their coefficients: each takes its place in
        // a table of the distinct ones.
        let mut coef = vec![0u32; 6 * size];
        let mut table: Vec<[f32; 2]> = vec![[0.0, 0.0]];
        let mut places: HashMap<(u32, u32), u32> = HashMap::new();
        for component in Component::ALL {
            if !used(component) {
                continue;
            }
            let seen = space.seen(component);
            let c = component.index();
            for (i, (&a, &b)) in seen.a.iter().zip(&seen.b).enumerate() {
                let pair = [a as f32, b as f32];
                coef[c * size + i] = *places
                    .entry((pair[0].to_bits(), pair[1].to_bits()))
                    .or_insert_with(|| {
                        table.push(pair);
                        (table.len() - 1) as u32
                    });
            }
        }
        let axis = |inv_node: &[f64], inv_cell: &[f64], pml: &super::space::Pml, count: usize| {
            let mut axes = vec![Axis::zeroed(); count];
            for (p, axis) in axes.iter_mut().enumerate() {
                axis.inv_node = inv_node.get(p).copied().unwrap_or(0.0) as f32;
                axis.inv_cell = inv_cell.get(p).copied().unwrap_or(0.0) as f32;
            }
            for &p in &pml.nodes {
                axes[p].node_b = pml.node_b[p] as f32;
                axes[p].node_a = pml.node_a[p] as f32;
                axes[p].flags |= NODE;
            }
            for &p in &pml.cells {
                axes[p].cell_b = pml.cell_b[p] as f32;
                axes[p].cell_a = pml.cell_a[p] as f32;
                axes[p].flags |= CELL;
            }
            axes
        };
        let mut axes = axis(&space.ixn, &space.ixc, &space.pml_x, sx);
        axes.extend(axis(&space.izn, &space.izc, &space.pml_z, sz));

        // Headers, then terms.
        let walls: Vec<_> = space
            .walls
            .list
            .iter()
            .filter(|wall| used(wall.component))
            .collect();
        let mut words: Vec<u32> = Vec::new();
        let mut terms: Vec<u32> = Vec::new();
        for wall in &walls {
            if wall.surface.is_some() {
                return Err("lossy metals' walls are not stepped on the GPU yet".into());
            }
            words.extend([
                global(size, wall.component, wall.index),
                (terms.len() / 2) as u32,
                wall.terms().len() as u32,
                (wall.factor() as f32).to_bits(),
            ]);
            for &(component, index, weight) in wall.terms() {
                terms.extend([global(size, component, index), (weight as f32).to_bits()]);
            }
        }
        words.extend(terms);

        let mut weight = vec![0f32; 6 * size];
        for component in Component::ALL {
            if !used(component) {
                continue;
            }
            let (lx, lz) = component.lattice();
            let wx = Space::weights(&space.x, lx);
            let wz = Space::weights(&space.z, lz);
            let seen = space.seen(component);
            for q in span(lz, nz) {
                for p in span(lx, nx) {
                    let i = space.layout.at(p, q);
                    weight[component.index() * size + i] =
                        (seen.value[i] * wx[p] * wz[q] / 2.0) as f32;
                }
            }
        }
        let groups = (6 * size).div_ceil(256).clamp(1, ENERGY_GROUPS);
        let gather_capacity = (4 * largest).max(GATHER_FLOOR);
        // Past the device's limits, wgpu would panic at the binding.
        let largest_binding = [4 * 8 * size, 4 * (gather_capacity + BATCH * groups)]
            .into_iter()
            .max()
            .unwrap_or(0) as u64;
        let limits = device.limits();
        let most = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size);
        if largest_binding > most {
            return Err(format!(
                "the grid needs {} MB in one buffer, more than the GPU {name} takes ({} MB); \
                 run the setup with the 2D FDTD",
                largest_binding >> 20,
                most >> 20
            ));
        }

        let storage = |label: &str, contents: &[u8], writable: bool| {
            use wgpu::util::DeviceExt;
            let mut usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
            if writable {
                usage |= wgpu::BufferUsages::COPY_SRC;
            }
            // A binding may not be empty.
            let mut bytes = contents.to_vec();
            bytes.resize(bytes.len().max(16), 0);
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: &bytes,
                usage,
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
        let fields_buffer = empty("fields", 4 * 6 * size, storage_usage);
        let psi = empty("psi", 4 * 8 * size, storage_usage);
        let coef = storage("coefficients", bytemuck::cast_slice(&coef), false);
        let table = storage("table", bytemuck::cast_slice(&table), false);
        let axes = storage("axes", bytemuck::cast_slice(&axes), false);
        let walls_buffer = storage("walls", bytemuck::cast_slice(&words), false);
        let all_targets: Vec<u32> = targets_h.iter().chain(targets_e).copied().collect();
        let targets = storage("targets", bytemuck::cast_slice(&all_targets), false);
        let energy_weight = storage("energy weights", bytemuck::cast_slice(&weight), false);
        let set_buffers = || {
            (
                empty(
                    "deltas",
                    4 * BATCH * (targets_h.len() + targets_e.len()),
                    storage_usage,
                ),
                empty("gather index", 4 * gather_capacity, storage_usage),
                empty("gathered", 4 * gather_capacity, storage_usage),
                empty("partials", 4 * BATCH * groups, storage_usage),
                empty(
                    "staging",
                    4 * (gather_capacity + BATCH * groups),
                    wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                ),
                empty(
                    "steps",
                    STEP_STRIDE as usize * BATCH,
                    wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                ),
            )
        };
        let buffers = [set_buffers(), set_buffers()];

        let source = include_str!("gpu.wgsl")
            .replace("{NX}", &nx.to_string())
            .replace("{NZ}", &nz.to_string())
            .replace("{SX}", &sx.to_string())
            .replace("{SIZE}", &size.to_string())
            .replace("{TE}", &fields.te.to_string())
            .replace("{TM}", &fields.tm.to_string())
            .replace("{WALLS}", &walls.len().to_string())
            .replace("{JH}", &targets_h.len().to_string())
            .replace("{JE}", &targets_e.len().to_string())
            .replace("{BATCH}", &BATCH.to_string())
            .replace("{EW}", &groups.to_string());
        let module = shader_module(&device, "fdtd_2d", source);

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
        let read = wgpu::BufferBindingType::Storage { read_only: true };
        let write = wgpu::BufferBindingType::Storage { read_only: false };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fdtd_2d"),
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
                entry(10, write, false),
                entry(11, wgpu::BufferBindingType::Uniform, true),
                entry(12, read, false),
            ],
        });
        fn whole(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry {
                binding,
                resource: buffer.as_entire_binding(),
            }
        }
        let sets = buffers.map(
            |(deltas, gather_index, gathered, partials, staging, steps)| {
                let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("fdtd_2d"),
                    layout: &layout,
                    entries: &[
                        whole(0, &fields_buffer),
                        whole(1, &psi),
                        whole(2, &coef),
                        whole(3, &axes),
                        whole(4, &walls_buffer),
                        whole(5, &targets),
                        whole(6, &deltas),
                        whole(7, &gather_index),
                        whole(8, &gathered),
                        whole(9, &energy_weight),
                        whole(10, &partials),
                        whole(12, &table),
                        wgpu::BindGroupEntry {
                            binding: 11,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: &steps,
                                offset: 0,
                                size: wgpu::BufferSize::new(std::mem::size_of::<Step>() as u64),
                            }),
                        },
                    ],
                });
                Set {
                    deltas,
                    gather_index,
                    gathered,
                    partials,
                    staging,
                    steps,
                    bind_group,
                }
            },
        );
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fdtd_2d"),
            bind_group_layouts: &[Some(&layout)],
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
        let pipelines = Pipelines {
            update_h: pipeline("update_h"),
            update_e: pipeline("update_e"),
            walls_h: pipeline("walls_h"),
            correct_h: pipeline("correct_h"),
            correct_e: pipeline("correct_e"),
            wrap_h_x: pipeline("wrap_h_x"),
            wrap_h_z: pipeline("wrap_h_z"),
            wrap_e_x: pipeline("wrap_e_x"),
            wrap_e_z: pipeline("wrap_e_z"),
            gather: pipeline("gather"),
            energy: pipeline("energy"),
        };
        Ok(Self {
            device,
            queue,
            adapter: name,
            sx,
            sz,
            periodic: (space.x.periodic(), space.z.periodic()),
            walls: walls.len(),
            targets_h: targets_h.len(),
            targets_e: targets_e.len(),
            gather_capacity,
            sets,
            pipelines,
            groups,
        })
    }

    /// How many values one batch may gather in all.
    pub fn gather_capacity(&self) -> usize {
        self.gather_capacity
    }

    /// Starts stepping the fields through `batch` with buffer set `set`,
    /// which no other pending batch may use.
    pub fn submit(&mut self, set: usize, batch: &Batch) -> Result<Pending, String> {
        let steps = batch.steps;
        assert!(steps <= BATCH);
        let buffers = &self.sets[set];
        let (jh, je) = (self.targets_h, self.targets_e);
        if jh + je > 0 {
            let mut deltas = vec![0f32; BATCH * (jh + je)];
            deltas[..steps * jh].copy_from_slice(&batch.deltas_h[..steps * jh]);
            deltas[BATCH * jh..BATCH * jh + steps * je]
                .copy_from_slice(&batch.deltas_e[..steps * je]);
            self.queue
                .write_buffer(&buffers.deltas, 0, bytemuck::cast_slice(&deltas));
        }
        let mut offsets = Vec::with_capacity(steps + 1);
        let mut indices: Vec<u32> = Vec::new();
        let mut uniforms = vec![0u8; STEP_STRIDE as usize * steps];
        let mut slot = 0;
        let mut slots = Vec::with_capacity(steps);
        for k in 0..steps {
            offsets.push(indices.len());
            let reads = &batch.reads[k];
            let info = Step {
                k: k as u32,
                gather_offset: indices.len() as u32,
                gather_count: reads.len() as u32,
                energy_slot: slot as u32,
            };
            indices.extend_from_slice(&reads.global);
            slots.push(batch.energy[k].then(|| {
                slot += 1;
                slot - 1
            }));
            let at = k * STEP_STRIDE as usize;
            uniforms[at..at + std::mem::size_of::<Step>()]
                .copy_from_slice(bytemuck::bytes_of(&info));
        }
        offsets.push(indices.len());
        if indices.len() > self.gather_capacity {
            return Err("a batch gathers more than the GPU's buffer holds".into());
        }
        self.queue.write_buffer(&buffers.steps, 0, &uniforms);
        if !indices.is_empty() {
            self.queue
                .write_buffer(&buffers.gather_index, 0, bytemuck::cast_slice(&indices));
        }

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: None,
                timestamp_writes: None,
            });
            let grid = (self.sx.div_ceil(16) as u32, self.sz.div_ceil(16) as u32);
            let linear = |count: usize| count.div_ceil(64) as u32;
            let p = &self.pipelines;
            for (k, (reads, slot)) in batch.reads.iter().zip(&slots).enumerate() {
                let offset = [(k as u64 * STEP_STRIDE) as u32];
                pass.set_bind_group(0, &buffers.bind_group, &offset);
                pass.set_pipeline(&p.update_h);
                pass.dispatch_workgroups(grid.0, grid.1, 1);
                if self.walls > 0 {
                    pass.set_pipeline(&p.walls_h);
                    pass.dispatch_workgroups(linear(self.walls), 1, 1);
                }
                if jh > 0 {
                    pass.set_pipeline(&p.correct_h);
                    pass.dispatch_workgroups(linear(jh), 1, 1);
                }
                if self.periodic.0 {
                    pass.set_pipeline(&p.wrap_h_x);
                    pass.dispatch_workgroups(linear(self.sz), 1, 1);
                }
                if self.periodic.1 {
                    pass.set_pipeline(&p.wrap_h_z);
                    pass.dispatch_workgroups(linear(self.sx), 1, 1);
                }
                pass.set_pipeline(&p.update_e);
                pass.dispatch_workgroups(grid.0, grid.1, 1);
                if self.periodic.0 {
                    pass.set_pipeline(&p.wrap_e_x);
                    pass.dispatch_workgroups(linear(self.sz), 1, 1);
                }
                if self.periodic.1 {
                    pass.set_pipeline(&p.wrap_e_z);
                    pass.dispatch_workgroups(linear(self.sx), 1, 1);
                }
                if je > 0 {
                    pass.set_pipeline(&p.correct_e);
                    pass.dispatch_workgroups(linear(je), 1, 1);
                }
                let count = reads.len();
                if count > 0 {
                    pass.set_pipeline(&p.gather);
                    pass.dispatch_workgroups(count.div_ceil(256) as u32, 1, 1);
                }
                if slot.is_some() {
                    pass.set_pipeline(&p.energy);
                    pass.dispatch_workgroups(self.groups as u32, 1, 1);
                }
            }
        }
        let gathered = 4 * indices.len() as u64;
        let partials = 4 * (slot * self.groups) as u64;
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
        let index = self.queue.submit([encoder.finish()]);
        Ok(Pending {
            set,
            index,
            offsets,
            slots,
            gathered,
            partials,
        })
    }

    /// Where the partial sums sit in the staging buffer, bytes.
    fn partials_at(&self) -> u64 {
        4 * self.gather_capacity as u64
    }

    /// Waits for `pending` and brings back what it gathered.
    pub fn collect(&self, pending: Pending) -> Result<Gathered, String> {
        let wait = wgpu::PollType::Wait {
            submission_index: Some(pending.index.clone()),
            timeout: None,
        };
        let failed = |error: wgpu::PollError| format!("the GPU failed: {error}");
        let staging = &self.sets[pending.set].staging;
        let end = if pending.partials > 0 {
            self.partials_at() + pending.partials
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
                    sums =
                        bytemuck::cast_slice::<u8, f32>(&view[at..at + pending.partials as usize])
                            .to_vec();
                }
            }
            staging.unmap();
        } else {
            self.device.poll(wait).map_err(failed)?;
        }
        let energy = pending
            .slots
            .iter()
            .map(|slot| {
                slot.map(|slot| {
                    sums[slot * self.groups..(slot + 1) * self.groups]
                        .iter()
                        .map(|&value| value as f64)
                        .sum()
                })
            })
            .collect();
        Ok(Gathered {
            values,
            offsets: pending.offsets,
            energy,
        })
    }
}

/// Maps correction targets to the slots of one list, shared by H's (or
/// E's) corrections of every source.
#[derive(Debug, Default)]
pub(super) struct Slots {
    index: HashMap<(usize, usize), usize>,
    pub targets: Vec<u32>,
}

impl Slots {
    /// The slot of each target in `list`, adding new ones.
    pub fn add(
        &mut self,
        size: usize,
        list: impl Iterator<Item = (Component, usize)>,
    ) -> Vec<usize> {
        list.map(|(component, index)| {
            let next = self.targets.len();
            *self
                .index
                .entry((component.index(), index))
                .or_insert_with(|| {
                    self.targets.push(global(size, component, index));
                    next
                })
        })
        .collect()
    }
}

/// A run's GPU: its engine, where each source's corrections go, what the
/// recording reads, and the batch it is in.
pub(super) struct GpuRun {
    engine: Engine,
    /// The plane waves' corrections' slots, H's and E's, then each port
    /// launch's.
    main: (Vec<usize>, Vec<usize>),
    launches: Vec<(Vec<usize>, Vec<usize>)>,
    targets: (usize, usize),
    step_reads: Reads,
    taps: HashMap<(usize, Needs), Reads>,
    current: Option<Current>,
    pending: std::collections::VecDeque<(usize, Vec<Reads>, Pending)>,
    next_set: usize,
}

/// The batch whose results the recording is taking.
struct Current {
    first: usize,
    reads: Vec<Reads>,
    gathered: Gathered,
}

impl GpuRun {
    pub fn new(
        space: &Space,
        fields: &Fields,
        corrections: &Corrections,
        launches: &[Corrections],
        mesh: &GridMesh,
        gpu: Option<&str>,
    ) -> Result<Self, String> {
        let size = space.layout.sx * space.layout.sz;
        let (mut h, mut e) = (Slots::default(), Slots::default());
        let main = (
            h.add(size, corrections.list(false)),
            e.add(size, corrections.list(true)),
        );
        let launches = launches
            .iter()
            .map(|launch| {
                (
                    h.add(size, launch.list(false)),
                    e.add(size, launch.list(true)),
                )
            })
            .collect();
        let has = |&(component, _): &(Component, usize)| !fields.component(component).is_empty();
        let reads = |list: Vec<(Component, usize)>| {
            let local: Vec<_> = list.into_iter().filter(has).collect();
            Reads {
                global: local
                    .iter()
                    .map(|&(component, index)| global(size, component, index))
                    .collect(),
                local,
            }
        };
        let step_reads = reads(mesh.step_reads());
        let mut taps = HashMap::new();
        let mut largest = step_reads.len();
        for tap in 0..mesh.tap_count() {
            let all = reads(mesh.tap_reads(tap, Needs::Both));
            largest += all.len();
            taps.insert((tap, Needs::Both), all);
            for needs in [Needs::Electric, Needs::Magnetic] {
                taps.insert((tap, needs), reads(mesh.tap_reads(tap, needs)));
            }
        }
        let engine = Engine::new(space, fields, (&h.targets, &e.targets), largest, gpu)?;
        Ok(Self {
            engine,
            main,
            launches,
            targets: (h.targets.len(), e.targets.len()),
            step_reads,
            taps,
            current: None,
            pending: Default::default(),
            next_set: 0,
        })
    }

    pub fn adapter(&self) -> &str {
        &self.engine.adapter
    }

    /// Whether the current batch holds step `n`.
    pub fn holds(&self, n: usize) -> bool {
        self.current.as_ref().is_some_and(|current| {
            (current.first..current.first + current.reads.len()).contains(&n)
        })
    }

    /// What one step's recording reads, given the taps it samples.
    pub fn reads(&self, taps: &[(usize, Needs)]) -> Reads {
        let mut reads = self.step_reads.clone();
        for key in taps {
            if let Some(tap) = self.taps.get(key) {
                reads.extend(tap);
            }
        }
        reads
    }

    pub fn capacity(&self) -> usize {
        self.engine.gather_capacity()
    }

    /// What H's (or E's) corrections add now, into `row`.
    pub fn deltas(
        &self,
        electric: bool,
        (corrections, launches): (&Corrections, &[Corrections]),
        incident: &[Incident],
        launched: &[PortIncident],
        row: &mut [f32],
    ) {
        row.fill(0.0);
        fn pick(slots: &(Vec<usize>, Vec<usize>), electric: bool) -> &[usize] {
            if electric { &slots.1 } else { &slots.0 }
        }
        for (&slot, value) in pick(&self.main, electric).iter().zip(corrections.values(
            electric,
            incident,
            Part::Real,
        )) {
            row[slot] += value as f32;
        }
        for ((slots, launch), port) in self.launches.iter().zip(launches).zip(launched) {
            let values = launch.values(electric, std::slice::from_ref(port), Part::Real);
            for (&slot, value) in pick(slots, electric).iter().zip(values) {
                row[slot] += value as f32;
            }
        }
    }

    /// Starts stepping the fields from step `first` through `reads.len()`
    /// steps, after any batch already pending.
    pub fn submit(
        &mut self,
        first: usize,
        reads: Vec<Reads>,
        (deltas_h, deltas_e): (&[f32], &[f32]),
        energy: &[bool],
    ) -> Result<(), String> {
        assert!(self.pending.len() < 2, "two batches at most are pending");
        let set = self.next_set;
        self.next_set = 1 - set;
        let pending = self.engine.submit(
            set,
            &Batch {
                steps: reads.len(),
                deltas_h,
                deltas_e,
                reads: &reads,
                energy,
            },
        )?;
        self.pending.push_back((first, reads, pending));
        Ok(())
    }

    /// The step the next batch starts at: after the last one submitted.
    pub fn next_start(&self) -> usize {
        match (self.pending.back(), &self.current) {
            (Some((first, reads, _)), _) => first + reads.len(),
            (None, Some(current)) => current.first + current.reads.len(),
            (None, None) => 0,
        }
    }

    /// Whether a batch is pending.
    pub fn pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Waits for the oldest pending batch, which the recording then takes.
    pub fn collect(&mut self) -> Result<(), String> {
        let (first, reads, pending) = self.pending.pop_front().expect("a pending batch");
        let gathered = self.engine.collect(pending)?;
        self.current = Some(Current {
            first,
            reads,
            gathered,
        });
        Ok(())
    }

    pub fn targets(&self) -> (usize, usize) {
        self.targets
    }

    /// Puts what step `n` gathered into `fields`, where the recording reads.
    pub fn refresh(&self, n: usize, fields: &mut Fields) {
        let current = self.current.as_ref().expect("a batch");
        let k = n - current.first;
        let at = current.gathered.offsets[k];
        for (&(component, index), &value) in current.reads[k]
            .local
            .iter()
            .zip(&current.gathered.values[at..])
        {
            fields.component_mut(component)[index] = value as f64;
        }
    }

    /// The energy after step `n`, if the batch summed it.
    pub fn energy(&self, n: usize) -> Option<f64> {
        let current = self.current.as_ref()?;
        let k = n.checked_sub(current.first)?;
        current.gathered.energy.get(k).copied().flatten()
    }
}

#[cfg(test)]
mod bandwidth {
    use wgpu::util::DeviceExt;

    /// The bandwidth a plain copy reaches, for comparison with the update.
    #[test]
    #[ignore = "a benchmark of the GPU's memory"]
    fn copy_bandwidth() {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let Ok(adapter) = super::adapter(&instance, None) else {
            return;
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: None,
            required_features: wgpu::Features::empty(),
            required_limits: adapter.limits(),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
        }))
        .unwrap();
        let n = 16 << 20;
        let make = |label| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytemuck::cast_slice(&vec![1f32; n]),
                usage: wgpu::BufferUsages::STORAGE,
            })
        };
        let (a, b) = (make("a"), make("b"));
        for (name, body) in [
            ("copy", "b[i] = a[i];"),
            (
                "scale 4 reads",
                "b[i] = a[i] * 0.5 + a[(i + 1u) % N] + a[(i + 4096u) % N] * 0.25;",
            ),
        ] {
            let source = format!(
                "const N: u32 = {n}u;
                 @group(0) @binding(0) var<storage, read> a: array<f32>;
                 @group(0) @binding(1) var<storage, read_write> b: array<f32>;
                 @compute @workgroup_size(256) fn main(@builtin(global_invocation_id) id: vec3<u32>) {{
                     let i = id.x + id.y * 65535u * 256u;
                     if i >= N {{ return; }}
                     {body}
                 }}"
            );
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: None,
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: None,
                layout: None,
                module: &module,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                cache: None,
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: a.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: b.as_entire_binding(),
                    },
                ],
            });
            let run = |times: usize| {
                let mut encoder = device.create_command_encoder(&Default::default());
                {
                    let mut pass = encoder.begin_compute_pass(&Default::default());
                    pass.set_pipeline(&pipeline);
                    pass.set_bind_group(0, &group, &[]);
                    for _ in 0..times {
                        pass.dispatch_workgroups(65535, (n as u32).div_ceil(256 * 65535), 1);
                    }
                }
                queue.submit([encoder.finish()]);
                device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            };
            run(5);
            let start = std::time::Instant::now();
            run(100);
            let seconds = start.elapsed().as_secs_f64() / 100.0;
            eprintln!(
                "{name}: {:.1} GB/s moved (8 bytes per value)",
                8.0 * n as f64 / seconds / 1e9
            );
        }
    }
}

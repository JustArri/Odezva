# Compressing recordings

Status: built (2026-12-18), options 1–3 with zstd and our own container,
snapshots written to disk as the run goes; see [Built](#built). The
measurements and options below are the proposal it came from.

## The problem

Results are stored as `.npy` files of f64 (complex: two f64), one per
dataset, written when the run ends. Field monitors over the whole domain
grow fast in 3D:

| Run | Points | Frames | One component | E (x, y, z) |
|---|---|---|---|---|
| Sphere, 12 cells per wavelength | 17³ | 258 | 10 MB | 30 MB |
| Same, 30 cells per wavelength (a 3 s run) | 40³ | 289 | 148 MB | 444 MB |
| 2.5 M points (the 40-cell speed test), 300 frames | 2.5 M | 300 | 6 GB | 18 GB |

A time monitor also holds every frame in memory until the run ends,
which is why it is capped at 100 M values (`MAX_SERIES_VALUES`, 800 MB):
a long whole-domain recording in 3D stops early and is marked cut.

## Measurements

Ex of the 30-cell run (40³ × 289 frames, 148 MB as f64), compressed
whole; ratios are against the f64 file:

| Encoding | Size | Ratio | Error |
|---|---|---|---|
| f64 | 148 MB | 1× | none |
| f64, zstd −3 | 53 MB | 2.8× | none |
| f32 | 74 MB | 2× | 6·10⁻⁸ relative |
| f32, byte shuffle, deflate −1 | 21 MB | 6.9× | as f32 |
| f32, byte shuffle, zstd −3 | 14 MB | 10.4× | as f32 |
| f32, byte shuffle, zstd −19 | 12.5 MB | 11.8× | as f32 |
| 16-bit steps of the peak, zstd | 4.0 MB | 37× | 1.5·10⁻⁵ of the peak |
| 12-bit steps of the peak, zstd | 2.5 MB | 60× | 2.4·10⁻⁴ of the peak |
| 8-bit steps of the peak, zstd | 1.0 MB | 150× | 3.9·10⁻³ of the peak |

- **f64 hardly compresses**: its low mantissa bits are noise. f32 keeps
  what is meaningful (the GPU solvers step in f32 anyway; the CPU's f64
  fields agree with them to 10⁻⁷–10⁻⁵ of the peak).
- **Byte shuffle** (each value's bytes grouped by significance, as HDF5
  and Blosc do) is what makes floats compress: f32 without it gains
  little.
- **zstd** beats deflate by 40 % in size at 2.6× its speed (some 430 MB/s
  a thread at level 1–3, against 170 MB/s).
- **Per-frame chunks** cost almost nothing (deflate: 21.7 MB per frame
  against 21.4 MB whole), so a reader can still fetch any frame alone,
  as the GUI's player does.
- Differencing frames in time gains 5 % on f32; not worth it.

## Options

1. **f32 for field monitors.** Halves every field recording, keeps
   `.npy` (NumPy reads it as before). Probes, port signals and spectra
   stay f64: they are small and summed in f64.
2. **Compressed chunks.** Each series frame (a snapshot: the whole array)
   byte-shuffled and compressed with zstd, written as the run goes, so a
   time monitor no longer waits in memory and its cap goes. The job
   service decompresses on read: `GET …/results/{output}/{dataset}`
   keeps serving `.npy` and frame ranges as now, so clients see no
   change. Container, **to decide**:
   - our own: a small header and an index of chunk offsets, the simplest
     to write and read;
   - Zarr v3: a directory of chunk files with JSON metadata, which Python
     (`zarr`) reads straight from the job directory.
3. **Lossy precision per monitor.** A monitor setting, *precision*: f32
   (default), or 16 or 12 bits of each frame's peak, for 37–60× where
   pictures matter more than digits. Stored as integers and a scale per
   frame; the job service turns them back into floats.
4. **Recording less.** Already: a region and a time spacing. Could add a
   spatial step (every n-th node) per monitor.

## Recommendation

1, 2 and 3 together: f32 field monitors, compressed per frame with byte
shuffle and zstd, written while the run goes, with the cap on time
monitors lifted; precision as a monitor setting, f32 unless asked. That
is about 10× without loss for display and analysis, 37× with 16 bits,
and long whole-domain recordings no longer stop early. 2D uses the same
recording, so it gains the same.

**To decide**: adding the `zstd` crate (a new dependency; `flate2`, in
the lock already, gives 7× instead of 10× at a third of the speed), and
which container. Decided: zstd, and our own container.

## Built

- `odezva_core::jobs::packed`: an array packed frame by frame, in one of
  the encodings `double`, `single`, `bits16`, `bits12`, `bits8`, each frame
  byte-shuffled and compressed with zstd at level 3. On disk,
  `<dataset>.odz`: the chunks, then a JSON footer with their offsets (the
  layout is in [Results](../results.md#storage)).
- `ArrayData::Packed` holds such an array in memory. Time monitors push
  each snapshot into one as they take it, so a run holds its recordings
  packed; frequency monitors pack their phasors once, as one frame.
- `precision` on a field monitor picks the encoding; `single` by default.
- Over JSON (results sent inline by a remote solver) a packed array goes
  as plain values with its `encoding` and `frame`, and the receiver packs
  it again: requantizing values already on a frame's steps gives them
  back.
- The index's `ArrayRef` carries the `encoding`; the job service reads
  `.odz` files a frame at a time for frame ranges and extents, and serves
  every array as f64 `.npy` or JSON, so clients see no change.
- Written as the run goes: `run_job_into` (how the job service and
  `run --data` run) gives the solver `SolverInput::recording`, a directory
  beside the data directory, `<data>.recording`. Each component of a time
  monitor appends its chunks to a file of its own there
  (`Packed::spilled`): a packed file without its footer. Writing the
  results adds the footer and renames the file into `data`, so nothing
  is copied; a run that fails or is cancelled drops its files, and the
  directory goes when the job ends. A write that fails (a full disk)
  fails the job when its results are written.
- The cap: only a monitor kept in memory (no recording directory: a
  library call, or a remote solver sending its arrays inline) stops, once
  its snapshots take 1 GB packed (`MAX_SERIES_BYTES`), instead of 10⁸
  values; in f32 that is about 25 times as many values.

Measured on the sphere at 12 cells (17³ points, 258 frames), the whole
job's data went from 30 MB to 4.7 MB: the time monitor's components from
10.1 MB to 1.3–1.7 MB each, the frequency monitors' from 79 kB to
10–14 kB; served values agree with the f64 run to 5·10⁻⁸ of the peak.
Small meshes gain less than the 40³ case measured above, since each
frame's zstd frame has its own overhead and less to find.

Written as it went, the same sphere at 40 cells per wavelength (53³
points, 252 snapshots, 112 M values: 0.9 GB as f64, past the old cap of
10⁸ values, which would have stopped it at 223) stored 98 MB, the
recording directory growing during the run while the solver's memory
stayed flat.

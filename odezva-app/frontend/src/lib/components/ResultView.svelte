<script lang="ts">
    import { goto } from '$app/navigation';
    import { openProjects } from '$lib/state/projects.svelte';
    import { handBlock } from '$lib/blockHandoff.svelte';
    import {
        formatImpedance,
        parseImpedance,
        real,
        sameImpedance,
        type Impedance
    } from '$lib/impedance';
    import { untrack, type Snippet } from 'svelte';
    import { terminalLabel } from '$lib/excitations';
    import { copyNumberName } from '$lib/copies';
    import type { NpyArray } from '$lib/api/npy';
    import type {
        ArrayRef,
        ConversionDataArrayRef,
        Extent,
        GridArrayRef,
        Job,
        OutputResultArrayRef,
        Units
    } from '$lib/generated/runtime/models';
    import { frameAt, loadJobMap, type MapFrames, type MapQuery } from '$lib/materialMap';
    import { ui, type ArrowLength } from '$lib/state/ui.svelte';
    import { errorMessage } from '$lib/api/fetch';
    import { constant, copySpans, objectSpans } from '$lib/geometry';
    import { outline, outlineEdges, outlinePath } from '$lib/shapes';
    import { bodyCopies, drawnBodies, leafWorld } from '$lib/tree';
    import { objectOf } from '$lib/nodes';
    import { svgMatrix } from '$lib/transform';
    import { cssColor } from '$lib/materials';
    import { boardView, loadBoards } from '$lib/boards.svelte';
    import { isBoard } from '$lib/boards';
    import {
        complexPart,
        downloadMdif,
        downloadTouchstone,
        fetchTouchstone,
        loadArray,
        loadExtent,
        loadFrames,
        loadNetwork,
        peak,
        scaled
    } from '$lib/results';
    import type { TouchstoneFormat } from '$lib/generated/runtime/models';
    import { fieldSymbols, monitorFields, type Parameter } from '$lib/outputs';
    import { colormapsOf, type ColormapId, type ColormapKind } from '$lib/colormaps';
    import { isVectorColormap, vectorColormaps } from '$lib/vectorColormaps';
    import type { JobSnapshot, MonitorField } from '$lib/generated/runtime/models';
    import type { ExprInfo, PointExprInfo, ProjectDetails } from '$lib/generated/editor/models';
    import { shownDevices } from '$lib/hiddenDevices';
    import { keepSharedCamera, sharedCamera } from '$lib/state/sharedView.svelte';
    import { withPlacedLoads } from '$lib/anchors';
    import { loadsOf, type SymbolKind } from '$lib/loadSymbols';
    import { apply3, type Vec3 } from '$lib/solids';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import {
        formatNumber,
        frequencyScale,
        frequencyUnits,
        lengthScale,
        lengthUnits,
        timeScale,
        timeUnits,
        formatValue
    } from '$lib/units';
    import DatasetDownloads from './DatasetDownloads.svelte';
    import SideCard from './SideCard.svelte';
    import NodeField from './NodeField.svelte';
    import FarFieldView from './FarFieldView.svelte';
    import MathName from './MathName.svelte';
    import ResonanceFinder from './ResonanceFinder.svelte';
    import Help from './Help.svelte';
    import Playback from './Playback.svelte';
    import DragNumber from './DragNumber.svelte';
    import Plot, { type PlotBackdrop, type PlotBand, type PlotSeries } from './Plot.svelte';
    import ComplexChart, { type ComplexCurve, type GoalMark } from './ComplexChart.svelte';
    import FieldMap from './FieldMap.svelte';
    import FieldView3D, { type ArrowOptions, type FieldPlane } from './FieldView3D.svelte';
    import ViewPlaceholder from './ViewPlaceholder.svelte';
    import type { FieldValue } from '$lib/fieldGeometry';
    import { domainRanges } from '$lib/points';
    import {
        fieldSymbol,
        isMap2d,
        isMap2dShape,
        phases,
        phaseValues,
        mapRange,
        signed,
        mapValues,
        timeAtPosition,
        type MapComponent,
        type MapPart
    } from '$lib/fieldMap';
    import {
        generalViews,
        scatteringViews,
        series as complexSeries,
        type ComplexView
    } from '$lib/complexViews';
    import { SeriesFrames } from '$lib/seriesFrames';
    import type { SavedView } from '$lib/viewCamera';
    import { keepFieldView, nearestNode, recallFieldView } from '$lib/state/fieldView';
    import { extrudeSegments, perTriangle } from '$lib/surfaceView';
    import {
        defaultNormal,
        lineAxis,
        planeAxes,
        planeMaterials,
        sectionMaterials,
        sectionConductors,
        sectionStructure,
        sliceArrays,
        volumeShape,
        type Axis3
    } from '$lib/fieldSlice';

    let {
        store,
        job,
        result,
        parameters = [],
        field = null,
        snapshotUnits = null,
        snapshot = null
    }: {
        store: ProjectStore;
        job: Job;
        result: OutputResultArrayRef;
        /** The output's parameters in the job's snapshot. */
        parameters?: Parameter[];
        /** The field a monitor recorded, if the job's snapshot has the monitor. */
        field?: MonitorField | null;
        /** The units of the job's snapshot, which map queries are in. */
        snapshotUnits?: Units | null;
        /** What the job's snapshot defined: its devices are drawn as the job had them. */
        snapshot?: JobSnapshot | null;
    } = $props();

    const details = $derived(store.details!);
    /**
     * The project with the job's own elements and excitations, those its setup
     * left out gone, while its units are the project's: what the run had.
     */
    const ran = $derived.by((): ProjectDetails => {
        if (!snapshot || JSON.stringify(snapshot.units) !== JSON.stringify(details.units))
            return shownDevices(details);
        const left = new Set(snapshot.left_out);
        return shownDevices({
            ...details,
            elements: snapshot.elements as unknown as ProjectDetails['elements'],
            excitations: snapshot.excitations.filter(
                (excitation) => !left.has(excitation.id)
            ) as unknown as ProjectDetails['excitations']
        });
    });
    // Boards draw in the maps and the 3D view once their views are fetched,
    // which the geometry editor may not have done yet.
    $effect(() => loadBoards(details));

    /** A port copy's name, as the model gives it. */
    function portCopyName(port: { excitation: number; copy?: number }): string {
        const excitation = details.excitations.find((entry) => entry.id === port.excitation);
        if (!excitation) return `excitation ${port.excitation}`;
        return copyNumberName(details, excitation.name, excitation.parent, port.copy ?? 0, true);
    }
    const units = $derived({
        length: {
            scale: lengthScale[details.units.length],
            name: lengthUnits[details.units.length]
        },
        frequency: {
            scale: frequencyScale[details.units.frequency],
            name: frequencyUnits[details.units.frequency]
        },
        time: { scale: timeScale[details.units.time], name: timeUnits[details.units.time] }
    });

    /** A grid axis' first and last coordinates, in project units. */
    function span(axis: NpyArray): [number, number] {
        const data = axis.data;
        return [data[0] / units.length.scale, data[data.length - 1] / units.length.scale];
    }

    /** Whether grid arrays span x and z, two points or more each: a 2D map's. */
    function isGrid2d(grid: Record<string, NpyArray>): boolean {
        return (grid['grid.x']?.data.length ?? 0) >= 2 && (grid['grid.z']?.data.length ?? 0) >= 2;
    }

    /** A 2D map's heading, which needs only the result's description. */
    function mapHeading(): string {
        const data = result.data;
        const at = (frequency: number) =>
            `${formatNumber(frequency / units.frequency.scale)} ${units.frequency.name}`;
        switch (data.type) {
            case 'field_snapshot':
                return `Field at ${at(data.frequency)}`;
            case 'scalar_snapshot':
                return `Averaged at ${at(data.frequency)}`;
            case 'field_series':
                return 'Field over time';
            default:
                return 'Over time';
        }
    }

    /** A field result's grid arrays, named like their datasets. */
    function gridRefs(grid: GridArrayRef): { name: string; ref: ArrayRef }[] {
        if (grid.type === 'points') return [{ name: 'grid.positions', ref: grid.positions }];
        if (grid.type === 'surface')
            return (['vertices', 'cells', 'normals', 'areas', 'materials'] as const).map(
                (name) => ({ name: `grid.${name}`, ref: grid[name] })
            );
        return (['x', 'y', 'z', 'materials'] as const).flatMap((axis) => {
            const ref = grid[axis];
            return ref ? [{ name: `grid.${axis}`, ref }] : [];
        });
    }

    /** A conversion's arrays, named like their datasets. */
    function conversionRefs(
        conversion: ConversionDataArrayRef | null | undefined
    ): { name: string; ref: ArrayRef }[] {
        if (!conversion) return [];
        return [
            { name: 'conversion_orders', ref: conversion.orders },
            { name: 'conversion_frequencies', ref: conversion.frequencies },
            { name: 'conversion', ref: conversion.values }
        ];
    }

    /** Every array of the result, by the name it is downloaded under. */
    const refs = $derived.by((): { name: string; ref: ArrayRef }[] => {
        const data = result.data;
        switch (data.type) {
            case 'time_signal':
                return [
                    { name: 'values', ref: data.values },
                    ...(data.spectrum
                        ? [
                              { name: 'frequencies', ref: data.spectrum.frequencies },
                              { name: 'spectrum', ref: data.spectrum.values }
                          ]
                        : []),
                    ...(data.band
                        ? [
                              { name: 'band_frequencies', ref: data.band.frequencies },
                              { name: 'band_spectrum', ref: data.band.values }
                          ]
                        : []),
                    ...conversionRefs(data.conversion)
                ];
            case 'spectrum':
                return [
                    { name: 'frequencies', ref: data.frequencies },
                    { name: 'values', ref: data.values }
                ];
            case 'field_snapshot':
                return [
                    ...gridRefs(data.grid),
                    { name: 'x', ref: data.x },
                    { name: 'y', ref: data.y },
                    { name: 'z', ref: data.z }
                ];
            case 'field_series':
                return [
                    { name: 'times', ref: data.times },
                    ...gridRefs(data.grid),
                    { name: 'x', ref: data.x },
                    { name: 'y', ref: data.y },
                    { name: 'z', ref: data.z }
                ];
            case 'scalar_snapshot':
                return [...gridRefs(data.grid), { name: 'values', ref: data.values }];
            case 'scalar_series':
                return [
                    { name: 'times', ref: data.times },
                    ...gridRefs(data.grid),
                    { name: 'values', ref: data.values }
                ];
            case 's_matrix':
                return [
                    { name: 'frequencies', ref: data.frequencies },
                    { name: 'values', ref: data.values },
                    ...(data.line_impedances
                        ? [{ name: 'line_impedances', ref: data.line_impedances }]
                        : []),
                    ...(data.load_impedances
                        ? [{ name: 'load_impedances', ref: data.load_impedances }]
                        : []),
                    ...conversionRefs(data.conversion)
                ];
            case 'port_signals':
                return [
                    { name: 'incident', ref: data.incident },
                    { name: 'outgoing', ref: data.outgoing },
                    { name: 'frequencies', ref: data.frequencies },
                    { name: 'incident_spectrum', ref: data.incident_spectrum },
                    { name: 'outgoing_spectrum', ref: data.outgoing_spectrum },
                    ...(data.incident_energy
                        ? [{ name: 'incident_energy', ref: data.incident_energy }]
                        : []),
                    ...(data.outgoing_energy
                        ? [{ name: 'outgoing_energy', ref: data.outgoing_energy }]
                        : []),
                    ...(data.tdr_impedance
                        ? [{ name: 'tdr_impedance', ref: data.tdr_impedance }]
                        : [])
                ];
            case 'active_s_parameters':
                return [
                    { name: 'frequencies', ref: data.frequencies },
                    { name: 'incident', ref: data.incident },
                    { name: 'outgoing', ref: data.outgoing },
                    { name: 'values', ref: data.values },
                    { name: 'impedances', ref: data.impedances }
                ];
            case 'far_field':
                return [
                    { name: 'theta', ref: data.theta },
                    { name: 'phi', ref: data.phi },
                    { name: 'e_theta', ref: data.e_theta },
                    { name: 'e_phi', ref: data.e_phi },
                    { name: 'directivity', ref: data.directivity },
                    ...(data.gain ? [{ name: 'gain', ref: data.gain }] : []),
                    ...(data.realized_gain
                        ? [{ name: 'realized_gain', ref: data.realized_gain }]
                        : []),
                    ...(data.rcs ? [{ name: 'rcs', ref: data.rcs }] : [])
                ];
            case 'energy_balance':
                return [
                    { name: 'frequencies', ref: data.frequencies },
                    { name: 'incident', ref: data.incident },
                    { name: 'ports', ref: data.ports },
                    { name: 'faces', ref: data.faces },
                    { name: 'materials', ref: data.materials },
                    ...(data.elements ? [{ name: 'elements', ref: data.elements }] : []),
                    ...(data.other_modes ? [{ name: 'other_modes', ref: data.other_modes }] : []),
                    ...(data.scattered ? [{ name: 'scattered', ref: data.scattered }] : []),
                    ...(data.intensity ? [{ name: 'intensity', ref: data.intensity }] : []),
                    { name: 'residual', ref: data.residual },
                    ...(data.radiation_efficiency
                        ? [{ name: 'radiation_efficiency', ref: data.radiation_efficiency }]
                        : []),
                    ...(data.total_efficiency
                        ? [{ name: 'total_efficiency', ref: data.total_efficiency }]
                        : [])
                ];
        }
    });

    /** A series' values by name, fetched a few frames at a time rather than with the other
     * arrays: a large monitor's can take gigabytes. */
    const seriesRefs = $derived.by((): Record<string, ArrayRef> | null => {
        const data = result.data;
        if (data.type === 'field_series') return { x: data.x, y: data.y, z: data.z };
        if (data.type === 'scalar_series') return { values: data.values };
        return null;
    });

    // The arrays, fetched as .npy; raw state, since they can be large.
    let loadedArrays = $state.raw<Record<string, NpyArray> | null>(null);
    // The grid alone, which comes first: a 2D map draws its axes and the structure from it.
    let loadedGrid = $state.raw<Record<string, NpyArray> | null>(null);
    let loadError = $state<string | null>(null);
    $effect(() => {
        const values = seriesRefs;
        const wanted = refs.filter(({ name }) => !values?.[name]);
        const jobId = job.id;
        const output = result.output;
        loadedArrays = null;
        loadedGrid = null;
        loadError = null;
        let current = true;
        const loading = wanted.map(({ ref }) => loadArray(jobId, output, ref));
        const gridAt = wanted.flatMap(({ name }, i) => (name.startsWith('grid.') ? [i] : []));
        Promise.all(gridAt.map((i) => loading[i]))
            .then((loaded) => {
                if (current) {
                    loadedGrid = Object.fromEntries(
                        gridAt.map((i, k) => [wanted[i].name, loaded[k]])
                    );
                }
            })
            .catch(() => {});
        Promise.all(loading)
            .then((loaded) => {
                if (current) {
                    loadedArrays = Object.fromEntries(
                        wanted.map(({ name }, i) => [name, loaded[i]])
                    );
                }
            })
            .catch((error) => {
                if (current) loadError = errorMessage(error);
            });
        return () => {
            current = false;
        };
    });

    // A 3D field is shown on a cutting plane: normal to an axis, at one of
    // its grid planes. A plane monitor opens across its thin axis; a line
    // of points shows as a line.
    const volume = $derived(
        details.domain.dimension === 'three' && loadedGrid ? volumeShape(loadedGrid) : null
    );
    const volumeLine = $derived(volume ? lineAxis(volume) : null);
    const normals = $derived.by((): Axis3[] => {
        if (!volume || volumeLine) return [];
        const thin = (['x', 'y', 'z'] as const).filter((_, a) => volume[a] === 1);
        return thin.length ? [defaultNormal(volume)] : ['x', 'y', 'z'];
    });
    let sliceNormal = $state<Axis3 | null>(null);
    let sliceIndex = $state<number | null>(null);
    const normal = $derived<Axis3>(
        sliceNormal && normals.includes(sliceNormal)
            ? sliceNormal
            : volume
              ? defaultNormal(volume)
              : 'y'
    );
    const planeCount = $derived(volume ? volume[['x', 'y', 'z'].indexOf(normal)] : 1);
    const planeIndex = $derived(
        Math.min(Math.max(sliceIndex ?? Math.floor(planeCount / 2), 0), planeCount - 1)
    );
    // Where the plane is, in project units.
    /** The geometry's material at each pixel of a map, so a coarse grid keeps
     * objects' shapes; for a 3D field's cutting plane or a 2D project. */
    const materialsAt = $derived.by(() => {
        if (!grid) return null;
        void details.geometry.filter(isBoard).map((node) => boardView(details, node));
        const planeSpan = { across: span(grid['grid.x']), up: span(grid['grid.z']) };
        if (volume && !volumeLine)
            return (width: number, height: number) =>
                sectionMaterials(details, normal, planeAt, planeSpan, width, height);
        if (details.domain.dimension === 'two')
            return (width: number, height: number) =>
                planeMaterials(details, planeSpan, width, height);
        return null;
    });

    const planeAt = $derived(
        (loadedGrid?.[`grid.${normal}`]?.data[planeIndex] ?? 0) / units.length.scale
    );
    // Half the cell beside the plane, within which a sheet lies in it.
    const planeTolerance = $derived.by(() => {
        const lines = loadedGrid?.[`grid.${normal}`]?.data;
        if (!lines || lines.length < 2) return 0;
        const k = Math.min(planeIndex, lines.length - 2);
        return Math.abs(lines[k + 1] - lines[k]) / 2 / units.length.scale;
    });
    const sliced = (loaded: Record<string, NpyArray> | null) =>
        loaded && volume ? sliceArrays(loaded, volume, normal, planeIndex) : loaded;
    const arrays = $derived(sliced(loadedArrays));
    const grid = $derived(sliced(loadedGrid));
    // The axes a map's x and z stand for.
    const mapAxes = $derived<[string, string]>(
        volume && !volumeLine ? planeAxes[normal] : ['x', 'z']
    );

    // A 3D view draws the field on a plane normal to each axis switched on,
    // inside the volume with the objects.
    const shows3d = $derived(ui.field3d && !!volume && !volumeLine);
    // Each plane's switch, null until switched: planes start off, so the view opens on the
    // objects, a monitor one node thick too.
    let planes3d = $state<Record<Axis3, { on: boolean | null; index: number | null }>>({
        x: { on: null, index: null },
        y: { on: null, index: null },
        z: { on: null, index: null }
    });
    const AXES3: Axis3[] = ['x', 'y', 'z'];
    // Planes with area: a monitor one node thick has only its own, the others are lines.
    const planes3dShown = $derived(
        volume ? AXES3.filter((axis) => AXES3.every((b, a) => b === axis || volume[a] > 1)) : []
    );
    const planeOn = (axis: Axis3): boolean => planes3d[axis].on ?? false;
    const count3d = (axis: Axis3) => (volume ? volume[AXES3.indexOf(axis)] : 1);
    const index3d = (axis: Axis3) =>
        Math.min(
            Math.max(planes3d[axis].index ?? Math.floor(count3d(axis) / 2), 0),
            count3d(axis) - 1
        );
    const grid3d = $derived.by(() =>
        loadedGrid && volume
            ? {
                  x: scaled(loadedGrid['grid.x'], units.length.scale),
                  y: scaled(loadedGrid['grid.y'], units.length.scale),
                  z: scaled(loadedGrid['grid.z'], units.length.scale)
              }
            : null
    );

    /** The axes along which a volume's nodes leave part of the simulated domain out: a
     * region less than the domain, or one node thick. */
    const partialAxes = $derived.by((): Axis3[] => {
        if (!grid3d) return [];
        const domain = domainRanges(details);
        if (!domain) return [];
        return (['x', 'y', 'z'] as const).filter((axis) => {
            const span = domain[axis];
            const nodes = grid3d[axis];
            const n = nodes.length;
            if (!span || !n) return false;
            if (n === 1) return true;
            // A cell's slack, as the nodes nearest the region's faces are taken.
            const cell = Math.max(nodes[1] - nodes[0], nodes[n - 1] - nodes[n - 2]);
            return nodes[0] > span[0] + cell || nodes[n - 1] < span[1] - cell;
        });
    });

    /** Values on conductors' surfaces, as triangles; how many. */
    const surfaceCells = $derived.by(() => {
        const data = result.data;
        if (!('grid' in data) || data.grid.type !== 'surface') return null;
        return data.grid.areas.shape[0] ?? 0;
    });

    /** A surface's triangles in display units, once its grid has loaded. */
    const surfaceGrid = $derived.by(() => {
        const g = loadedGrid;
        if (surfaceCells === null || !g?.['grid.vertices'] || !g['grid.cells']) return null;
        const mesh = {
            vertices: scaled(g['grid.vertices'], units.length.scale),
            cells: g['grid.cells'].data,
            normals: g['grid.normals'].data
        };
        const materials = g['grid.materials'].data;
        if (g['grid.cells'].shape[1] !== 2) return { ...mesh, materials, cellOf: null };
        // 2D: the outlines' segments as thin prisms, a tenth of the larger span deep along
        // y and a fiftieth wide.
        const span = [0, 2].map((a) => {
            let [low, high] = [Infinity, -Infinity];
            for (let i = a; i < mesh.vertices.length; i += 3) {
                low = Math.min(low, mesh.vertices[i]);
                high = Math.max(high, mesh.vertices[i]);
            }
            return high - low;
        });
        const size = Math.max(...span, 0) || 1;
        const strips = extrudeSegments(mesh, 0.1 * size, 0.02 * size);
        return { ...strips, materials: perTriangle(materials, strips.cellOf) };
    });
    /** Per-cell values for the drawn triangles: a 2D surface's segment values per strip. */
    const onSurface = <T extends ArrayLike<number>>(values: T): T | Float64Array =>
        surfaceGrid?.cellOf ? perTriangle(values, surfaceGrid.cellOf) : values;

    /** The surface's box, as a grid of its two ends along each axis. */
    const surfaceBox = $derived.by(() => {
        if (!surfaceGrid) return null;
        const { vertices } = surfaceGrid;
        const ends = AXES3.map((_, a) => {
            let [low, high] = [Infinity, -Infinity];
            for (let i = a; i < vertices.length; i += 3) {
                low = Math.min(low, vertices[i]);
                high = Math.max(high, vertices[i]);
            }
            return low <= high ? [low, high] : [0, 1];
        });
        return { x: ends[0], y: ends[1], z: ends[2] };
    });

    /** Whether `values` show as a map: over a plane, or on a surface. */
    const isMap = (values: Record<string, NpyArray>) => isMap2d(values) || !!surfaceGrid;

    /** The isosurfaces' values over the whole volume, as `values` gives them for a cut, or
     * none while they are off. */
    function isoValues(
        values: (cut: Record<string, NpyArray>) => ArrayLike<number> | null,
        reference?: number
    ): {
        level: number;
        values: () => ArrayLike<number>;
        skip?: (node: number) => boolean;
        key?: string;
        field?: {
            fields: ({ data: ArrayLike<number>; complex: boolean } | null)[];
            value: FieldValue;
            phases?: ArrayLike<number>;
            key: string;
        };
    } | null {
        const source = seriesRefs ? rawFrames : loadedArrays;
        if (!ui.fieldIso.show || planes3dShown.length !== 3 || !source) return null;
        // A snapshot's field goes to the worker once, which works out each phase's values.
        const snapshot = result.data.type === 'field_snapshot' && !seriesRefs;
        const fields = AXES3.map((c) => source[c] ?? null);
        const field =
            snapshot && fields.some(Boolean)
                ? {
                      fields,
                      value: {
                          component: mapShown === 'vector' ? ('magnitude' as const) : mapShown,
                          part: mapPartShown,
                          phase: shownPhase,
                          db:
                              reference !== undefined
                                  ? { reference, floor: ui.fieldDbFloor }
                                  : undefined
                      },
                      phases: phaseFrames,
                      key: `${job.id}:${result.output}:${mapShown}:${mapPartShown}:${reference}:${ui.fieldDbFloor}`
                  }
                : undefined;
        return {
            field,
            level: ui.fieldIso.level,
            // Read only when no surface of this phase is kept.
            values: () => values(source) ?? new Float64Array(),
            skip: inConductor,
            key: snapshotKey(
                `${mapShown}:${mapPartShown}:${ui.fieldDb}:${ui.fieldDbFloor}:${clampTop}:${clampBottom}`
            )
        };
    }

    /** The value as fog through the whole volume, as `values` gives it for a cut, or none
     * while it is off. */
    function fogValues(
        values: (cut: Record<string, NpyArray>) => ArrayLike<number> | null,
        db: boolean
    ): {
        density: number;
        from: number;
        values: () => ArrayLike<number>;
        skip?: (node: number) => boolean;
        key?: string;
    } | null {
        const source = seriesRefs ? rawFrames : loadedArrays;
        if (!ui.fieldFog.show || planes3dShown.length !== 3 || !source) return null;
        return {
            density: ui.fieldFog.density,
            from: db ? ui.fieldFog.fromDb : ui.fieldFog.from,
            values: () => values(source) ?? new Float64Array(),
            skip: inConductor,
            key: snapshotKey(
                `${mapShown}:${mapPartShown}:${ui.fieldDb}:${ui.fieldDbFloor}:${clampTop}:${clampBottom}`
            )
        };
    }

    /** What a snapshot's volume shows at the phase shown, for what the 3D view keeps;
     * none for a series, whose frames change. */
    const snapshotKey = (what: string) =>
        result.data.type === 'field_snapshot'
            ? `${job.id}:${result.output}:${shownPhase}:${arrowPhase}:${what}`
            : undefined;

    /** Whether a volume node lies in a conductor, where isosurfaces stay open. */
    const inConductor = $derived.by(() => {
        const materials = loadedGrid?.['grid.materials']?.data;
        return materials ? (node: number) => conductors.has(materials[node]) : undefined;
    });

    /** Materials that hold no field, whose nodes maps leave clear. */
    const conductors = $derived(
        new Set(
            details.materials
                .filter((material) => material.kind.type === 'pec')
                .map((material) => Number(material.id))
        )
    );

    /** The planes switched on, each with `values` of the arrays cut by it, and with
     * `arrows` the field's vectors on it. */
    function fieldPlanes(
        values: (sliced: Record<string, NpyArray>) => ArrayLike<number> | null,
        arrows = false
    ): FieldPlane[] {
        const source = seriesRefs ? rawFrames : loadedArrays;
        return planes3dShown
            .filter((axis) => planeOn(axis))
            .map((axis) => {
                const index = index3d(axis);
                const cut = source && volume ? sliceArrays(source, volume, axis, index) : null;
                return {
                    normal: axis,
                    index,
                    values: cut && values(cut),
                    vectors:
                        cut && ((arrows && arrowsShown) || vectorShown) ? arrowVectors(cut) : null,
                    regions:
                        loadedGrid && volume
                            ? (sliceArrays(loadedGrid, volume, axis, index)['grid.materials']
                                  ?.data ?? null)
                            : null
                };
            });
    }

    // A series' frames, and the range of its values for a color scale that holds still.
    let series = $state.raw<SeriesFrames | null>(null);
    let extent = $state.raw<Extent | null>(null);
    // Counts frames arriving, so what shows them looks again.
    let framesLoaded = $state(0);
    $effect(() => {
        const values = seriesRefs;
        const jobId = job.id;
        const output = result.output;
        series = null;
        extent = null;
        if (!values) return;
        let current = true;
        const names = Object.keys(values);
        const first = values[names[0]];
        const failed = (error: unknown) => {
            if (current) loadError = errorMessage(error);
        };
        series = new SeriesFrames(
            names,
            first.shape,
            first.dtype === 'complex',
            (name, start, count) => loadFrames(jobId, output, values[name], start, count),
            () => {
                if (current) framesLoaded++;
            },
            failed
        );
        loadExtent(
            jobId,
            output,
            names.map((name) => values[name].dataset)
        )
            .then((loaded) => {
                if (current) extent = loaded;
            })
            .catch(failed);
        return () => {
            current = false;
        };
    });

    /** The largest |value| of a series' `name`, from its extent. */
    function seriesPeak(name: string): number {
        const index = seriesRefs ? Object.keys(seriesRefs).indexOf(name) : -1;
        const range = extent?.datasets[index];
        return range ? Math.max(Math.abs(range.min), Math.abs(range.max)) : 0;
    }

    // Whether a series is a 2D map, from its shape.
    const seriesMap2d = $derived.by(() => {
        const first = seriesRefs && Object.values(seriesRefs)[0];
        if (!arrays || !first) return false;
        if (surfaceCells !== null) return true;
        if (!volume) return isMap2dShape(arrays, first.shape, true);
        const [across, up] = planeAxes[normal].map((axis) => ['x', 'y', 'z'].indexOf(axis));
        return isMap2dShape(arrays, [first.shape[0], volume[across], volume[up]], true);
    });

    // The series at the frame shown; the last frames shown stay until the next arrive.
    let lastFrames: { series: SeriesFrames; frames: Record<string, NpyArray> } | null = null;
    const rawFrames = $derived.by((): Record<string, NpyArray> | null => {
        void framesLoaded;
        if (!series) return null;
        const frames = series.at(frame);
        if (frames) {
            lastFrames = { series, frames };
            return frames;
        }
        return lastFrames?.series === series ? lastFrames.frames : null;
    });
    const seriesFrames = $derived(sliced(rawFrames));

    const fileName = $derived(
        [result.name, terminalLabel(details, result.terminal)]
            .filter(Boolean)
            .join('-')
            .replace(/[^\w.-]+/g, '_')
    );

    const frequencyBand = $derived.by(() => {
        const start = constant(details.frequencies_of_interest.start.value);
        const end = constant(details.frequencies_of_interest.end.value);
        return start != null && end != null ? { start, end } : null;
    });

    /**
     * Ports, sources and elements on the map: along the cut plane as glyphs,
     * across it as marks where they cross; in 2D, those that span y as marks.
     */
    type MapDevice = { from: [number, number]; to: [number, number] | null; kind: SymbolKind };
    const devices = $derived.by((): MapDevice[] => {
        if (!ui.structure.show) return [];
        const cut = volume && !volumeLine;
        if (!cut && ran.domain.dimension !== 'two') return [];
        const [across, up] = (cut ? planeAxes[normal] : ['x', 'z']).map((axis) =>
            ['x', 'y', 'z'].indexOf(axis)
        );
        const n = cut ? ['x', 'y', 'z'].indexOf(normal) : 1;
        const at = cut ? planeAt : 0;
        const tolerance = Math.max(cut ? planeTolerance : 0, 1e-9);
        const coordinate = (info: ExprInfo | undefined) => (info ? constant(info.value) : 0);
        const point = (p: PointExprInfo | null | undefined): Vec3 | null => {
            if (!p) return null;
            const xyz = [coordinate(p.x), coordinate(p.y), coordinate(p.z)];
            return xyz.some((v) => v == null) ? null : (xyz as Vec3);
        };
        const flat = (p: Vec3): [number, number] => [p[across], p[up]];
        return loadsOf(withPlacedLoads(ran)).flatMap((load): MapDevice[] => {
            const start = point(load.position);
            if (!start) return [];
            const end = load.end ? point(load.end) : null;
            return load.copies.flatMap((map): MapDevice[] => {
                const a = apply3(map, start);
                if (!end) return [{ from: flat(a), to: null, kind: load.kind }];
                const b = apply3(map, end);
                const [da, db] = [a[n] - at, b[n] - at];
                if (Math.abs(da) <= tolerance && Math.abs(db) <= tolerance)
                    return [{ from: flat(a), to: flat(b), kind: load.kind }];
                if (da * db > 0) return [];
                const t = da / (da - db);
                const crossing = a.map((v, i) => v + t * (b[i] - v)) as Vec3;
                return [{ from: flat(crossing), to: null, kind: load.kind }];
            });
        });
    });

    // Objects behind field plots, in display length units.
    const geometry = $derived<PlotBand[]>(
        [...objectSpans(details), ...copySpans(details)].map((span) => {
            const object = objectOf(details, span.id);
            const material = details.materials.find((m) => m.id === object?.material);
            return { start: span.start, end: span.end, color: cssColor(material, 0.14) };
        })
    );

    // Objects over 2D field maps, drawn as the canvas draws them; over a 3D
    // field's cutting plane, where they cut it.
    const structure = $derived(
        volume && !volumeLine && grid
            ? [
                  ...sectionStructure(details, normal, planeAt, {
                      across: span(grid['grid.x']),
                      up: span(grid['grid.z'])
                  }),
                  ...sectionConductors(details, normal, planeAt, planeTolerance)
              ]
            : details.domain.dimension === 'two'
              ? drawnBodies(details).flatMap(({ node, body }) =>
                    bodyCopies(body).flatMap((leaf) => {
                        const object = leaf.object;
                        const form = outline(object.shape);
                        const world = leafWorld(details, leaf);
                        if (!form || !world) return [];
                        // A boolean's operands in its material: their outlines show
                        // what it is made of.
                        const material = details.materials.find((m) => m.id === node.material);
                        return [
                            {
                                name: object.name,
                                path: outlinePath(form),
                                edges: outlineEdges(form),
                                matrix: svgMatrix(world),
                                fill: cssColor(material)
                            }
                        ];
                    })
                )
              : []
    );

    // The material map of the job's snapshot, drawn behind fields; for a
    // series, sampled at its times. Job services map 1D runs only.
    let map = $state.raw<MapFrames | null>(null);
    $effect(() => {
        const data = result.data;
        const loaded = arrays;
        map = null;
        if (!ui.sampledColors || !loaded || details.domain.dimension !== 'one') return;
        let query: MapQuery = {};
        if (data.type === 'field_series' || data.type === 'scalar_series') {
            if (!snapshotUnits) return;
            const times = loaded.times.data;
            const scale = timeScale[snapshotUnits.time];
            if (times.length >= 2) {
                query = {
                    start: times[0] / scale,
                    end: times[times.length - 1] / scale,
                    frames: Math.min(times.length, 1000)
                };
            }
        } else if (data.type !== 'field_snapshot' && data.type !== 'scalar_snapshot') return;
        let current = true;
        loadJobMap(job.id, query)
            .then((loaded) => {
                if (current) map = loaded;
            })
            .catch(() => {});
        return () => {
            current = false;
        };
    });

    /** The map at `time` (s), or its first frame, stretched over its extent. */
    function backdrop(time?: number): PlotBackdrop | null {
        if (!map) return null;
        return {
            image: time == null ? map.frames[0] : frameAt(map, time),
            start: map.start / units.length.scale,
            end: map.end / units.length.scale,
            opacity: 0.35
        };
    }

    // Field components that carry data; 1D fields have x and y, and z only
    // for the power flow.
    let component = $state<'x' | 'y' | 'z' | null>(null);
    const components = $derived.by(() => {
        if (!arrays) return [];
        if (result.data.type === 'field_series')
            return (['x', 'y', 'z'] as const).filter((c) => seriesPeak(c) > 0);
        return (['x', 'y', 'z'] as const).filter((c) => arrays![c] && peak(arrays![c]) > 0);
    });
    const shown = $derived(
        component && components.includes(component) ? component : (components[0] ?? 'x')
    );

    // The field series' frame shown.
    let frame = $state(0);

    const fieldLabel = $derived(
        result.data.type === 'field_snapshot' || result.data.type === 'field_series'
            ? result.data.x.unit
            : ''
    );
    // What a density map shows, for its readout.
    const quantity = $derived(field ? monitorFields[field] : result.name);

    // Components are named by their field's letter: Ex, Ey, Ez.
    const symbol = $derived((field && fieldSymbols[field]) || fieldSymbol(fieldLabel));
    const componentName = (c: string) => `${symbol}${c}`;
    // The whole vector is written with an arrow above (E⃗), its components without.
    const magnitudeName = $derived(symbol ? `|${symbol}\u20d7|` : 'Magnitude');
    // A snapshot's values are phasors, complex, written with a hat (Ê); the
    // field at a phase and its peak and RMS are real, plain E.
    const phasor = $derived(result.data.type === 'field_snapshot');
    const hatSymbol = $derived(symbol ? `${symbol}\u0302` : '');
    const phasorName = (c: string) => `${hatSymbol}${c}`;
    const phasorMagnitudeName = $derived(symbol ? `|${hatSymbol}\u20d7|` : 'Magnitude');
    // The magnitude of the vector differs from a component's only with two or more.
    const mapChoices = $derived<MapComponent[]>(
        components.length > 1 ? [...components, 'magnitude', 'vector'] : [...components]
    );
    // The vector itself: E⃗, colored by all its components.
    const vectorName = $derived(symbol ? `${symbol}\u20d7` : 'Vector');
    const phasorVectorName = $derived(symbol ? `${hatSymbol}\u20d7` : 'Vector');

    // A 2D snapshot's map: a component or the magnitude, and its part.
    let mapComponent = $state<MapComponent | null>(null);
    // What of the period a phasor's map shows: the field at the instant the player stands at,
    // Re{c·e^{jφ}}, or its peak or RMS over the whole period, which have no player.
    let fieldTime = $state<'instant' | 'peak' | 'rms'>('instant');
    /** Whether the player over a map plays, so it hides unless pointed at. */
    let playerPlaying = $state(false);

    // Results of one kind in a project open as the last was left: the camera, the cutting
    // plane, the 3D planes and what the map shows. Positions are kept in the grid's units and
    // land on the nearest node of the next result's grid.
    const viewKey = $derived(`${store.id}/${result.data.type}`);
    const remembered = untrack(() => recallFieldView(viewKey));
    if (remembered) {
        sliceNormal = remembered.normal;
        component = remembered.component;
        mapComponent = remembered.mapComponent;
        fieldTime = remembered.fieldTime;
        for (const axis of AXES3) planes3d[axis].on = remembered.planes[axis].on;
    }
    /** Whether the remembered positions are placed, after which the view is kept. */
    let positioned = !remembered;
    const nodesAlong = (axis: Axis3) => loadedGrid?.[`grid.${axis}`]?.data;
    $effect(() => {
        if (positioned || !loadedGrid || !remembered) return;
        untrack(() => {
            const along = nodesAlong(normal);
            if (remembered.at !== null && along && remembered.normal === normal)
                sliceIndex = nearestNode(along, remembered.at);
            for (const axis of AXES3) {
                const at = remembered.planes[axis].at;
                const nodes = nodesAlong(axis);
                if (at !== null && nodes) planes3d[axis].index = nearestNode(nodes, at);
            }
        });
        positioned = true;
    });
    $effect(() => {
        if (!loadedGrid) return;
        const at = (axis: Axis3, index: number) => nodesAlong(axis)?.[index] ?? null;
        const view = {
            normal: sliceNormal,
            at: sliceIndex === null ? null : at(normal, planeIndex),
            planes: Object.fromEntries(
                AXES3.map((axis) => [
                    axis,
                    {
                        on: planes3d[axis].on,
                        at: planes3d[axis].index === null ? null : at(axis, index3d(axis))
                    }
                ])
            ) as Record<Axis3, { on: boolean | null; at: number | null }>,
            component,
            mapComponent,
            fieldTime
        };
        untrack(() => {
            if (positioned) keepFieldView(viewKey, view);
        });
    });
    // The camera is the project's, shared with the other sections' views.
    const keepCamera = (camera: SavedView) => {
        keepFieldView(viewKey, { camera });
        keepSharedCamera(store.id, camera);
    };
    /** Whether the result shows as a map, whose side column then holds the downloads. */
    /** A map's arrays still loading: an empty view holds its place, laid out as it will be. */
    const mapPending = $derived(
        !arrays &&
            !loadError &&
            'grid' in result.data &&
            result.data.grid.type !== 'points' &&
            (result.data.type === 'field_snapshot' ||
                result.data.type === 'scalar_snapshot' ||
                result.data.type === 'field_series' ||
                result.data.type === 'scalar_series') &&
            !volumeLine
    );
    const downloadsAside = $derived(
        !!arrays &&
            (((result.data.type === 'field_snapshot' || result.data.type === 'scalar_snapshot') &&
                isMap(arrays)) ||
                ((result.data.type === 'field_series' || result.data.type === 'scalar_series') &&
                    !!seriesMap2d))
    );
    // |E| unless another was picked.
    const mapShown = $derived<MapComponent>(
        mapComponent && mapChoices.includes(mapComponent)
            ? mapComponent
            : mapChoices.includes('magnitude')
              ? 'magnitude'
              : shown
    );
    // The vector shows only at an instant; a component's peak is its |·|.
    const mapPartShown = $derived<MapPart | 'phase'>(
        fieldTime === 'instant' || mapShown === 'vector'
            ? 'phase'
            : fieldTime === 'rms'
              ? 'rms'
              : mapShown === 'magnitude'
                ? 'peak'
                : 'abs'
    );
    /** Whether a map shows the whole vector, colored by its components. */
    const vectorShown = $derived(
        mapShown === 'vector' &&
            (result.data.type === 'field_snapshot' || result.data.type === 'field_series')
    );
    /** Whether a field map's values are signed: a component's, not a length. */
    const signedMap = $derived(mapShown !== 'magnitude' && mapShown !== 'vector');
    const partNames = {
        re: 'Re',
        im: 'Im',
        abs: '|·|',
        peak: 'Peak',
        rms: 'RMS',
        phase: 'Phase'
    } as const;
    const timeTitles = {
        instant:
            'The field at one instant of the period, Re{c·e^{jφ}}: the player moves through it; φ = 0° is the real part, −90° the imaginary part',
        peak: 'The largest the value gets over one period',
        rms: 'The root-mean-square value over one period'
    } as const;
    /** The top of maps' color range the user fixed, in the values' unit;
     * null for the values' own. Stronger values saturate. */
    let clampTop = $state<number | null>(null);
    /** The bottom of a linear magnitude's color range the user fixed; null for zero.
     * Weaker values take the bottom color. */
    let clampBottom = $state<number | null>(null);
    $effect(() => {
        void result;
        clampTop = null;
        clampBottom = null;
    });

    type ShownScale = {
        values: ArrayLike<number> | null;
        planeValues: ((cut: Record<string, NpyArray>) => ArrayLike<number> | null) | null;
        range: [number, number] | null;
        unit: string;
        diverging: boolean;
        /** On a dB scale, what 0 dB is, in the values' unit. */
        reference?: number;
    };

    /** The color bar's handles for a map shown on `scale`; none for whole vectors. */
    function limitsOf(scale: ShownScale) {
        if (vectorShown) return null;
        const db = scale.reference !== undefined;
        return {
            fixed: {
                top: clampTop !== null,
                bottom: db ? ui.fieldDbFloor !== -40 : clampBottom !== null
            },
            bottom: !scale.diverging,
            onlimit: (edge: 'top' | 'bottom', value: number | null, shown: [number, number]) =>
                dragLimit(scale, edge, value, shown),
            onarrows: (edge: 'top' | 'bottom', value: number | null) => {
                if (edge === 'top') clampTop = value !== null && value > 0 ? value : null;
                else
                    ui.fieldDbFloor =
                        value === null ? -40 : Math.min(-1, Math.max(-200, Math.round(value)));
            },
            arrowsFixed: { top: clampTop !== null, bottom: ui.fieldDbFloor !== -40 }
        };
    }

    /** Sets an end of the color range dragged on the color bar to `value`, in the scale's
     * unit (dB on a dB scale), or resets it when null; `shown` is the range shown. */
    function dragLimit(
        scale: ShownScale,
        edge: 'top' | 'bottom',
        value: number | null,
        shown: [number, number]
    ) {
        if (scale.reference !== undefined) {
            if (edge === 'top')
                clampTop =
                    value === null ? null : scale.reference * 10 ** (Math.min(value, 200) / 20);
            else
                ui.fieldDbFloor =
                    value === null ? -40 : Math.min(-1, Math.max(-200, Math.round(value)));
        } else if (scale.diverging) {
            clampTop = value === null || Math.abs(value) === 0 ? null : Math.abs(value);
        } else if (edge === 'top') {
            clampTop =
                value === null
                    ? null
                    : Math.max(
                          value,
                          (clampBottom ?? 0) + 1e-12 * Math.abs(value) + Number.MIN_VALUE
                      );
        } else {
            clampBottom = value === null || value <= 0 ? null : Math.min(value, shown[1]);
            // Kept apart from a top that follows the values.
            if (clampBottom !== null && clampTop === null) clampTop = shown[1];
        }
    }

    /** A map's values as shown: linear with the range clamped, or for
     * magnitudes in dB under the top of the range, down to the floor. */
    function shownScale(
        values: ArrayLike<number> | null,
        planeValues: ShownScale['planeValues'],
        range: [number, number] | null,
        unit: string,
        diverging: boolean
    ): ShownScale {
        const top = clampTop ?? range?.[1] ?? null;
        if (diverging || !ui.fieldDb || vectorShown) {
            const high = clampTop ?? range?.[1];
            const clamped: [number, number] | null =
                high === undefined || (clampTop === null && (diverging || clampBottom === null))
                    ? range
                    : diverging
                      ? [-high, high]
                      : [Math.min(clampBottom ?? 0, high), high];
            return { values, planeValues, range: clamped, unit, diverging };
        }
        // 0 dB is the top of the range: fixed, the series' or period's, or the values' largest.
        const reference =
            top ??
            (shows3d && planeValues
                ? Math.max(
                      ...fieldPlanes(planeValues).map((plane) =>
                          plane.values ? mapRange(plane.values, false)[1] : 0
                      ),
                      0
                  )
                : values
                  ? mapRange(values, false)[1]
                  : 1);
        const floor = ui.fieldDbFloor;
        const db = (v: ArrayLike<number>) => {
            const out = new Float64Array(v.length);
            for (let i = 0; i < v.length; i++) {
                const level = 20 * Math.log10(Math.abs(v[i]) / (reference || 1));
                out[i] = Number.isNaN(v[i]) ? NaN : Math.max(level, floor);
            }
            return out;
        };
        return {
            values: values && db(values),
            planeValues:
                planeValues &&
                ((cut) => {
                    const v = planeValues(cut);
                    return v && db(v);
                }),
            range: [floor, 0],
            unit: `dB re ${formatValue(reference)} ${unit}`,
            diverging: false,
            reference
        };
    }

    /**
     * Maps on a rectilinear grid or a surface export as VTK: one file, or a
     * series' frames.
     */
    const vtkKind = $derived.by<'snapshot' | 'series' | null>(() => {
        const data = result.data;
        if (!('grid' in data) || data.grid.type === 'points') return null;
        if (data.type === 'field_snapshot' || data.type === 'scalar_snapshot') return 'snapshot';
        if (data.type === 'field_series' || data.type === 'scalar_series') return 'series';
        return null;
    });

    /** Whether a part shows signed values, colored about zero. */
    const signedPart = (part: MapPart | 'phase') => part === 're' || part === 'im';
    const kindsDiverging: ColormapKind[] = ['diverging', 'sequential'];
    const kindsSequential: ColormapKind[] = ['sequential', 'diverging'];

    // One period of a snapshot, as the field goes through it: Re{c·e^{jφ}} at each phase.
    const phaseFrames = $derived(phases(ui.phaseFrames));
    let phaseFrame = $state(0);
    /** Whether a 1D snapshot plays through its period rather than showing its parts. */
    let linePhase = $state(false);
    // Arrows show a field's direction in 3D: at the instant played, else at φ = 0 (or −90°
    // for the imaginary part); a series' frame.
    const arrowsShown = $derived(
        ui.fieldArrows.show &&
            (result.data.type === 'field_snapshot' || result.data.type === 'field_series')
    );

    /** Whether the view offers arrows or field lines, which draw the whole vector. */
    const vectorsOffered = $derived(
        (result.data.type === 'field_snapshot' || result.data.type === 'field_series') &&
            (shows3d || !!surfaceGrid)
    );
    /** Whether arrows or field lines show, which keep the player while Peak or RMS shows. */
    const vectorsActive = $derived(
        vectorsOffered && (arrowsShown || (ui.fieldStreams.show && shows3d))
    );
    /** The phase arrows and field lines show a snapshot at, degrees: the player's. */
    const arrowPhase = $derived(phaseFrames[Math.min(phaseFrame, phaseFrames.length - 1)] ?? 0);

    /** The real field's components on a cut, at the instant arrows show. */
    function arrowVectors(cut: Record<string, NpyArray>): Partial<Record<Axis3, Float64Array>> {
        const snapshot = result.data.type === 'field_snapshot';
        const out: Partial<Record<Axis3, Float64Array>> = {};
        for (const c of AXES3)
            if (cut[c])
                out[c] = snapshot ? phaseValues(cut, c, arrowPhase) : mapValues(cut, c, 're');
        return out;
    }

    /** The whole field's peak over the period, for arrows through the volume. */
    const volumePeak = $derived.by(() => {
        if (!arrowsShown || ui.fieldArrows.where !== 'volume' || seriesRefs || !loadedArrays)
            return null;
        return mapRange(mapValues(loadedArrays, 'magnitude', 'peak'), false)[1];
    });

    // Arrows hold their scale as the field plays: a snapshot's peak over the period on the
    // planes, a series' largest magnitude.
    /** The field vector at a volume node, at the instant shown: the phase arrows take, or
     * the series' frame. */
    const volumeAt = $derived.by(() => {
        const source = seriesRefs ? rawFrames : loadedArrays;
        if (!source) return null;
        const fields = AXES3.map((c) => source[c] ?? null);
        if (!fields.some(Boolean)) return null;
        const angle = (arrowPhase * Math.PI) / 180;
        const [cos, sin] = [Math.cos(angle), Math.sin(angle)];
        return (node: number) =>
            fields.map((field) =>
                !field
                    ? 0
                    : field.complex
                      ? field.data[2 * node] * cos - field.data[2 * node + 1] * sin
                      : field.data[node]
            ) as [number, number, number];
    });

    /** Field lines through the volume, while they are on: a snapshot's at the phase arrows
     * take, the period's next phases made ahead while it plays. */
    const streamOptions = $derived.by(() => {
        const source = seriesRefs ? rawFrames : loadedArrays;
        const snapshot = result.data.type === 'field_snapshot';
        if (
            !ui.fieldStreams.show ||
            !shows3d ||
            planes3dShown.length !== 3 ||
            !source ||
            !(snapshot || result.data.type === 'field_series')
        )
            return null;
        const fields = AXES3.map((c) => source[c] ?? null);
        if (!fields.some(Boolean)) return null;
        return {
            fields,
            phase: snapshot ? arrowPhase : 0,
            phases: snapshot ? phaseFrames : undefined,
            skip: inConductor,
            count: ui.fieldStreams.count,
            key: snapshot ? `${job.id}:${result.output}` : undefined
        };
    });

    const arrowOptions = $derived.by<ArrowOptions | null>(() => {
        if (!arrowsShown || !(shows3d || surfaceGrid)) return null;
        const { density, length, where } = ui.fieldArrows;
        // Arrows take the color scale's terms: linear or dB down to its floor, and its top.
        const db = ui.fieldDb && !vectorShown ? ui.fieldDbFloor : null;
        let top: number | null = null;
        if (result.data.type === 'field_series') top = extent?.magnitude ?? null;
        else if (surfaceGrid)
            top =
                mapPartShown === 'phase' && loadedArrays
                    ? mapRange(mapValues(loadedArrays, 'magnitude', 'peak'), false)[1]
                    : null;
        else if (mapPartShown === 'phase')
            top =
                where === 'volume'
                    ? volumePeak
                    : Math.max(
                          0,
                          ...fieldPlanes((cut) => mapValues(cut, 'magnitude', 'peak')).map(
                              (plane) => (plane.values ? mapRange(plane.values, false)[1] : 0)
                          )
                      );
        const source = seriesRefs ? rawFrames : loadedArrays;
        const name =
            result.data.type === 'field_snapshot'
                ? `${magnitudeName} at φ = ${arrowPhase}°`
                : magnitudeName;
        const unit = fieldLabel || '1';
        if (clampTop !== null) top = clampTop;
        if (where !== 'volume' || surfaceGrid) return { density, length, db, top, name, unit };
        if (!source) return null;
        // Read only at the nodes arrows stand on.
        const at = volumeAt;
        if (!at) return null;
        return {
            density,
            length,
            db,
            top,
            name,
            unit,
            volume: { at, regions: loadedGrid?.['grid.materials']?.data ?? null }
        };
    });

    // Counts that divide 360 by quarters too, so Im (270°) is a frame.
    const phaseCounts = [12, 24, 36, 60, 72, 120, 180, 360];
    /** The frame at `degrees`, or the nearest. */
    const phaseFrameAt = (degrees: number) =>
        Math.round((degrees / 360) * phaseFrames.length) % phaseFrames.length;
    const shownPhase = $derived(phaseFrames[Math.min(phaseFrame, phaseFrames.length - 1)] ?? 0);

    // Another count keeps the phase shown as near as its frames allow.
    function setPhaseFrames(count: number) {
        const phase = phaseFrames[Math.min(phaseFrame, phaseFrames.length - 1)] ?? 0;
        ui.phaseFrames = count;
        phaseFrame = Math.round((phase / 360) * count) % count;
    }
    // A volume's cuts and planes share one scale, the whole volume's, so they compare: a
    // weak cut does not fill the colors as a strong one does.
    const phaseRange = $derived.by<[number, number] | null>(() => {
        if (!arrays || result.data.type !== 'field_snapshot' || !isMap(arrays)) return null;
        const whole = volume && loadedArrays ? loadedArrays : arrays;
        return mapRange(mapValues(whole, mapShown, 'abs'), signedMap);
    });

    /** A volume's range of what its maps show, over all of it; null for others, whose
     * maps take their own values' range. */
    const volumeRange = $derived.by<[number, number] | null>(() => {
        if (!volume || volumeLine || !loadedArrays || seriesRefs) return null;
        if (result.data.type === 'field_snapshot' && mapPartShown !== 'phase')
            return mapRange(
                mapValues(loadedArrays, mapShown, mapPartShown),
                signedPart(mapPartShown) && signedMap
            );
        const values = loadedArrays.values?.data;
        if (result.data.type === 'scalar_snapshot' && values)
            return mapRange(values, signed(values));
        return null;
    });

    // A 2D series' colors span all its frames, so they hold still as it plays. Their top is
    // the 99th percentile over the frames, as a snapshot's is over its values: the largest
    // would be a few points at a conductor's edge, and the rest would show as nothing.
    const seriesRange = $derived.by<[number, number] | null>(() => {
        const type = result.data.type;
        if (!extent || !seriesRefs || !seriesMap2d) return null;
        if (type === 'field_series' && !signedMap)
            return [0, extent.magnitude_p99 || extent.magnitude || 1];
        const name = type === 'scalar_series' ? 'values' : mapShown;
        const range = extent.datasets[Object.keys(seriesRefs).indexOf(name)];
        if (!range) return null;
        const top = range.p99 || Math.max(Math.abs(range.min), Math.abs(range.max)) || 1;
        return range.min < 0 ? [-top, top] : [0, top];
    });

    // S-matrix entries shown, as [row, column], by default port 1 excited;
    // active S-parameters shown, as their port.
    let entries = $state<string[] | null>(null);
    // F-parameter waves shown, as `a` or `b` and the port; by default every
    // outgoing one.
    let fEntries = $state<string[] | null>(null);
    /** Energy spectra in dB under the largest shown, where sidebands stand out. */
    let energyDb = $state(true);

    // For S-parameters, the conversion's entry as "i,j".
    let conversionEntry = $state<string | null>(null);

    /** One curve per order of `conversion`, `[orders, frequencies, …]`, at `offset` within
     * each frequency's `stride` values; order 0 of a reflection is one, referred to
     * `reference`. */
    function orderCurves(
        orders: NpyArray,
        conversion: NpyArray,
        count: number,
        offset = 0,
        stride = 1,
        reference: number | null = null
    ): ComplexCurve[] {
        return Array.from(orders.data, (order, index) => ({
            label: `n = ${order > 0 ? '+' : ''}${order}`,
            values: complexSeries(conversion, index * count * stride + offset, count, stride),
            dash: order === 0,
            reflection: order === 0 && reference != null,
            reference: reference ?? undefined
        }));
    }

    // The S-matrix's form shown, and for S the impedances it is renormalized to.
    let network = $state<'s' | 'z' | 'y'>('s');
    let renormalized = $state<Impedance[] | null>(null);
    const networkNames = { s: 'S', z: 'Z', y: 'Y' } as const;

    /** The renormalization asked for, if it fits the shown S-matrix. */
    const target = $derived.by(() => {
        const data = result.data;
        if (data.type !== 's_matrix' || network !== 's' || !renormalized) return null;
        return renormalized.length === data.terminals.length &&
            renormalized.some((r, i) => !sameImpedance(r, real(data.reference_impedances[i])))
            ? renormalized
            : null;
    });
    /** Whether S is referred to the ports' loads, where they have them. */
    let toLoads = $state(true);
    const loadsShown = $derived(
        result.data.type === 's_matrix' &&
            result.data.load_impedances != null &&
            network === 's' &&
            toLoads &&
            !target
    );
    /** A complex target: power waves, which Touchstone files cannot hold. */
    const complexTarget = $derived(target?.some((z) => z.im !== 0) ?? false);

    // The matrix in the shown form, when it is not the stored S-matrix.
    let networkArray = $state.raw<NpyArray | null>(null);
    let networkError = $state<string | null>(null);
    $effect(() => {
        const data = result.data;
        const parameters = network;
        const impedances = target;
        networkArray = null;
        networkError = null;
        if (data.type !== 's_matrix' || (parameters === 's' && !impedances && !loadsShown)) return;
        let current = true;
        loadNetwork(job.id, result.output, parameters, impedances ?? undefined, result.point)
            .then((loaded) => {
                if (current) networkArray = loaded;
            })
            .catch((error) => {
                if (current) networkError = errorMessage(error);
            });
        return () => {
            current = false;
        };
    });

    const goalViews: Partial<Record<string, ComplexView>> = {
        db: 'db',
        magnitude: 'linear',
        phase: 'phase',
        real: 're',
        imaginary: 'im'
    };
    const goalSigns: Record<string, string> = { below: '<', above: '>', equal: '=' };
    const goalUnit = (view: ComplexView, network: 's' | 'z' | 'y') =>
        view === 'db'
            ? ' dB'
            : view === 'phase'
              ? '°'
              : network === 'z'
                ? ' Ω'
                : network === 'y'
                  ? ' S'
                  : '';
    const bandText = (band: { start: number; end: number } | null | undefined) =>
        !band
            ? ''
            : band.start === band.end
              ? ` at ${formatNumber(band.start)} ${units.frequency.name}`
              : ` over ${formatNumber(band.start)}–${formatNumber(band.end)} ${units.frequency.name}`;

    /**
     * The targets of the project's optimization goals on output `output`'s
     * `network` parameters, named as its curves are.
     */
    function goalMarks(output: number, network: 's' | 'z' | 'y', name: string): GoalMark[] {
        return (store.details?.optimizations ?? []).flatMap((optimization) =>
            (optimization.goals ?? []).flatMap((goal): GoalMark[] => {
                const m = goal.measure;
                if (m.type !== 'network' || (m.parameters ?? 's') !== network) return [];
                if (m.output != null && m.output !== output) return [];
                const view = goalViews[m.part ?? 'db'];
                const sign = goalSigns[goal.operator];
                // Expressions take each point's values, so they have no one mark.
                const band = m.band;
                const target = goal.target;
                if (!view || !sign || m.distance_from || typeof target !== 'number') return [];
                if (band && (typeof band.start !== 'number' || typeof band.end !== 'number')) {
                    return [];
                }
                const span = band ? { start: band.start as number, end: band.end as number } : null;
                const referred = m.load_impedances?.length
                    ? ', to the load'
                    : m.reference_impedances?.length
                      ? `, re ${m.reference_impedances.join(', ')} Ω`
                      : '';
                return [
                    {
                        label: `${optimization.name}: ${name}${m.row + 1}${m.column + 1} ${sign} ${formatNumber(target)}${goalUnit(view, network)}${bandText(span)}${referred}`,
                        view,
                        start: span?.start,
                        end: span?.end,
                        target
                    }
                ];
            })
        );
    }

    // The Touchstone export's number format, per network, and its failure:
    // S in dB, Z and Y as real and imaginary parts, until another is chosen.
    let touchstoneFormats = $state<Record<'s' | 'z' | 'y', TouchstoneFormat>>({
        s: 'db',
        z: 'ri',
        y: 'ri'
    });
    const touchstoneFormat = $derived(touchstoneFormats[network]);
    let exportError = $state<string | null>(null);

    async function exportTouchstone() {
        exportError = null;
        try {
            await downloadTouchstone(
                job.id,
                result.output,
                network,
                touchstoneFormat,
                complexTarget ? undefined : target?.map((z) => z.re),
                result.point
            );
        } catch (error) {
            exportError = errorMessage(error);
        }
    }

    /** Whether the list of projects to use the S-matrix in is open. */
    let choosingProject = $state(false);

    /** The S-matrix shown, as a block in project `project`'s geometry. */
    async function useAsBlock(project: string) {
        exportError = null;
        choosingProject = false;
        try {
            const file = await fetchTouchstone(
                job.id,
                result.output,
                complexTarget ? undefined : target?.map((z) => z.re),
                result.point
            );
            handBlock(project, file);
            await goto(`/projects/${project}/geometry`);
        } catch (error) {
            exportError = errorMessage(error);
        }
    }

    async function exportMdif() {
        exportError = null;
        try {
            await downloadMdif(
                job.id,
                result.output,
                network,
                touchstoneFormat,
                complexTarget ? undefined : target?.map((z) => z.re)
            );
        } catch (error) {
            exportError = errorMessage(error);
        }
    }

    function setImpedance(defaults: number[], index: number, text: string) {
        const value = parseImpedance(text);
        if (!value) return;
        const current =
            renormalized?.length === defaults.length ? renormalized : defaults.map(real);
        renormalized = current.map((r, i) => (i === index ? value : r));
    }

    // Energy balances as shares of the incident power, or as powers.
    let balanceMode = $state<'share' | 'power'>('share');

    /** Column `index` of a real `[rows, count]` array. */
    /** A y range for impedances: their own, padded to at least ±1 % of their size, so a
     * flat line impedance reads as flat rather than as its rounding. */
    function impedanceRange(curves: Float64Array[]): [number, number] | null {
        const finite = curves.flatMap((curve) => Array.from(curve).filter(Number.isFinite));
        if (!finite.length) return null;
        const [low, high] = [Math.min(...finite), Math.max(...finite)];
        const pad = Math.max(0.01 * Math.max(Math.abs(low), Math.abs(high)), 0.1 * (high - low));
        return [low - pad, high + pad];
    }

    function column(array: NpyArray, index: number, count: number): Float64Array {
        const rows = Math.floor(array.data.length / count);
        return Float64Array.from({ length: rows }, (_, r) => array.data[r * count + index]);
    }

    /** Row `index` of a `[rows, count]` array. */
    function row(array: NpyArray, index: number, count: number): Float64Array {
        return array.data.subarray(index * count, (index + 1) * count);
    }
</script>

<!-- A map runs to the pane's edges; the rest keeps a margin. -->
<div class={['grid gap-5', !(downloadsAside || mapPending) && 'p-5']}>
    <!-- A map shows them in its controls, so the view starts at the top. -->
    {#if parameters.length && !(downloadsAside || mapPending)}
        {@render parameterList()}
    {/if}
    {#if normals.length && !arrays && !mapPending}
        {@render cuttingPlane()}
    {/if}
    {#if loadError}
        <p class="text-danger">{loadError}</p>
    {:else if !arrays && grid && isGrid2d(grid)}
        <div class="grid gap-1">
            {@render map2d(grid, null, true, quantity, '', null, mapHeading(), null, null)}
        </div>
    {:else if mapPending && !(grid && isGrid2d(grid))}
        <ViewPlaceholder />
    {:else if !arrays || (seriesRefs && !extent)}
        <p class="text-muted">Loading…</p>
    {:else if result.data.type === 'time_signal'}
        {@const data = result.data}
        {@const values = arrays.values}
        {@const x = Float64Array.from(
            { length: values.data.length },
            (_, i) => (data.start + i * data.step) / units.time.scale
        )}
        <div class="grid gap-1">
            <h4 class="eyebrow">Time signal</h4>
            <Plot
                {x}
                series={[
                    { label: `${result.name} (${data.values.unit || '1'})`, values: values.data }
                ]}
                xLabel="t ({units.time.name})"
                yLabel={data.values.unit || '1'} />
        </div>
        {#if data.spectrum && arrays.frequencies && arrays.spectrum}
            <ComplexChart
                title="Spectrum"
                kind="spectrum"
                frequencies={arrays.frequencies}
                curves={[{ label: result.name, values: complexSeries(arrays.spectrum) }]}
                unit={data.spectrum.values.unit}
                views={generalViews}
                frequencyScale={units.frequency.scale}
                frequencyUnit={units.frequency.name}
                timeScale={units.time.scale}
                timeUnit={units.time.name}
                band={frequencyBand} />
        {/if}
        {#if data.band && arrays.band_frequencies && arrays.band_spectrum}
            <ComplexChart
                title="Absolute spectrum"
                kind="spectrum"
                frequencies={arrays.band_frequencies}
                curves={[{ label: result.name, values: complexSeries(arrays.band_spectrum) }]}
                unit={data.band.values.unit}
                views={generalViews}
                frequencyScale={units.frequency.scale}
                frequencyUnit={units.frequency.name}
                timeScale={units.time.scale}
                timeUnit={units.time.name}
                band={frequencyBand} />
        {/if}
        {#if data.conversion && arrays.conversion}
            {@const count = arrays.conversion_frequencies.data.length}
            {@render conversionChart(
                data.conversion.modulation_frequency,
                orderCurves(arrays.conversion_orders, arrays.conversion, count),
                data.conversion.values.unit,
                false
            )}
        {/if}
        <ResonanceFinder
            job={job.id}
            output={result.output}
            dataset={data.values.dataset}
            band={frequencyBand}
            frequencyScale={units.frequency.scale}
            frequencyUnit={units.frequency.name}
            timeScale={units.time.scale}
            timeUnit={units.time.name}
            unit={data.values.unit} />
    {:else if result.data.type === 'spectrum'}
        <ComplexChart
            title="Spectrum"
            kind="spectrum"
            frequencies={arrays.frequencies}
            curves={[{ label: result.name, values: complexSeries(arrays.values) }]}
            unit={result.data.values.unit}
            views={generalViews}
            frequencyScale={units.frequency.scale}
            frequencyUnit={units.frequency.name}
            timeScale={units.time.scale}
            timeUnit={units.time.name}
            band={frequencyBand} />
    {:else if result.data.type === 'field_snapshot' && isMap(arrays)}
        {@const data = result.data}
        {@const title = `Field at ${formatNumber(data.frequency / units.frequency.scale)} ${units.frequency.name}`}
        {@const phase = phaseFrames[Math.min(phaseFrame, phaseFrames.length - 1)]}
        {@const instant = playerPlaying ? null : phase === 0 ? 'Re' : phase === 270 ? 'Im' : null}
        {@const name =
            mapPartShown === 'phase'
                ? mapShown === 'vector'
                    ? instant
                        ? `${instant} ${phasorVectorName}`
                        : `${vectorName} at φ = ${phase}°`
                    : mapShown === 'magnitude'
                      ? instant
                          ? `|${instant} ${phasorVectorName}|`
                          : `${magnitudeName} at φ = ${phase}°`
                      : instant
                        ? `${instant} ${phasorName(mapShown)}`
                        : `${componentName(mapShown)} at φ = ${phase}°`
                : mapShown === 'magnitude'
                  ? mapPartShown === 'peak' || mapPartShown === 'rms'
                      ? `${partNames[mapPartShown]} ${magnitudeName}`
                      : phasorMagnitudeName
                  : mapPartShown === 'rms'
                    ? `RMS ${componentName(mapShown)}`
                    : `|${phasorName(mapShown)}|`}
        <div class="grid gap-1">
            {#snippet heading()}
                {@render mapPicker(true)}
            {/snippet}
            {#if mapPartShown === 'phase'}
                {@render map2d(
                    arrays,
                    phaseValues(arrays, mapShown, phase),
                    signedMap,
                    name,
                    fieldLabel || '1',
                    phaseRange,
                    title,
                    heading,
                    (cut) => phaseValues(cut, mapShown, phase),
                    player
                )}
            {:else}
                {@render map2d(
                    arrays,
                    mapValues(arrays, mapShown, mapPartShown),
                    signedPart(mapPartShown) && signedMap,
                    name,
                    fieldLabel || '1',
                    volumeRange,
                    title,
                    heading,
                    (cut) => mapValues(cut, mapShown, mapPartShown),
                    vectorsActive ? player : null
                )}
            {/if}
            <!-- One player for every part: moving it shows the field at that instant. -->
            {#snippet player()}
                <Playback
                    overlay
                    times={phaseFrames}
                    unit="°"
                    axis="φ"
                    bind:index={phaseFrame}
                    bind:playing={playerPlaying}>
                    {@render phaseFrameControls(1 / data.frequency, phase, true)}
                </Playback>
            {/snippet}
        </div>
    {:else if result.data.type === 'field_snapshot'}
        {@const data = result.data}
        {@const field = arrays[shown]}
        {@const phase = phaseFrames[Math.min(phaseFrame, phaseFrames.length - 1)]}
        {@const modulus = complexPart(field, 'abs')}
        {@const peak = Math.max(...Array.from(modulus).filter(Number.isFinite), 0) || 1}
        <div class="grid gap-1">
            <div class="flex items-center gap-3">
                <h4 class="eyebrow">
                    Field at {formatNumber(data.frequency / units.frequency.scale)}
                    {units.frequency.name}
                </h4>
                {@render componentPicker()}
                <button
                    type="button"
                    class={[
                        'rounded-md px-2 py-0.5 text-xs',
                        linePhase ? 'bg-accent-soft text-accent' : 'text-muted hover:bg-hover'
                    ]}
                    aria-pressed={linePhase}
                    title={'Play the field through one period, Re{c·e^{jφ}}, between ±|c|'}
                    onclick={() => (linePhase = !linePhase)}>
                    Phase
                </button>
            </div>
            {#if linePhase}
                {@const period = 1 / data.frequency}
                <Plot
                    x={scaled(arrays['grid.z'], units.length.scale)}
                    series={[
                        {
                            label: `${componentName(shown)} at φ = ${phase}°`,
                            values: phaseValues({ [shown]: field }, shown, phase)
                        },
                        { label: `|${phasorName(shown)}|`, values: modulus, dash: true },
                        {
                            label: `−|${phasorName(shown)}|`,
                            values: modulus.map((v) => -v),
                            dash: true
                        }
                    ] satisfies PlotSeries[]}
                    xLabel="z ({units.length.name})"
                    yLabel={fieldLabel || '1'}
                    yRange={[-peak, peak]}
                    bands={map ? [] : geometry}
                    backdrop={backdrop()} />
                <Playback times={phaseFrames} unit="°" axis="φ" bind:index={phaseFrame} />
                {@render phaseFrameControls(period, phase)}
            {:else}
                <Plot
                    x={scaled(arrays['grid.z'], units.length.scale)}
                    series={[
                        { label: `|${phasorName(shown)}|`, values: complexPart(field, 'abs') },
                        {
                            label: `Re ${phasorName(shown)}`,
                            values: complexPart(field, 're'),
                            dash: true
                        },
                        {
                            label: `Im ${phasorName(shown)}`,
                            values: complexPart(field, 'im'),
                            dash: true
                        }
                    ] satisfies PlotSeries[]}
                    xLabel="z ({units.length.name})"
                    yLabel={fieldLabel || '1'}
                    bands={map ? [] : geometry}
                    backdrop={backdrop()} />
            {/if}
        </div>
    {:else if result.data.type === 'field_series' && seriesMap2d}
        {@const times = arrays.times}
        {@const values = seriesFrames
            ? mapValues(seriesFrames, mapShown, mapShown === 'magnitude' ? 'abs' : 're')
            : null}
        <div class="grid gap-1">
            {#snippet heading()}
                {@render mapPicker(false)}
            {/snippet}
            {@render map2d(
                arrays,
                values,
                signedMap,
                mapShown === 'magnitude'
                    ? magnitudeName
                    : mapShown === 'vector'
                      ? vectorName
                      : componentName(mapShown),
                fieldLabel || '1',
                seriesRange,
                'Field over time',
                heading,
                (cut) => mapValues(cut, mapShown, mapShown === 'magnitude' ? 'abs' : 're'),
                timePlayer
            )}
            {#snippet timePlayer()}
                <Playback
                    overlay
                    times={scaled(times, units.time.scale)}
                    unit={units.time.name}
                    smoothing
                    bind:index={frame}
                    bind:playing={playerPlaying} />
            {/snippet}
        </div>
    {:else if result.data.type === 'field_series'}
        {@const times = arrays.times}
        {@const index = Math.min(frame, times.data.length - 1)}
        {@const top = seriesPeak(shown) * 1.05 || 1}
        <div class="grid gap-1">
            <div class="flex items-center gap-3">
                <h4 class="eyebrow">Field over time</h4>
                {@render componentPicker()}
            </div>
            <Plot
                x={scaled(arrays['grid.z'], units.length.scale)}
                series={[
                    {
                        label: componentName(shown),
                        values:
                            seriesFrames?.[shown]?.data ??
                            new Float64Array(arrays['grid.z'].data.length)
                    }
                ]}
                xLabel="z ({units.length.name})"
                yLabel={fieldLabel || '1'}
                yRange={[-top, top]}
                bands={map ? [] : geometry}
                backdrop={backdrop(timeAtPosition(times.data, index))} />
            <Playback
                times={scaled(times, units.time.scale)}
                unit={units.time.name}
                smoothing
                bind:index={frame} />
        </div>
    {:else if result.data.type === 'scalar_snapshot' && isMap(arrays) && arrays.values.complex}
        <!-- A phasor, such as the surface charge: its parts, or played through a period. -->
        {@const data = result.data}
        {@const phasorValues = { x: arrays.values }}
        {@const phase = phaseFrames[Math.min(phaseFrame, phaseFrames.length - 1)]}
        {@const instant = playerPlaying ? null : phase === 0 ? 'Re' : phase === 270 ? 'Im' : null}
        {@const part = mapPartShown === 'peak' ? 'abs' : mapPartShown}
        {@const name =
            part === 'phase'
                ? instant
                    ? `${instant} ${quantity}`
                    : `${quantity} at φ = ${phase}°`
                : part === 'rms'
                  ? `RMS ${quantity}`
                  : part === 'abs'
                    ? `|${quantity}|`
                    : `${partNames[part]} ${quantity}`}
        {@const whole = mapValues(phasorValues, 'x', 'abs')}
        <div class="grid gap-1">
            {#snippet heading()}
                {@render mapPicker(true, false)}
            {/snippet}
            {@render map2d(
                arrays,
                part === 'phase'
                    ? phaseValues(phasorValues, 'x', phase)
                    : mapValues(phasorValues, 'x', part),
                part === 'phase' || part === 're' || part === 'im',
                name,
                data.values.unit,
                part === 'phase' || part === 're' || part === 'im'
                    ? mapRange(whole, true)
                    : part === 'abs'
                      ? mapRange(whole, false)
                      : null,
                `At ${formatNumber(data.frequency / units.frequency.scale)} ${units.frequency.name}`,
                heading,
                null,
                part === 'phase' ? player : null
            )}
            {#snippet player()}
                <Playback
                    overlay
                    times={phaseFrames}
                    unit="°"
                    axis="φ"
                    bind:index={phaseFrame}
                    bind:playing={playerPlaying}>
                    {@render phaseFrameControls(1 / data.frequency, phase, true)}
                </Playback>
            {/snippet}
        </div>
    {:else if result.data.type === 'scalar_snapshot' && isMap(arrays)}
        {@const data = result.data}
        {@const values = arrays.values.data}
        <div class="grid gap-1">
            {@render map2d(
                arrays,
                values,
                signed(values),
                quantity,
                data.values.unit,
                volumeRange,
                `Averaged at ${formatNumber(data.frequency / units.frequency.scale)} ${units.frequency.name}`,
                null,
                (cut) => cut.values.data
            )}
        </div>
    {:else if result.data.type === 'scalar_snapshot'}
        {@const data = result.data}
        <div class="grid gap-1">
            <h4 class="eyebrow">
                Averaged at {formatNumber(data.frequency / units.frequency.scale)}
                {units.frequency.name}
            </h4>
            <Plot
                x={scaled(arrays['grid.z'], units.length.scale)}
                series={[{ label: data.values.unit, values: arrays.values.data }]}
                xLabel="z ({units.length.name})"
                yLabel={data.values.unit}
                bands={map ? [] : geometry}
                backdrop={backdrop()} />
        </div>
    {:else if result.data.type === 'scalar_series' && seriesMap2d}
        {@const data = result.data}
        {@const times = arrays.times}
        <div class="grid gap-1">
            {@render map2d(
                arrays,
                seriesFrames?.values.data ?? null,
                (seriesRange?.[0] ?? 0) < 0,
                quantity,
                data.values.unit,
                seriesRange,
                'Over time',
                null,
                (cut) => cut.values?.data ?? null,
                timePlayer
            )}
            {#snippet timePlayer()}
                <Playback
                    overlay
                    times={scaled(times, units.time.scale)}
                    unit={units.time.name}
                    smoothing
                    bind:index={frame}
                    bind:playing={playerPlaying} />
            {/snippet}
        </div>
    {:else if result.data.type === 'scalar_series'}
        {@const data = result.data}
        {@const times = arrays.times}
        {@const index = Math.min(frame, times.data.length - 1)}
        {@const top = seriesPeak('values') * 1.05 || 1}
        <div class="grid gap-1">
            <h4 class="eyebrow">Over time</h4>
            <Plot
                x={scaled(arrays['grid.z'], units.length.scale)}
                series={[
                    {
                        label: data.values.unit,
                        values:
                            seriesFrames?.values.data ??
                            new Float64Array(arrays['grid.z'].data.length)
                    }
                ]}
                xLabel="z ({units.length.name})"
                yLabel={data.values.unit}
                yRange={[0, top]}
                bands={map ? [] : geometry}
                backdrop={backdrop(timeAtPosition(times.data, index))} />
            <Playback
                times={scaled(times, units.time.scale)}
                unit={units.time.name}
                smoothing
                bind:index={frame} />
        </div>
    {:else if result.data.type === 's_matrix'}
        {@const data = result.data}
        {@const ports = data.terminals}
        {@const count = ports.length}
        {@const all = ports.flatMap((_, i) => ports.map((_, j) => `${i},${j}`))}
        {@const chosen = entries ?? ports.map((_, i) => `${i},0`)}
        {@const frequencyCount = arrays.frequencies.data.length}
        {@const name = networkNames[network]}
        {@const references = target ?? data.reference_impedances.map(real)}
        {@const loads = loadsShown ? arrays.load_impedances : null}
        {@const hasLoad = (i: number) =>
            loads != null && Number.isFinite(complexSeries(loads, i, frequencyCount, count).re[0])}
        {@const values = network === 's' && !target && !loadsShown ? arrays.values : networkArray}
        <div class="grid gap-2">
            <div class="flex flex-wrap items-center gap-3 text-xs">
                <span class="text-muted">Parameters</span>
                <div class="flex gap-1" role="radiogroup" aria-label="Network parameters">
                    {#each ['s', 'z', 'y'] as const as form (form)}
                        <button
                            type="button"
                            role="radio"
                            aria-checked={network === form}
                            class="btn btn-sm {network === form ? 'btn-primary' : 'btn-secondary'}"
                            onclick={() => (network = form)}>
                            {networkNames[form]}
                        </button>
                    {/each}
                </div>
                <span class="text-faint">
                    {#if network === 's'}
                        Scattering parameters, referred to the impedances below.
                    {:else if network === 'z'}
                        The impedance matrix, Ω: Vᵢ = Σⱼ Zᵢⱼ Iⱼ.
                    {:else}
                        The admittance matrix, S: Iᵢ = Σⱼ Yᵢⱼ Vⱼ.
                    {/if}
                </span>
                <div class="ml-auto flex items-center gap-1">
                    <select
                        class="control py-0.5 text-xs"
                        aria-label="Touchstone number format"
                        title="How the file writes each entry"
                        value={touchstoneFormat}
                        onchange={(event) =>
                            (touchstoneFormats[network] = event.currentTarget
                                .value as TouchstoneFormat)}>
                        <option value="ma">Magnitude, angle</option>
                        <option value="db">dB, angle</option>
                        <option value="ri">Real, imaginary</option>
                    </select>
                    <button
                        type="button"
                        class="btn btn-secondary btn-sm"
                        title={network === 's'
                            ? `Download S as a Touchstone file: version 1 (.s${count}p) where one reference impedance serves every port, else 2.0 (.ts)`
                            : `Download ${networkNames[network]} as a Touchstone 2.0 file (.ts), in ${network === 'z' ? 'Ω' : 'S'}`}
                        onclick={exportTouchstone}>
                        Touchstone
                    </button>
                    {#if network === 's' && !complexTarget}
                        <div class="relative">
                            <button
                                type="button"
                                class="btn btn-secondary btn-sm"
                                title="Use this S-matrix as a Touchstone block in an open project: its ports are chosen and placed there"
                                aria-expanded={choosingProject}
                                onclick={() => (choosingProject = !choosingProject)}>
                                Use as a block…
                            </button>
                            {#if choosingProject}
                                <ul
                                    class="bg-raised border-line absolute right-0 z-20 mt-1 grid min-w-56 gap-0.5 rounded-md border p-1 text-xs shadow-lg">
                                    <li class="text-muted px-2 py-1">In which project?</li>
                                    {#each openProjects() as project (project.id)}
                                        <li>
                                            <button
                                                type="button"
                                                class="hover:bg-hover w-full rounded px-2 py-1 text-left"
                                                onclick={() => useAsBlock(project.id)}>
                                                {project.name}
                                            </button>
                                        </li>
                                    {/each}
                                </ul>
                            {/if}
                        </div>
                    {/if}
                    {#if result.point != null}
                        <button
                            type="button"
                            class="btn btn-secondary btn-sm"
                            title="Download every point of the sweep as one MDIF file (.mdf), each block after its parameters' values, for ADS or AWR"
                            onclick={exportMdif}>
                            MDIF
                        </button>
                    {/if}
                </div>
            </div>
            {#if exportError}
                <p class="text-danger text-xs">{exportError}</p>
            {/if}
            {#if networkError}
                <p class="text-danger">{networkError}</p>
            {:else if !values}
                <p class="text-muted">Loading…</p>
            {:else}
                <ComplexChart
                    title="{name}-parameters"
                    kind={network === 's' ? 's_parameters' : `${network}_parameters`}
                    frequencies={arrays.frequencies}
                    curves={all
                        .filter((key) => chosen.includes(key))
                        .map((key) => {
                            const [i, j] = key.split(',').map(Number);
                            return {
                                label: `${name}${i + 1}${j + 1}`,
                                values: complexSeries(
                                    values,
                                    i * count + j,
                                    frequencyCount,
                                    count * count
                                ),
                                reflection: network === 's' && i === j,
                                reference: hasLoad(i)
                                    ? complexSeries(loads!, i, frequencyCount, count)
                                    : references[i],
                                referenceLabel: `the load of ${terminalLabel(details, ports[i])}`
                            };
                        })}
                    unit={network === 's' ? '' : network === 'z' ? 'Ω' : 'S'}
                    views={network === 's' ? scatteringViews(true) : generalViews}
                    initial={network === 's' ? undefined : 'reim'}
                    goals={goalMarks(result.output, network, name)}
                    frequencyScale={units.frequency.scale}
                    frequencyUnit={units.frequency.name}
                    timeScale={units.time.scale}
                    timeUnit={units.time.name}
                    band={frequencyBand}>
                    {#snippet controls()}
                        {#each all as key (key)}
                            {@const [i, j] = key.split(',').map(Number)}
                            <label class="inline-flex items-center gap-1">
                                <input
                                    type="checkbox"
                                    checked={chosen.includes(key)}
                                    onchange={(event) =>
                                        (entries = event.currentTarget.checked
                                            ? [...chosen, key]
                                            : chosen.filter((entry) => entry !== key))} />
                                {name}{i + 1}{j + 1}
                            </label>
                        {/each}
                    {/snippet}
                </ComplexChart>
            {/if}
            <div class="grid gap-1">
                <div class="flex flex-wrap items-center gap-2">
                    <div class="flex items-center gap-1.5">
                        <h4 class="eyebrow">
                            {network === 's' ? 'Reference impedances' : 'Ports'}
                        </h4>
                        {#if loadsShown}
                            <Help title="Referred to the loads">
                                <p>
                                    Referred after the run to each port’s load, such as a chip, at
                                    each frequency, as the power wave reflected at it (Kurokawa):
                                    zero at its conjugate match.
                                </p>
                                <p>
                                    The stored result and the Touchstone downloads keep the ports’
                                    own impedances, which Touchstone files need to be real.
                                </p>
                            </Help>
                        {:else if network === 's' && target}
                            <Help title="Renormalized">
                                <p>
                                    Renormalized after the run from the ports’ reference impedances;
                                    the stored result stays as the run made them.
                                </p>
                                {#if complexTarget}
                                    <p>
                                        Against a complex impedance S is the power wave reflected at
                                        that load (Kurokawa), zero at its conjugate match.
                                    </p>
                                    <p>
                                        Touchstone files hold only real reference impedances, so the
                                        downloads keep the ports’ own.
                                    </p>
                                {/if}
                            </Help>
                        {/if}
                    </div>
                    {#if network === 's' && (target || loadsShown)}
                        <button
                            type="button"
                            class="btn btn-secondary btn-sm"
                            title="The impedances the run was referred to"
                            onclick={() => {
                                renormalized = null;
                                toLoads = false;
                            }}>
                            The ports’ own
                        </button>
                    {/if}
                    {#if network === 's' && data.load_impedances && !loadsShown}
                        <button
                            type="button"
                            class="btn btn-secondary btn-sm"
                            title="Each port's load, such as a chip, at each frequency"
                            onclick={() => {
                                renormalized = null;
                                toLoads = true;
                            }}>
                            Their loads
                        </button>
                    {/if}
                </div>
                <table class="w-fit text-xs tabular-nums">
                    <thead class="text-muted text-left">
                        <tr>
                            <th class="pr-4 font-normal">Port</th>
                            <th class="pr-4 font-normal">Name</th>
                            <th class="font-normal">
                                {network === 's' ? 'S referred to' : 'Port impedance'}
                            </th>
                        </tr>
                    </thead>
                    <tbody>
                        {#each ports as port, index (index)}
                            <tr>
                                <td class="pr-4">{index + 1}</td>
                                <td class="pr-4">{terminalLabel(details, port)}</td>
                                <td class="py-0.5">
                                    {#if network === 's' && hasLoad(index)}
                                        <span class="text-muted">Its load, at each frequency</span>
                                    {:else if network === 's'}
                                        <span class="inline-flex items-center gap-1.5">
                                            <input
                                                class="control w-28 py-0.5 text-xs"
                                                aria-label="Reference impedance of port {index + 1}"
                                                title="Real, such as 50, or complex, such as 15-133.8j: S is then the power wave reflected at that load, zero at its conjugate match"
                                                value={formatImpedance(references[index])}
                                                onchange={(event) =>
                                                    setImpedance(
                                                        data.reference_impedances,
                                                        index,
                                                        event.currentTarget.value
                                                    )} />
                                            Ω
                                        </span>
                                    {:else}
                                        {formatValue(data.reference_impedances[index])} Ω
                                    {/if}
                                </td>
                            </tr>
                        {/each}
                    </tbody>
                </table>
            </div>
            {#if arrays.line_impedances}
                {@const lines = arrays.line_impedances}
                {@const withLine = ports
                    .map((_, i) => i)
                    .filter((i) => column(lines, i, count).some((z) => Number.isFinite(z)))}
                <div class="grid gap-1">
                    <div class="flex items-center gap-1.5">
                        <h4 class="eyebrow">Line impedance</h4>
                        <Help title="Line impedance">
                            <p>
                                Each port mode’s line impedance from its voltage path or current
                                loop, at each frequency.
                            </p>
                            {#if data.reference_impedance_spectrum}
                                <p>
                                    A port without a reference impedance is referred to it there:
                                    the impedances above are its values at the mode frequency, and
                                    the Touchstone file is renormalized to them.
                                </p>
                            {/if}
                        </Help>
                    </div>
                    <Plot
                        x={scaled(arrays.frequencies, units.frequency.scale)}
                        series={withLine.map((i) => ({
                            label: `Z${i + 1} (Ω)`,
                            values: column(lines, i, count)
                        }))}
                        yRange={impedanceRange(withLine.map((i) => column(lines, i, count)))}
                        xLabel="f ({units.frequency.name})"
                        yLabel="Ω" />
                </div>
            {/if}
        </div>
        {#if data.conversion && arrays.conversion}
            {@const frequencies = arrays.conversion_frequencies.data.length}
            {@const entry = conversionEntry ?? (count > 1 ? '1,0' : '0,0')}
            {@const [i, j] = entry.split(',').map(Number)}
            {@render conversionChart(
                data.conversion.modulation_frequency,
                orderCurves(
                    arrays.conversion_orders,
                    arrays.conversion,
                    frequencies,
                    i * count + j,
                    count * count,
                    i === j ? (data.wave_impedances?.[i] ?? null) : null
                ),
                '',
                true,
                entryPicker
            )}
            {#snippet entryPicker()}
                <select
                    class="control py-0.5 text-xs"
                    aria-label="Conversion matrix entry"
                    value={entry}
                    onchange={(event) => (conversionEntry = event.currentTarget.value)}>
                    {#each all as key (key)}
                        {@const [row, column] = key.split(',').map(Number)}
                        <option value={key}>S{row + 1}{column + 1}</option>
                    {/each}
                </select>
            {/snippet}
            <p class="text-muted text-xs">
                Referred to each port’s own wave impedance:
                {data.wave_impedances?.map((value) => `${formatValue(value)} Ω`).join(', ')}.
            </p>
        {/if}
    {:else if result.data.type === 'port_signals'}
        {@const data = result.data}
        {@const ports = data.terminals}
        {@const count = ports.length}
        {@const driven = ports
            .map((_, i) => i)
            .filter((i) => column(arrays!.incident, i, count).some((value) => value !== 0))}
        {@const waves = fEntries ?? [
            ...driven.map((i) => `a${i}`),
            ...ports.map((_, i) => `b${i}`)
        ]}
        {@const shownWaves = ports.flatMap((_, i) =>
            (['a', 'b'] as const)
                .filter((wave) => waves.includes(`${wave}${i}`))
                .map((wave) => ({ wave, i }))
        )}
        {@const times = arrays.incident.data.length / Math.max(count, 1)}
        {@const x = Float64Array.from(
            { length: times },
            (_, n) => (data.start + n * data.step) / units.time.scale
        )}
        {#snippet waveControls()}
            {#each ports.keys() as i (i)}
                {#each ['a', 'b'] as wave (wave)}
                    <label class="inline-flex items-center gap-1">
                        <input
                            type="checkbox"
                            checked={waves.includes(`${wave}${i}`)}
                            onchange={(event) =>
                                (fEntries = event.currentTarget.checked
                                    ? [...waves, `${wave}${i}`]
                                    : waves.filter((entry) => entry !== `${wave}${i}`))} />
                        {wave}{i + 1}
                    </label>
                {/each}
            {/each}
        {/snippet}
        <div class="grid gap-2">
            <div class="grid gap-1">
                <div class="flex flex-wrap items-center gap-3">
                    <div class="flex items-center gap-1.5">
                        <h4 class="eyebrow">Port waves</h4>
                        <Help title="Port waves">
                            <p>
                                Each port’s incident (a) and outgoing (b) power wave as it is,
                                referred to its reference impedance, and its Fourier transform, not
                                divided by the excitation’s spectrum.
                            </p>
                            <p>
                                What a nonlinear or time-varying structure sends to DC, harmonics
                                and sidebands shows here.
                            </p>
                        </Help>
                    </div>
                    <div class="flex flex-wrap gap-3 text-xs">{@render waveControls()}</div>
                </div>
                <Plot
                    {x}
                    series={shownWaves.map(({ wave, i }) => ({
                        label: `${wave}${i + 1} (${data.incident.unit})`,
                        values: column(wave === 'a' ? arrays!.incident : arrays!.outgoing, i, count)
                    }))}
                    xLabel="t ({units.time.name})"
                    yLabel={data.incident.unit} />
            </div>
            <ComplexChart
                title="Absolute spectra"
                kind="spectrum"
                frequencies={arrays.frequencies}
                curves={shownWaves.map(({ wave, i }) => ({
                    label: `${wave}${i + 1}`,
                    values: complexSeries(
                        wave === 'a' ? arrays!.incident_spectrum : arrays!.outgoing_spectrum,
                        i,
                        arrays!.frequencies.data.length,
                        count
                    )
                }))}
                unit={data.outgoing_spectrum.unit}
                views={generalViews}
                frequencyScale={units.frequency.scale}
                frequencyUnit={units.frequency.name}
                timeScale={units.time.scale}
                timeUnit={units.time.name}
                band={frequencyBand} />
            {#if arrays.incident_energy && arrays.outgoing_energy && data.outgoing_energy}
                {@const frequencies = arrays.frequencies.data}
                {@const densities = { a: arrays.incident_energy, b: arrays.outgoing_energy }}
                {@const bins = frequencies.length}
                {@const energyUnit =
                    data.outgoing_energy.unit === 'J/(m²·Hz)'
                        ? 'J/m²'
                        : data.outgoing_energy.unit.replace('/Hz', '')}
                {@const total = (values: Float64Array) => {
                    let sum = 0;
                    for (let k = 1; k < values.length; k++) {
                        sum +=
                            ((values[k] + values[k - 1]) / 2) *
                            (frequencies[k] - frequencies[k - 1]);
                    }
                    return sum;
                }}
                {@const shown = shownWaves.map(({ wave, i }) => ({
                    label: `${wave}${i + 1}`,
                    values: column(densities[wave as 'a' | 'b'], i, count)
                }))}
                {@const peak = Math.max(
                    0,
                    ...shown.map(({ values }) => values.reduce((m, v) => Math.max(m, v), 0))
                )}
                <div class="grid gap-1">
                    <div class="flex flex-wrap items-center gap-3">
                        <div class="flex items-center gap-1.5">
                            <h4 class="eyebrow">Energy spectra</h4>
                            <Help title="Energy spectra">
                                <p>The energy each wave carries per hertz, 2|X(f)|².</p>
                                <p>
                                    It shows where a time-varying or nonlinear structure put the
                                    energy, which the balance per frequency cannot say.
                                </p>
                            </Help>
                        </div>
                        <label class="inline-flex items-center gap-1 text-xs">
                            <input type="checkbox" bind:checked={energyDb} />
                            dB under the largest
                        </label>
                    </div>
                    <Plot
                        x={Float64Array.from(frequencies, (f) => f / units.frequency.scale)}
                        series={shown.map(({ label, values }) => ({
                            label: energyDb
                                ? `${label} (dB)`
                                : `${label} (${data.outgoing_energy!.unit})`,
                            values:
                                energyDb && peak > 0
                                    ? values.map((v) => Math.max(10 * Math.log10(v / peak), -150))
                                    : values
                        }))}
                        xLabel="f ({units.frequency.name})"
                        yLabel={energyDb ? 'dB' : data.outgoing_energy.unit} />
                    <p class="text-muted text-xs">
                        Within the band:
                        {#each shownWaves as { wave, i } (`${wave}${i}`)}
                            {wave}{i + 1}
                            {formatValue(total(column(densities[wave as 'a' | 'b'], i, count)))}
                            {energyUnit}{' '}
                        {/each}
                        ({bins} frequencies).
                    </p>
                </div>
            {/if}
            {#if arrays.tdr_impedance}
                {@const profile = arrays.tdr_impedance}
                {@const profiled = ports
                    .map((_, i) => i)
                    .filter((i) => column(profile, i, count).some((z) => Number.isFinite(z)))}
                <div class="grid gap-1">
                    <div class="flex items-center gap-1.5">
                        <h4 class="eyebrow">TDR impedance</h4>
                        <Help title="TDR impedance">
                            <p>
                                The impedance a step sees at each port driven with DC content, ∫V /
                                ∫I over the round-trip time:
                            </p>
                            <ul>
                                <li>matched where it stays at the reference impedance (dashed),</li>
                                <li>higher at a series inductance or a narrower line,</li>
                                <li>lower at a shunt capacitance or a denser medium.</li>
                            </ul>
                            <!-- prettier-ignore -->
                            <p>
                                The step’s rise time is the signal’s, 0.876 / f<sub>max</sub> for a
                                Gaussian pulse from 0 Hz.
                            </p>
                        </Help>
                    </div>
                    <Plot
                        {x}
                        series={profiled.flatMap((i) => [
                            {
                                label: `Z${i + 1} (Ω)`,
                                values: column(profile, i, count)
                            },
                            {
                                label: `R${i + 1} (Ω)`,
                                values: new Float64Array(times).fill(data.reference_impedances[i]),
                                dash: true
                            }
                        ])}
                        xLabel="t ({units.time.name})"
                        yLabel="Ω" />
                </div>
            {/if}
            <ResonanceFinder
                job={job.id}
                output={result.output}
                dataset={data.outgoing.dataset}
                columns={ports.map((_, i) => `b${i + 1}`)}
                band={frequencyBand}
                frequencyScale={units.frequency.scale}
                frequencyUnit={units.frequency.name}
                timeScale={units.time.scale}
                timeUnit={units.time.name}
                unit={data.outgoing.unit} />
        </div>
    {:else if result.data.type === 'active_s_parameters'}
        {@const data = result.data}
        {@const ports = data.terminals}
        {@const count = ports.length}
        {@const driven = data.driven}
        {@const chosen = entries ?? driven.map((i) => `${i}`)}
        {@const waves = fEntries ?? ports.map((_, i) => `b${i}`)}
        {@const frequencyCount = arrays.frequencies.data.length}
        {@const waveUnit = data.outgoing.unit}
        <div class="grid gap-2">
            {#if driven.length}
                <ComplexChart
                    title="Active S-parameters"
                    kind="s_parameters"
                    frequencies={arrays.frequencies}
                    curves={driven
                        .map((port, column) => ({ port, column }))
                        .filter(({ port }) => chosen.includes(`${port}`))
                        .map(({ port, column }) => ({
                            label: `S${port + 1},active`,
                            values: complexSeries(
                                arrays!.values,
                                column,
                                frequencyCount,
                                driven.length
                            ),
                            reflection: true,
                            reference: data.reference_impedances[port]
                        }))}
                    unit=""
                    views={scatteringViews(true)}
                    frequencyScale={units.frequency.scale}
                    frequencyUnit={units.frequency.name}
                    timeScale={units.time.scale}
                    timeUnit={units.time.name}
                    band={frequencyBand}>
                    {#snippet help()}
                        <Help title="Active S-parameters">
                            <!-- prettier-ignore -->
                            <p>
                                Each driven port’s outgoing wave over its own incident one, with
                                every drive on: <code>Sᵢ = Σⱼ Sᵢⱼ aⱼ / aᵢ</code>.
                            </p>
                            <p>Values above 1 mean the port takes in more than it sends.</p>
                        </Help>
                    {/snippet}
                    {#snippet controls()}
                        {#each driven as port (port)}
                            <label class="inline-flex items-center gap-1">
                                <input
                                    type="checkbox"
                                    checked={chosen.includes(`${port}`)}
                                    onchange={(event) =>
                                        (entries = event.currentTarget.checked
                                            ? [...chosen, `${port}`]
                                            : chosen.filter((entry) => entry !== `${port}`))} />
                                S{port + 1},active
                            </label>
                        {/each}
                    {/snippet}
                </ComplexChart>
            {/if}
            <ComplexChart
                title="F-parameters"
                kind="f_parameters"
                frequencies={arrays.frequencies}
                curves={ports.flatMap((_, i) =>
                    (['a', 'b'] as const)
                        .filter((wave) => waves.includes(`${wave}${i}`))
                        .map((wave) => ({
                            label: `${wave}${i + 1}`,
                            values: complexSeries(
                                wave === 'a' ? arrays!.incident : arrays!.outgoing,
                                i,
                                frequencyCount,
                                count
                            )
                        }))
                )}
                unit={waveUnit}
                views={generalViews}
                frequencyScale={units.frequency.scale}
                frequencyUnit={units.frequency.name}
                timeScale={units.time.scale}
                timeUnit={units.time.name}
                band={frequencyBand}>
                {#snippet help()}
                    <Help title="F-parameters">
                        <p>
                            Each port’s incident (a) and outgoing (b) wave over the reference
                            signal’s spectrum, referred to its reference impedance.
                        </p>
                    </Help>
                {/snippet}
                {#snippet controls()}
                    {#each ports.keys() as i (i)}
                        {#each ['a', 'b'] as wave (wave)}
                            <label class="inline-flex items-center gap-1">
                                <input
                                    type="checkbox"
                                    checked={waves.includes(`${wave}${i}`)}
                                    onchange={(event) =>
                                        (fEntries = event.currentTarget.checked
                                            ? [...waves, `${wave}${i}`]
                                            : waves.filter((entry) => entry !== `${wave}${i}`))} />
                                {wave}{i + 1}
                            </label>
                        {/each}
                    {/each}
                {/snippet}
            </ComplexChart>
            <p class="text-muted text-xs">
                {#each ports as port, index (index)}
                    <span class="mr-4">
                        {index + 1} = {terminalLabel(details, port)}
                        <span class="text-faint">
                            ({formatValue(data.reference_impedances[index])} Ω{driven.includes(
                                index
                            )
                                ? ''
                                : ', not driven'})
                        </span>
                    </span>
                {/each}
            </p>
        </div>
    {:else if result.data.type === 'energy_balance'}
        {@const data = result.data}
        {@const count = arrays.frequencies.data.length}
        {@const incident = arrays.incident.data}
        {@const unit = data.incident.unit}
        {@const shown = (values: Float64Array) =>
            balanceMode === 'share'
                ? values.map((value, k) => (100 * value) / incident[k])
                : values}
        <div class="grid gap-2">
            <div class="flex flex-wrap items-center gap-3 text-xs">
                <h4 class="eyebrow">Energy balance</h4>
                <div class="ml-auto flex gap-1" role="group" aria-label="Energy balance view">
                    {#each [['share', 'Share'], ['power', 'Power']] as [id, label] (id)}
                        <button
                            type="button"
                            class={[
                                'rounded-md px-2 py-0.5',
                                balanceMode === id
                                    ? 'bg-accent-soft text-accent'
                                    : 'text-muted hover:bg-hover'
                            ]}
                            aria-pressed={balanceMode === id}
                            onclick={() => (balanceMode = id as typeof balanceMode)}>
                            {label}
                        </button>
                    {/each}
                </div>
            </div>
            <Plot
                x={scaled(arrays.frequencies, units.frequency.scale)}
                series={[
                    ...(balanceMode === 'power'
                        ? [
                              {
                                  label: 'incident',
                                  values: incident,
                                  color: 'rgb(127 127 127)',
                                  dash: true
                              }
                          ]
                        : []),
                    ...data.port_terminals.map((port, i) => ({
                        label: `to ${terminalLabel(details, port)}`,
                        values: shown(row(arrays!.ports, i, count))
                    })),
                    ...(data.other_mode_ports ?? []).map((port, i) => ({
                        label: `to ${portCopyName(port)}, other modes`,
                        values: shown(row(arrays!.other_modes, i, count))
                    })),
                    ...data.face_names.map((face, i) => ({
                        label: `out through ${face.replace('_', '-')}`,
                        values: shown(row(arrays!.faces, i, count))
                    })),
                    ...data.material_ids.map((material, i) => ({
                        label: `absorbed in ${material.name}`,
                        values: shown(row(arrays!.materials, i, count))
                    })),
                    ...(data.element_ids ?? []).map((element, i) => ({
                        label: `absorbed in element ${element.name}`,
                        values: shown(row(arrays!.elements, i, count))
                    })),
                    { label: 'residual', values: shown(arrays.residual.data), dash: true }
                ] satisfies PlotSeries[]}
                xLabel="f ({units.frequency.name})"
                yLabel={balanceMode === 'share' ? '% of incident' : unit}
                bands={frequencyBand
                    ? [{ ...frequencyBand, color: 'rgb(127 127 127 / 0.12)' }]
                    : []} />
            {#if arrays.radiation_efficiency && arrays.total_efficiency}
                <h4 class="eyebrow">Efficiencies</h4>
                <Plot
                    x={scaled(arrays.frequencies, units.frequency.scale)}
                    series={[
                        {
                            label: 'radiation (radiated / accepted)',
                            values: arrays.radiation_efficiency.data.map((value) => 100 * value)
                        },
                        {
                            label: 'total (radiated / incident)',
                            values: arrays.total_efficiency.data.map((value) => 100 * value)
                        }
                    ] satisfies PlotSeries[]}
                    xLabel="f ({units.frequency.name})"
                    yLabel="%"
                    bands={frequencyBand
                        ? [{ ...frequencyBand, color: 'rgb(127 127 127 / 0.12)' }]
                        : []} />
            {/if}
            {#if arrays.scattered && arrays.intensity}
                {@const intensity = arrays.intensity.data}
                {@const absorbed = Float64Array.from({ length: count }, (_, k) =>
                    data.material_ids.reduce(
                        (sum, _material, i) => sum + arrays!.materials.data[i * count + k],
                        0
                    )
                )}
                {@const width = (values: Float64Array) =>
                    values.map((value, k) => value / intensity[k] / units.length.scale)}
                <div class="flex items-center gap-1.5">
                    <h4 class="eyebrow">Cross sections</h4>
                    <Help title="Cross sections">
                        <p>
                            Powers over the plane wave’s intensity: widths per unit length along y.
                        </p>
                    </Help>
                </div>
                <Plot
                    x={scaled(arrays.frequencies, units.frequency.scale)}
                    series={[
                        { label: 'scattering', values: width(arrays.scattered.data) },
                        { label: 'absorption', values: width(absorbed) },
                        {
                            label: 'extinction',
                            values: width(
                                arrays.scattered.data.map((value, k) => value + absorbed[k])
                            )
                        }
                    ] satisfies PlotSeries[]}
                    xLabel="f ({units.frequency.name})"
                    yLabel={units.length.name}
                    bands={frequencyBand
                        ? [{ ...frequencyBand, color: 'rgb(127 127 127 / 0.12)' }]
                        : []} />
            {/if}
            {#if data.totals}
                {@const totals = data.totals}
                {@const rows = [
                    ['Injected', totals.injected],
                    ['To ports', totals.ports],
                    ['Radiated', totals.radiated],
                    ['Absorbed', totals.absorbed],
                    ['Left in the domain', totals.stored],
                    ...(totals.modulation ? [['Given by modulation', totals.modulation]] : []),
                    ['Residual', totals.residual]
                ] as [string, number][]}
                <div class="grid gap-1">
                    <div class="flex items-center gap-1.5">
                        <h4 class="eyebrow">Over the whole run</h4>
                        {#if totals.modulation}
                            <Help title="Totals under modulation">
                                <p>
                                    A time-varying material or element moves energy between
                                    frequencies, so the balance above does not hold frequency by
                                    frequency.
                                </p>
                                <p>These totals do, with what the modulation gave the field.</p>
                            </Help>
                        {/if}
                    </div>
                    <table class="w-fit text-xs tabular-nums">
                        <tbody>
                            {#each rows as [label, value] (label)}
                                <tr>
                                    <th class="text-muted pr-4 text-left font-normal">{label}</th>
                                    <td class="pr-4 text-right">
                                        {formatValue(value)}
                                        {totals.unit}
                                    </td>
                                    <td class="text-muted text-right">
                                        {totals.injected
                                            ? `${((100 * value) / totals.injected).toFixed(2)} %`
                                            : ''}
                                    </td>
                                </tr>
                            {/each}
                        </tbody>
                    </table>
                    {#if totals.radiation_efficiency != null && totals.total_efficiency != null}
                        <table class="w-fit text-xs tabular-nums">
                            <tbody>
                                {#each [['Radiation efficiency', totals.radiation_efficiency], ['Total efficiency', totals.total_efficiency]] as [label, value] (label)}
                                    <tr>
                                        <th class="text-muted pr-4 text-left font-normal">
                                            {label}
                                        </th>
                                        <td class="text-right">
                                            {(100 * Number(value)).toFixed(2)} %
                                        </td>
                                    </tr>
                                {/each}
                            </tbody>
                        </table>
                    {/if}
                </div>
            {/if}
        </div>
    {:else if result.data.type === 'far_field'}
        <FarFieldView
            data={result.data}
            {arrays}
            twoD={details.domain.dimension === 'two'}
            frequencyUnit={details.units.frequency} />
    {/if}

    {#if !(downloadsAside || mapPending)}
        {@render downloads()}
    {/if}
</div>

{#snippet parameterList()}
    <dl class="flex flex-wrap gap-x-6 gap-y-1 text-xs" aria-label="Parameters">
        {#each parameters as parameter (parameter.label)}
            <div class="flex gap-1.5">
                <dt class="text-muted">{parameter.label}</dt>
                <dd>{@render parameterValue(parameter)}</dd>
            </div>
        {/each}
    </dl>
{/snippet}

<!-- A parameter's value: a region as a table, an axis to a row, the axes it leaves part of
the domain out along marked, what that means in their tooltip. -->
{#snippet parameterValue(parameter: Parameter)}
    {#if parameter.rows?.length}
        <table class="text-xs tabular-nums">
            <thead>
                <tr class="text-muted text-left">
                    <th class="pr-3 font-normal"></th>
                    <th class="pr-3 font-normal">From</th>
                    <th class="font-normal">To, {parameter.unit}</th>
                </tr>
            </thead>
            <tbody>
                {#each parameter.rows as { axis, from, to } (axis)}
                    {@const short = parameter.label === 'Region' && partialAxes.includes(axis)}
                    <tr
                        class="border-line border-t"
                        title={short
                            ? `Less than the whole domain along ${axis}: the rest is not recorded`
                            : undefined}>
                        <td class={'py-0.5 pr-3 pl-1 font-medium'}>
                            {axis}
                            {#if from === to || (parameter.label === 'Region' && grid3d?.[axis].length === 1)}
                                <span
                                    class="text-faint text-[10px] font-normal"
                                    title="One node along {axis}: a plane, not a range">
                                    point
                                </span>
                            {/if}
                        </td>
                        {#if from === to}
                            <td class="py-0.5 font-mono" colspan="2">{from}</td>
                        {:else}
                            <td class="py-0.5 pr-3 font-mono">{from}</td>
                            <td class="py-0.5 font-mono">{to}</td>
                        {/if}
                    </tr>
                {/each}
            </tbody>
        </table>
    {:else}
        {parameter.value}
    {/if}
{/snippet}

{#snippet downloads(bare = false)}
    <DatasetDownloads
        job={job.id}
        output={result.output}
        copy={result.copy ?? 0}
        point={result.point}
        arrays={refs}
        {fileName}
        vtk={vtkKind}
        {bare} />
{/snippet}

{#snippet conversionChart(
    modulation: number,
    curves: ComplexCurve[],
    unit: string,
    scattering: boolean,
    picker?: Snippet
)}
    <div class="grid gap-1">
        <ComplexChart
            title="Conversion · fm = {formatNumber(modulation / units.frequency.scale)} {units
                .frequency.name}"
            kind="conversion"
            frequencies={arrays!.conversion_frequencies}
            {curves}
            {unit}
            views={scattering
                ? scatteringViews(curves.some((curve) => curve.reflection))
                : generalViews}
            frequencyScale={units.frequency.scale}
            frequencyUnit={units.frequency.name}
            timeScale={units.time.scale}
            timeUnit={units.time.name}
            xLabel="input f ({units.frequency.name})"
            controls={picker}>
            {#snippet help()}
                <Help title="Conversion">
                    <p>What leaves at f + n·fm for each unit coming in at f.</p>
                </Help>
            {/snippet}
        </ComplexChart>
    </div>
{/snippet}

{#snippet componentPicker()}
    <label
        class="text-muted ml-auto flex items-center gap-1.5 text-xs"
        title="Draw parametrized preview colors as the job's model samples them, or one color per material">
        <input
            type="checkbox"
            class="accent-(--c-accent)"
            checked={ui.sampledColors}
            onchange={(event) => (ui.sampledColors = event.currentTarget.checked)} />
        Sampled colors
    </label>
    <div class="flex gap-1 text-xs" role="group" aria-label="Field component">
        {#each components as c (c)}
            <button
                type="button"
                class={[
                    'rounded-md px-2 py-0.5',
                    shown === c ? 'bg-accent-soft text-accent' : 'text-muted hover:bg-hover'
                ]}
                aria-pressed={shown === c}
                onclick={() => (component = c)}>
                {@render componentLabel(c)}
            </button>
        {/each}
    </div>
{/snippet}

{#snippet mapPicker(parts: boolean, shows = true)}
    {#if shows}
        <dt class="text-muted">Shows</dt>
        <dd class="-ml-2 flex flex-wrap gap-1" role="group" aria-label="Field component">
            {#each mapChoices as c (c)}
                <button
                    type="button"
                    class={[
                        'rounded-md px-2 py-0.5',
                        mapShown === c ? 'bg-accent-soft text-accent' : 'text-muted hover:bg-hover'
                    ]}
                    aria-pressed={mapShown === c}
                    onclick={() => (mapComponent = c)}>
                    {#if c === 'magnitude'}<MathName
                            name={phasor
                                ? phasorMagnitudeName
                                : magnitudeName} />{:else if c === 'vector'}<MathName
                            name={phasor
                                ? phasorVectorName
                                : vectorName} />{:else}{@render componentLabel(c)}{/if}
                </button>
            {/each}
        </dd>
    {/if}
    {#if parts}
        <dt class="text-muted">Time</dt>
        <dd class="-ml-2 flex flex-wrap gap-1" role="group" aria-label="What of the period shows">
            {#each ['instant', 'peak', 'rms'] as const as t (t)}
                {@const on = t === 'instant' ? mapPartShown === 'phase' : fieldTime === t}
                <button
                    type="button"
                    class={[
                        'rounded-md px-2 py-0.5 disabled:opacity-40',
                        on ? 'bg-accent-soft text-accent' : 'text-muted hover:bg-hover'
                    ]}
                    aria-pressed={on}
                    disabled={mapShown === 'vector' && t !== 'instant'}
                    title={mapShown === 'vector' && t !== 'instant'
                        ? 'The vector shows at an instant'
                        : timeTitles[t]}
                    onclick={() => (fieldTime = t)}>
                    {t === 'instant' ? 'Instant' : t === 'peak' ? 'Peak' : 'RMS'}
                </button>
            {/each}
        </dd>
    {/if}
{/snippet}

{#snippet map2d(
    grid: Record<string, NpyArray>,
    values: ArrayLike<number> | null,
    diverging: boolean,
    name: string,
    unit: string,
    range: [number, number] | null,
    title: string,
    heading: Snippet | null,
    planeValues: ((cut: Record<string, NpyArray>) => ArrayLike<number> | null) | null,
    player: Snippet | null = null
)}
    {@const shown = shownScale(values, planeValues, range, unit, diverging)}
    {@const flat = !(surfaceGrid && surfaceBox) && !(shows3d && planeValues && grid3d)}
    <!-- In 3D the player lies over the view's bottom edge, as on a video, and hides
    while playing unless the pointer is over the view; a flat map has it below. -->
    {#snippet overlay()}
        <div
            class={[
                'bg-panel/85 rounded-md px-2 py-1.5 backdrop-blur-sm transition-opacity',
                flat ? 'my-1' : 'm-2',
                !flat &&
                    playerPlaying &&
                    'opacity-0 group-hover/view:opacity-100 focus-within:opacity-100'
            ]}>
            {@render player?.()}
        </div>
    {/snippet}
    <!-- The view takes the whole area, with its controls over it. -->
    {#snippet panel()}
        {#if downloadsAside && parameters.length}
            <!-- What the result is, folded at first. -->
            <SideCard name="result" {title} closed>
                <dl class="grid grid-cols-[auto_1fr] items-center gap-x-3 gap-y-1.5">
                    {#each parameters as parameter (parameter.label)}
                        <dt class={['text-muted', parameter.rows?.length && 'self-start']}>
                            {parameter.label}
                        </dt>
                        <dd class="min-w-0">{@render parameterValue(parameter)}</dd>
                    {/each}
                </dl>
            </SideCard>
        {/if}
        {#if heading || normals.length}
            <!-- What value shows, and everything that draws it: planes, isosurfaces, fog. -->
            <SideCard name="value" title={downloadsAside && parameters.length ? 'Scalars' : title}>
                {#if heading}
                    <dl class="grid grid-cols-[auto_1fr] items-center gap-x-3 gap-y-1.5">
                        {@render heading()}
                    </dl>
                {/if}
                {#if normals.length}
                    {@render cuttingPlane(shown.reference !== undefined)}
                {/if}
            </SideCard>
        {/if}
        {#if vectorsOffered}
            <!-- What draws the whole vector, which Shows and Time leave alone. -->
            <SideCard name="vectors" title="Vectors">
                {@render vectorDisplays()}
            </SideCard>
        {/if}
        <SideCard name="display" title="Display">
            <div class="text-muted flex flex-wrap items-center gap-3">
                {@render smoothControl()}
                {#if !vectorShown && !surfaceGrid}
                    {@render isolineControls()}
                {/if}
                {@render scaleControls(diverging, unit)}
                {#if structure.length}
                    {@render structureControls()}
                {/if}
                {#if vectorShown}
                    {@render vectorColormapPicker()}
                {:else}
                    {@render colormapPicker(diverging ? 'diverging' : 'sequential')}
                {/if}
            </div>
        </SideCard>
        {#if downloadsAside}
            <SideCard
                name="downloads"
                title="Data and downloads"
                closed
                note="{refs.length} {refs.length === 1 ? 'array' : 'arrays'}{vtkKind &&
                typeof result.output === 'number'
                    ? ' · VTK'
                    : ''}">
                {@render downloads(true)}
            </SideCard>
        {/if}
    {/snippet}
    {#if surfaceGrid && surfaceBox}
        {@const source = seriesRefs ? seriesFrames : grid}
        <FieldView3D
            camera={sharedCamera(store.id) ?? remembered?.camera}
            oncamera={keepCamera}
            grid={surfaceBox}
            planes={[]}
            surface={{
                ...surfaceGrid,
                values: shown.values && onSurface(shown.values),
                vectors:
                    source && (arrowOptions || vectorShown) && source.x
                        ? Object.fromEntries(
                              Object.entries(arrowVectors(source)).map(([c, v]) => [
                                  c,
                                  onSurface(v)
                              ])
                          )
                        : null
            }}
            arrows={arrowOptions}
            vectorColors={vectorShown ? ui.fieldVectorColormap : null}
            diverging={shown.diverging}
            range={shown.range}
            limits={limitsOf(shown)}
            details={ran}
            driven={snapshot?.driven ?? null}
            lengthUnit={units.length.name}
            valueName={name}
            valueUnit={shown.unit}
            overlay={player ? overlay : undefined}
            {panel}
            mode={volume && !volumeLine ? viewMode : undefined} />
    {:else if shows3d && planeValues && grid3d}
        <FieldView3D
            camera={sharedCamera(store.id) ?? remembered?.camera}
            oncamera={keepCamera}
            grid={grid3d}
            planes={fieldPlanes(
                shown.planeValues ?? planeValues,
                !!arrowOptions && !arrowOptions.volume
            )}
            arrows={arrowOptions}
            vectorColors={vectorShown ? ui.fieldVectorColormap : null}
            diverging={shown.diverging}
            range={shown.range}
            limits={limitsOf(shown)}
            details={ran}
            driven={snapshot?.driven ?? null}
            blank={conductors}
            lengthUnit={units.length.name}
            valueName={name}
            valueUnit={shown.unit}
            overlay={player ? overlay : undefined}
            iso={isoValues(shown.planeValues ?? planeValues, shown.reference)}
            fog={fogValues(shown.planeValues ?? planeValues, shown.reference !== undefined)}
            isolines={ui.fieldIsolines.show && !vectorShown ? ui.fieldIsolines.count : null}
            streams={streamOptions}
            {panel}
            mode={volume && !volumeLine ? viewMode : undefined} />
    {:else}
        <!-- A flat map keeps a margin for its axes; the 3D view runs to the edges. -->
        <div class="px-5 pt-4">
            <FieldMap
                axes={mapAxes}
                x={scaled(grid['grid.x'], units.length.scale)}
                z={scaled(grid['grid.z'], units.length.scale)}
                values={shown.values}
                regions={grid['grid.materials']?.data ?? null}
                blank={conductors}
                {materialsAt}
                diverging={shown.diverging}
                lengthUnit={units.length.name}
                valueName={name}
                valueUnit={shown.unit}
                range={shown.range}
                limits={limitsOf(shown)}
                structure={ui.structure.show ? structure : []}
                structureOpacity={ui.structure.opacity}
                {devices}
                draft={playerPlaying}
                overlay={player ? overlay : undefined}
                {panel}
                mode={volume && !volumeLine ? viewMode : undefined}
                isolines={ui.fieldIsolines.show && !vectorShown ? ui.fieldIsolines.count : null}
                vectors={vectorShown
                    ? {
                          ...arrowVectors((seriesRefs ? seriesFrames : grid) ?? {}),
                          colors: ui.fieldVectorColormap
                      }
                    : null} />
        </div>
    {/if}
{/snippet}

<!-- Whether a volume shows on one flat cut or in 3D, which changes the whole view. -->
{#snippet viewMode()}
    <div
        class="border-line bg-panel/85 flex gap-0.5 rounded-md border p-0.5 text-xs shadow-sm backdrop-blur-sm"
        role="group"
        aria-label="View">
        {#each [false, true] as three (three)}
            <button
                type="button"
                class={[
                    'rounded px-3 py-1 font-medium',
                    ui.field3d === three
                        ? 'bg-accent-soft text-accent'
                        : 'text-muted hover:bg-hover'
                ]}
                aria-pressed={ui.field3d === three}
                title={three
                    ? 'The field on planes normal to each axis, inside the volume with the solids'
                    : 'The field on one cutting plane, flat'}
                onclick={() => (ui.field3d = three)}>
                {three ? '3D' : 'Cut'}
            </button>
        {/each}
    </div>
{/snippet}

{#snippet vectorDisplays()}
    <div class="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs">
        <Help title="Vectors">
            <p>
                {result.data.type === 'field_series'
                    ? 'The whole field at the frame shown, whatever Shows picks.'
                    : "The whole field at the player's instant, whatever Shows and Time pick."}
            </p>
        </Help>
        {@render arrowControls()}
        {#if shows3d}
            <!-- Lines along the field, at the instant shown, through the volume. -->
            {#if planes3dShown.length === 3}
                {@const streams = ui.fieldStreams}
                <div
                    class="border-line flex flex-wrap items-center gap-1.5 rounded-md border px-2 py-0.5"
                    role="group"
                    aria-label="Field lines">
                    <label
                        class="flex items-center gap-1.5"
                        title="Lines along the field at the instant shown, from where it is strongest, colored by strength">
                        <input
                            type="checkbox"
                            class="accent-(--c-accent)"
                            checked={streams.show}
                            onchange={(event) =>
                                (ui.fieldStreams = {
                                    ...streams,
                                    show: event.currentTarget.checked
                                })} />
                        Field lines
                    </label>
                    <DragNumber
                        label="How many field lines"
                        title="How many lines at most: drag, click to type, or scroll"
                        suffix=" lines"
                        min={5}
                        max={400}
                        value={streams.count}
                        disabled={!streams.show}
                        onchange={(count) => (ui.fieldStreams = { ...streams, count })} />
                </div>
            {/if}
        {/if}
    </div>
{/snippet}

{#snippet arrowControls()}
    {@const arrows = ui.fieldArrows}
    <div
        class="border-line flex flex-wrap items-center gap-1.5 rounded-md border px-2 py-0.5"
        role="group"
        aria-label="Arrows">
        <label
            class="flex items-center gap-1.5"
            title={surfaceGrid
                ? "The current's direction on the surface, at the instant shown"
                : "The field's direction on the planes, at the instant shown"}>
            <input
                type="checkbox"
                class="accent-(--c-accent)"
                checked={arrows.show}
                onchange={(event) =>
                    (ui.fieldArrows = {
                        ...arrows,
                        show: event.currentTarget.checked
                    })} />
            Arrows
        </label>
        {#if !surfaceGrid}
            <select
                class="control h-7 w-auto py-0 text-xs"
                aria-label="Where arrows stand"
                title="Arrows through the whole volume, colored by strength, or on the planes shown"
                disabled={!arrows.show}
                value={arrows.where}
                onchange={(event) =>
                    (ui.fieldArrows = {
                        ...arrows,
                        where: event.currentTarget.value === 'planes' ? 'planes' : 'volume'
                    })}>
                <option value="volume">In the volume</option>
                <option value="planes">On the planes</option>
            </select>
        {/if}
        <DragNumber
            label="Arrow density"
            title="Arrows along the longer side: drag, click to type, or scroll"
            suffix=" across"
            min={4}
            max={64}
            value={arrows.density}
            disabled={!arrows.show}
            onchange={(density) => (ui.fieldArrows = { ...arrows, density })} />
        <select
            class="control h-7 w-auto py-0 text-xs"
            aria-label="Arrow length"
            title="Whether an arrow's length follows the field's strength, on the color scale's terms: in proportion on a linear scale, by its level above the floor on a dB scale, so weak fields show beside strong ones"
            disabled={!arrows.show}
            value={arrows.length}
            onchange={(event) =>
                (ui.fieldArrows = {
                    ...arrows,
                    length: event.currentTarget.value as ArrowLength
                })}>
            <option value="value">Length by strength</option>
            <option value="fixed">Fixed length</option>
        </select>
    </div>
{/snippet}

{#snippet cuttingPlane(db = false)}
    <div class="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs" aria-label="Cutting plane">
        {#if shows3d}
            <!-- One row per plane, aligned: its switch, its position along its normal, and where it is. -->
            {@const onCount = planes3dShown.filter((axis) => planeOn(axis)).length}
            <div
                class="border-line grid w-full grid-cols-[auto_1fr] items-center gap-x-2 gap-y-1 rounded-md border px-2 py-1"
                role="group"
                aria-label="Planes">
                <label class="col-span-2 flex items-center gap-1.5" title="Every plane at once">
                    <input
                        type="checkbox"
                        class="accent-(--c-accent)"
                        checked={onCount === planes3dShown.length}
                        indeterminate={onCount > 0 && onCount < planes3dShown.length}
                        onchange={(event) => {
                            const on = event.currentTarget.checked;
                            for (const axis of planes3dShown)
                                planes3d[axis] = { ...planes3d[axis], on };
                        }} />
                    Planes
                </label>
                {#each planes3dShown as axis (axis)}
                    {@const count = count3d(axis)}
                    {@const index = index3d(axis)}
                    <label
                        class="flex items-center gap-1.5 pl-3 tabular-nums"
                        title="The plane normal to {axis}">
                        <input
                            type="checkbox"
                            class="accent-(--c-accent)"
                            checked={planeOn(axis)}
                            onchange={(event) =>
                                (planes3d[axis] = {
                                    ...planes3d[axis],
                                    on: event.currentTarget.checked
                                })} />
                        {planeAxes[axis].join('')}
                    </label>
                    {#if count > 1 && grid3d}
                        <NodeField
                            nodes={grid3d[axis]}
                            {index}
                            name={axis}
                            unit={units.length.name}
                            label="Position along {axis}"
                            disabled={!planeOn(axis)}
                            onchange={(next) =>
                                (planes3d[axis] = { ...planes3d[axis], index: next })} />
                    {:else}
                        <span
                            class={[
                                'text-faint flex justify-between gap-2 tabular-nums',
                                !planeOn(axis) && 'opacity-40'
                            ]}>
                            the monitor's plane
                            <span>
                                {axis} = {formatValue(grid3d ? grid3d[axis][index] : 0)}
                                {units.length.name}
                            </span>
                        </span>
                    {/if}
                {/each}
            </div>
            {#if result.data.type === 'field_snapshot' || result.data.type === 'field_series'}
                <!-- Where the shown value reaches a level, through the whole volume. -->
                {#if planes3dShown.length === 3}
                    {@const iso = ui.fieldIso}
                    <div
                        class="border-line flex flex-wrap items-center gap-1.5 rounded-md border px-2 py-0.5"
                        role="group"
                        aria-label="Isosurfaces">
                        <label
                            class="flex items-center gap-1.5"
                            title="Surfaces where the value shown reaches a level, through the whole volume; a signed value has one at each sign">
                            <input
                                type="checkbox"
                                class="accent-(--c-accent)"
                                checked={iso.show}
                                onchange={(event) =>
                                    (ui.fieldIso = {
                                        ...iso,
                                        show: event.currentTarget.checked
                                    })} />
                            Isosurface
                        </label>
                        <input
                            type="range"
                            class="range min-w-16 flex-1"
                            style:--fill="{iso.level * 100}%"
                            min="0.02"
                            max="0.98"
                            step="0.01"
                            value={iso.level}
                            disabled={!iso.show}
                            aria-label="Isosurface level"
                            title="The level, as a share of the color range"
                            oninput={(event) =>
                                (ui.fieldIso = {
                                    ...iso,
                                    level: event.currentTarget.valueAsNumber
                                })} />
                        <span class={['tabular-nums', !iso.show && 'opacity-40']}>
                            {Math.round(iso.level * 100)} %
                        </span>
                    </div>
                {/if}
                <!-- The value as a glowing fog through the volume. -->
                {#if planes3dShown.length === 3}
                    {@const fog = ui.fieldFog}
                    <div
                        class="border-line flex flex-wrap items-center gap-1.5 rounded-md border px-2 py-0.5"
                        role="group"
                        aria-label="Fog">
                        <label
                            class="flex items-center gap-1.5"
                            title="The value as a fog through the whole volume, denser where it is stronger, in the colors of the scale; it stops at conductors">
                            <input
                                type="checkbox"
                                class="accent-(--c-accent)"
                                checked={fog.show}
                                onchange={(event) =>
                                    (ui.fieldFog = {
                                        ...fog,
                                        show: event.currentTarget.checked
                                    })} />
                            Fog
                        </label>
                        <DragNumber
                            label="Fog density"
                            narrow
                            title="How thick the fog is: drag, click to type, or scroll"
                            min={1}
                            max={100}
                            value={fog.density}
                            disabled={!fog.show}
                            onchange={(density) => (ui.fieldFog = { ...fog, density })} />
                        <DragNumber
                            label="Where the fog starts"
                            narrow
                            title={`Where the fog starts, as a share of the color range: weaker values stay clear. ${db ? 'This start is for dB scales, where weak fields take much of the range; linear scales keep their own' : 'This start is for linear scales; dB scales keep their own'}. Drag, click to type, or scroll`}
                            prefix="from "
                            suffix={db ? ' % dB' : ' %'}
                            min={0}
                            max={95}
                            value={Math.round((db ? fog.fromDb : fog.from) * 100)}
                            disabled={!fog.show}
                            onchange={(from) =>
                                (ui.fieldFog = db
                                    ? { ...fog, fromDb: from / 100 }
                                    : { ...fog, from: from / 100 })} />
                    </div>
                {/if}
            {/if}
        {:else}
            <span class="text-muted">Cutting plane</span>
            <div class="flex gap-1" role="group" aria-label="Normal to">
                {#each normals as axis (axis)}
                    <button
                        type="button"
                        class={[
                            'rounded-md px-2 py-0.5',
                            normal === axis
                                ? 'bg-accent-soft text-accent'
                                : 'text-muted hover:bg-hover'
                        ]}
                        aria-pressed={normal === axis}
                        title="The plane normal to {axis}"
                        onclick={() => {
                            sliceNormal = axis;
                            sliceIndex = null;
                        }}>
                        {planeAxes[axis].join('')}
                    </button>
                {/each}
            </div>
            {#if planeCount > 1 && loadedGrid?.[`grid.${normal}`]}
                <div class="w-full">
                    <NodeField
                        nodes={scaled(loadedGrid[`grid.${normal}`], units.length.scale)}
                        index={planeIndex}
                        name={normal}
                        unit={units.length.name}
                        label="Position along {normal}"
                        onchange={(next) => (sliceIndex = next)} />
                </div>
            {:else}
                <span class="tabular-nums">
                    {normal} = {formatValue(planeAt)}
                    {units.length.name}
                </span>
            {/if}
        {/if}
    </div>
{/snippet}

{#snippet componentLabel(c: string)}
    <!-- prettier-ignore -->
    <span><MathName name={phasor ? hatSymbol : symbol} /><sub>{c}</sub></span>
{/snippet}

{#snippet vectorColormapPicker()}
    <label class="flex items-center gap-1.5" title={vectorColormaps[ui.fieldVectorColormap].about}>
        Colors
        <select
            class="control h-7 w-auto py-0 text-xs"
            aria-label="Vector colors"
            value={ui.fieldVectorColormap}
            onchange={(event) => {
                const id = event.currentTarget.value;
                if (isVectorColormap(id)) ui.fieldVectorColormap = id;
            }}>
            {#each Object.entries(vectorColormaps) as [id, map] (id)}
                <option value={id}>{map.name}</option>
            {/each}
        </select>
    </label>
{/snippet}

{#snippet colormapPicker(kind: ColormapKind)}
    <label
        class="flex items-center gap-1.5"
        title={kind === 'diverging'
            ? 'Colors of signed values, about zero'
            : 'Colors of magnitudes, from zero'}>
        Colors
        <select
            class="control h-7 w-auto py-0 text-xs"
            aria-label="Field colors"
            value={ui.fieldColormap(kind)}
            onchange={(event) =>
                ui.setFieldColormap(kind, event.currentTarget.value as ColormapId)}>
            <!-- Either kind fits a map; the one of its values comes first. -->
            {#each kind === 'diverging' ? kindsDiverging : kindsSequential as group (group)}
                <optgroup label={group === 'diverging' ? 'Diverging' : 'Sequential'}>
                    {#each colormapsOf(group) as [id, name] (id)}
                        <option value={id}>{name}</option>
                    {/each}
                </optgroup>
            {/each}
        </select>
    </label>
{/snippet}

{#snippet scaleControls(diverging: boolean, unit: string)}
    <!-- One scale for all that is shown: planes, isosurfaces, fog and arrows. Arrows show a
    magnitude, so they take dB beside a signed plane, which stays linear. -->
    {@const free = (!diverging || !!arrowOptions) && !vectorShown}
    <label
        class="flex items-center gap-1.5"
        title={free
            ? 'Linear, or dB under the top of the range, which shows weak fields beside strong ones: for everything shown, arrows, isosurfaces and fog too' +
              (diverging ? '; signed values on planes stay linear' : '')
            : 'Signed values show on a linear scale; dB is for magnitudes'}>
        Scale
        <select
            class="control h-7 w-auto py-0 text-xs"
            aria-label="Color scale"
            disabled={!free}
            value={ui.fieldDb && free ? 'db' : 'linear'}
            onchange={(event) => (ui.fieldDb = event.currentTarget.value === 'db')}>
            <option value="linear">Linear</option>
            <option value="db">dB</option>
        </select>
    </label>
    {#if ui.fieldDb && free}
        <label class="flex items-center gap-1.5" title="The lowest level told apart">
            Floor
            <input
                type="number"
                class="control h-7 w-16 py-0 text-xs"
                aria-label="dB floor"
                step="10"
                max="-1"
                min="-200"
                value={ui.fieldDbFloor}
                onchange={(event) => {
                    const floor = event.currentTarget.valueAsNumber;
                    if (floor < 0 && floor >= -200) ui.fieldDbFloor = floor;
                    event.currentTarget.value = String(ui.fieldDbFloor);
                }} />
            dB
        </label>
    {/if}
    {#if !diverging && !ui.fieldDb && !vectorShown}
        <label
            class="flex items-center gap-1.5"
            title="Fix the bottom of the color range; weaker values take the bottom color. Empty: zero">
            Min
            <input
                type="number"
                class="control h-7 w-20 py-0 text-xs"
                aria-label="Bottom of the color range"
                placeholder="0"
                min="0"
                value={clampBottom ?? ''}
                onchange={(event) => {
                    const bottom = event.currentTarget.valueAsNumber;
                    clampBottom = Number.isFinite(bottom) && bottom > 0 ? bottom : null;
                    event.currentTarget.value = clampBottom === null ? '' : String(clampBottom);
                }} />
            {unit}
        </label>
    {/if}
    <label
        class="flex items-center gap-1.5"
        title="Fix the top of the color range (0 dB on a dB scale); stronger values take the top color. Empty: the values' own">
        Max
        <input
            type="number"
            class="control h-7 w-20 py-0 text-xs"
            aria-label="Top of the color range"
            placeholder="auto"
            min="0"
            value={clampTop ?? ''}
            onchange={(event) => {
                const top = event.currentTarget.valueAsNumber;
                clampTop = Number.isFinite(top) && top > 0 ? top : null;
                event.currentTarget.value = clampTop === null ? '' : String(clampTop);
            }} />
        {unit}
    </label>
{/snippet}

{#snippet phaseFrameControls(period: number, phase: number, compact = false)}
    <div class={['flex flex-wrap items-center gap-3 text-xs', !compact && 'text-muted']}>
        <select
            class="control h-7 w-auto py-0 text-xs"
            aria-label="Frames per period"
            title="Frames per period"
            value={ui.phaseFrames}
            onchange={(event) => setPhaseFrames(Number(event.currentTarget.value))}>
            {#each phaseCounts.includes(ui.phaseFrames) ? phaseCounts : [...phaseCounts, ui.phaseFrames].sort((a, b) => a - b) as count (count)}
                <option value={count}>{count} frames</option>
            {/each}
        </select>
        {#if compact}
            <div class="flex gap-0.5" role="group" aria-label="Instants">
                {#each [['Re', 0], ['Im', 270]] as const as [label, degrees] (label)}
                    {@const on = !playerPlaying && phase === degrees}
                    <button
                        type="button"
                        class={[
                            'rounded px-1.5 py-0.5',
                            on ? 'bg-accent-soft text-accent' : 'text-muted hover:bg-hover'
                        ]}
                        aria-pressed={on}
                        title={label === 'Re'
                            ? 'The real part: the field at φ = 0°'
                            : 'The imaginary part: the field at φ = −90° (270°)'}
                        onclick={() => {
                            playerPlaying = false;
                            phaseFrame = phaseFrameAt(degrees);
                        }}>
                        {label}
                    </button>
                {/each}
            </div>
        {/if}
        <span class="tabular-nums" title="The instant within one period">
            t = {formatValue(((phase / 360) * period) / units.time.scale)}
            {#if compact}
                / {formatValue(period / units.time.scale)} {units.time.name}
            {:else}
                {units.time.name} of a period of {formatValue(period / units.time.scale)}
                {units.time.name}
            {/if}
        </span>
    </div>
{/snippet}

{#snippet isolineControls()}
    {@const setting = ui.fieldIsolines}
    <div class="flex items-center gap-1.5" role="group" aria-label="Isolines">
        <label
            class="flex items-center gap-1.5"
            title="Lines of equal value, evenly spaced inside the color scale">
            <input
                type="checkbox"
                class="accent-(--c-accent)"
                checked={setting.show}
                onchange={(event) =>
                    (ui.fieldIsolines = { ...setting, show: event.currentTarget.checked })} />
            Isolines
        </label>
        <select
            class="control h-7 w-auto py-0 text-xs"
            aria-label="How many isolines"
            disabled={!setting.show}
            value={setting.count}
            onchange={(event) =>
                (ui.fieldIsolines = { ...setting, count: Number(event.currentTarget.value) })}>
            {#each [3, 5, 9, 15, 19] as n (n)}
                <option value={n}>{n} levels</option>
            {/each}
        </select>
    </div>
{/snippet}

{#snippet smoothControl()}
    <label
        class="flex items-center gap-1.5"
        title="Blend between grid points, or show each point's value over its cell">
        <input
            type="checkbox"
            class="accent-(--c-accent)"
            checked={ui.fieldSmooth}
            onchange={(event) => (ui.fieldSmooth = event.currentTarget.checked)} />
        Interpolate
    </label>
{/snippet}

{#snippet structureControls()}
    <div class="flex items-center gap-3">
        <label class="flex items-center gap-1.5" title="Draw the project's geometry over the field">
            <input
                type="checkbox"
                class="accent-(--c-accent)"
                checked={ui.structure.show}
                onchange={(event) =>
                    (ui.structure = { ...ui.structure, show: event.currentTarget.checked })} />
            Structure
        </label>
        <label
            class={['flex items-center gap-1.5', !ui.structure.show && 'opacity-40']}
            title="How opaque the geometry's fill is; its outlines always show">
            Fill
            <input
                type="range"
                class="w-24 accent-(--c-accent)"
                min="0"
                max="1"
                step="0.05"
                disabled={!ui.structure.show}
                value={ui.structure.opacity}
                oninput={(event) =>
                    (ui.structure = {
                        ...ui.structure,
                        opacity: event.currentTarget.valueAsNumber
                    })} />
            <span class="w-8 tabular-nums">{Math.round(ui.structure.opacity * 100)} %</span>
        </label>
    </div>
{/snippet}

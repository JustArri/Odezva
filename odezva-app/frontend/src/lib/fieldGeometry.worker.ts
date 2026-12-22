/// <reference lib="webworker" />
// Field lines and isosurfaces off the page's thread, so a field plays while they are made.
import { colormapColor } from '$lib/colormaps';
import { isosurfaceMesh, vertexNormals } from '$lib/isosurface';
import {
    streamGeometry,
    type FieldValue,
    type GeometryRequest,
    type Volume
} from '$lib/fieldGeometry';
import { mapValues, phaseValues } from '$lib/fieldMap';
import type { NpyArray } from '$lib/api/npy';
import { streamlines } from '$lib/streamlines';

/** The volumes field lines are traced in, the latest few. */
const volumes = new Map<number, Volume>();
const KEPT = 2;

self.onmessage = ({ data: request }: MessageEvent<GeometryRequest>) => {
    if (request.kind === 'volume') {
        volumes.delete(request.id);
        volumes.set(request.id, request.volume);
        for (const old of volumes.keys()) if (volumes.size > KEPT) volumes.delete(old);
        return;
    }
    if (request.kind === 'streams') {
        const volume = volumes.get(request.volume);
        if (!volume) {
            self.postMessage({ id: request.id, missing: true });
            return;
        }
        const angle = (request.phase * Math.PI) / 180;
        const [cos, sin] = [Math.cos(angle), Math.sin(angle)];
        const value = [0, 0, 0] as [number, number, number];
        const fields = volume.fields;
        const at = (node: number) => {
            for (let c = 0; c < 3; c++) {
                const field = fields[c];
                value[c] = !field
                    ? 0
                    : field.complex
                      ? field.data[2 * node] * cos - field.data[2 * node + 1] * sin
                      : field.data[node];
            }
            return value;
        };
        const skip = volume.skip;
        const fill = (out: Float64Array) => {
            for (let c = 0; c < 3; c++) {
                const field = fields[c];
                if (!field) continue;
                const data = field.data;
                const n = out.length / 3;
                if (field.complex)
                    for (let node = 0; node < n; node++)
                        out[3 * node + c] = data[2 * node] * cos - data[2 * node + 1] * sin;
                else for (let node = 0; node < n; node++) out[3 * node + c] = data[node];
            }
        };
        const lines = streamlines(
            {
                x: volume.x,
                y: volume.y,
                z: volume.z,
                at,
                fill,
                skip: skip ? (n) => skip[n] === 1 : undefined
            },
            { count: request.count }
        );
        const geometry = streamGeometry(lines, (t) =>
            colormapColor(t, request.colormap, request.dark)
        );
        self.postMessage({ id: request.id, streams: geometry }, [
            geometry.positions.buffer,
            geometry.colors.buffer
        ]);
        return;
    }
    let grid: { x: Float64Array; y: Float64Array; z: Float64Array };
    let values: Float64Array;
    let skip: Uint8Array | null;
    if (request.kind === 'isoField') {
        const volume = volumes.get(request.volume);
        if (!volume) {
            self.postMessage({ id: request.id, missing: true });
            return;
        }
        grid = volume;
        values = valuesOf(volume, request.value);
        skip = volume.skip;
    } else ({ grid, values, skip } = request);
    const surfaces = request.levels.map((level) => {
        const surface = isosurfaceMesh(
            { ...grid, values, skip: skip ? (n) => skip[n] === 1 : undefined },
            level
        );
        return { ...surface, normals: vertexNormals(surface) };
    });
    self.postMessage(
        { id: request.id, surfaces },
        surfaces.flatMap((s) => [s.positions.buffer, s.index.buffer, s.normals.buffer])
    );
};

/** The value an isosurface follows at each of a volume's nodes, as the map shows it. */
function valuesOf(volume: Volume, value: FieldValue): Float64Array {
    const fields: Partial<Record<'x' | 'y' | 'z', NpyArray>> = {};
    (['x', 'y', 'z'] as const).forEach((c, i) => {
        const field = volume.fields[i];
        if (field) fields[c] = field as unknown as NpyArray;
    });
    const values =
        value.part === 'phase'
            ? phaseValues(fields, value.component, value.phase)
            : mapValues(fields, value.component, value.part);
    if (value.db) {
        const { reference, floor } = value.db;
        for (let i = 0; i < values.length; i++)
            if (!Number.isNaN(values[i]))
                values[i] = Math.max(
                    20 * Math.log10(Math.abs(values[i]) / (reference || 1)),
                    floor
                );
    }
    return values;
}

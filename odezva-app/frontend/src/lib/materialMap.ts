import * as editor from '$lib/generated/editor/api';
import * as runtime from '$lib/generated/runtime/api';
import type { MaterialMap } from '$lib/generated/editor/models';
import { ok } from '$lib/api/fetch';

/** What a map is asked for: the span in the project's time unit, and frames. */
export type MapQuery = { start?: number; end?: number; frames?: number };

/** A material map ready to draw: one image per frame, one pixel high. */
export type MapFrames = {
    revision: number;
    /** The frames' times, s; null when no color depends on `$t`. */
    times: number[] | null;
    frames: HTMLCanvasElement[];
    /** The extent the images stretch over, m. */
    start: number;
    end: number;
};

/** The material map of a project's last built model. */
export async function loadMap(projectId: string, query: MapQuery): Promise<MapFrames> {
    return decode(ok(await editor.map(projectId, query)).data);
}

/** The material map of the project snapshot a job ran. */
export async function loadJobMap(jobId: string, query: MapQuery): Promise<MapFrames> {
    return decode(ok(await runtime.materialMap(jobId, query)).data as MaterialMap);
}

/** The frame nearest to `time`, s. */
export function frameAt(map: MapFrames, time: number): HTMLCanvasElement {
    const times = map.times;
    if (!times || times.length < 2) return map.frames[0];
    const [first, last] = [times[0], times[times.length - 1]];
    const index = Math.round(((time - first) / (last - first)) * (times.length - 1));
    return map.frames[Math.min(Math.max(index, 0), map.frames.length - 1)];
}

function decode(data: MaterialMap): MapFrames {
    const binary = atob(data.colors);
    const bytes = new Uint8ClampedArray(binary.length);
    for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);

    const points = data.materials.length;
    const count = Math.max(1, data.times?.length ?? 1);
    const frames = [];
    for (let frame = 0; frame < count; frame++) {
        const canvas = document.createElement('canvas');
        canvas.width = points;
        canvas.height = 1;
        const pixels = bytes.slice(frame * points * 4, (frame + 1) * points * 4);
        canvas.getContext('2d')!.putImageData(new ImageData(pixels, points, 1), 0, 0);
        frames.push(canvas);
    }

    // Sample points are cell centers of a uniform grid.
    const grid = data.grid;
    const values = grid.type === 'rectilinear' ? grid.z : undefined;
    const z = values?.dtype === 'real' ? values.values : undefined;
    const step = z && z.length > 1 ? z[1] - z[0] : 0;
    return {
        revision: data.revision,
        times: data.times ?? null,
        frames,
        start: z ? z[0] - step / 2 : 0,
        end: z ? z[z.length - 1] + step / 2 : 0
    };
}

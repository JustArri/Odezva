import * as api from '$lib/generated/editor/api';
import { ok } from '$lib/api/fetch';

/** A material map ready to draw: one image per frame, as data URLs. */
export type MapFrames = {
    revision: number;
    /** The frames' times, s; null when no colour depends on `$t`. */
    times: number[] | null;
    frames: string[];
};

/**
 * Fetches the model's material map and turns each frame into an image one
 * pixel high, to stretch over the domain. `start` and `end` are the preview
 * span in the project's time unit; the editor picks one when they are absent.
 */
export async function loadMap(
    projectId: string,
    span: { start?: number; end?: number }
): Promise<MapFrames> {
    const { data } = ok(await api.map(projectId, span));
    const binary = atob(data.colors);
    const bytes = new Uint8ClampedArray(binary.length);
    for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);

    const points = data.materials.length;
    const count = Math.max(1, data.times?.length ?? 1);
    const canvas = document.createElement('canvas');
    canvas.width = points;
    canvas.height = 1;
    const context = canvas.getContext('2d')!;
    const frames = [];
    for (let frame = 0; frame < count; frame++) {
        const pixels = bytes.subarray(frame * points * 4, (frame + 1) * points * 4);
        context.putImageData(new ImageData(new Uint8ClampedArray(pixels), points, 1), 0, 0);
        frames.push(canvas.toDataURL());
    }
    return { revision: data.revision, times: data.times ?? null, frames };
}

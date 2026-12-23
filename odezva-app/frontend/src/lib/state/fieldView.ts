// How each project's field results were last looked at, so switching from
// one result to another of the same kind keeps the view: the camera, the
// cutting plane, the 3D planes and what the map shows. Kept for the
// session; positions in project units, so a different grid takes the
// nearest node.
import type { SavedView } from '$lib/viewCamera';

type Axis3 = 'x' | 'y' | 'z';

export type FieldViewMemory = {
    camera: SavedView | null;
    normal: Axis3 | null;
    /** The cutting plane's position along `normal`. */
    at: number | null;
    planes: Record<Axis3, { on: boolean | null; at: number | null }>;
    component: 'x' | 'y' | 'z' | null;
    mapComponent: 'x' | 'y' | 'z' | 'magnitude' | 'vector' | null;
    fieldTime: 'instant' | 'peak' | 'rms';
};

const memory = new Map<string, FieldViewMemory>();

/** The view last kept under `key`, if any. */
export const recallFieldView = (key: string): FieldViewMemory | null => memory.get(key) ?? null;

/** Keeps `view` under `key`, over what was there. */
export function keepFieldView(key: string, view: Partial<FieldViewMemory>) {
    const old = memory.get(key);
    memory.set(key, {
        camera: null,
        normal: null,
        at: null,
        planes: {
            x: { on: null, at: null },
            y: { on: null, at: null },
            z: { on: null, at: null }
        },
        component: null,
        mapComponent: null,
        fieldTime: 'instant',
        ...old,
        ...view
    });
}

/** The index of the node in `nodes` nearest `at`. */
export function nearestNode(nodes: ArrayLike<number>, at: number): number {
    let best = 0;
    for (let k = 1; k < nodes.length; k++) {
        if (Math.abs(nodes[k] - at) < Math.abs(nodes[best] - at)) best = k;
    }
    return best;
}

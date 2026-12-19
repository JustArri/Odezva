/** Triangle meshes as the GUI shows them: what needs no fetching. */

import type { MeshView, NodeInfo, ProjectDetails } from '$lib/generated/editor/models';
import { constant } from '$lib/geometry';
import { formatNumber } from '$lib/units';
import { nodeMaps } from '$lib/conductors';
import { apply3, type Box3, type Vec3 } from '$lib/solids';

export type MeshInfo = Extract<NodeInfo, { kind: 'mesh' }>;

export const isMesh = (node: NodeInfo): node is MeshInfo => node.kind === 'mesh';

type MeshViews = (details: ProjectDetails, node: MeshInfo) => MeshView | null;
let meshView: MeshViews = () => null;

/** Where meshes' triangles come from: the GUI's fetched ones. */
export function useMeshViews(views: MeshViews) {
    meshView = views;
}

/** The boxes around the enabled meshes' copies where they are, once their triangles are fetched. */
export function meshBoxes(details: ProjectDetails): Box3[] {
    const boxes: Box3[] = [];
    for (const node of details.geometry.filter(isMesh)) {
        const view = meshView(details, node);
        const scale = meshScale(node);
        if (!view || scale == null || !node.enabled || !view.vertices.length) continue;
        const low = [Infinity, Infinity, Infinity];
        const high = [-Infinity, -Infinity, -Infinity];
        for (let k = 0; k < view.vertices.length; k++) {
            low[k % 3] = Math.min(low[k % 3], view.vertices[k] * scale);
            high[k % 3] = Math.max(high[k % 3], view.vertices[k] * scale);
        }
        for (const map of nodeMaps(details, node)) {
            const corners = [0, 1, 2, 3, 4, 5, 6, 7].map((c) =>
                apply3(map, [0, 1, 2].map((i) => ((c >> i) & 1 ? high[i] : low[i])) as Vec3)
            );
            boxes.push({
                min: [0, 1, 2].map((i) => Math.min(...corners.map((p) => p[i]))) as Vec3,
                max: [0, 1, 2].map((i) => Math.max(...corners.map((p) => p[i]))) as Vec3
            });
        }
    }
    return boxes;
}

/** A mesh's length units per unit of its file; null while not a number. */
export const meshScale = (node: MeshInfo): number | null =>
    node.scale ? constant(node.scale.value) : 1;

/** A line on a mesh: its file, triangles and size. */
export function meshSummary(view: MeshView | null, node: MeshInfo, unit: string): string {
    if (!view) return 'reading…';
    const scale = meshScale(node) ?? 1;
    const size = [0, 1, 2].map((axis) => {
        let [low, high] = [Infinity, -Infinity];
        for (let k = axis; k < view.vertices.length; k += 3) {
            low = Math.min(low, view.vertices[k]);
            high = Math.max(high, view.vertices[k]);
        }
        return formatNumber((high - low) * scale);
    });
    const open = view.closed ? '' : ' · not closed';
    return `${view.name} · ${view.triangles.length / 3} triangles · ${size.join(' × ')} ${unit}${open}`;
}

/** Reads an STL file the user picks, as base64. */
export function pickMeshFile(): Promise<{ name: string; base64: string } | null> {
    return new Promise((resolve) => {
        const input = document.createElement('input');
        input.type = 'file';
        input.accept = '.stl';
        input.onchange = async () => {
            const file = input.files?.[0];
            if (!file) return resolve(null);
            const bytes = new Uint8Array(await file.arrayBuffer());
            let binary = '';
            for (let k = 0; k < bytes.length; k += 0x8000) {
                binary += String.fromCharCode(...bytes.subarray(k, k + 0x8000));
            }
            resolve({ name: file.name, base64: btoa(binary) });
        };
        input.oncancel = () => resolve(null);
        input.click();
    });
}

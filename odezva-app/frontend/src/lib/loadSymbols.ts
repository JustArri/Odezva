// Lumped elements and discrete sources in 3D: each device's schematic glyph
// at the edge the solver puts it on, along its path's direction.
import * as THREE from 'three';
import type {
    CircuitExprInfo,
    ExprInfo,
    ModeExprInfo,
    PointExprInfo,
    ProjectDetails
} from '$lib/generated/editor/models';
import { copiersOf, holderWorld3, worldCopies } from '$lib/copies';
import { compose3, IDENTITY3, type Affine3 } from '$lib/solids';
import { constant } from '$lib/geometry';
import { glyph, type GlyphPoint } from '$lib/schematic';

/** Whether an angle of 0° or 180° is 180°: pointing from `end` to `position`. */
export const reversed = (angle: ExprInfo | null | undefined) =>
    angle != null && Math.abs((constant(angle.value) ?? 0) - 180) < 1;

/**
 * What a device is, for its glyph. `reverse`: it points from `end` to
 * `position`. A circuit block's pin, node 1, is at `position`, or at `end`
 * when reversed; a Touchstone block, a one-port, has no direction.
 */
export type SymbolKind =
    | { type: 'rlc'; parts: ('r' | 'l' | 'c')[]; parallel: boolean }
    | { type: 'diode'; reverse: boolean }
    | { type: 'block'; reverse?: boolean }
    | { type: 'voltage'; reverse: boolean }
    | { type: 'current'; reverse: boolean }
    | { type: 'port'; reverse: boolean };

/** Elements' color in 3D; sources and ports take their glyph's. */
const ELEMENT_COLOR = 0xe6c35c;

/** An element's circuit as a glyph. */
export function circuitSymbol(circuit: CircuitExprInfo): SymbolKind {
    if (circuit.type === 'rlc') {
        const parts = (['r', 'l', 'c'] as const).filter(
            (part) =>
                circuit[({ r: 'resistance', l: 'inductance', c: 'capacitance' } as const)[part]] !=
                null
        );
        return {
            type: 'rlc',
            parts: parts.length ? [...parts] : ['r'],
            parallel: circuit.topology === 'parallel'
        };
    }
    if (circuit.type === 'diode') return { type: 'diode', reverse: reversed(circuit.angle) };
    if (circuit.type === 'netlist') return { type: 'block', reverse: reversed(circuit.angle) };
    return { type: 'block' };
}

/** A port mode's polarization angle, where it has one: a TEM mode's. */
const portAngle = (mode: ModeExprInfo | undefined) =>
    mode && 'polarization' in mode ? mode.polarization.angle : null;

/** A lumped element or discrete source, as the views draw it. */
export type Load = {
    section: 'elements' | 'excitations';
    id: number;
    name: string;
    position: PointExprInfo;
    end?: PointExprInfo | null;
    kind: SymbolKind;
    /** Where each copy of it is: one map a copy, the first the identity. */
    copies: Affine3[];
};

/** Where the copy nodes holding `parent` put what sits in it: one map each copy. */
function copyMaps(details: ProjectDetails, parent: unknown, excitation: boolean): Affine3[] {
    let maps: Affine3[] = [IDENTITY3];
    for (const copier of copiersOf(details, parent as number | null, excitation)) {
        const copies = worldCopies(copier, holderWorld3(details, copier.id));
        if (!copies) continue;
        maps = maps.flatMap((outer) => copies.map(({ map }) => compose3(outer, map)));
    }
    return maps;
}

/** Every lumped element and discrete port, voltage source and current source. */
export function loadsOf(details: ProjectDetails): Load[] {
    // A multiport block draws each port's path, the first at `position`.
    const loads: Load[] = details.elements.flatMap((element) => {
        const kind = circuitSymbol(element.circuit);
        const copies = copyMaps(details, element.parent, false);
        const paths = [{ position: element.position, end: element.end }, ...(element.ports ?? [])];
        return paths.map(({ position, end }) => ({
            section: 'elements' as const,
            id: element.id,
            name: element.name,
            position,
            end,
            kind,
            copies
        }));
    });
    for (const excitation of details.excitations) {
        const kind = excitation.kind;
        if (
            kind.type !== 'discrete_port' &&
            kind.type !== 'voltage_source' &&
            kind.type !== 'current_source'
        )
            continue;
        loads.push({
            section: 'excitations',
            id: excitation.id,
            name: excitation.name,
            position: kind.position,
            end: kind.end,
            kind:
                kind.type === 'discrete_port'
                    ? { type: 'port', reverse: reversed(portAngle(kind.modes[0])) }
                    : {
                          type: kind.type === 'voltage_source' ? 'voltage' : 'current',
                          reverse: reversed(kind.polarization.angle)
                      },
            copies: copyMaps(details, excitation.parent, true)
        });
    }
    return loads;
}

/**
 * Where a path from `start` along x, then y, then z to `end` puts its
 * device: the path's points, its middle, and the direction and room of the
 * straight run holding the middle.
 */
export function devicePlace(start: THREE.Vector3, end: THREE.Vector3) {
    const points = [
        start,
        new THREE.Vector3(end.x, start.y, start.z),
        new THREE.Vector3(end.x, end.y, start.z),
        end
    ].filter((point, k, all) => k === 0 || point.distanceTo(all[k - 1]) > 0);
    const lengths = points.slice(1).map((point, k) => point.distanceTo(points[k]));
    const total = lengths.reduce((a, b) => a + b, 0);
    let rest = total / 2;
    for (let k = 0; k < lengths.length; k++) {
        if (rest <= lengths[k] + 1e-12) {
            const direction = points[k + 1].clone().sub(points[k]).normalize();
            const middle = points[k].clone().addScaledVector(direction, rest);
            const room = 2 * Math.min(rest, lengths[k] - rest);
            return { points, middle, direction, total, room };
        }
        rest -= lengths[k];
    }
    return { points, middle: start.clone(), direction: new THREE.Vector3(0, 0, 1), total, room: 0 };
}

/** The color a device's glyph and terminals take. */
export const symbolColor = (kind: SymbolKind): THREE.ColorRepresentation =>
    glyph(kind).color ?? ELEMENT_COLOR;

/**
 * The parts of a path outside its glyph, `half` either side of its middle:
 * from the start to the glyph and from the glyph to the end, so no line runs
 * through the glyph. A glyph longer than the path leaves none.
 */
export function pathBeside(points: THREE.Vector3[], half: number): THREE.Vector3[][] {
    const lengths = points.slice(1).map((point, k) => point.distanceTo(points[k]));
    const total = lengths.reduce((a, b) => a + b, 0);
    /** The path between distances `from` and `to` along it. */
    const between = (from: number, to: number) => {
        const out: THREE.Vector3[] = [];
        let walked = 0;
        lengths.forEach((length, k) => {
            const [a, b] = [Math.max(from, walked), Math.min(to, walked + length)];
            if (b > a && length > 0) {
                const at = (d: number) =>
                    points[k].clone().lerp(points[k + 1], (d - walked) / length);
                if (!out.length) out.push(at(a));
                out.push(at(b));
            }
            walked += length;
        });
        return out;
    };
    return [between(0, total / 2 - half), between(total / 2 + half, total)].filter(
        (part) => part.length > 1
    );
}

/** How long a device's glyph is, in the path's units: half the path where its run has room. */
export function glyphLength(place: ReturnType<typeof devicePlace>): number {
    const length = Math.min(place.total * 0.5, place.room * 0.9);
    return length < place.total * 0.2 ? place.total * 0.3 : length;
}

// Devices draw in front of the geometry, so ones inside solids show, and
// flat in one color, as an icon: the glyph faces the camera, and its
// strokes' far sides drawn over their near ones then cannot show.
// They join the see-through pass, which three.js draws after the opaque one,
// so see-through solids drawn later do not wash them out.
const material = (color: THREE.ColorRepresentation) =>
    new THREE.MeshBasicMaterial({
        color,
        side: THREE.DoubleSide,
        depthTest: false,
        transparent: true
    });

/**
 * The glyph of `kind` in the group's x–y plane, along y (its x across),
 * `length` long: strokes as tubes, fills as thin plates.
 */
function shape(kind: SymbolKind, length: number): THREE.Group {
    const drawn = glyph(kind);
    const color = symbolColor(kind);
    const r = length * 0.016;
    const at = ([x, y]: GlyphPoint) => new THREE.Vector3(y * length, x * length, 0);
    const group = new THREE.Group();
    for (const line of drawn.lines) {
        const path = new THREE.CurvePath<THREE.Vector3>();
        for (let k = 1; k < line.length; k++) {
            path.add(new THREE.LineCurve3(at(line[k - 1]), at(line[k])));
        }
        // Corners stay sharp with a few samples a segment; arcs come sampled.
        const segments = (line.length - 1) * (line.length > 12 ? 1 : 6);
        group.add(
            new THREE.Mesh(new THREE.TubeGeometry(path, segments, r, 6, false), material(color))
        );
        // A closed outline joins where it starts too.
        const [first, last] = [line[0], line[line.length - 1]];
        const closed = first[0] === last[0] && first[1] === last[1];
        for (const corner of closed ? line.slice(0, -1) : line.slice(1, -1)) {
            const joint = new THREE.Mesh(new THREE.SphereGeometry(r, 8, 6), material(color));
            joint.position.copy(at(corner));
            group.add(joint);
        }
    }
    for (const fill of drawn.fills) {
        const outline = new THREE.Shape(
            fill.map((point) => new THREE.Vector2(at(point).x, at(point).y))
        );
        const plate = new THREE.ExtrudeGeometry(outline, { depth: 2 * r, bevelEnabled: false });
        plate.translate(0, 0, -r);
        group.add(new THREE.Mesh(plate, material(color)));
    }
    group.traverse((object) => (object.renderOrder = 2));
    return group;
}

/**
 * A device's symbol at the middle of its path from `start` to `end`,
 * along the run that holds it: as long as half the path where the run
 * has room. It turns about the run to face the camera ([`keepVisible`]).
 */
export function loadSymbol(
    kind: SymbolKind,
    start: THREE.Vector3,
    end: THREE.Vector3
): THREE.Group | null {
    const place = devicePlace(start, end);
    if (!(place.total > 0)) return null;
    const length = glyphLength(place);
    const symbol = shape(kind, length);
    symbol.quaternion.setFromUnitVectors(new THREE.Vector3(0, 1, 0), place.direction);
    symbol.position.copy(place.middle);
    symbol.userData.length = length;
    symbol.userData.axis = place.direction.clone();
    return symbol;
}

/**
 * The path beside a glyph, as two lines, which `keepVisible` cuts back as
 * the glyph grows: `points` the whole path, `scale` the glyph's last.
 */
export type LeadLines = { lines: THREE.Line[]; points: THREE.Vector3[]; scale: number };

/**
 * The path of `symbol`'s device from its `points`, as lines in `material`
 * that stop at the glyph and follow its size.
 */
export function leadLines(
    symbol: THREE.Object3D,
    points: THREE.Vector3[],
    material: THREE.LineBasicMaterial
): THREE.Line[] {
    const lines = [0, 1].map(() => new THREE.Line(new THREE.BufferGeometry(), material));
    const leads: LeadLines = { lines, points, scale: 0 };
    symbol.userData.leads = leads;
    return lines;
}

/** The fewest pixels a symbol is long on screen: a small device grows to it. */
const SHOWN = 44;

/** Pixels across a terminal's dot. */
const TERMINAL = 7;

/**
 * A terminal, where a device's path starts or ends: a dot of a fixed size
 * on screen, in front of everything ([`keepVisible`]).
 */
export function terminal(at: THREE.Vector3, color: THREE.ColorRepresentation): THREE.Mesh {
    const dot = new THREE.Mesh(
        new THREE.SphereGeometry(0.5, 16, 12),
        new THREE.MeshBasicMaterial({ color, depthTest: false, transparent: true })
    );
    dot.position.copy(at);
    dot.renderOrder = 3;
    dot.userData.pixels = TERMINAL;
    return dot;
}

/**
 * Sizes and turns `symbols` for `camera`, `height` the view's in pixels:
 * a glyph turns about its axis to face the camera, and grows where it would
 * be shorter on screen than `SHOWN` pixels; a terminal keeps its pixels.
 */
export function keepVisible(symbols: THREE.Object3D[], camera: THREE.Camera, height: number) {
    if (!(height > 0)) return;
    const toCamera = new THREE.Vector3();
    for (const symbol of symbols) {
        // World units a pixel spans where the symbol is.
        const perPixel =
            camera instanceof THREE.OrthographicCamera
                ? (camera.top - camera.bottom) / camera.zoom / height
                : camera instanceof THREE.PerspectiveCamera
                  ? (2 *
                        camera.position.distanceTo(symbol.position) *
                        Math.tan((camera.fov * Math.PI) / 360)) /
                    height
                  : 0;
        const pixels = symbol.userData.pixels as number | undefined;
        if (pixels) {
            symbol.scale.setScalar(pixels * perPixel || 1);
            continue;
        }
        const length = symbol.userData.length as number | undefined;
        if (!length) continue;
        const scale = Math.max(1, (SHOWN * perPixel) / length);
        symbol.scale.setScalar(scale);
        const leads = symbol.userData.leads as LeadLines | undefined;
        if (leads && Math.abs(scale - leads.scale) > leads.scale * 0.01) {
            leads.scale = scale;
            const parts = pathBeside(leads.points, (length * scale) / 2);
            leads.lines.forEach((line, k) => {
                line.geometry.setFromPoints(parts[k] ?? []);
                line.visible = !!parts[k];
            });
        }
        const axis = symbol.userData.axis as THREE.Vector3 | undefined;
        if (!axis) continue;
        if (camera instanceof THREE.OrthographicCamera) camera.getWorldDirection(toCamera).negate();
        else toCamera.copy(camera.position).sub(symbol.position);
        // The glyph's plane holds the axis and faces the camera as far as it can.
        const normal = toCamera.addScaledVector(axis, -toCamera.dot(axis));
        if (normal.lengthSq() < 1e-12) continue;
        normal.normalize();
        const across = new THREE.Vector3().crossVectors(axis, normal);
        symbol.quaternion.setFromRotationMatrix(
            new THREE.Matrix4().makeBasis(across, axis, normal)
        );
    }
}

/** Every mesh of `group` in `color`, as the selection shows. */
export function tint(group: THREE.Object3D, color: THREE.Color) {
    group.traverse((object) => {
        if (object instanceof THREE.Mesh) {
            (object.material as THREE.MeshBasicMaterial).color.copy(color);
        }
    });
}

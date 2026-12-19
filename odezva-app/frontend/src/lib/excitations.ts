import type {
    Axis,
    ExcitationKindExprInfo,
    ExpressionValue,
    Face,
    ModeExprInfo,
    PointExprInfo,
    PortRegionExprInfo,
    ProjectDetails,
    SpanExprInfo,
    System
} from '$lib/generated/editor/models';
import type { Terminal } from '$lib/generated/runtime/models';
import { constant } from '$lib/geometry';
import { copyNumberName } from '$lib/copies';
import type { Vec3 } from '$lib/integrals';

export const faces: Record<Face, string> = {
    x_min: 'x min',
    x_max: 'x max',
    y_min: 'y min',
    y_max: 'y max',
    z_min: 'z min',
    z_max: 'z max'
};

/** The two systems of 2D fields, as the GUI names them. */
export const systems: Record<System, string> = {
    te_y: 'E along y',
    tm_y: 'E in the plane'
};

/**
 * A port mode for summaries: `90°` for TEM, `E along y 2` for a 2D
 * eigenmode, `mode 2` for a 3D one.
 */
export function modeText(mode: ModeExprInfo): string {
    if (mode.type === 'tem') return angleText(mode.polarization.angle);
    return mode.system ? `${systems[mode.system]} ${mode.number}` : `mode ${mode.number}`;
}

/** Whether a port's region is a 2D stretch along its face. */
export const isSpan = (region: PortRegionExprInfo): region is SpanExprInfo => 'start' in region;

/** A face's two tangent axes in 3D, the first then the second. */
export const faceTangents: Record<Face, [Axis, Axis]> = {
    x_min: ['y', 'z'],
    x_max: ['y', 'z'],
    y_min: ['z', 'x'],
    y_max: ['z', 'x'],
    z_min: ['x', 'y'],
    z_max: ['x', 'y']
};

/** An angle field's value: editor fields are in project units, degrees for angles. */
const degrees = (value: ExpressionValue): number | null =>
    value.kind === 'value' ? value.value : null;

const rounded = (value: number) => Number(value.toFixed(6)).toString();

/** An angle field for summaries: `90°`, or its expression when it has no value. */
export function angleText(info: { expression: string; value: ExpressionValue }): string {
    const value = degrees(info.value);
    return value == null ? info.expression : `${rounded(value)}°`;
}

/** The face a plane wave enters through: z min for θ = 0, z max for θ = 180°. */
export function waveFace(kind: ExcitationKindExprInfo & { type: 'plane_wave' }): Face {
    const theta = degrees(kind.direction.theta.value);
    return theta != null && Math.abs(theta - 180) < 1e-6 ? 'z_max' : 'z_min';
}

/**
 * The unit E of a plane wave, (x, y, z): cos ψ θ̂ + sin ψ φ̂. `null` while an
 * angle has no value.
 */
export function waveField(
    kind: ExcitationKindExprInfo & { type: 'plane_wave' }
): [number, number, number] | null {
    const [theta, phi, psi] = [
        kind.direction.theta.value,
        kind.direction.phi.value,
        kind.polarization.angle.value
    ].map((value) => {
        const angle = degrees(value);
        return angle == null ? null : (angle * Math.PI) / 180;
    });
    if (theta == null || phi == null || psi == null) return null;
    const thetaHat = [
        Math.cos(theta) * Math.cos(phi),
        Math.cos(theta) * Math.sin(phi),
        -Math.sin(theta)
    ];
    const phiHat = [-Math.sin(phi), Math.cos(phi), 0];
    const e = thetaHat.map((value, i) => Math.cos(psi) * value + Math.sin(psi) * phiHat[i]);
    return e.map((value) => (Math.abs(value) < 1e-12 ? 0 : value)) as [number, number, number];
}

/** A short text for a unit vector: `Ex`, `−Ey`, or `(0.87, 0.5) E`. */
export function fieldText([x, y]: [number, number, number]): string {
    if (y === 0) return x > 0 ? 'Ex' : '−Ex';
    if (x === 0) return y > 0 ? 'Ey' : '−Ey';
    return `E along (${rounded(Number(x.toFixed(3)))}, ${rounded(Number(y.toFixed(3)))})`;
}

/**
 * A run's name: the excitation's, with its copy's indices when copied
 * and the mode when its port has several: `port 1`, `feed[2]`,
 * `port 1, mode 2`. `null` terminals are whole-run results.
 */
export function terminalLabel(
    details: ProjectDetails | null | undefined,
    terminal: Terminal | null | undefined,
    /** Names the excitation as a whole, every copy, as a drive with no `copy` does. */
    whole = false
): string {
    if (!terminal) return '';
    const excitation = details?.excitations.find((entry) => entry.id === terminal.excitation);
    const name = !excitation
        ? `excitation ${terminal.excitation}`
        : whole
          ? excitation.name
          : copyNumberName(details, excitation.name, excitation.parent, terminal.copy ?? 0, true);
    const modes = excitation && 'modes' in excitation.kind ? excitation.kind.modes.length : 1;
    return modes > 1 ? `${name}, mode ${terminal.mode + 1}` : name;
}

/** A waveguide port mode's voltage path and current loop, in three coordinates. */
export type PortLine = {
    /** The mode's index in its port. */
    mode: number;
    path: [Vec3, Vec3] | null;
    loop: [Vec3, Vec3] | null;
    /** The face's normal axis, 0 to 2, and +1 on a min face, −1 on a max face. */
    normal: number;
    side: 1 | -1;
};

const AXES = ['x', 'y', 'z'] as const;

/**
 * A waveguide port's paths and loops, for the modes that have one. Points lie on the
 * port's face; a coordinate they leave out or have no value for is the middle of
 * `bounds`, the domain's extent along x, y and z.
 */
export function portLines(kind: ExcitationKindExprInfo, bounds: [number, number][]): PortLine[] {
    if (kind.type !== 'waveguide_port') return [];
    const normal = AXES.indexOf(kind.face[0] as 'x' | 'y' | 'z');
    const side = kind.face.endsWith('min') ? 1 : -1;
    const at = (point: PointExprInfo): Vec3 =>
        [0, 1, 2].map((i) => {
            if (i === normal) return bounds[i][side === 1 ? 0 : 1];
            const info = point[AXES[i]];
            return (info ? constant(info.value) : null) ?? (bounds[i][0] + bounds[i][1]) / 2;
        }) as Vec3;
    return kind.modes.flatMap((mode, index) => {
        const path = mode.voltage
            ? ([at(mode.voltage.position), at(mode.voltage.end)] as [Vec3, Vec3])
            : null;
        const loop = mode.current
            ? ([at(mode.current.min), at(mode.current.max)] as [Vec3, Vec3])
            : null;
        return path || loop ? [{ mode: index, path, loop, normal, side }] : [];
    });
}

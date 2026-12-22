import type {
    Encoding,
    ExcitationInfo,
    MonitorField,
    OutputKindExprInfo,
    ProbeField,
    Units
} from '$lib/generated/runtime/models';
import { frequencyUnits, lengthUnits, timeUnits } from '$lib/units';

export const probeFields: Record<ProbeField, string> = { e: 'E', h: 'H' };
/** A field monitor's precision. */
export const precisions: Record<Encoding, string> = {
    double: 'f64, exact',
    single: 'f32',
    bits16: '16 bits',
    bits12: '12 bits',
    bits8: '8 bits'
};

export const monitorFields: Record<MonitorField, string> = {
    e: 'E',
    h: 'H',
    power_flow: 'Power flow S',
    current_density: 'Current density J',
    electric_energy_density: 'Electric energy density',
    magnetic_energy_density: 'Magnetic energy density',
    power_loss_density: 'Power loss density',
    surface_current: 'Surface current Jₛ',
    surface_charge: 'Surface charge ρₛ'
};

/** Whether a monitor records on conductors' surfaces rather than through the volume. */
export const surfaceFields: ReadonlySet<MonitorField> = new Set([
    'surface_current',
    'surface_charge'
]);

/** The letter of each vector field monitors record, which names its components: Eᵧ, Sₓ. */
export const fieldSymbols: Partial<Record<MonitorField, string>> = {
    e: 'E',
    h: 'H',
    power_flow: 'S',
    current_density: 'J',
    surface_current: 'Jₛ'
};

export interface Parameter {
    label: string;
    value: string;
    /** What the reader should know of it, marked where it shows. */
    warning?: string;
}

type Coordinates = {
    x?: { expression: string } | null;
    y?: { expression: string } | null;
    z?: { expression: string } | null;
};

/** A point's coordinates as written, along the axes it has: `x = 1, z = 2 mm`. */
export function pointText(point: Coordinates, unit: string): string {
    const parts = (['x', 'y', 'z'] as const).flatMap((axis) =>
        point[axis] ? [`${axis} = ${point[axis].expression}`] : []
    );
    return `${parts.join(', ')} ${unit}`;
}

/** A region's span along each axis it has: `x = 0 to 5, z = 1 to 2 mm`. */
export function regionText(min: Coordinates, max: Coordinates, unit: string): string {
    const parts = (['x', 'y', 'z'] as const).flatMap((axis) =>
        min[axis] && max[axis]
            ? [`${axis} = ${min[axis].expression} to ${max[axis].expression}`]
            : []
    );
    return `${parts.join(', ')} ${unit}`;
}

/** An output's parameters as written, for showing next to its results. */
export function outputParameters(
    kind: OutputKindExprInfo,
    units: Units,
    excitations: ExcitationInfo[]
): Parameter[] {
    const length = lengthUnits[units.length];
    switch (kind.type) {
        case 'field_probe':
            return [
                { label: 'Field', value: `${probeFields[kind.field]}${kind.component}` },
                { label: 'Position', value: pointText(kind.position, length) }
            ];
        case 'voltage':
            return [
                { label: 'From', value: pointText(kind.position, length) },
                { label: 'To', value: pointText(kind.end, length) }
            ];
        case 'current':
            return [
                { label: 'Around', value: regionText(kind.region.min, kind.region.max, length) }
            ];
        case 'field_monitor': {
            const at = kind.at;
            const sampling =
                at.type === 'frequency'
                    ? `at ${at.frequency.expression} ${frequencyUnits[units.frequency]}`
                    : `${at.start.expression} ${timeUnits[units.time]} to ` +
                      (at.end
                          ? `${at.end.expression} ${timeUnits[units.time]}`
                          : 'the end of the run') +
                      (at.every
                          ? `, every ${at.every.expression} time steps`
                          : ', automatic spacing');
            const surface = surfaceFields.has(kind.field);
            const region = kind.region
                ? (surface ? 'conductors in ' : '') +
                  regionText(kind.region.min, kind.region.max, length)
                : surface
                  ? 'every conductor'
                  : 'the whole domain';
            return [
                { label: 'Quantity', value: monitorFields[kind.field] },
                { label: at.type === 'frequency' ? 'Frequency' : 'Times', value: sampling },
                { label: 'Region', value: region }
            ];
        }
        case 's_parameters': {
            const names = kind.ports?.map(
                (id) => excitations.find((excitation) => excitation.id === id)?.name ?? `#${id}`
            );
            return [{ label: 'Ports', value: names ? names.join(', ') : 'all ports' }];
        }
        case 'energy_balance':
            return [];
        case 'port_signals': {
            const names = kind.ports?.map(
                (id) => excitations.find((excitation) => excitation.id === id)?.name ?? `#${id}`
            );
            const rows = [{ label: 'Ports', value: names ? names.join(', ') : 'all ports' }];
            if (kind.band) {
                rows.push({
                    label: 'Band',
                    value: `${kind.band.start.expression} to ${kind.band.end.expression} ${frequencyUnits[units.frequency]}`
                });
            }
            return rows;
        }
        case 'far_field':
            return [
                {
                    label: 'Frequency',
                    value: `${kind.frequency.expression} ${frequencyUnits[units.frequency]}`
                },
                {
                    label: 'Surface',
                    value: kind.region
                        ? regionText(kind.region.min, kind.region.max, length)
                        : 'automatic, just inside the open faces'
                },
                { label: 'Step', value: `${kind.step?.expression ?? '5'}°` }
            ];
    }
}

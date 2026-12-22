import type {
    Encoding,
    ExcitationInfo,
    ExpressionValue,
    MonitorField,
    OutputKindExprInfo,
    ProbeField,
    Units
} from '$lib/generated/runtime/models';
import { constant } from '$lib/geometry';
import { formatNumber, frequencyUnits, lengthUnits, timeUnits } from '$lib/units';

/** A field as results show it: its value, as a job's snapshot fixes it, else as written. */
function shown(field: { expression: string; value?: ExpressionValue }): string {
    const value = field.value ? constant(field.value) : null;
    return value === null ? field.expression : formatNumber(value);
}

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
    /** A region's ends per axis, as written, shown as a table, with their unit. */
    rows?: { axis: 'x' | 'y' | 'z'; from: string; to: string }[];
    unit?: string;
}

/** A region's ends per axis it has. */
function regionRows(min: Coordinates, max: Coordinates): Parameter['rows'] {
    return (['x', 'y', 'z'] as const).flatMap((axis) => {
        const [from, to] = [min[axis], max[axis]];
        return from && to ? [{ axis, from: shown(from), to: shown(to) }] : [];
    });
}

type Field = { expression: string; value?: ExpressionValue };
type Coordinates = { x?: Field | null; y?: Field | null; z?: Field | null };

/** A point's coordinates along the axes it has: `x = 1, z = 2 mm`. */
export function pointText(point: Coordinates, unit: string): string {
    const parts = (['x', 'y', 'z'] as const).flatMap((axis) =>
        point[axis] ? [`${axis} = ${shown(point[axis])}`] : []
    );
    return `${parts.join(', ')} ${unit}`;
}

/** A region's span along each axis it has: `x = 0 to 5, z = 1 to 2 mm`. */
export function regionText(min: Coordinates, max: Coordinates, unit: string): string {
    const parts = (['x', 'y', 'z'] as const).flatMap((axis) =>
        min[axis] && max[axis]
            ? [
                  shown(min[axis]) === shown(max[axis])
                      ? `${axis} = ${shown(min[axis])}`
                      : `${axis} = ${shown(min[axis])} to ${shown(max[axis])}`
              ]
            : []
    );
    return `${parts.join(', ')} ${unit}`;
}

/** An output's parameters, for showing next to its results: values where they are known. */
/** What an output measures, shortly, for lists of results; null where its kind says it. */
export function outputQuantity(kind: OutputKindExprInfo): string | null {
    switch (kind.type) {
        case 'field_probe':
            return `${probeFields[kind.field]}${kind.component}`;
        case 'voltage':
            return 'Voltage';
        case 'current':
            return 'Current';
        case 'field_monitor':
            return monitorFields[kind.field];
        default:
            return null;
    }
}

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
                {
                    label: 'Around',
                    value: regionText(kind.region.min, kind.region.max, length),
                    rows: regionRows(kind.region.min, kind.region.max),
                    unit: length
                }
            ];
        case 'field_monitor': {
            const at = kind.at;
            const sampling =
                at.type === 'frequency'
                    ? `at ${shown(at.frequency)} ${frequencyUnits[units.frequency]}`
                    : `${shown(at.start)} ${timeUnits[units.time]} to ` +
                      (at.end
                          ? `${shown(at.end)} ${timeUnits[units.time]}`
                          : 'the end of the run') +
                      (at.every ? `, every ${shown(at.every)} time steps` : ', automatic spacing');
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
                kind.region
                    ? {
                          label: surface ? 'Conductors in' : 'Region',
                          value: region,
                          rows: regionRows(kind.region.min, kind.region.max),
                          unit: length
                      }
                    : { label: 'Region', value: region }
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
                    value: `${shown(kind.band.start)} to ${shown(kind.band.end)} ${frequencyUnits[units.frequency]}`
                });
            }
            return rows;
        }
        case 'far_field':
            return [
                {
                    label: 'Frequency',
                    value: `${shown(kind.frequency)} ${frequencyUnits[units.frequency]}`
                },
                {
                    label: 'Surface',
                    value: kind.region
                        ? regionText(kind.region.min, kind.region.max, length)
                        : 'automatic, just inside the open faces'
                },
                { label: 'Step', value: `${kind.step ? shown(kind.step) : '5'}°` }
            ];
    }
}

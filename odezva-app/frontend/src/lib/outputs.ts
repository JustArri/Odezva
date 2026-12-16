import type {
    ExcitationInfo,
    MonitorField,
    OutputKindExprInfo,
    ProbeField,
    Units
} from '$lib/generated/runtime/models';
import { frequencyUnits, lengthUnits, timeUnits } from '$lib/units';

export const probeFields: Record<ProbeField, string> = { e: 'E', h: 'H' };
export const monitorFields: Record<MonitorField, string> = {
    e: 'E',
    h: 'H',
    power_flow: 'Power flow S',
    current_density: 'Current density J',
    electric_energy_density: 'Electric energy density',
    magnetic_energy_density: 'Magnetic energy density',
    power_loss_density: 'Power loss density'
};

/** The letter of each vector field monitors record, which names its components: Eᵧ, Sₓ. */
export const fieldSymbols: Partial<Record<MonitorField, string>> = {
    e: 'E',
    h: 'H',
    power_flow: 'S',
    current_density: 'J'
};

export interface Parameter {
    label: string;
    value: string;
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
                { label: 'Position', value: `z = ${kind.position.z?.expression} ${length}` }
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
                      `, every ${at.step.expression} ${timeUnits[units.time]}`;
            const region = kind.region
                ? `z = ${kind.region.min.z?.expression} to ${kind.region.max.z?.expression} ${length}`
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
    }
}

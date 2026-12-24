import { expect, test } from 'bun:test';
import type { ElementInfo, PartModelInfo } from '$lib/generated/editor/models';
import { fileStem, isIdeal, matchFiles, modelState, padNumbers } from './partModels';

const model = (part_number: string, measured?: 'series'): PartModelInfo => ({
    part_number,
    file_name: `${part_number}.s2p`,
    ports: 2,
    band: [1e8, 1e10],
    measured,
    problem: measured ? undefined : 'its two ports look like neither',
    elements: []
});

const element = (model?: string, circuit: object = { type: 'rlc' }) =>
    ({ id: 1, name: 'C1', model, circuit }) as unknown as ElementInfo;

const spice = (part_number: string): PartModelInfo => ({
    part_number,
    file_name: 'diodes.lib',
    diode: { name: part_number, parameters: { saturation_current: 1e-8 } },
    elements: []
});

test('files match part numbers by name, case ignored', () => {
    const files = [{ name: 'grm1555c1h100ja01.s2p' }, { name: 'other.s2p' }];
    const { matched, unmatched } = matchFiles(files, ['GRM1555C1H100JA01', 'LQW15']);
    expect(matched.map((m) => m.number)).toEqual(['GRM1555C1H100JA01']);
    expect(unmatched.map((f) => f.name)).toEqual(['other.s2p']);
    expect(fileStem('a.b.s2p')).toBe('a.b');
});

test('an element runs measured, unusable, missing or as its circuit', () => {
    const models = [model('A', 'series'), model('B')];
    expect(modelState(element('A'), models).kind).toBe('measured');
    expect(modelState(element('B'), models).kind).toBe('unusable');
    expect(modelState(element('C'), models).kind).toBe('missing');
    expect(modelState(element(), models).kind).toBe('none');
});

test('a diode runs on its SPICE model, its own parameters or as ideal', () => {
    const models = [spice('BAT15'), model('A', 'series')];
    const bare = { type: 'diode' };
    const own = { type: 'diode', saturation_current: { expression: '1e-8' } };
    expect(modelState(element('BAT15', bare), models).kind).toBe('spice');
    expect(modelState(element('BAT15'), models).kind).toBe('unusable');
    expect(modelState(element(undefined, own), models).kind).toBe('own');
    expect(modelState(element('A', own), models).kind).toBe('measured');
    expect(isIdeal(modelState(element(undefined, bare), models))).toBe(true);
    expect(isIdeal(modelState(element('X', own), models))).toBe(false);
});

test('a multipin part runs as its network in its state, the first by default', () => {
    const switcher: PartModelInfo = {
        part_number: 'SW1',
        file_name: 'rf1.s3p',
        ports: 3,
        pads: ['1', '3', '4'],
        states: [
            { name: 'RF1', file_name: 'rf1.s3p', band: [1e8, 1e10] },
            { name: 'RF2', file_name: 'rf2.s3p', band: [1e8, 1e10] }
        ],
        elements: []
    };
    const block = (state?: string, paths = 2) =>
        ({
            id: 1,
            name: 'U1',
            model: 'SW1',
            state,
            ports: Array.from({ length: paths }, () => ({ position: {}, end: {} })),
            circuit: { type: 'touchstone' }
        }) as unknown as ElementInfo;
    expect(modelState(block(), [switcher])).toEqual({
        kind: 'multiport',
        model: switcher,
        state: 'RF1'
    });
    const second = modelState(block('RF2'), [switcher]);
    expect(second.kind === 'multiport' && second.state).toBe('RF2');
    expect(modelState(block(undefined, 1), [switcher]).kind).toBe('unusable');
    expect(isIdeal(second)).toBe(false);
    expect(padNumbers(['U1.1', 'U1.2', 'U1.2', 'U1.EP'], 'U1')).toEqual(['1', '2', 'EP']);
});

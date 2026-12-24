import { expect, test } from 'bun:test';
import type { ElementInfo, PartModelInfo } from '$lib/generated/editor/models';
import { fileStem, matchFiles, modelState } from './partModels';

const model = (part_number: string, measured?: 'series'): PartModelInfo => ({
    part_number,
    file_name: `${part_number}.s2p`,
    ports: 2,
    band: [1e8, 1e10],
    measured,
    problem: measured ? undefined : 'its two ports look like neither',
    elements: []
});

const element = (model?: string) => ({ id: 1, name: 'C1', model }) as unknown as ElementInfo;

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

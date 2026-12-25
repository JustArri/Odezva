import { expect, test } from 'bun:test';
import type { ParameterInfo } from '$lib/generated/editor/models';
import { complete } from './expressions';

const parameter = (name: string) =>
    ({ name, value: { kind: 'value', value: 1 } }) as unknown as ParameterInfo;

test('a complete name keeps its place over a function containing it', () => {
    const found = complete('er', 2, [parameter('er')]);
    expect(found?.items.some((item) => item.label === 'interp') ?? false).toBe(false);
});

test('a partial name offers what starts with it', () => {
    const found = complete('e', 1, [parameter('er')]);
    expect(found?.items[0]?.label).toBe('er');
});

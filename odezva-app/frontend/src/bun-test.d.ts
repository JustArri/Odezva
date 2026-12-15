// What the unit tests use of Bun's test runner, without its full types.
declare module 'bun:test' {
    interface Matchers {
        toBe(expected: unknown): void;
        toBeCloseTo(expected: number, digits?: number): void;
    }

    export function test(name: string, run: () => void): void;
    export function expect(value: unknown): Matchers;
}

/**
 * A sheet's profile lies in the plane across its axis, such as x–y for a
 * sheet along z, while the shape fields edit plane shapes in x–z, as 2D
 * projects have them. These rename a profile's axes into that frame and
 * back: coordinate keys and corner names (`x_max·y_max`) alike.
 */

type Axis = 'x' | 'y' | 'z';

/** The renaming of each axis: a permutation, so nothing collides. */
export type AxisMap = Record<Axis, Axis>;

/** Into the x–z frame for a profile whose plane axes are `u` and `v`. */
export function intoXZ([u, v]: readonly [Axis, Axis]): AxisMap {
    const w = (['x', 'y', 'z'] as const).find((axis) => axis !== u && axis !== v)!;
    return { [u]: 'x', [v]: 'z', [w]: 'y' } as AxisMap;
}

/** The renaming that undoes `map`. */
export function inverse(map: AxisMap): AxisMap {
    return Object.fromEntries(Object.entries(map).map(([from, to]) => [to, from])) as AxisMap;
}

const isAxis = (key: string): key is Axis => key === 'x' || key === 'y' || key === 'z';

/** `value` with its axes renamed by `map`. */
export function renameAxes<T>(value: T, map: AxisMap): T {
    if (Array.isArray(value)) return value.map((item) => renameAxes(item, map)) as T;
    if (!value || typeof value !== 'object') return value;
    return Object.fromEntries(
        Object.entries(value).map(([key, item]) => {
            if (key === 'edges' && Array.isArray(item))
                return [key, item.map((name: string) => renameCorner(name, map))];
            return [isAxis(key) ? map[key] : key, renameAxes(item, map)];
        })
    ) as T;
}

/** `x_max·y_min` with its axes renamed. */
function renameCorner(name: string, map: AxisMap): string {
    return name
        .split('·')
        .map((side) => side.replace(/^([xyz])_/, (_, axis: Axis) => `${map[axis]}_`))
        .join('·');
}

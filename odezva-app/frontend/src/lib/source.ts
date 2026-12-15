/** A field as the API reports it: its expression and its value. */
type Field = { expression: string; value: unknown };

/** The request form of an `…ExprInfo` type: every field as its expression. */
export type Source<T> = T extends Field
    ? string
    : T extends (infer U)[]
      ? Source<U>[]
      : T extends object
        ? { [K in keyof T]: Source<T[K]> }
        : T;

function isField(value: unknown): value is Field {
    return (
        typeof value === 'object' &&
        value !== null &&
        'expression' in value &&
        'value' in value &&
        Object.keys(value).length === 2
    );
}

/**
 * Turns what the API reports into what it accepts: every field becomes its
 * expression, everything else is copied. Edits then change one field of the
 * copy and send all of it.
 */
export function toSource<T>(info: T): Source<T> {
    if (isField(info)) return info.expression as Source<T>;
    if (Array.isArray(info)) return info.map(toSource) as Source<T>;
    if (typeof info === 'object' && info !== null) {
        return Object.fromEntries(
            Object.entries(info).map(([key, value]) => [key, toSource(value)])
        ) as Source<T>;
    }
    return info as Source<T>;
}

/** A copy of `source` with the value at `path` replaced. */
export function withValue<T>(source: T, path: (string | number)[], value: unknown): T {
    if (!path.length) return value as T;
    const [head, ...rest] = path;
    const copy = (Array.isArray(source) ? [...source] : { ...(source as object) }) as Record<
        string | number,
        unknown
    >;
    copy[head] = withValue(copy[head], rest, value);
    return copy as T;
}

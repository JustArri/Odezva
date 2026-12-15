/**
 * A reader for the NumPy `.npy` files results are served as: little-endian
 * `float64` (`<f8`) and `complex128` (`<c16`) in C order, as the server
 * writes them.
 */
export interface NpyArray {
    shape: number[];
    complex: boolean;
    /** The values in C order; complex ones interleaved as re, im. */
    data: Float64Array;
}

const MAGIC = [0x93, 0x4e, 0x55, 0x4d, 0x50, 0x59]; // \x93NUMPY

export function parseNpy(buffer: ArrayBuffer): NpyArray {
    const bytes = new Uint8Array(buffer);
    if (!MAGIC.every((byte, index) => bytes[index] === byte)) {
        throw new Error('Not a .npy file');
    }
    const view = new DataView(buffer);
    const major = bytes[6];
    const headerLength = major === 1 ? view.getUint16(8, true) : view.getUint32(8, true);
    const headerStart = major === 1 ? 10 : 12;
    const header = new TextDecoder('latin1').decode(
        bytes.subarray(headerStart, headerStart + headerLength)
    );

    const descr = /'descr':\s*'([^']+)'/.exec(header)?.[1];
    if (descr !== '<f8' && descr !== '<c16') throw new Error(`Unsupported .npy type ${descr}`);
    if (/'fortran_order':\s*True/.test(header))
        throw new Error('Fortran-order .npy is unsupported');
    const shapeText = /'shape':\s*\(([^)]*)\)/.exec(header)?.[1] ?? '';
    const shape = shapeText
        .split(',')
        .map((part) => part.trim())
        .filter(Boolean)
        .map(Number);

    const complex = descr === '<c16';
    const count = shape.reduce((product, size) => product * size, 1) * (complex ? 2 : 1);
    const start = headerStart + headerLength;
    if (buffer.byteLength < start + count * 8) throw new Error('Truncated .npy file');
    // Data starts 64-byte aligned, so a view is possible; copy to own it.
    const data = new Float64Array(buffer.slice(start, start + count * 8));
    if (!littleEndian()) {
        const swapped = new DataView(buffer, start, count * 8);
        for (let index = 0; index < count; index++)
            data[index] = swapped.getFloat64(index * 8, true);
    }
    return { shape, complex, data };
}

function littleEndian(): boolean {
    return new Uint8Array(new Uint16Array([1]).buffer)[0] === 1;
}

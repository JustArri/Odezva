import { impedanceQuery, type Impedance } from '$lib/impedance';
import { ApiError, OfflineError } from '$lib/api/fetch';
import { parseNpy, type NpyArray } from '$lib/api/npy';
import { jobServiceUrl } from '$lib/api/services';
import type {
    ArrayRef,
    Extent,
    JobId,
    NetworkParameters,
    OutputId,
    Resonances,
    TouchstoneFormat
} from '$lib/generated/runtime/models';

/** What a dataset belongs to: an output, or a diagnostic by its id. */
export type Owner = OutputId | { diagnostic: string };

export function datasetUrl(job: JobId, owner: Owner, dataset: string): string {
    const path =
        typeof owner === 'number'
            ? `results/${owner}`
            : `diagnostics/${encodeURIComponent(owner.diagnostic)}`;
    return `${jobServiceUrl(job)}/api/jobs/${job}/${path}/${encodeURIComponent(dataset)}`;
}

/** An output's map as VTK, for ParaView: a `.vtr`, or a zip of a series' frames; in a
 * sweep job, point `point`'s. */
export function vtkUrl(job: JobId, output: OutputId, copy = 0, point?: number | null): string {
    const query = new URLSearchParams();
    if (copy) query.set('copy', String(copy));
    if (point != null) query.set('point', String(point));
    const suffix = query.size ? `?${query}` : '';
    return `${jobServiceUrl(job)}/api/jobs/${job}/results/${output}/vtk${suffix}`;
}

// Results never change once written, so arrays are cached for the session,
// a few at a time (a field series can be tens of megabytes).
const cache = new Map<string, Promise<NpyArray>>();
const CACHE_SIZE = 24;

async function fetchNpy(url: string): Promise<ArrayBuffer> {
    let response: Response;
    try {
        response = await fetch(url, { headers: { Accept: 'application/x-npy' } });
    } catch (error) {
        throw new OfflineError('runtime', error);
    }
    if (!response.ok) {
        const text = (await response.text()).trim();
        let body: { message?: string } | undefined;
        try {
            body = JSON.parse(text);
        } catch {
            body = undefined;
        }
        throw new ApiError(response.status, body?.message || text || response.statusText, body);
    }
    return response.arrayBuffer();
}

/** One result array, fetched as `.npy`. */
export function loadArray(job: JobId, owner: Owner, ref: ArrayRef): Promise<NpyArray> {
    return cached(datasetUrl(job, owner, ref.dataset));
}

/** Frames `start` to `start + count` of a result array along its first axis; not cached
 * here, as whoever asks for frames keeps those it needs. */
export async function loadFrames(
    job: JobId,
    owner: Owner,
    ref: ArrayRef,
    start: number,
    count: number
): Promise<NpyArray> {
    const url = `${datasetUrl(job, owner, ref.dataset)}?start=${start}&count=${count}`;
    return parseNpy(await fetchNpy(url));
}

const extents = new Map<string, Promise<Extent>>();

/** The range of each of an output's `datasets`, and the largest magnitude of the vector
 * they form, without fetching them. */
export function loadExtent(job: JobId, output: OutputId, datasets: string[]): Promise<Extent> {
    const query = new URLSearchParams({ datasets: datasets.join(',') });
    const url = `${jobServiceUrl(job)}/api/jobs/${job}/results/${output}/extent?${query}`;
    let entry = extents.get(url);
    if (!entry) {
        entry = fetchJson<Extent>(url);
        entry.catch(() => extents.delete(url));
        extents.set(url, entry);
    }
    return entry;
}

async function fetchJson<T>(url: string): Promise<T> {
    let response: Response;
    try {
        response = await fetch(url);
    } catch (error) {
        throw new OfflineError('runtime', error);
    }
    const text = await response.text();
    if (!response.ok) {
        let body: { message?: string } | undefined;
        try {
            body = JSON.parse(text);
        } catch {
            body = undefined;
        }
        throw new ApiError(
            response.status,
            body?.message || text.trim() || response.statusText,
            body
        );
    }
    return JSON.parse(text);
}

/** An S-parameters output's matrix in the form `parameters`, `[frequency, i, j]`; for S,
 * renormalized to `impedances` (Ω, one per terminal; complex ones as power waves) when given;
 * in a sweep job, point `point`'s. */
export function loadNetwork(
    job: JobId,
    output: OutputId,
    parameters: NetworkParameters,
    impedances?: Impedance[],
    point?: number | null
): Promise<NpyArray> {
    const query = new URLSearchParams({ parameters });
    if (impedances) query.set('reference_impedances', impedances.map(impedanceQuery).join(','));
    if (point != null) query.set('point', String(point));
    return cached(`${jobServiceUrl(job)}/api/jobs/${job}/results/${output}/network?${query}`);
}

function cached(url: string): Promise<NpyArray> {
    let entry = cache.get(url);
    if (entry) {
        cache.delete(url);
    } else {
        entry = fetchNpy(url).then(parseNpy);
        entry.catch(() => cache.delete(url));
    }
    cache.set(url, entry);
    while (cache.size > CACHE_SIZE) cache.delete(cache.keys().next().value!);
    return entry;
}

/** What to fit resonances to: a time signal dataset of an output, a column of it, and a
 * band (Hz); absent entries take the job service's defaults. */
export interface ResonanceQuery {
    dataset: string;
    column?: number;
    bandStart?: number;
    bandEnd?: number;
}

/** Resonances fitted to a stored time signal after the drives end. */
export async function loadResonances(
    job: JobId,
    output: OutputId,
    query: ResonanceQuery
): Promise<Resonances> {
    const params = new URLSearchParams({ dataset: query.dataset });
    if (query.column) params.set('column', String(query.column));
    if (query.bandStart != null) params.set('band_start', String(query.bandStart));
    if (query.bandEnd != null) params.set('band_end', String(query.bandEnd));
    const url = `${jobServiceUrl(job)}/api/jobs/${job}/results/${output}/resonances?${params}`;
    let response: Response;
    try {
        response = await fetch(url);
    } catch (error) {
        throw new OfflineError('runtime', error);
    }
    const text = await response.text();
    if (!response.ok) {
        let message = text.trim() || response.statusText;
        try {
            message = JSON.parse(text).message ?? message;
        } catch {
            // Not JSON: the text itself.
        }
        throw new ApiError(response.status, message);
    }
    return JSON.parse(text);
}

/**
 * Saves an S-parameters output's matrix as a Touchstone file through the browser: S
 * against `impedances` (Ω) when given, or Z or Y.
 */
export async function downloadTouchstone(
    job: JobId,
    output: OutputId,
    parameters: NetworkParameters,
    format: TouchstoneFormat,
    impedances?: number[],
    point?: number | null
) {
    const query = new URLSearchParams({ parameters, format });
    if (impedances) query.set('reference_impedances', impedances.join(','));
    if (point != null) query.set('point', String(point));
    await downloadText(
        `${jobServiceUrl(job)}/api/jobs/${job}/results/${output}/touchstone?${query}`,
        'network.ts'
    );
}

/**
 * An S-matrix result as a version 2.0 Touchstone file's text, its ports
 * named and against `impedances` (absent, its own), for use as a block.
 */
export async function fetchTouchstone(
    job: JobId,
    output: OutputId,
    impedances?: number[],
    point?: number | null
): Promise<{ name: string; content: string }> {
    const query = new URLSearchParams({ parameters: 's', format: 'ri', version: '2' });
    if (impedances) query.set('reference_impedances', impedances.join(','));
    if (point != null) query.set('point', String(point));
    const response = await fetchOk(
        `${jobServiceUrl(job)}/api/jobs/${job}/results/${output}/touchstone?${query}`
    );
    const disposition = response.headers.get('Content-Disposition') ?? '';
    const name = /filename="([^"]+)"/.exec(disposition)?.[1] ?? 'network.ts';
    return { name: `job ${job.slice(0, 8)} · ${name}`, content: await response.text() };
}

/** Saves a sweep's S-parameters output, every point, as one MDIF file. */
export async function downloadMdif(
    job: JobId,
    output: OutputId,
    parameters: NetworkParameters,
    format: TouchstoneFormat,
    impedances?: number[]
) {
    const query = new URLSearchParams({ parameters, format });
    if (impedances) query.set('reference_impedances', impedances.join(','));
    await downloadText(
        `${jobServiceUrl(job)}/api/jobs/${job}/results/${output}/mdif?${query}`,
        'network.mdf'
    );
}

/** Saves the file a job service answers through the browser, under its name. */
/** A job service's answer, thrown with its message unless it is OK. */
async function fetchOk(url: string): Promise<Response> {
    let response: Response;
    try {
        response = await fetch(url);
    } catch (error) {
        throw new OfflineError('runtime', error);
    }
    if (!response.ok) {
        const text = (await response.text()).trim();
        let message = text || response.statusText;
        try {
            message = JSON.parse(text).message ?? message;
        } catch {
            // Not JSON: the text itself.
        }
        throw new ApiError(response.status, message);
    }
    return response;
}

async function downloadText(url: string, fallback: string) {
    const response = await fetchOk(url);
    const disposition = response.headers.get('Content-Disposition') ?? '';
    const name = /filename="([^"]+)"/.exec(disposition)?.[1] ?? fallback;
    const link = document.createElement('a');
    link.href = URL.createObjectURL(await response.blob());
    link.download = name;
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 1000);
}

/** Saves an array as a `.npy` file through the browser. */
export async function downloadArray(job: JobId, owner: Owner, ref: ArrayRef, name: string) {
    const buffer = await fetchNpy(datasetUrl(job, owner, ref.dataset));
    const url = URL.createObjectURL(new Blob([buffer], { type: 'application/x-npy' }));
    const link = document.createElement('a');
    link.href = url;
    link.download = `${name}.npy`;
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/** Real values, scaled: `values[i] / scale`. */
export function scaled(array: NpyArray, scale = 1): Float64Array {
    return scale === 1 ? array.data : array.data.map((value) => value / scale);
}

/** Views of complex values, from the interleaved re, im pairs. */
export type ComplexPart = 'db' | 'abs' | 'phase' | 're' | 'im';

export function complexPart(
    array: NpyArray,
    part: ComplexPart,
    offset = 0,
    count = array.data.length / 2,
    stride = 1
): Float64Array {
    const out = new Float64Array(count);
    const data = array.data;
    for (let index = 0; index < count; index++) {
        const at = 2 * (offset + index * stride);
        const re = data[at];
        const im = data[at + 1];
        switch (part) {
            case 're':
                out[index] = re;
                break;
            case 'im':
                out[index] = im;
                break;
            case 'abs':
                out[index] = Math.hypot(re, im);
                break;
            case 'db':
                // Floored, so exact zeros stay on the chart.
                out[index] = Math.max(-300, 20 * Math.log10(Math.hypot(re, im)));
                break;
            case 'phase':
                out[index] = (Math.atan2(im, re) * 180) / Math.PI;
                break;
        }
    }
    return out;
}

/** The largest |value| of an array, real or complex. */
export function peak(array: NpyArray): number {
    let max = 0;
    const data = array.data;
    if (array.complex) {
        for (let index = 0; index < data.length; index += 2) {
            max = Math.max(max, Math.hypot(data[index], data[index + 1]));
        }
    } else {
        for (const value of data) max = Math.max(max, Math.abs(value));
    }
    return max;
}

/** Symbols for SI units as the server names them. */
export function unitLabel(unit: string): string {
    return unit || '1';
}

<script lang="ts">
    import { withPlacedLoads } from '$lib/anchors';
    import { shownDevices } from '$lib/hiddenDevices';
    import { drawn } from '$lib/stretches';
    import { objectOf } from '$lib/nodes';
    import { page } from '$app/state';
    import type { Boundary } from '$lib/generated/editor/models';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import Icon from '@iconify/svelte';
    import plus from '@iconify-icons/lucide/plus';
    import trash from '@iconify-icons/lucide/trash-2';
    import scan from '@iconify-icons/lucide/scan';
    import palette from '@iconify-icons/lucide/palette';
    import gridLines from '@iconify-icons/lucide/grid-lines';
    import { ui, type ViewRange } from '$lib/state/ui.svelte';
    import { errorMessage } from '$lib/api/fetch';
    import * as edits from '$lib/edits';
    import { grouped } from '$lib/state/history.svelte';
    import {
        dragLimits,
        endpoints,
        formatAt,
        isLiteral,
        niceStep,
        shiftedShapes,
        interval,
        copySpans,
        objectSpans,
        ticks,
        type Endpoint
    } from '$lib/geometry';
    import { appendObject, deleteObject, splitObject } from '$lib/objects';
    import { cssColor } from '$lib/materials';
    import { waveFace } from '$lib/excitations';
    import { loadsOf, type SymbolKind } from '$lib/loadSymbols';
    import { glyph, glyphPaths } from '$lib/schematic';
    import { formatNumber, lengthUnits, timeScale, timeUnits } from '$lib/units';
    import { drawnNodes, meshView, type CellRun } from '$lib/meshView';
    import { loadMesh } from '$lib/state/meshLoader.svelte';
    import MeshPicker from './MeshPicker.svelte';
    import { loadMap, type MapFrames } from '$lib/materialMap';
    import Playback from './Playback.svelte';
    import { select, selectedId, viewedLoad } from '$lib/selection';

    let { store }: { store: ProjectStore } = $props();

    // Loads where the geometry puts them, less those the views leave out.
    const details = $derived(shownDevices(withPlacedLoads(drawn(store.details!)), true));
    const unit = $derived(lengthUnits[details.units.length]);
    const saved = $derived(objectSpans(details));
    const section = $derived(page.params.section);
    const selected = $derived(section === 'geometry' ? selectedId() : null);
    const shownLoad = $derived(viewedLoad(section));
    const selectedExcitation = $derived(shownLoad.section === 'excitations' ? shownLoad.id : null);
    const selectedOutput = $derived(shownLoad.section === 'outputs' ? shownLoad.id : null);
    const selectedElement = $derived(shownLoad.section === 'elements' ? shownLoad.id : null);
    const background = $derived(details.materials.find((m) => m.id === details.domain.background));

    let width = $state(800);
    const height = 112;
    const margin = { left: 28, right: 40 };
    const band = { top: 18, bottom: 70 };

    type Plan = {
        moving: Endpoint[];
        limits: { min: number; max: number };
        targets: number[];
        locked: string | null;
    };

    // An object pushes the neighbor it moves into and leaves the other behind,
    // so which ends move depends on the direction.
    type Drag = {
        /** Without Ctrl: ends move alone, over other objects. */
        free: { forward: Plan; backward: Plan };

        /**
         * With Ctrl: ends stop at others, from where they were when Ctrl
         * went down (`base`). Touching ends move together only from the start.
         */
        aligned: { base: number; forward: Plan; backward: Plan } | null;
        loose: Moves;
        glued: Moves;

        moving: Endpoint[];
        x0: number;
        z0: number;
        frozenView: { start: number; end: number; span: number };
        offset: number;

        /** Snapped to another end, so written exactly. */
        exact: boolean;

        active: boolean;
        blocked: string | null;
    };
    let drag = $state<Drag | null>(null);

    // A probe moves alone, to a snapped position inside the domain.
    type ProbeDrag = {
        id: number;
        from: number;
        x0: number;
        z0: number;
        frozenView: { start: number; end: number; span: number };
        z: number;
        exact: boolean;
        active: boolean;
        locked: string | null;
    };
    let probeDrag = $state<ProbeDrag | null>(null);
    let svg = $state<SVGSVGElement>();
    let error = $state<string | null>(null);

    // Set when a drag ends, so the click that follows does not select.
    let swallowClick = false;

    // The material map of the last built model, drawn behind the geometry
    // while the model is up to date; the span is in the project's time unit.
    let span = $state<{ start?: number; end?: number }>({});
    let map = $state<MapFrames | null>(null);
    let frame = $state(0);

    $effect(() => {
        const revision = store.model?.revision;
        const wanted = { ...span };
        if (revision == null || store.dirty) return;
        let current = true;
        loadMap(store.id, wanted)
            .then((loaded) => {
                if (current) map = loaded;
            })
            .catch(() => {
                if (current) map = null;
            });
        return () => {
            current = false;
        };
    });

    // The mesh a setup's mesher makes of the last built model, drawn over
    // the geometry while the model is up to date.
    const meshes = loadMesh(() => store, meshView);
    const mesh = $derived(meshes.mesh);

    /** Three significant digits: enough to compare meshes while tuning. */
    const short = (value: number) => formatNumber(Number(value.toPrecision(3)));

    const resolutionStyle = { fine: 'fill-ok', coarse: 'fill-warn', poor: 'fill-danger' };

    function runTitle(run: CellRun): string {
        const range = ([low, high]: [number, number]) =>
            short(low) === short(high) ? short(low) : `${short(low)}–${short(high)}`;
        return `${run.resolution} · cells ${range(run.sizes)} ${unit} · ${range(run.perWavelength)} per wavelength`;
    }

    const timeUnit = $derived(timeScale[details.units.time]);
    const showMap = $derived(
        ui.sampledColors &&
            !!map &&
            !store.dirty &&
            map.revision === store.model?.revision &&
            !drag?.active
    );
    const mapTimes = $derived(showMap ? (map?.times ?? null) : null);
    const mapImage = $derived(
        map ? map.frames[Math.min(frame, map.frames.length - 1)].toDataURL() : null
    );

    function setSpan(side: 'start' | 'end', text: string) {
        const value = Number(text);
        span = {
            ...span,
            [side]: text.trim() === '' || !Number.isFinite(value) ? undefined : value
        };
    }

    const ends = $derived(endpoints(details));

    const spans = $derived.by(() => {
        const moving = drag?.active ? drag : nudge;
        if (!moving) return saved;
        const moved = new Map(moving.moving.map((end) => [`${end.id}/${end.side}`, true]));
        const offset = moving.offset;
        return saved.map((span) => ({
            ...span,
            start: span.start + (moved.has(`${span.id}/start`) ? offset : 0),
            end: span.end + (moved.has(`${span.id}/end`) ? offset : 0)
        }));
    });

    /** The other copies of objects in copy nodes, drawn faint; they move with their object. */
    const copies = $derived(
        copySpans(details).map((span) => {
            const object = objectOf(details, span.id)!;
            const material = details.materials.find((entry) => entry.id === object.material);
            return { ...span, name: object.name, material };
        })
    );

    const extent = $derived.by(() => {
        const all = [...spans, ...copies];
        if (!all.length) return null;
        const box = {
            start: Math.min(...all.map((span) => span.start)),
            end: Math.max(...all.map((span) => span.end))
        };
        const before = details.domain.padding.z_min.value;
        const after = details.domain.padding.z_max.value;
        const pad = (value: typeof before) => (value.kind === 'value' ? value.value : 0);
        return { box, start: box.start - pad(before), end: box.end + pad(after) };
    });

    const fixedRange = $derived(ui.geometryRange(store.id));
    const liveView = $derived.by(() => {
        const range = fixedRange ?? extent;
        if (!range) return null;
        const span = range.end - range.start || 1;
        return { start: range.start, end: range.end, span };
    });

    /** Frames the domain, padding included. */
    function resetView() {
        if (extent) ui.setGeometryRange(store.id, { start: extent.start, end: extent.end });
    }

    // The view is free: it starts framing the domain and then stays where
    // it is put, through edits too, until it is reset.
    $effect(() => {
        if (!fixedRange && extent) resetView();
    });

    const view = $derived(
        drag?.active ? drag.frozenView : probeDrag?.active ? probeDrag.frozenView : liveView
    );
    const plotWidth = $derived(Math.max(1, width - margin.left - margin.right));
    const step = $derived(view ? niceStep(view.span / plotWidth) : 1);

    // Positions are written to a pixel, so unsnapped drags and snaps to
    // other ends keep their value; grid values still read as round numbers.
    const precision = $derived(view ? niceStep(view.span / plotWidth, 1) : 1);
    const EXACT = 1e-9;

    function zAt(clientX: number): number {
        const box = svg!.getBoundingClientRect();
        return view!.start + ((clientX - box.left - margin.left) / plotWidth) * view!.span;
    }

    const SNAP_PX = 6;
    const DRAG_PX = 3;

    function endsAt(z: number): Endpoint[] {
        const eps = (view?.span ?? 1) * 1e-9;
        return ends.filter((end) => Math.abs(end.z - z) <= eps);
    }

    function lockReason(moving: Endpoint[]): string | null {
        const fixed = moving.find((end) => !end.literal);
        if (!fixed) return null;
        const name = objectOf(details, fixed.id)?.name;
        return `The ${fixed.side} of ‘${name}’ is ${fixed.expression}; change it in Geometry`;
    }

    /**
     * Drags are free by default. With Ctrl they snap, touching ends move
     * together and objects stop at each other.
     */
    const aligned = (event: MouseEvent) => event.ctrlKey || event.metaKey;

    const objectHint =
        'Drag to move, over others too (Ctrl: snap and push neighbors), ' +
        'double-click to split, Delete to remove';

    function zoom(event: WheelEvent) {
        if (!liveView || drag) return;
        event.preventDefault();
        const { start, end, span } = liveView;
        if (event.shiftKey || Math.abs(event.deltaX) > Math.abs(event.deltaY)) {
            const pan = event.deltaX || event.deltaY;
            const shift = (pan / plotWidth) * span;
            ui.setGeometryRange(store.id, { start: start + shift, end: end + shift });
            return;
        }
        const factor = Math.exp(event.deltaY * 0.0015);
        const z = Math.min(end, Math.max(start, zAt(event.clientX)));
        ui.setGeometryRange(store.id, {
            start: z - (z - start) * factor,
            end: z + (end - z) * factor
        });
    }

    // Not passive, so zooming can stop the page from scrolling.
    $effect(() => {
        const target = svg;
        if (!target) return;
        target.addEventListener('wheel', zoom, { passive: false });
        return () => target.removeEventListener('wheel', zoom);
    });

    const key = (end: Endpoint) => `${end.id}/${end.side}`;

    /**
     * With `collide`, moving ends stop at the other objects' ends, as seen
     * with the moving ends shifted by `base`.
     */
    function plan(moving: Endpoint[], collide: boolean, base = 0): Plan {
        const keys = new Set(moving.map(key));
        const ids = new Set(moving.map((end) => end.id));
        const obstacles = collide ? ends : ends.filter((end) => ids.has(end.id));
        const shifted = moving.map((end) => ({ ...end, z: end.z + base }));
        const limits = dragLimits(obstacles, shifted, step, (view?.span ?? 1) * 1e-9);
        return {
            moving,
            limits: { min: limits.min + base, max: limits.max + base },
            targets: ends.filter((end) => !keys.has(key(end))).map((end) => end.z),
            locked: lockReason(moving)
        };
    }

    type Moves = { forward: Endpoint[]; backward: Endpoint[] };

    /** A view being dragged along z, from where it was pressed. */
    let pan = $state<{ x0: number; from: ViewRange; active: boolean } | null>(null);

    /**
     * Pans with the middle button anywhere, or the left one where no
     * object, edge or probe took the press: the axis and empty space.
     */
    function pressView(event: PointerEvent) {
        if (drag || probeDrag || !liveView) return;
        if (event.button !== 0 && event.button !== 1) return;
        // No autoscroll from the middle button.
        if (event.button === 1) event.preventDefault();
        pan = {
            x0: event.clientX,
            from: { start: liveView.start, end: liveView.end },
            active: false
        };
    }

    function movePan(event: PointerEvent, active: NonNullable<typeof pan>) {
        const dx = event.clientX - active.x0;
        if (!active.active) {
            if (Math.abs(dx) < DRAG_PX) return;
            active.active = true;
            svg!.setPointerCapture(event.pointerId);
        }
        const shift = (dx / plotWidth) * (active.from.end - active.from.start);
        ui.setGeometryRange(store.id, {
            start: active.from.start - shift,
            end: active.from.end - shift
        });
    }

    function begin(event: PointerEvent, loose: Moves, glued: Moves) {
        if (event.button !== 0 || !view) return;
        // Ends are where nudges not saved yet left them only once saved.
        if (nudge) return void saveNudge();
        const forward = loose.forward;
        drag = {
            free: { forward: plan(loose.forward, false), backward: plan(loose.backward, false) },
            aligned: null,
            loose,
            glued,
            moving: forward,
            x0: event.clientX,
            z0: zAt(event.clientX),
            frozenView: view,
            offset: 0,
            exact: false,
            active: false,
            blocked: null
        };
    }

    function pressProbe(event: PointerEvent, id: number) {
        const probe = probes.find((entry) => entry.id === id);
        if (event.button !== 0 || !view || !probe) return;
        event.stopPropagation();
        probeDrag = {
            id,
            from: probe.z,
            x0: event.clientX,
            z0: zAt(event.clientX),
            frozenView: view,
            z: probe.z,
            exact: false,
            active: false,
            locked: isLiteral(probe.expression)
                ? null
                : `The position of ‘${probe.name}’ is ${probe.expression}; change it in the Outputs editor`
        };
    }

    function moveProbe(event: PointerEvent, active: ProbeDrag) {
        if (!active.active) {
            if (Math.abs(event.clientX - active.x0) < DRAG_PX) return;
            active.active = true;
            svg!.setPointerCapture(event.pointerId);
        }
        if (active.locked) return;
        const raw = active.from + zAt(event.clientX) - active.z0;
        let z = raw;
        if (aligned(event)) {
            const pxPerUnit = plotWidth / active.frozenView.span;
            let best = SNAP_PX / pxPerUnit;
            let snapped = false;
            for (const target of ends.map((end) => end.z)) {
                if (Math.abs(raw - target) < best) {
                    best = Math.abs(raw - target);
                    z = target;
                    snapped = true;
                }
            }
            if (!snapped) z = Math.round(raw / step) * step;
            active.exact = snapped;
        } else {
            active.exact = false;
        }
        active.z = extent ? Math.min(extent.end, Math.max(extent.start, z)) : z;
    }

    async function endProbe(event: PointerEvent, finished: ProbeDrag) {
        if (svg?.hasPointerCapture(event.pointerId)) svg.releasePointerCapture(event.pointerId);
        if (!finished.active) return;
        swallowClick = true;
        setTimeout(() => (swallowClick = false));
        if (finished.locked) {
            error = finished.locked;
            return;
        }
        const output = details.outputs.find((entry) => entry.id === finished.id);
        if (finished.z === finished.from || output?.kind.type !== 'field_probe') return;
        error = null;
        const { field, component } = output.kind;
        await act(async () => {
            await edits.outputs.update(store, finished.id, {
                kind: {
                    type: 'field_probe',
                    field,
                    component,
                    position: { z: formatAt(finished.z, finished.exact ? EXACT : precision) }
                }
            });
        });
    }

    /** Plans for Ctrl, from the ends shifted by `base`; glued only where they started. */
    function alignedPlans(current: Drag, base: number) {
        const moves = base === 0 ? current.glued : current.loose;
        return {
            base,
            forward: plan(moves.forward, true, base),
            backward: plan(moves.backward, true, base)
        };
    }

    function move(event: PointerEvent) {
        if (pan) return movePan(event, pan);
        if (probeDrag) return moveProbe(event, probeDrag);
        if (!drag) return;
        if (!drag.active) {
            if (Math.abs(event.clientX - drag.x0) < DRAG_PX) return;
            drag.active = true;
            // Only now, so a plain click or double-click still reaches the object.
            svg!.setPointerCapture(event.pointerId);
        }
        const raw = zAt(event.clientX) - drag.z0;
        let plans: { forward: Plan; backward: Plan } = drag.free;
        let base = 0;
        if (aligned(event)) {
            drag.aligned ??= alignedPlans(drag, drag.offset);
            plans = drag.aligned;
            base = drag.aligned.base;
        } else {
            drag.aligned = null;
        }
        const chosen = raw >= base ? plans.forward : plans.backward;
        drag.moving = chosen.moving;
        drag.blocked = chosen.locked;
        if (chosen.locked) {
            drag.offset = 0;
            return;
        }
        const pxPerUnit = plotWidth / drag.frozenView.span;
        let offset = raw;
        let best = aligned(event) ? SNAP_PX / pxPerUnit : 0;
        let snapped = false;
        for (const end of chosen.moving) {
            for (const target of chosen.targets) {
                const distance = Math.abs(end.z + raw - target);
                if (distance < best) {
                    best = distance;
                    offset = target - end.z;
                    snapped = true;
                }
            }
        }
        if (!snapped && aligned(event)) {
            const first = chosen.moving[0].z;
            offset = Math.round((first + raw) / step) * step - first;
        }
        const limited = Math.min(chosen.limits.max, Math.max(chosen.limits.min, offset));
        drag.exact = snapped && limited === offset;
        drag.offset = limited;
    }

    async function end(event: PointerEvent) {
        if (pan) {
            const finished = pan;
            pan = null;
            if (svg?.hasPointerCapture(event.pointerId)) svg.releasePointerCapture(event.pointerId);
            if (finished.active) {
                swallowClick = true;
                setTimeout(() => (swallowClick = false));
            }
            return;
        }
        if (probeDrag) {
            const finished = probeDrag;
            probeDrag = null;
            return endProbe(event, finished);
        }
        const finished = drag;
        drag = null;
        if (!finished) return;
        if (svg?.hasPointerCapture(event.pointerId)) svg.releasePointerCapture(event.pointerId);
        if (!finished.active) return;
        swallowClick = true;
        setTimeout(() => (swallowClick = false));
        if (finished.blocked) error = finished.blocked;
        await save(finished.moving, finished.offset, finished.exact);
    }

    async function save(moving: Endpoint[], offset: number, exact: boolean) {
        if (offset === 0) return;
        error = null;
        // Each object gets both its bounds in one edit, so it never turns
        // inside out halfway.
        const shapes = shiftedShapes(details, moving, offset, exact ? EXACT : precision);
        const names = [...shapes.keys()].map((id) => objectOf(details, id)?.name);
        const label = names.length === 1 ? `move ‘${names[0]}’` : 'move shapes';
        try {
            await grouped(store.id, label, async () => {
                for (const [id, shape] of shapes) {
                    await edits.nodes.update(store, id, {
                        shape: interval(shape.start, shape.end)
                    });
                }
            });
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    function cancel() {
        pan = null;
        drag = null;
        probeDrag = null;
    }

    // ---- Nudging: ←/→ move the selected object a grid step, saved once a burst ends.

    const NUDGE_PAUSE = 400;

    /** Nudges not saved yet: the selected object's ends, how far, and the timer that saves them. */
    let nudge = $state<{ moving: Endpoint[]; offset: number; timer: number } | null>(null);

    function nudgeBy(event: KeyboardEvent, direction: -1 | 1) {
        if (drag || probeDrag || pan || selected == null) return;
        event.preventDefault();
        const own = ends.filter((end) => end.id === selected);
        if (own.length !== 2) return;
        const locked = lockReason(own);
        if (locked) {
            error = locked;
            return;
        }
        const ongoing = nudge?.moving[0].id === selected ? nudge : null;
        if (nudge && !ongoing) saveNudge();
        if (ongoing) clearTimeout(ongoing.timer);
        nudge = {
            moving: own,
            offset: (ongoing?.offset ?? 0) + direction * step * (event.shiftKey ? 10 : 1),
            timer: window.setTimeout(saveNudge, NUDGE_PAUSE)
        };
    }

    async function saveNudge() {
        const done = nudge;
        if (!done) return;
        clearTimeout(done.timer);
        await save(done.moving, done.offset, false);
        // Unless more nudges came meanwhile.
        if (nudge === done) nudge = null;
    }

    function onKey(event: KeyboardEvent) {
        const editing = (event.target as HTMLElement | null)?.closest('input, textarea, select');
        const arrow = event.key === 'ArrowLeft' ? -1 : event.key === 'ArrowRight' ? 1 : 0;
        if (
            arrow &&
            section === 'geometry' &&
            !editing &&
            !event.defaultPrevented &&
            !event.ctrlKey &&
            !event.altKey &&
            !event.metaKey
        )
            nudgeBy(event, arrow);
        if (event.key === 'Escape' && nudge) {
            event.preventDefault();
            clearTimeout(nudge.timer);
            nudge = null;
        }
        if (event.key === 'Escape' && (drag || probeDrag || pan)) {
            event.preventDefault();
            cancel();
            swallowClick = true;
            setTimeout(() => (swallowClick = false));
        }
    }

    function pressObject(event: PointerEvent, id: number) {
        const own = ends.filter((end) => end.id === id);
        const start = own.find((end) => end.side === 'start')!;
        const finish = own.find((end) => end.side === 'end')!;
        const before = endsAt(start.z).filter((end) => end.id !== id && end.side === 'end');
        const after = endsAt(finish.z).filter((end) => end.id !== id && end.side === 'start');
        begin(
            event,
            { forward: own, backward: own },
            { forward: [...own, ...after], backward: [...before, ...own] }
        );
    }

    /** Dragging an edge apart moves the ends on the side it goes away from. */
    function pressEdge(event: PointerEvent, moving: Endpoint[]) {
        const starts = moving.filter((end) => end.side === 'start');
        const finishes = moving.filter((end) => end.side === 'end');
        begin(
            event,
            {
                forward: starts.length ? starts : moving,
                backward: finishes.length ? finishes : moving
            },
            { forward: moving, backward: moving }
        );
    }

    const selectedObject = $derived(
        selected == null ? null : (objectOf(details, selected) ?? null)
    );

    async function act(action: () => Promise<void>) {
        error = null;
        try {
            await action();
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    const addObject = () =>
        act(async () => {
            await select(store.id, 'geometry', await appendObject(store, details));
        });

    const removeObject = (id: number) =>
        act(async () => {
            const target = objectOf(details, id);
            if (target && (await deleteObject(store, target))) {
                await select(store.id, 'geometry', null);
            }
        });

    function split(event: MouseEvent, id: number) {
        const span = saved.find((entry) => entry.id === id);
        const target = objectOf(details, id);
        if (!span || !target || !view) return;
        const raw = zAt(event.clientX);
        const z = aligned(event) ? Math.round(raw / step) * step : raw;
        if (!(z > span.start && z < span.end)) return;
        void act(async () => {
            const created = await splitObject(store, details, target, formatAt(z, precision));
            await select(store.id, 'geometry', created);
        });
    }

    const edges = $derived.by(() => {
        const seen: number[] = [];
        const eps = (view?.span ?? 1) * 1e-9;
        for (const end of ends) {
            if (!seen.some((z) => Math.abs(z - end.z) <= eps)) seen.push(end.z);
        }
        return seen.map((z) => {
            const moving = endsAt(z);
            return { z, moving, locked: lockReason(moving) };
        });
    });
    const x = (z: number) =>
        view
            ? margin.left + ((z - view.start) / view.span) * (width - margin.left - margin.right)
            : 0;

    const axis = $derived(
        view ? ticks(view.start, view.end, Math.max(2, Math.floor(width / 110))) : []
    );

    // Moving objects are drawn last, over the ones they slide across.
    const objects = $derived.by(() => {
        const moving = new Set(drag?.active ? drag.moving.map((end) => end.id) : []);
        return spans
            .map((span) => {
                const object = objectOf(details, span.id)!;
                const material = details.materials.find((entry) => entry.id === object.material);
                return { ...span, name: object.name, material };
            })
            .sort((a, b) => Number(moving.has(a.id)) - Number(moving.has(b.id)));
    });

    const marks: Record<Boundary, { label: string; style: string }> = {
        open: { label: 'open', style: 'stroke-muted [stroke-dasharray:3_3]' },
        electric: { label: 'PEC', style: 'stroke-fg [stroke-width:3]' },
        magnetic: { label: 'PMC', style: 'stroke-accent [stroke-width:3]' },
        periodic: { label: 'periodic', style: 'stroke-ok [stroke-dasharray:6_2]' }
    };

    /** Excitations at their faces, stacked when several share one. */
    const sources = $derived.by(() => {
        if (!extent) return [];
        const counts = { x_min: 0, x_max: 0, z_min: 0, z_max: 0 };
        return details.excitations.flatMap((excitation) => {
            const kind = excitation.kind;
            if (!(kind.type === 'waveguide_port' || kind.type === 'plane_wave')) return [];
            const face = kind.type === 'waveguide_port' ? kind.face : waveFace(kind);
            if (face === 'y_min' || face === 'y_max') return [];
            const slot = counts[face]++;
            return {
                id: excitation.id,
                name: excitation.name,
                port: kind.type === 'waveguide_port',
                face,
                z: face === 'z_min' ? extent.start : extent.end,
                // Arrows point into the domain.
                inward: face === 'z_min' ? 1 : -1,
                slot
            };
        });
    });

    const probes = $derived(
        details.outputs.flatMap((output) => {
            if (output.kind.type !== 'field_probe') return [];
            const position = output.kind.position.z;
            if (position?.value.kind !== 'value') return [];
            const field = output.kind.field.toUpperCase() + output.kind.component;
            const moving = probeDrag?.active && probeDrag.id === output.id;
            return [
                {
                    id: output.id,
                    name: output.name,
                    z: moving ? probeDrag!.z : position.value.value,
                    expression: position.expression,
                    field
                }
            ];
        })
    );

    const feedNames = {
        discrete_port: 'discrete port',
        voltage_source: 'voltage source',
        current_source: 'current source',
        field_source: 'field source'
    };
    const feedLabels = {
        discrete_port: 'Discrete port',
        voltage_source: 'Voltage source',
        current_source: 'Current source',
        field_source: 'Field source'
    };

    /**
     * Whether an element's or feed's marker crosses an object's name centered
     * at `cx`: the glyphs would show beside the marker, so the name is left out.
     */
    function labelCovered(cx: number, name: string): boolean {
        const half = (name.length * 6.5) / 2 + 8;
        return [...sheets, ...feeds].some((marker) => Math.abs(x(marker.z) - cx) < half);
    }

    /** Each element's and discrete source's glyph, by section and id. */
    const glyphKinds = $derived(
        new Map(loadsOf(details).map((load) => [`${load.section}-${load.id}`, load.kind]))
    );

    /** How long a glyph is across the strip, in pixels. */
    const GLYPH = 40;

    /** A glyph's paths along the sheet, its forward end up, and its color. */
    function sheetGlyph(kind: SymbolKind | undefined) {
        if (!kind) return null;
        const shape = glyph(kind);
        return { ...glyphPaths(shape, GLYPH), color: shape.color };
    }

    /** Discrete ports and sources, as sheets with a source at their z. */
    const feeds = $derived(
        details.excitations.flatMap((excitation) => {
            const kind = excitation.kind;
            if (
                kind.type === 'waveguide_port' ||
                kind.type === 'plane_wave' ||
                kind.type === 'current_density'
            )
                return [];
            const position = kind.position.z;
            if (position?.value.kind !== 'value') return [];
            return [
                {
                    id: excitation.id,
                    name: excitation.name,
                    type: kind.type,
                    z: position.value.value
                }
            ];
        })
    );

    /** Current densities, as the stretch of z they fill. */
    const densities = $derived(
        details.excitations.flatMap((excitation) => {
            const kind = excitation.kind;
            if (kind.type !== 'current_density') return [];
            const [start, end] = [kind.region.min.z?.value, kind.region.max.z?.value];
            if (start?.kind !== 'value' || end?.kind !== 'value') return [];
            return [
                { id: excitation.id, name: excitation.name, start: start.value, end: end.value }
            ];
        })
    );

    /** Lumped elements, as sheets at their z. */
    const sheets = $derived(
        details.elements.flatMap((element) => {
            const position = element.position.z;
            if (position?.value.kind !== 'value') return [];
            return [{ id: element.id, name: element.name, z: position.value.value }];
        })
    );

    const faces = $derived(
        extent
            ? [
                  { z: extent.start, boundary: details.domain.boundaries.z_min, anchor: 'start' },
                  { z: extent.end, boundary: details.domain.boundaries.z_max, anchor: 'end' }
              ]
            : []
    );
</script>

<!-- A sheet across the strip with its glyph in the middle, the line stopping
     at the glyph so nothing runs through it. -->
{#snippet sheetWithGlyph(
    px: number,
    cy: number,
    drawn: { stroke: string; fill: string; color: string | null },
    chosen: boolean
)}
    {@const color = chosen ? undefined : (drawn.color ?? undefined)}
    {@const tone = chosen ? 'stroke-accent' : drawn.color ? '' : 'stroke-fg'}
    {@const toneFill = chosen ? 'fill-accent' : drawn.color ? '' : 'fill-fg'}
    <line
        x1={px}
        x2={px}
        y1={band.top}
        y2={cy - GLYPH / 2}
        stroke={color}
        class={tone}
        stroke-width={chosen ? 3 : 2} />
    <line
        x1={px}
        x2={px}
        y1={cy + GLYPH / 2}
        y2={band.bottom}
        stroke={color}
        class={tone}
        stroke-width={chosen ? 3 : 2} />
    <!-- Along the sheet, its forward end up. -->
    <g transform="translate({px},{cy}) rotate(-90)">
        <rect
            x={-GLYPH / 2}
            y={-GLYPH * 0.2}
            width={GLYPH}
            height={GLYPH * 0.4}
            fill="transparent" />
        <path
            d={drawn.stroke}
            fill="none"
            stroke={color}
            class={tone}
            stroke-width="1.5"
            stroke-linejoin="round" />
        <path d={drawn.fill} fill={color} class={toneFill} />
    </g>
{/snippet}

<svelte:window onkeydown={onKey} />

<!-- The view, with its mesh's status in a bar under it. -->
<div class="flex min-h-0 shrink-0 flex-col">
    <div
        class={['border-line bg-inset relative shrink-0 border-b select-none', !mapTimes && 'h-28']}
        bind:clientWidth={width}>
        {#if !view || !extent}
            <div class="text-faint flex h-28 items-center justify-center text-xs">
                Add an object (+) to give the domain a size.
            </div>
        {:else}
            <svg
                bind:this={svg}
                {width}
                {height}
                class={['block', (drag?.active || pan?.active) && 'cursor-grabbing']}
                role="img"
                aria-label="Geometry along z"
                onpointerdown={pressView}
                onauxclick={(event) => event.preventDefault()}
                onpointermove={move}
                onpointerup={end}
                onpointercancel={cancel}>
                <defs>
                    <pattern
                        id="padding-hatch"
                        width="6"
                        height="6"
                        patternUnits="userSpaceOnUse"
                        patternTransform="rotate(45)">
                        <line
                            x1="0"
                            y1="0"
                            x2="0"
                            y2="6"
                            class="stroke-line-strong"
                            stroke-width="1" />
                    </pattern>
                </defs>

                <clipPath id="geometry-plot">
                    <rect x={margin.left - 2} y="0" width={plotWidth + 4} {height} />
                </clipPath>

                <g clip-path="url(#geometry-plot)">
                    <!-- The background fills the domain; padding is hatched. -->
                    <rect
                        role="button"
                        tabindex="-1"
                        aria-label="Domain"
                        class="cursor-pointer outline-none"
                        x={x(extent.start)}
                        y={band.top}
                        width={x(extent.end) - x(extent.start)}
                        height={band.bottom - band.top}
                        fill={showMap ? 'transparent' : cssColor(background, 0.25)}
                        onclick={() => {
                            if (!swallowClick) select(store.id, 'domain', null);
                        }}
                        onkeydown={() => {}} />
                    {#if showMap && mapImage}
                        <!-- What the solver sees, colored, from the model. -->
                        <image
                            href={mapImage}
                            x={x(extent.start)}
                            y={band.top}
                            width={x(extent.end) - x(extent.start)}
                            height={band.bottom - band.top}
                            preserveAspectRatio="none"
                            opacity="0.85"
                            pointer-events="none" />
                    {/if}
                    {#each [[extent.start, extent.box.start], [extent.box.end, extent.end]] as [from, to], index (index)}
                        {#if to > from}
                            <rect
                                x={x(from)}
                                y={band.top}
                                width={x(to) - x(from)}
                                height={band.bottom - band.top}
                                fill="url(#padding-hatch)"
                                pointer-events="none" />
                        {/if}
                    {/each}

                    {#each copies as copy, index (index)}
                        {@const left = x(copy.start)}
                        <rect
                            role="button"
                            tabindex="-1"
                            aria-label="Copy of {copy.name}"
                            x={left}
                            y={band.top + 4}
                            width={Math.max(1, x(copy.end) - left)}
                            height={band.bottom - band.top - 8}
                            rx="2"
                            fill={showMap ? 'transparent' : cssColor(copy.material, 0.5)}
                            class={[
                                'cursor-pointer outline-none [stroke-dasharray:3_2]',
                                copy.id === selected ? 'stroke-accent' : 'stroke-line-strong'
                            ]}
                            stroke-width={copy.id === selected ? 2 : 1}
                            onclick={() => select(store.id, 'geometry', copy.id)}
                            onkeydown={() => {}}>
                            <title>
                                {`A copy of ${copy.name} · ${copy.material?.name ?? '?'}`}
                            </title>
                        </rect>
                    {/each}

                    {#each objects as object (object.id)}
                        {@const left = x(object.start)}
                        {@const w = Math.max(1, x(object.end) - left)}
                        <g
                            role="button"
                            tabindex="-1"
                            aria-label="Shape {object.name}"
                            class={['outline-none', !drag?.active && 'cursor-grab']}
                            onpointerdown={(event) => pressObject(event, object.id)}
                            onclick={() => {
                                if (!swallowClick) select(store.id, 'geometry', object.id);
                            }}
                            ondblclick={(event) => split(event, object.id)}
                            onkeydown={(event) => {
                                if (event.key === 'Delete' || event.key === 'Backspace') {
                                    event.preventDefault();
                                    removeObject(object.id);
                                }
                            }}>
                            <title>
                                {`${object.name} · ${object.material?.name ?? '?'} · ${formatNumber(object.start)} … ${formatNumber(object.end)} ${unit}\n${objectHint}`}
                            </title>
                            <rect
                                x={left}
                                y={band.top + 4}
                                width={w}
                                height={band.bottom - band.top - 8}
                                rx="2"
                                fill={showMap ? 'transparent' : cssColor(object.material, 0.8)}
                                class={object.id === selected
                                    ? 'stroke-accent'
                                    : 'stroke-line-strong'}
                                stroke-width={object.id === selected ? 2.5 : 1} />
                            {#if w > object.name.length * 6.5 + 8 && !labelCovered(left + w / 2, object.name)}
                                <text
                                    x={left + w / 2}
                                    y={(band.top + band.bottom) / 2 + 4}
                                    text-anchor="middle"
                                    class="fill-fg pointer-events-none text-[11px]">
                                    {object.name}
                                </text>
                            {/if}
                        </g>
                    {/each}

                    {#each edges as edge (edge.z)}
                        {@const ex = x(edge.z)}
                        <rect
                            role="separator"
                            aria-orientation="vertical"
                            aria-label="Edge at {formatNumber(edge.z)} {unit}"
                            x={ex - 4}
                            y={band.top + 4}
                            width="8"
                            height={band.bottom - band.top - 8}
                            fill="transparent"
                            class={[
                                'peer',
                                drag?.active
                                    ? ''
                                    : edge.locked
                                      ? 'cursor-not-allowed'
                                      : 'cursor-ew-resize'
                            ]}
                            onpointerdown={(event) => pressEdge(event, edge.moving)}>
                            <title>
                                {edge.locked ??
                                    `${formatNumber(edge.z)} ${unit} · drag to move one side (Ctrl: snap, all ends here)`}
                            </title>
                        </rect>
                    {/each}

                    {#if mesh && view}
                        {@const pixels = plotWidth / view.span}
                        {#each [[mesh.nodes[0], mesh.extent[0]], [mesh.extent[1], mesh.nodes[mesh.nodes.length - 1]]] as [from, to], index (index)}
                            {#if to > from}
                                <rect
                                    x={x(from)}
                                    y={band.top}
                                    width={x(to) - x(from)}
                                    height={band.bottom - band.top}
                                    class="fill-warn/10"
                                    pointer-events="none" />
                                <text
                                    x={(x(from) + x(to)) / 2}
                                    y={band.bottom - 4}
                                    text-anchor="middle"
                                    class="fill-warn pointer-events-none text-[10px]">
                                    PML
                                </text>
                            {/if}
                        {/each}
                        <path
                            d={drawnNodes(mesh.nodes, pixels)
                                .map((z) => `M${x(z)} ${band.top}V${band.bottom}`)
                                .join('')}
                            class="stroke-fg/35"
                            stroke-width="1"
                            pointer-events="none" />
                        {#each mesh.runs as run, index (index)}
                            <rect
                                x={x(run.start)}
                                y={band.bottom + 2}
                                width={Math.max(0.5, x(run.end) - x(run.start))}
                                height="5"
                                class={resolutionStyle[run.resolution]}>
                                <title>{runTitle(run)}</title>
                            </rect>
                        {/each}
                    {/if}

                    {#if drag?.active}
                        {#each [...new Set(drag.moving.map((end) => end.z + drag!.offset))] as z (z)}
                            <line
                                x1={x(z)}
                                x2={x(z)}
                                y1={band.top}
                                y2={band.bottom}
                                class="stroke-accent pointer-events-none"
                                stroke-width="2" />
                            <text
                                x={x(z)}
                                y={band.top - 4}
                                text-anchor="middle"
                                class="fill-accent pointer-events-none text-[10px] font-medium tabular-nums">
                                {formatAt(z, precision)}
                                {unit}
                            </text>
                        {/each}
                    {/if}

                    {#each densities as density (density.id)}
                        {@const chosen = density.id === selectedExcitation}
                        {@const left = x(density.start)}
                        <g
                            role="button"
                            tabindex="-1"
                            aria-label="Current density {density.name}"
                            class="cursor-pointer outline-none"
                            onclick={() => {
                                if (!swallowClick) select(store.id, 'excitations', density.id);
                            }}
                            onkeydown={() => {}}>
                            <title>
                                {`${density.name} · current density from z = ${formatNumber(density.start)} to ${formatNumber(density.end)} ${unit}`}
                            </title>
                            <rect
                                x={left}
                                y={band.bottom - 6}
                                width={Math.max(x(density.end) - left, 2)}
                                height="6"
                                class={chosen ? 'fill-warn' : 'fill-warn/50'}
                                stroke="none" />
                        </g>
                    {/each}

                    {#each feeds as feed (feed.id)}
                        {@const px = x(feed.z)}
                        {@const chosen = feed.id === selectedExcitation}
                        {@const cy = (band.top + band.bottom) / 2}
                        {@const drawn = sheetGlyph(glyphKinds.get(`excitations-${feed.id}`))}
                        <g
                            role="button"
                            tabindex="-1"
                            aria-label="{feedLabels[feed.type]} {feed.name}"
                            class="cursor-pointer outline-none"
                            onclick={() => {
                                if (!swallowClick) select(store.id, 'excitations', feed.id);
                            }}
                            onkeydown={() => {}}>
                            <title>
                                {`${feed.name} · ${feedNames[feed.type]} at z = ${formatNumber(feed.z)} ${unit}`}
                            </title>
                            <line
                                x1={px}
                                x2={px}
                                y1={band.top}
                                y2={band.bottom}
                                class="stroke-transparent"
                                stroke-width="8" />
                            {#if drawn}
                                {@render sheetWithGlyph(px, cy, drawn, chosen)}
                            {:else}
                                <line
                                    x1={px}
                                    x2={px}
                                    y1={band.top}
                                    y2={band.bottom}
                                    class="stroke-warn"
                                    stroke-width={chosen ? 3 : 2} />
                                <circle
                                    cx={px}
                                    {cy}
                                    r="7"
                                    class={chosen
                                        ? 'fill-warn stroke-warn'
                                        : 'fill-panel stroke-warn'}
                                    stroke-width="1.5" />
                                <!-- A field source's double wave. -->
                                <path
                                    d="M {px - 4} {cy - 2} q 2 -3 4 0 t 4 0 M {px - 4} {cy +
                                        2} q 2 -3 4 0 t 4 0"
                                    fill="none"
                                    class={chosen ? 'stroke-panel' : 'stroke-warn'}
                                    stroke-width="1.5" />
                            {/if}
                        </g>
                    {/each}

                    {#each sheets as sheet (sheet.id)}
                        {@const px = x(sheet.z)}
                        {@const chosen = sheet.id === selectedElement}
                        <g
                            role="button"
                            tabindex="-1"
                            aria-label="Element {sheet.name}"
                            class="cursor-pointer outline-none"
                            onclick={() => {
                                if (!swallowClick) select(store.id, 'elements', sheet.id);
                            }}
                            onkeydown={() => {}}>
                            <title>
                                {`${sheet.name} · lumped element at z = ${formatNumber(sheet.z)} ${unit}`}
                            </title>
                            <line
                                x1={px}
                                x2={px}
                                y1={band.top}
                                y2={band.bottom}
                                class="stroke-transparent"
                                stroke-width="8" />
                            {@render sheetWithGlyph(
                                px,
                                (band.top + band.bottom) / 2,
                                sheetGlyph(glyphKinds.get(`elements-${sheet.id}`)) ?? {
                                    stroke: '',
                                    fill: '',
                                    color: null
                                },
                                chosen
                            )}
                        </g>
                    {/each}

                    {#each probes as probe (probe.id)}
                        {@const px = x(probe.z)}
                        <g
                            role="button"
                            tabindex="-1"
                            aria-label="Probe {probe.name}"
                            class={probeDrag?.active
                                ? 'outline-none'
                                : isLiteral(probe.expression)
                                  ? 'cursor-ew-resize outline-none'
                                  : 'cursor-not-allowed outline-none'}
                            onpointerdown={(event) => pressProbe(event, probe.id)}
                            onclick={() => {
                                if (!swallowClick) select(store.id, 'outputs', probe.id);
                            }}
                            onkeydown={() => {}}>
                            <title>
                                {`${probe.name} · ${probe.field} at z = ${formatNumber(probe.z)} ${unit}\n${
                                    isLiteral(probe.expression)
                                        ? 'Drag to move (Ctrl: snap)'
                                        : `Position is ${probe.expression}; change it in the Outputs editor`
                                }`}
                            </title>
                            {#if probeDrag?.active && probeDrag.id === probe.id && !probeDrag.locked}
                                <text
                                    x={px}
                                    y={band.top - 6}
                                    text-anchor="middle"
                                    class="fill-accent pointer-events-none text-[10px] font-medium tabular-nums">
                                    {formatAt(probe.z, precision)}
                                    {unit}
                                </text>
                            {/if}
                            <line
                                x1={px}
                                x2={px}
                                y1={band.top}
                                y2={band.bottom}
                                class={probe.id === selectedOutput ? 'stroke-accent' : 'stroke-fg'}
                                stroke-width={probe.id === selectedOutput ? 2 : 1}
                                stroke-dasharray="2 2" />
                            <circle
                                cx={px}
                                cy={band.top}
                                r={probe.id === selectedOutput ? 4.5 : 3.5}
                                class={probe.id === selectedOutput ? 'fill-accent' : 'fill-fg'} />
                            <!-- A wider target than the thin line. -->
                            <rect
                                x={px - 5}
                                y={band.top}
                                width="10"
                                height={band.bottom - band.top}
                                fill="transparent" />
                        </g>
                    {/each}

                    {#each sources as source (source.id)}
                        {@const sx = x(source.z) + source.inward * 4}
                        {@const sy = band.top + 14 + source.slot * 16}
                        {@const chosen = source.id === selectedExcitation}
                        <g
                            role="button"
                            tabindex="-1"
                            aria-label="{source.port ? 'Port' : 'Plane wave'} {source.name}"
                            class="cursor-pointer outline-none"
                            onclick={() => {
                                if (!swallowClick) select(store.id, 'excitations', source.id);
                            }}
                            onkeydown={() => {}}>
                            <title>{`${source.port ? 'Port' : 'Plane wave'} ${source.name}`}</title>
                            <path
                                d="M {sx} {sy - 6} L {sx + source.inward * 10} {sy} L {sx} {sy +
                                    6} Z"
                                class={[
                                    source.port ? 'fill-warn' : 'fill-ok',
                                    chosen ? 'stroke-accent' : 'stroke-canvas'
                                ]}
                                stroke-width={chosen ? 2 : 1} />
                            <text
                                x={sx + source.inward * 13}
                                y={sy + 4}
                                text-anchor={source.inward > 0 ? 'start' : 'end'}
                                class="fill-fg text-[10px] font-medium">
                                {source.name}
                            </text>
                        </g>
                    {/each}

                    {#each faces as face (face.anchor)}
                        {@const mark = marks[face.boundary]}
                        <line
                            x1={x(face.z)}
                            x2={x(face.z)}
                            y1={band.top - 6}
                            y2={band.bottom + 6}
                            class={mark.style}
                            stroke-width="1.5" />
                        <text
                            x={x(face.z) + (face.anchor === 'start' ? 3 : -3)}
                            y={band.top - 6}
                            text-anchor={face.anchor}
                            class="fill-muted text-[10px]">
                            {mark.label}
                        </text>
                    {/each}
                </g>

                <line
                    x1={margin.left}
                    x2={width - margin.right}
                    y1={band.bottom + 10}
                    y2={band.bottom + 10}
                    class="stroke-line-strong" />
                {#each axis as tick, index (tick)}
                    <line
                        x1={x(tick)}
                        x2={x(tick)}
                        y1={band.bottom + 10}
                        y2={band.bottom + 14}
                        class="stroke-line-strong" />
                    <text
                        x={x(tick)}
                        y={band.bottom + 26}
                        text-anchor="middle"
                        class="fill-muted text-[10px] tabular-nums">
                        {formatNumber(tick)}{index === axis.length - 1 ? ` ${unit}` : ''}
                    </text>
                {/each}
            </svg>
        {/if}

        {#if mapTimes}
            {@const times = mapTimes}
            <div class="flex flex-wrap items-center gap-x-4 gap-y-1 px-2 pb-2">
                <Playback
                    times={times.map((time) => time / timeUnit)}
                    unit={timeUnits[details.units.time]}
                    bind:index={frame} />
                <div
                    class="text-muted flex items-center gap-1 text-xs"
                    role="group"
                    aria-label="Preview span">
                    <span>Preview from</span>
                    <input
                        class="control h-7 w-20 tabular-nums"
                        type="number"
                        aria-label="Preview start"
                        value={formatNumber(times[0] / timeUnit)}
                        onchange={(event) => setSpan('start', event.currentTarget.value)} />
                    <span>to</span>
                    <input
                        class="control h-7 w-20 tabular-nums"
                        type="number"
                        aria-label="Preview end"
                        value={formatNumber(times[times.length - 1] / timeUnit)}
                        onchange={(event) => setSpan('end', event.currentTarget.value)} />
                    <span>{timeUnits[details.units.time]}</span>
                </div>
            </div>
        {/if}

        <div class="absolute top-1 right-1.5 flex flex-col gap-1">
            <button
                type="button"
                class="btn btn-ghost btn-sm size-6 px-0"
                title="Reset the view to the whole domain (scroll to zoom; Shift+scroll, middle-drag or drag the axis to pan)"
                aria-label="Reset view"
                disabled={!extent}
                onclick={resetView}>
                <Icon icon={scan} class="size-3.5" />
            </button>
            <button
                type="button"
                class={['btn btn-ghost btn-sm size-6 px-0', ui.sampledColors && 'text-accent']}
                title={ui.sampledColors
                    ? 'Drawing parametrized preview colors as the model samples them; click for one color per material'
                    : 'Drawing one color per material; click to draw parametrized preview colors as sampled'}
                aria-label="Sampled preview colors"
                aria-pressed={ui.sampledColors}
                onclick={() => (ui.sampledColors = !ui.sampledColors)}>
                <Icon icon={palette} class="size-3.5" />
            </button>
            {#if section === 'geometry'}
                <button
                    type="button"
                    class={[
                        'btn btn-ghost btn-sm size-6 px-0',
                        meshes.setting.show && 'text-accent'
                    ]}
                    title={!details.setups.length
                        ? 'Add a setup to see the mesh its mesher makes'
                        : meshes.setting.show
                          ? 'Hide the mesh'
                          : 'Show the mesh a setup’s mesher makes of the model'}
                    aria-label="Mesh"
                    aria-pressed={meshes.setting.show}
                    disabled={!details.setups.length}
                    onclick={meshes.toggle}>
                    <Icon icon={gridLines} class="size-3.5" />
                </button>
                {#if meshes.setting.show && meshes.setupId != null && view && extent}
                    <MeshPicker
                        {store}
                        loader={meshes}
                        summary={mesh
                            ? `${mesh.cells} cells, ${short(mesh.sizes[0])}–${short(mesh.sizes[1])} ${unit} · fewest ${short(mesh.fewest)} per wavelength`
                            : null} />
                {/if}
            {/if}
            <button
                type="button"
                class="btn btn-ghost btn-sm size-6 px-0"
                title="Add a shape after the last one"
                aria-label="Add a shape"
                onclick={addObject}>
                <Icon icon={plus} class="size-3.5" />
            </button>
            {#if selectedObject}
                <button
                    type="button"
                    class="btn btn-ghost btn-sm text-danger size-6 px-0"
                    title="Delete ‘{selectedObject.name}’"
                    aria-label="Delete ‘{selectedObject.name}’"
                    onclick={() => removeObject(selectedObject.id)}>
                    <Icon icon={trash} class="size-3.5" />
                </button>
            {/if}
        </div>

        {#if error}
            <button
                type="button"
                class="bg-panel border-line text-danger absolute bottom-1 left-1/2 -translate-x-1/2 rounded-md border px-2 py-0.5 text-xs shadow"
                title="Dismiss"
                onclick={() => (error = null)}>
                {error}
            </button>
        {/if}
    </div>
</div>

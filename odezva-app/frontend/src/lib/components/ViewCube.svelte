<script lang="ts">
    import { axisColors } from '$lib/axes3d';

    type Vec3 = [number, number, number];

    let {
        turn,
        orthographic,
        onlook,
        ondrag
    }: {
        /** The camera's world-to-view rotation, as a column-major 4 × 4. */
        turn: number[];
        /** Drawn flat, as the view is, rather than in perspective. */
        orthographic: boolean;
        /** Asked to look at the target from `direction`. */
        onlook: (direction: Vec3) => void;
        /** Dragged by `dx` and `dy` pixels: the view turns as the cube does. */
        ondrag?: (dx: number, dy: number) => void;
    } = $props();

    // Dragging the cube turns the view; a press that does not move clicks what it is on.
    // The pointer is captured only once it moves: captured, the click would go to the
    // cube rather than to the cell under it.
    let press: { x: number; y: number; moved: boolean } | null = null;
    let dragged = false;
    function down(event: PointerEvent) {
        if (!ondrag || event.button !== 0) return;
        press = { x: event.clientX, y: event.clientY, moved: false };
        dragged = false;
    }
    function move(event: PointerEvent) {
        if (!press) return;
        const [dx, dy] = [event.clientX - press.x, event.clientY - press.y];
        if (!press.moved && Math.hypot(dx, dy) < 3) return;
        if (!press.moved) {
            (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
        }
        press = { x: event.clientX, y: event.clientY, moved: true };
        dragged = true;
        ondrag?.(dx, dy);
    }
    function up() {
        press = null;
    }

    const HALF = 24;
    /** The box the cube and its axes' letters fit in. */
    const BOX = 120;
    /** From about as far as the view's camera sees a model it frames. */
    const DISTANCE = 3.3 * HALF * Math.sqrt(3);
    /** The axes run a gap away from the cube's edges at −x, −y, −z, and end
     * a little past its far faces. */
    const GAP = 5;
    const CORNER = -HALF - GAP;
    const LENGTH = 2 * HALF + GAP + 5;
    const AXES = [0, 1, 2].map((axis) => {
        const along: Vec3 = [0, 0, 0];
        along[axis] = 1;
        // Two strips crossed along the axis, so it shows from any side.
        const across: Vec3[] = [
            [0, 0, 0],
            [0, 0, 0]
        ];
        across[0][(axis + 1) % 3] = 1;
        across[1][(axis + 2) % 3] = 1;
        return { axis, along, across };
    });

    /** Each face: its outward normal, and its right and up directions as
     * read on it (z is up). */
    const faces: { name: string; n: Vec3; u: Vec3; v: Vec3 }[] = [
        { name: 'Top', n: [0, 0, 1], u: [1, 0, 0], v: [0, 1, 0] },
        { name: 'Bottom', n: [0, 0, -1], u: [1, 0, 0], v: [0, -1, 0] },
        { name: 'Front', n: [0, -1, 0], u: [1, 0, 0], v: [0, 0, 1] },
        { name: 'Back', n: [0, 1, 0], u: [-1, 0, 0], v: [0, 0, 1] },
        { name: 'Right', n: [1, 0, 0], u: [0, 1, 0], v: [0, 0, 1] },
        { name: 'Left', n: [-1, 0, 0], u: [0, -1, 0], v: [0, 0, 1] }
    ];

    // CSS's y points down where the view's points up.
    const cube = $derived(
        `matrix3d(${turn.map((value, index) => (index % 4 === 1 ? -value : value)).join(',')})`
    );

    /** A face's place: its right along u, its down along −v, its front
     * along n, HALF out from the middle. */
    const placed = ({ n, u, v }: (typeof faces)[number]) =>
        `matrix3d(${[...u, 0, ...v.map((x) => -x), 0, ...n, 0, ...n.map((x) => x * HALF), 1].join(',')})`;

    /** A strip from the axes' corner along `along`, its width across
     * `across`. */
    function strip(along: Vec3, across: Vec3): string {
        const normal: Vec3 = [
            along[1] * across[2] - along[2] * across[1],
            along[2] * across[0] - along[0] * across[2],
            along[0] * across[1] - along[1] * across[0]
        ];
        const at = [CORNER, CORNER, CORNER].map((c, k) => c - across[k]);
        return `matrix3d(${[...along, 0, ...across, 0, ...normal, 0, ...at, 1].join(',')})`;
    }

    /** Undoes the cube's turn, so that a letter faces the viewer. */
    const facing = $derived(
        `matrix3d(${Array.from({ length: 16 }, (_, index) => {
            const [column, row] = [Math.floor(index / 4), index % 4];
            if (column === 3 || row === 3) return column === row ? 1 : 0;
            return turn[row * 4 + column] * (column === 1 ? -1 : 1);
        }).join(',')})`
    );

    /** An axis' letter, just past its tip. */
    function letter(axis: number): string {
        const at = [CORNER, CORNER, CORNER];
        at[axis] += LENGTH + 7;
        return `translate3d(${at.join('px,')}px) ${facing} translate(-50%, -50%)`;
    }

    /** The view from cell (row, column) of a face: its face, an edge or a
     * corner. */
    function direction({ n, u, v }: (typeof faces)[number], row: number, column: number): Vec3 {
        return [0, 1, 2].map((k) => n[k] + (column - 1) * u[k] + (1 - row) * v[k]) as Vec3;
    }

    function named(d: Vec3): string {
        const parts = [
            d[2] > 0 ? 'top' : d[2] < 0 ? 'bottom' : '',
            d[1] < 0 ? 'front' : d[1] > 0 ? 'back' : '',
            d[0] < 0 ? 'left' : d[0] > 0 ? 'right' : ''
        ].filter(Boolean);
        const text = parts.join(' ');
        return text.charAt(0).toUpperCase() + text.slice(1);
    }
</script>

<div
    class="pointer-events-none absolute right-1 bottom-1"
    style="width: {BOX}px; height: {BOX}px; perspective: {orthographic ? 'none' : `${DISTANCE}px`}"
    role="group"
    aria-label="View cube">
    <div
        class={['absolute top-1/2 left-1/2', ondrag && 'cursor-grab']}
        style="transform-style: preserve-3d; transform: {cube}"
        role="presentation"
        onpointerdown={down}
        onpointermove={move}
        onpointerup={up}
        onpointercancel={up}
        onclickcapture={(event) => {
            if (!dragged) return;
            dragged = false;
            event.stopPropagation();
            event.preventDefault();
        }}>
        {#each AXES as { axis, along, across } (axis)}
            {#each across as side, index (index)}
                <div
                    class="absolute top-0 left-0"
                    style="width: {LENGTH}px; height: 2px; transform-origin: 0 0; transform: {strip(
                        along,
                        side
                    )}; background: {axisColors[axis]}">
                </div>
            {/each}
        {/each}
        {#each AXES as { axis } (axis)}
            <span
                class="absolute top-0 left-0 text-[11px] leading-none font-semibold"
                style="transform: {letter(axis)}; color: {axisColors[axis]}">
                {'XYZ'[axis]}
            </span>
        {/each}
        {#each faces as face (face.name)}
            <div
                class="border-line bg-panel text-muted pointer-events-auto absolute grid grid-cols-3 grid-rows-3 border text-[9px] font-medium"
                style="left: {-HALF}px; top: {-HALF}px; width: {2 * HALF}px; height: {2 *
                    HALF}px; transform: {placed(face)}; backface-visibility: hidden">
                <span
                    class="pointer-events-none absolute inset-0 flex items-center justify-center uppercase">
                    {face.name}
                </span>
                {#each [0, 1, 2] as row (row)}
                    {#each [0, 1, 2] as column (column)}
                        {@const d = direction(face, row, column)}
                        <button
                            type="button"
                            class="hover:bg-accent/30 relative"
                            title={named(d)}
                            aria-label="View from {named(d).toLowerCase()}"
                            onclick={() => onlook(d)}>
                        </button>
                    {/each}
                {/each}
            </div>
        {/each}
    </div>
</div>

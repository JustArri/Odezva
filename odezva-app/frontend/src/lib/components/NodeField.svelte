<script lang="ts">
    import { nearest } from '$lib/fieldMap';
    import { formatValue } from '$lib/units';

    let {
        nodes,
        index,
        onchange,
        name,
        unit,
        label,
        disabled = false
    }: {
        /** The positions it picks among, ascending, in display units. */
        nodes: ArrayLike<number>;
        index: number;
        onchange: (index: number) => void;
        /** What the value is, shown before it, such as `x`. */
        name: string;
        unit: string;
        /** The field's accessible name. */
        label: string;
        disabled?: boolean;
    } = $props();

    // As Blender's number fields: a drag sideways moves the value (Shift finer), a click
    // types one, arrow keys step a node; the fill shows where it is along the range.
    let editing = $state(false);
    let text = $state('');
    let start: { x: number; value: number } | null = null;
    let moved = false;

    const last = $derived(nodes.length - 1);
    const fill = $derived(last > 0 ? (index / last) * 100 : 0);

    function set(next: number) {
        const clamped = Math.min(Math.max(next, 0), last);
        if (clamped !== index) onchange(clamped);
    }

    function down(event: PointerEvent) {
        if (disabled || editing || event.button !== 0) return;
        start = { x: event.clientX, value: nodes[index] };
        moved = false;
        (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    }

    function move(event: PointerEvent) {
        if (!start) return;
        const dx = event.clientX - start.x;
        if (!moved && Math.abs(dx) < 3) return;
        moved = true;
        const span = nodes[last] - nodes[0];
        const width = (event.currentTarget as HTMLElement).clientWidth || 200;
        const perPixel = (span / width) * (event.shiftKey ? 0.1 : 1);
        set(nearest(nodes, start.value + dx * perPixel));
    }

    function up() {
        if (!start) return;
        start = null;
        if (!moved) {
            text = formatValue(nodes[index]).replace('−', '-');
            editing = true;
        }
    }

    function commit() {
        const value = Number(text.replace('−', '-').trim());
        editing = false;
        if (text.trim() && Number.isFinite(value)) set(nearest(nodes, value));
    }

    function key(event: KeyboardEvent) {
        if (event.key === 'ArrowLeft' || event.key === 'ArrowDown') set(index - 1);
        else if (event.key === 'ArrowRight' || event.key === 'ArrowUp') set(index + 1);
        else if (event.key === 'Home') set(0);
        else if (event.key === 'End') set(last);
        else if (event.key === 'Enter') {
            text = formatValue(nodes[index]).replace('−', '-');
            editing = true;
        } else return;
        event.preventDefault();
    }

    function focusInput(element: HTMLInputElement) {
        element.focus();
        element.select();
    }
</script>

{#if editing}
    <input
        class="control h-7 w-full px-2 text-right text-xs tabular-nums"
        aria-label="{label}, in {unit}"
        bind:value={text}
        use:focusInput
        onblur={commit}
        onkeydown={(event) => {
            if (event.key === 'Enter') commit();
            else if (event.key === 'Escape') editing = false;
        }} />
{:else}
    <div
        class={[
            'border-line-strong bg-raised relative flex h-7 w-full items-center overflow-hidden rounded-md border px-2 text-xs tabular-nums select-none',
            disabled ? 'opacity-40' : 'focus-visible:border-accent cursor-ew-resize outline-none'
        ]}
        role="slider"
        tabindex={disabled ? -1 : 0}
        aria-label={label}
        aria-valuemin={0}
        aria-valuemax={last}
        aria-valuenow={index}
        aria-valuetext="{name} = {formatValue(nodes[index])} {unit}"
        aria-disabled={disabled}
        title={disabled
            ? undefined
            : 'Drag sideways to move it (Shift for finer), click to type a position, arrow keys step a grid line'}
        onpointerdown={down}
        onpointermove={move}
        onpointerup={up}
        onpointercancel={() => (start = null)}
        onkeydown={key}>
        <div class="bg-accent/25 absolute inset-y-0 left-0" style:width="{fill}%"></div>
        <span class="text-muted relative">{name}</span>
        <span class="relative ml-auto">{formatValue(nodes[index])} {unit}</span>
    </div>
{/if}

<script lang="ts">
    // A number to drag, as Blender's fields: dragging sideways changes it, a click types
    // it, the arrows at its ends step it, as do the arrow keys and the wheel.
    let {
        value,
        min,
        max,
        step = 1,
        /** Pixels of drag per step. */
        pixels = 6,
        label,
        prefix = '',
        suffix = '',
        title,
        disabled = false,
        /** Narrower, for a row of several. */
        narrow = false,
        onchange
    }: {
        value: number;
        min: number;
        max: number;
        step?: number;
        pixels?: number;
        label: string;
        prefix?: string;
        suffix?: string;
        title?: string;
        disabled?: boolean;
        narrow?: boolean;
        onchange: (value: number) => void;
    } = $props();

    const widest = $derived(
        [min, max, value]
            .map((v) => `${prefix}${v}${suffix}`)
            .reduce((a, b) => (b.length > a.length ? b : a))
    );

    let editing = $state(false);
    let input = $state<HTMLInputElement>();

    const clamp = (v: number) =>
        Math.min(max, Math.max(min, Math.round((v - min) / step) * step + min));
    const set = (v: number) => {
        const next = clamp(v);
        if (next !== value) onchange(next);
    };

    // A press that does not move is a click, which types the value.
    let start: { x: number; value: number; moved: boolean } | null = null;
    function down(event: PointerEvent) {
        if (disabled || editing || event.button !== 0) return;
        (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
        start = { x: event.clientX, value, moved: false };
    }
    function move(event: PointerEvent) {
        if (!start) return;
        const dx = event.clientX - start.x;
        if (!start.moved && Math.abs(dx) < 3) return;
        start.moved = true;
        set(start.value + Math.round(dx / pixels) * step);
    }
    function up() {
        if (start && !start.moved) {
            editing = true;
            queueMicrotask(() => input?.select());
        }
        start = null;
    }
    function commit(text: string) {
        editing = false;
        const typed = Number(text);
        if (Number.isFinite(typed)) set(typed);
    }
</script>

{#if editing}
    <input
        bind:this={input}
        class={['control h-7 py-0 text-center text-xs tabular-nums', narrow ? 'w-16' : 'w-24']}
        type="number"
        aria-label={label}
        {min}
        {max}
        {step}
        {value}
        onblur={(event) => commit(event.currentTarget.value)}
        onkeydown={(event) => {
            if (event.key === 'Enter') commit(event.currentTarget.value);
            if (event.key === 'Escape') editing = false;
        }} />
{:else}
    <div
        class={[
            'control group flex h-7 w-auto items-center justify-between gap-0.5 px-0.5 py-0 text-xs whitespace-nowrap tabular-nums select-none',
            narrow ? 'min-w-16' : 'min-w-24',
            disabled ? 'opacity-40' : 'cursor-ew-resize'
        ]}
        role="spinbutton"
        tabindex={disabled ? -1 : 0}
        aria-label={label}
        aria-valuenow={value}
        aria-valuemin={min}
        aria-valuemax={max}
        aria-disabled={disabled}
        {title}
        onpointerdown={down}
        onpointermove={move}
        onpointerup={up}
        onpointercancel={up}
        onwheel={(event) => {
            if (disabled) return;
            event.preventDefault();
            set(value + (event.deltaY < 0 ? step : -step));
        }}
        onkeydown={(event) => {
            if (disabled) return;
            if (event.key === 'ArrowRight' || event.key === 'ArrowUp') set(value + step);
            else if (event.key === 'ArrowLeft' || event.key === 'ArrowDown') set(value - step);
            else if (event.key === 'Enter') editing = true;
            else return;
            event.preventDefault();
        }}>
        <button
            type="button"
            class="text-muted hover:text-fg invisible px-1 group-hover:visible"
            tabindex="-1"
            aria-label="Less"
            {disabled}
            onpointerdown={(event) => event.stopPropagation()}
            onclick={() => set(value - step)}>
            ‹
        </button>
        <!-- As wide as the widest value, so dragging never reflows a row. -->
        <span class="grid">
            <span class="invisible col-start-1 row-start-1" aria-hidden="true">{widest}</span>
            <span class="col-start-1 row-start-1">{prefix}{value}{suffix}</span>
        </span>
        <button
            type="button"
            class="text-muted hover:text-fg invisible px-1 group-hover:visible"
            tabindex="-1"
            aria-label="More"
            {disabled}
            onpointerdown={(event) => event.stopPropagation()}
            onclick={() => set(value + step)}>
            ›
        </button>
    </div>
{/if}

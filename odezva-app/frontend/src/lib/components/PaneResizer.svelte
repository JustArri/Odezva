<script lang="ts">
    import { ui } from '$lib/state/ui.svelte';

    /** The pane it resizes: the list on its left, or the form on its right. */
    let { pane }: { pane: 'list' | 'form' } = $props();

    const width = () => (pane === 'list' ? ui.listWidth : ui.formWidth);
    const setWidth = (value: number) => {
        if (pane === 'list') ui.listWidth = value;
        else ui.formWidth = value;
    };
    // The list grows as the handle goes right, the form as it goes left.
    const sign = $derived(pane === 'list' ? 1 : -1);

    function start(event: PointerEvent) {
        event.preventDefault();
        const startX = event.clientX;
        const startWidth = width();
        const move = (moved: PointerEvent) =>
            setWidth(startWidth + sign * (moved.clientX - startX));
        const up = () => {
            window.removeEventListener('pointermove', move);
            window.removeEventListener('pointerup', up);
            document.body.style.cursor = '';
            document.body.style.userSelect = '';
        };
        document.body.style.cursor = 'col-resize';
        document.body.style.userSelect = 'none';
        window.addEventListener('pointermove', move);
        window.addEventListener('pointerup', up);
    }
</script>

<!-- No width of its own: the handle straddles the panes' border. -->
<div class="relative w-0 shrink-0">
    <button
        type="button"
        class="hover:bg-accent/40 absolute inset-y-0 -left-1 z-10 w-2 cursor-col-resize"
        aria-label="Resize the {pane === 'list' ? 'list' : 'form'} (arrow keys)"
        title="Drag to resize; double-click for the default width"
        onpointerdown={start}
        ondblclick={() => setWidth(pane === 'list' ? 288 : 416)}
        onkeydown={(event) => {
            if (event.key === 'ArrowLeft') setWidth(width() - sign * 24);
            if (event.key === 'ArrowRight') setWidth(width() + sign * 24);
        }}>
    </button>
</div>

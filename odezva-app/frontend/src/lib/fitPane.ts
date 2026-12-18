/**
 * Fits `element` to the pane that scrolls it: calls `fit` with the height its flexible part
 * (`flexible()` tall now) can take so that it, and what stands below it in the pane, show
 * whole. What stands beside it, such as a column of controls, does not count. Returns the
 * cleanup.
 */
export function fitToPane(
    element: HTMLElement,
    flexible: () => number,
    fit: (height: number) => void
): () => void {
    let pane = element.parentElement;
    while (pane && !/(auto|scroll)/.test(getComputedStyle(pane).overflowY)) {
        pane = pane.parentElement;
    }
    if (!pane) return () => {};
    const scroller = pane;
    const measure = () => {
        const own = element.getBoundingClientRect();
        // What follows each enclosing box and starts below it, up to the pane.
        let below = 0;
        let node: Element | null = element;
        while (node && node !== scroller) {
            const bottom = node.getBoundingClientRect().bottom;
            let lowest = bottom;
            for (let after = node.nextElementSibling; after; after = after.nextElementSibling) {
                const box = after.getBoundingClientRect();
                if (box.height > 0 && box.top >= bottom - 1) lowest = Math.max(lowest, box.bottom);
            }
            below += lowest - bottom;
            node = node.parentElement;
        }
        const top = own.top - scroller.getBoundingClientRect().top + scroller.scrollTop;
        const padding = parseFloat(getComputedStyle(scroller).paddingBottom) || 0;
        const chrome = own.height - flexible();
        fit(Math.floor(scroller.clientHeight - top - padding - below - chrome));
    };
    const observer = new ResizeObserver(measure);
    // Every box up to the pane: what follows the view, such as a section opened or folded,
    // resizes one of them without resizing the pane.
    observer.observe(scroller);
    for (let box = element.parentElement; box && box !== scroller; box = box.parentElement) {
        observer.observe(box);
    }
    measure();
    return () => observer.disconnect();
}

<script lang="ts">
    /**
     * A quantity's name, such as `|E⃗|` or `Re Êx`, in the bundled math font,
     * which has the combining hat (U+0302) and arrow (U+20D7) the sans font
     * lacks.
     */
    let { name }: { name: string } = $props();
</script>

<span class="font-math">{name}</span>

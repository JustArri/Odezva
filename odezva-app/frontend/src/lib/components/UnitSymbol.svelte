<script lang="ts">
    let { base, sub }: { base: string; sub: string } = $props();
</script>

<!-- prettier-ignore -->
<span class="whitespace-nowrap">{base}<sub>{sub}</sub></span>

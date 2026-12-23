<script lang="ts">
    import Help from './Help.svelte';
    import Icon from '@iconify/svelte';
    import plus from '@iconify-icons/lucide/plus';
    import trash from '@iconify-icons/lucide/trash-2';
    import x from '@iconify-icons/lucide/x';
    import type {
        ExprInfo,
        MeshRuleExprInfo,
        MeshRuleString,
        ProjectDetails,
        SolverSetupString
    } from '$lib/generated/editor/models';
    import { treeRows } from '$lib/tree';
    import { loadTags, tagsOf } from '$lib/tags.svelte';
    import ExprInput from './ExprInput.svelte';

    let {
        details,
        setup,
        rules,
        unit,
        commit
    }: {
        details: ProjectDetails;
        /** The setup as written. */
        setup: SolverSetupString;
        /** Its rules as the server reports them, with their values. */
        rules: MeshRuleExprInfo[];
        /** The project's length unit. */
        unit: string;
        commit: (setup: SolverSetupString) => Promise<unknown>;
    } = $props();

    const written = $derived(setup.mesh_rules ?? []);
    let open = $state<boolean | null>(null);
    const shown = $derived(open ?? written.length > 0);
    const rows = $derived(treeRows(details, new Set()));
    $effect(() => loadTags(details));
    const tags = $derived(tagsOf(details).map((info) => info.tag));

    const absent: ExprInfo = { expression: '', value: { kind: 'unevaluated' } };

    const save = (next: MeshRuleString[]) => commit({ ...setup, mesh_rules: next });
    const change = (index: number, rule: MeshRuleString) =>
        save(written.map((old, i) => (i === index ? rule : old)));

    /** Sets or, with an empty expression, leaves out an optional field. */
    function field(index: number, key: 'step' | 'cells_across' | 'edge_step' | 'buffer') {
        return (expression: string) => {
            const rule: MeshRuleString = { ...written[index] };
            if (expression.trim()) rule[key] = expression.trim();
            else delete rule[key];
            return change(index, rule);
        };
    }

    const nameOf = (id: number) =>
        details.geometry.find((node) => node.id === id)?.name ?? `node ${id}`;

    /** Adds a node (`node:3`) or a tag (`tag:feed`) to a rule's selection. */
    function pick(index: number, value: string) {
        const rule = written[index];
        const [kind, rest] = [
            value.slice(0, value.indexOf(':')),
            value.slice(value.indexOf(':') + 1)
        ];
        if (kind === 'node') {
            const id = Number(rest);
            if (rule.nodes?.includes(id)) return;
            return change(index, { ...rule, nodes: [...(rule.nodes ?? []), id] });
        }
        if (rule.tags?.includes(rest)) return;
        return change(index, { ...rule, tags: [...(rule.tags ?? []), rest] });
    }

    function unpick(index: number, kind: 'nodes' | 'tags', value: number | string) {
        const rule = written[index];
        const list = (rule[kind] ?? []) as (number | string)[];
        return change(index, { ...rule, [kind]: list.filter((entry) => entry !== value) });
    }
</script>

<section class="grid gap-2">
    <div class="flex items-center gap-1.5">
        <button
            type="button"
            class="eyebrow flex items-center gap-2 text-left"
            aria-expanded={shown}
            onclick={() => (open = !shown)}>
            <span>{shown ? '▾' : '▸'} Mesh rules</span>
            {#if written.length}
                <span class="text-muted normal-case">{written.length}</span>
            {/if}
        </button>
        <Help title="Mesh rules">
            <p>Finer cells over chosen geometry.</p>
            <ul>
                <li>
                    A <b>step</b>
                    is the largest cell over each chosen part's box.
                </li>
                <li>
                    <b>Cells across</b>
                    sets at least that many across it.
                </li>
                <li>
                    An <b>edge step</b>
                    refines around its faces.
                </li>
                <li>
                    The <b>buffer</b>
                    is how many refined cells reach out around them (3 when empty).
                </li>
                <li>
                    <b>Ignore</b>
                    keeps the part from placing mesh lines of its own.
                </li>
            </ul>
            <p>Where rules and settings overlap, the finest cell wins.</p>
        </Help>
    </div>
    {#if shown}
        {#each written as rule, index (index)}
            {@const info = rules[index]}
            <div class="border-line grid gap-3 rounded-md border p-3">
                <div class="flex flex-wrap items-center gap-1.5">
                    <span class="label mr-1">Rule {index + 1}</span>
                    {#each rule.nodes ?? [] as id (id)}
                        <span
                            class="bg-inset flex items-center gap-1 rounded px-1.5 py-0.5 text-xs">
                            {nameOf(id)}
                            <button
                                type="button"
                                class="text-muted hover:text-fg"
                                aria-label="Remove {nameOf(id)} from rule {index + 1}"
                                onclick={() => unpick(index, 'nodes', id)}>
                                <Icon icon={x} class="size-3" />
                            </button>
                        </span>
                    {/each}
                    {#each rule.tags ?? [] as tag (tag)}
                        <span
                            class="bg-inset flex items-center gap-1 rounded px-1.5 py-0.5 text-xs">
                            #{tag}
                            <button
                                type="button"
                                class="text-muted hover:text-fg"
                                aria-label="Remove tag {tag} from rule {index + 1}"
                                onclick={() => unpick(index, 'tags', tag)}>
                                <Icon icon={x} class="size-3" />
                            </button>
                        </span>
                    {/each}
                    <select
                        class="control h-7 w-40 text-xs"
                        aria-label="Add geometry to rule {index + 1}"
                        value=""
                        onchange={(event) => {
                            const value = event.currentTarget.value;
                            event.currentTarget.value = '';
                            if (value) pick(index, value);
                        }}>
                        <option value="">Add geometry…</option>
                        {#each rows as row (`${row.kind}:${row.item.id}`)}
                            <option value="node:{row.item.id}">
                                {' '.repeat(row.depth * 2)}{row.item.name}
                            </option>
                        {/each}
                        {#each tags as tag (tag)}
                            <option value="tag:{tag}">#{tag}</option>
                        {/each}
                    </select>
                    <button
                        type="button"
                        class="text-danger hover:bg-danger-soft ml-auto rounded p-1.5"
                        title="Delete rule {index + 1}"
                        aria-label="Delete rule {index + 1}"
                        onclick={() => save(written.filter((_, i) => i !== index))}>
                        <Icon icon={trash} class="size-3.5" />
                    </button>
                </div>
                <div class="grid grid-cols-2 gap-3">
                    <ExprInput
                        label="Step"
                        {unit}
                        info={info?.step ?? absent}
                        commit={field(index, 'step')} />
                    <ExprInput
                        label="Cells across"
                        info={info?.cells_across ?? absent}
                        commit={field(index, 'cells_across')} />
                    <ExprInput
                        label="Edge step"
                        {unit}
                        info={info?.edge_step ?? absent}
                        commit={field(index, 'edge_step')} />
                    <ExprInput
                        label="Buffer, cells"
                        info={info?.buffer ?? absent}
                        commit={field(index, 'buffer')} />
                </div>
                <label class="flex items-center gap-2 text-sm">
                    <input
                        type="checkbox"
                        checked={rule.ignore ?? false}
                        onchange={(event) =>
                            change(index, { ...rule, ignore: event.currentTarget.checked })} />
                    Ignore: no mesh lines of its own
                </label>
            </div>
        {/each}
        <button
            type="button"
            class="btn btn-sm text-accent hover:bg-hover w-fit gap-1"
            onclick={() => save([...written, {}])}>
            <Icon icon={plus} class="size-3.5" />
            Add a rule
        </button>
    {/if}
</section>

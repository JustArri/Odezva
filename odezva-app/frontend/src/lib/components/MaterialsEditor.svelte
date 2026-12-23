<script lang="ts">
    import { materialOf } from '$lib/nodes';
    import WorkspaceCanvas from './WorkspaceCanvas.svelte';
    import { formPane, formWidth, workspaceCanvas } from '$lib/state/workspace';
    import PaneResizer from './PaneResizer.svelte';
    import * as edits from '$lib/edits';
    import { errorMessage } from '$lib/api/fetch';
    import type {
        ColorScale,
        MaterialColorExprInfo,
        MaterialInfo,
        MaterialKindString,
        MaterialPatch,
        NormalMaterialExprInfo,
        PreviewColorInput
    } from '$lib/generated/editor/models';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { select, selectedId } from '$lib/selection';
    import { toSource } from '$lib/source';
    import {
        colorChannel,
        colorChannels,
        colorScaleNames,
        colorTypeNames,
        colorVaries,
        convertColor,
        cssColor,
        freshName,
        hexColor,
        kindSource,
        paletteColor,
        parseHex,
        summarize
    } from '$lib/materials';
    import EntityList from './EntityList.svelte';
    import ExprInput from './ExprInput.svelte';
    import OptionalExpr from './OptionalExpr.svelte';
    import TextCell from './TextCell.svelte';
    import DispersionTerms from './DispersionTerms.svelte';
    import DispersionTableEditor from './DispersionTableEditor.svelte';
    import MaterialResponse from './MaterialResponse.svelte';
    import Help from './Help.svelte';
    import { constant } from '$lib/geometry';
    import { formatNumber, frequencyUnits, unitOf } from '$lib/units';

    let { store }: { store: ProjectStore } = $props();

    const canvas = workspaceCanvas();

    const details = $derived(store.details!);
    const materials = $derived(details.materials);
    const material = $derived(materials.find((entry) => entry.id === selectedId()) ?? null);
    let error = $state<string | null>(null);

    const users = $derived.by(() => {
        if (!material) return [];
        const list = details.geometry
            .filter((node) => materialOf(node) === material.id)
            .map((node) => node.path);
        if (details.domain.background === material.id) list.unshift('domain background');
        return list;
    });

    async function add() {
        error = null;
        try {
            const created = await edits.materials.create(store, {
                name: freshName('material', materials),
                preview_color: paletteColor(materials.length),
                kind: { type: 'normal', epsilon_r: '1', mu_r: '1', sigma: '0', sigma_m: '0' }
            });
            await select(store.id, 'materials', created);
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    const patch = (id: number, fields: MaterialPatch) => edits.materials.update(store, id, fields);

    /** Sends the kind with one change applied to its sources. */
    function patchKind(
        target: MaterialInfo,
        change: (kind: MaterialKindString & { type: 'normal' }) => void
    ) {
        const kind = kindSource(target.kind);
        if (kind.type !== 'normal') throw new Error('PEC has no properties');
        change(kind);
        return patch(target.id, { kind });
    }

    type KindType = MaterialInfo['kind']['type'];

    const kindNames: Record<KindType, string> = {
        normal: 'Dielectric / magnetic',
        lossy_metal: 'Lossy metal',
        pec: 'Perfect electric conductor'
    };

    async function setType(target: MaterialInfo, type: KindType) {
        error = null;
        try {
            await patch(target.id, {
                kind:
                    type === 'pec'
                        ? { type: 'pec' }
                        : type === 'lossy_metal'
                          ? // Copper, as a start.
                            { type: 'lossy_metal', sigma: '5.8e7', mu_r: '1' }
                          : { type: 'normal', epsilon_r: '1', mu_r: '1', sigma: '0', sigma_m: '0' }
            });
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    /** Sends the preview color, all of it, with `change` applied. */
    async function setPreviewColor(target: MaterialInfo, change: Partial<PreviewColorInput>) {
        error = null;
        try {
            await patch(target.id, {
                preview_color: {
                    ...(toSource(target.preview_color) as PreviewColorInput),
                    ...change
                } as PreviewColorInput
            });
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    /** Picks one constant RGB color; a parametrized color stays parametrized. */
    function pick(target: MaterialInfo, hex: string) {
        const color = target.preview_color;
        return setPreviewColor(target, {
            ...parseHex(hex, color.a.expression),
            parametrized: color.parametrized
        });
    }

    async function remove(target: MaterialInfo) {
        error = null;
        try {
            await edits.materials.remove(store, target.id);
            await select(store.id, 'materials', null);
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    function patchColor(target: MaterialInfo, change: Partial<Record<string, string>>) {
        return patch(target.id, {
            preview_color: {
                ...toSource(target.preview_color),
                ...change
            } as PreviewColorInput
        });
    }

    /** Switches the color's model, starting from a constant that looks the same. */
    function setColorType(target: MaterialInfo, type: MaterialColorExprInfo['type']) {
        const color = target.preview_color;
        return setPreviewColor(target, {
            ...convertColor(type, target.rgba, color.a.expression),
            parametrized: true
        } as PreviewColorInput);
    }

    /** Each side of a material's loss: ε with its loss tangent and terms, μ with its own. */
    const lossSides = [
        {
            loss: 'loss_tangent',
            relative: 'epsilon_r',
            title: 'Loss tangent',
            dispersion: 'electric_dispersion',
            dispersionTitle: 'Electric dispersion',
            table: 'dispersion_table',
            tableTitle: 'Dispersion table',
            symbol: 'ε',
            text: [
                'Dielectric loss as a datasheet gives it: tan δ at one frequency, held nearly constant three decades either side of it by the Djordjevic–Sarkar model.',
                'Both are constants, εr must be too, and electric dispersion terms cannot be added alongside.'
            ]
        },
        {
            loss: 'magnetic_loss_tangent',
            relative: 'mu_r',
            title: 'Magnetic loss tangent',
            dispersion: 'magnetic_dispersion',
            dispersionTitle: 'Magnetic dispersion',
            table: 'magnetic_dispersion_table',
            tableTitle: 'Magnetic dispersion table',
            symbol: 'μ',
            text: [
                'Magnetic loss the same way as dielectric loss, tan δμ at one frequency, as for ferrites and absorbers.',
                'Both are constants, μr must be too, and magnetic dispersion terms cannot be added alongside.'
            ]
        }
    ] as const;

    /** Turns a loss tangent on, at the center of the frequencies of interest, or off. */
    function setLossTangent(
        target: MaterialInfo,
        key: (typeof lossSides)[number]['loss'],
        on: boolean
    ) {
        const range = details.frequencies_of_interest;
        const start = constant(range.start.value);
        const end = constant(range.end.value);
        const center = start != null && end != null ? formatNumber((start + end) / 2) : '1';
        return patchKind(target, (source) => {
            source[key] = on ? { tan_delta: '0.02', frequency: center } : null;
        });
    }

    /** “… at f” while the property's side has a loss tangent; unused beside a table. */
    function propertyLabel(
        kind: NormalMaterialExprInfo,
        property: (typeof properties)[number]
    ): string {
        const side = lossSides.find((entry) => entry.relative === property.key);
        if (side && kind[side.table]) return `${property.label} (unused: the table's fit)`;
        return side && kind[side.loss] ? `${property.label} at f` : property.label;
    }

    const axes = ['x', 'y', 'z'] as const;

    /** Turns nonlinear terms on, with a weak Kerr term, or off. */
    function setNonlinear(target: MaterialInfo, on: boolean) {
        return patchKind(target, (source) => {
            source.nonlinear = on ? { chi3: '1e-20' } : null;
        });
    }

    /** Turns a ferrite on, biased along z and above its resonance, or off. */
    function setFerrite(target: MaterialInfo, on: boolean) {
        return patchKind(target, (source) => {
            source.ferrite = on
                ? {
                      bias: { x: '0', y: '0', z: '1' },
                      larmor_frequency: '1',
                      magnetization_frequency: '5',
                      damping: '0.001'
                  }
                : null;
        });
    }

    const nonlinearTerms = [
        { key: 'chi2', label: 'Second order χ⁽²⁾', unit: 'm/V', initial: '1e-12' },
        { key: 'chi3', label: 'Third order (Kerr) χ⁽³⁾', unit: 'm²/V²', initial: '1e-20' }
    ] as const;

    /** Turns per-axis values on, with none set yet, or off. */
    function setAnisotropic(target: MaterialInfo, on: boolean) {
        return patchKind(target, (source) => {
            source.anisotropy = on ? { x: {}, y: {}, z: {} } : null;
        });
    }

    const properties = $derived([
        { key: 'epsilon_r', label: 'Relative permittivity εr', unit: '' },
        { key: 'mu_r', label: 'Relative permeability μr', unit: '' },
        {
            key: 'sigma',
            label: 'Conductivity σ',
            unit: unitOf(details.units, 'conductivity').symbol
        },
        {
            key: 'sigma_m',
            label: 'Magnetic conductivity σm',
            unit: unitOf(details.units, 'magnetic_conductivity').symbol
        }
    ] as const);
</script>

{#snippet kindHelp(type: KindType)}
    {#if type === 'pec'}
        <p>A perfect electric conductor: the tangential electric field is zero inside it.</p>
    {:else if type === 'lossy_metal'}
        <!-- prettier-ignore -->
        <p>
            A good conductor seen through its surface impedance <code>Zs = √(jωμ/σ)</code>.
        </p>
        <ul>
            <li>
                The field inside is not solved, so the metal needs no mesh, but it must be thicker
                than a few skin depths.
            </li>
            <li>Both values are constants.</li>
        </ul>
    {:else}
        <ul>
            <!-- prettier-ignore -->
            <li>
                Properties may vary with <code>$t</code>
                and
                <code>$z</code>.
            </li>
            <li>With dispersion terms, εr and μr are the values at infinite frequency.</li>
            <li>With a loss tangent, they are the values at its frequency.</li>
        </ul>
    {/if}
{/snippet}

<div class="flex h-full min-h-0">
    <EntityList
        title="Materials"
        items={materials}
        selected={material?.id ?? null}
        select={(id) => select(store.id, 'materials', id)}
        remove={material && !material.builtin && !users.length ? remove : undefined}
        {add}
        addLabel="New">
        {#snippet row(entry)}
            <div class="flex items-center gap-2">
                <span
                    class="border-line-strong size-3 shrink-0 rounded-sm border"
                    style:background={cssColor(entry)}>
                </span>
                <span class="truncate">{entry.name}</span>
                {#if entry.builtin}
                    <span class="text-faint ml-auto text-[10px] tracking-wide uppercase">
                        built-in
                    </span>
                {/if}
            </div>
            <div class="text-muted truncate pl-5 text-xs">{summarize(entry)}</div>
        {/snippet}
    </EntityList>

    <WorkspaceCanvas />

    {#if canvas()}
        <PaneResizer pane="form" />
    {/if}

    <div class={formPane(canvas())} style:width={formWidth(canvas())}>
        {#if material}
            {@const target = material}
            <div class="grid max-w-3xl gap-5 p-5">
                <div class="flex flex-wrap items-end gap-3">
                    <div class="flex min-w-48 flex-1 flex-col gap-1">
                        <span class="label">Name</span>
                        <TextCell
                            boxed
                            label="Material name"
                            value={target.name}
                            commit={(name) => patch(target.id, { name: name.trim() })} />
                    </div>
                    {#if !target.builtin}
                        <label class="flex flex-col gap-1">
                            <span class="label flex items-center gap-1">
                                Type
                                <Help title={kindNames[target.kind.type]}>
                                    {@render kindHelp(target.kind.type)}
                                </Help>
                            </span>
                            <select
                                class="control"
                                value={target.kind.type}
                                onchange={(event) =>
                                    setType(target, event.currentTarget.value as KindType)}>
                                <option value="normal">Dielectric / magnetic</option>
                                <option value="lossy_metal">Lossy metal</option>
                                <option value="pec">Perfect electric conductor</option>
                            </select>
                        </label>
                    {/if}
                    <button
                        type="button"
                        class="btn btn-danger"
                        disabled={!!target.builtin || users.length > 0}
                        title={target.builtin
                            ? 'Built-in materials cannot be deleted'
                            : users.length
                              ? `Used by ${users.join(', ')}`
                              : undefined}
                        onclick={() => remove(target)}>
                        Delete
                    </button>
                </div>

                {#if error}
                    <p class="text-danger text-xs">{error}</p>
                {/if}

                {#if target.builtin}
                    <p class="text-muted flex items-center gap-1">
                        A built-in material: only its name and color can change.
                        {#if target.kind.type !== 'normal'}
                            <Help title={kindNames[target.kind.type]}>
                                {@render kindHelp(target.kind.type)}
                            </Help>
                        {/if}
                    </p>
                {/if}

                {#if target.kind.type === 'lossy_metal'}
                    {@const metal = target.kind}
                    <section class="grid gap-3">
                        <div class="grid grid-cols-2 gap-3">
                            <ExprInput
                                label="Conductivity σ"
                                unit={unitOf(details.units, 'conductivity').symbol}
                                info={metal.sigma}
                                commit={(expression) =>
                                    patch(target.id, {
                                        kind: {
                                            ...kindSource(target.kind),
                                            sigma: expression
                                        } as MaterialKindString
                                    })} />
                            <ExprInput
                                label="Relative permeability μr"
                                unit=""
                                info={metal.mu_r}
                                commit={(expression) =>
                                    patch(target.id, {
                                        kind: {
                                            ...kindSource(target.kind),
                                            mu_r: expression
                                        } as MaterialKindString
                                    })} />
                        </div>
                    </section>
                {:else if target.kind.type === 'normal' && !target.builtin}
                    {@const kind = target.kind}
                    <section class="grid gap-3">
                        <div class="grid grid-cols-2 gap-3">
                            {#each properties as property (property.key)}
                                <ExprInput
                                    label={propertyLabel(kind, property)}
                                    unit={property.unit}
                                    info={kind[property.key]}
                                    commit={(expression) =>
                                        patchKind(target, (source) => {
                                            source[property.key] = expression;
                                        })} />
                            {/each}
                        </div>
                    </section>
                    <section class="grid gap-3">
                        <label class="flex items-center gap-1.5">
                            <input
                                type="checkbox"
                                class="accent-(--c-accent)"
                                checked={!!kind.anisotropy}
                                onchange={(event) =>
                                    setAnisotropic(target, event.currentTarget.checked)} />
                            <span class="eyebrow">Anisotropic</span>
                            <Help title="Anisotropic">
                                <p>
                                    Values along the coordinate axes, for a crystal aligned with
                                    them: a diagonal tensor. Each one left unset is the isotropic
                                    value.
                                </p>
                                <ul>
                                    <li>
                                        E along an axis sees that axis's εr and σ; H along it, its
                                        μr and σm.
                                    </li>
                                    <li>
                                        In 1D along z, a wave sees x and y, so z only matters to
                                        solvers in more dimensions.
                                    </li>
                                    <li>Dispersion terms and loss tangents stay isotropic.</li>
                                </ul>
                            </Help>
                        </label>
                        {#if kind.anisotropy}
                            {@const anisotropy = kind.anisotropy}
                            <div class="grid grid-cols-3 gap-3">
                                {#each properties as property (property.key)}
                                    {#each axes as axis (axis)}
                                        <OptionalExpr
                                            label={`${property.label.split(' ').at(-1)} along ${axis}`}
                                            unit={property.unit}
                                            info={anisotropy[axis]?.[property.key]}
                                            fallback={`as above, ${kind[property.key].expression}`}
                                            initial={kind[property.key].expression}
                                            clearLabel="Unset"
                                            commit={(expression) =>
                                                patchKind(target, (source) => {
                                                    const axisSource = (source.anisotropy![axis] ??=
                                                        {});
                                                    axisSource[property.key] = expression;
                                                })} />
                                    {/each}
                                {/each}
                            </div>
                        {/if}
                    </section>
                    <section class="grid gap-3">
                        <label class="flex items-center gap-1.5">
                            <input
                                type="checkbox"
                                class="accent-(--c-accent)"
                                checked={!!kind.nonlinear}
                                onchange={(event) =>
                                    setNonlinear(target, event.currentTarget.checked)} />
                            <span class="eyebrow">Nonlinear</span>
                            <Help title="Nonlinear">
                                <p>
                                    D gains <code>ε₀(χ⁽²⁾E² + χ⁽³⁾E³)</code>
                                    along E, instantly: harmonics, self-phase modulation, a field-dependent
                                    index.
                                </p>
                                <ul>
                                    <li>Both are constants in SI.</li>
                                    <li>
                                        Runs with it are nonlinear, so they cannot be combined, and
                                        an energy balance holds only over the whole run.
                                    </li>
                                </ul>
                            </Help>
                        </label>
                        {#if kind.nonlinear}
                            {@const nonlinear = kind.nonlinear}
                            <div class="grid grid-cols-2 gap-3">
                                {#each nonlinearTerms as term (term.key)}
                                    <OptionalExpr
                                        label={term.label}
                                        unit={term.unit}
                                        info={nonlinear[term.key] ?? undefined}
                                        fallback="none"
                                        initial={term.initial}
                                        clearLabel="Unset"
                                        commit={(expression) =>
                                            patchKind(target, (source) => {
                                                source.nonlinear![term.key] = expression;
                                            })} />
                                {/each}
                            </div>
                        {/if}
                    </section>
                    <section class="grid gap-3">
                        <label class="flex items-center gap-1.5">
                            <input
                                type="checkbox"
                                class="accent-(--c-accent)"
                                checked={!!kind.ferrite}
                                onchange={(event) =>
                                    setFerrite(target, event.currentTarget.checked)} />
                            <span class="eyebrow">Ferrite</span>
                            <Help title="Ferrite">
                                <p>
                                    Saturated by a static field along the bias: across it, the
                                    Polder tensor; along it, μr.
                                </p>
                                <ul>
                                    <li>
                                        <code>f₀ = γμ₀H₀/2π</code>
                                        is about 2.8 MHz per oersted of the field inside.
                                    </li>
                                    <li>
                                        <code>f_m = γμ₀M_s/2π</code>
                                        is 2.8 MHz per gauss of 4πM_s.
                                    </li>
                                    <li>α is Gilbert's damping.</li>
                                </ul>
                                <p>
                                    All constants; 3D only, and μr must be constant with no other
                                    magnetic dispersion.
                                </p>
                            </Help>
                        </label>
                        {#if kind.ferrite}
                            {@const ferrite = kind.ferrite}
                            <div class="grid grid-cols-3 gap-3">
                                {#each axes as axis (axis)}
                                    <ExprInput
                                        label={`Bias ${axis}`}
                                        unit=""
                                        info={ferrite.bias[axis]}
                                        commit={(expression) =>
                                            patchKind(target, (source) => {
                                                source.ferrite!.bias[axis] = expression;
                                            })} />
                                {/each}
                            </div>
                            <div class="grid grid-cols-2 gap-3">
                                <ExprInput
                                    label="Larmor frequency f₀"
                                    unit={frequencyUnits[details.units.frequency]}
                                    info={ferrite.larmor_frequency}
                                    commit={(expression) =>
                                        patchKind(target, (source) => {
                                            source.ferrite!.larmor_frequency = expression;
                                        })} />
                                <ExprInput
                                    label="Magnetization frequency f_m"
                                    unit={frequencyUnits[details.units.frequency]}
                                    info={ferrite.magnetization_frequency}
                                    commit={(expression) =>
                                        patchKind(target, (source) => {
                                            source.ferrite!.magnetization_frequency = expression;
                                        })} />
                                <OptionalExpr
                                    label="Damping α"
                                    unit=""
                                    info={ferrite.damping ?? undefined}
                                    fallback="0"
                                    initial="0.001"
                                    clearLabel="Unset"
                                    commit={(expression) =>
                                        patchKind(target, (source) => {
                                            source.ferrite!.damping = expression;
                                        })} />
                            </div>
                        {/if}
                    </section>
                    {#each lossSides as side (side.loss)}
                        {@const loss = kind[side.loss]}
                        {@const terms = kind[side.dispersion] ?? []}
                        {@const table = kind[side.table]}
                        <DispersionTableEditor
                            title={side.tableTitle}
                            symbol={side.symbol}
                            {table}
                            units={details.units}
                            commit={(next) =>
                                patchKind(target, (source) => {
                                    source[side.table] = next;
                                })} />
                        {#if !table || loss}
                            <section class="grid gap-3">
                                <label class="flex items-center gap-1.5">
                                    <input
                                        type="checkbox"
                                        class="accent-(--c-accent)"
                                        checked={!!loss}
                                        onchange={(event) =>
                                            setLossTangent(
                                                target,
                                                side.loss,
                                                event.currentTarget.checked
                                            )} />
                                    <span class="eyebrow">{side.title}</span>
                                    <Help title={side.title}>
                                        {#each side.text as paragraph (paragraph)}
                                            <p>{paragraph}</p>
                                        {/each}
                                    </Help>
                                </label>
                                {#if loss}
                                    <div class="grid grid-cols-2 gap-3">
                                        <ExprInput
                                            label="Loss tangent tan δ"
                                            unit=""
                                            info={loss.tan_delta}
                                            commit={(expression) =>
                                                patchKind(target, (source) => {
                                                    source[side.loss]!.tan_delta = expression;
                                                })} />
                                        <ExprInput
                                            label="At frequency f"
                                            unit={frequencyUnits[details.units.frequency]}
                                            info={loss.frequency}
                                            commit={(expression) =>
                                                patchKind(target, (source) => {
                                                    source[side.loss]!.frequency = expression;
                                                })} />
                                    </div>
                                {/if}
                            </section>
                        {/if}
                        {#if (!loss && !table) || terms.length}
                            <DispersionTerms
                                title={side.dispersionTitle}
                                {terms}
                                units={details.units}
                                commit={(next) =>
                                    patchKind(target, (source) => {
                                        source[side.dispersion] = next;
                                    })} />
                        {/if}
                    {/each}
                    <MaterialResponse
                        projectId={store.id}
                        materialId={target.id}
                        revision={details.revision}
                        units={details.units} />
                {/if}

                <section class="grid gap-3">
                    <div class="flex items-center gap-1.5">
                        <h3 class="eyebrow">Preview color</h3>
                        <Help title="Preview color">
                            <p>How views draw the material. Solvers never read it.</p>
                            <!-- prettier-ignore -->
                            <p>
                                A parametrized color is written in a color model as expressions,
                                which may vary with <code>$t</code>
                                and
                                <code>$z</code>
                                like the properties, and with the material's own
                                <code>$eps_r</code>,
                                <code>$mu_r</code>,
                                <code>$sigma</code>
                                and
                                <code>$sigma_m</code>
                                in project units, to show how the material behaves:
                            </p>
                            <ul>
                                <li>channels from 0 to 1, clamped;</li>
                                <li>hue in degrees, wrapping.</li>
                            </ul>
                            <p>
                                The geometry view and results draw it as sampled by the last model
                                update.
                            </p>
                        </Help>
                    </div>
                    <div class="flex flex-wrap items-end gap-3">
                        <label class="flex flex-col gap-1">
                            <span class="label">Color</span>
                            <input
                                type="color"
                                class="border-line bg-raised h-8 w-10 cursor-pointer rounded-md border"
                                title={target.preview_color.parametrized &&
                                colorVaries(target.preview_color)
                                    ? 'Picking a color makes every channel constant'
                                    : undefined}
                                value={hexColor(target)}
                                onchange={(event) => pick(target, event.currentTarget.value)} />
                        </label>
                        <label class="flex h-8 items-center gap-1.5">
                            <input
                                type="checkbox"
                                class="accent-(--c-accent)"
                                checked={target.preview_color.parametrized}
                                onchange={(event) =>
                                    setPreviewColor(target, {
                                        parametrized: event.currentTarget.checked
                                    })} />
                            Parametrized
                        </label>
                        {#if target.preview_color.parametrized}
                            {@const color = target.preview_color}
                            <label class="flex flex-col gap-1">
                                <span class="label">Model</span>
                                <select
                                    class="control"
                                    value={color.type}
                                    onchange={(event) =>
                                        setColorType(
                                            target,
                                            event.currentTarget
                                                .value as MaterialColorExprInfo['type']
                                        )}>
                                    {#each Object.entries(colorTypeNames) as [type, name] (type)}
                                        <option value={type}>{name}</option>
                                    {/each}
                                </select>
                            </label>
                            {#if color.type === 'scale'}
                                <label class="flex flex-col gap-1">
                                    <span class="label">Scale</span>
                                    <select
                                        class="control"
                                        value={color.scale}
                                        onchange={(event) =>
                                            patchColor(target, {
                                                scale: event.currentTarget.value as ColorScale
                                            })}>
                                        {#each Object.entries(colorScaleNames) as [scale, name] (scale)}
                                            <option value={scale}>{name}</option>
                                        {/each}
                                    </select>
                                </label>
                            {/if}
                        {/if}
                    </div>
                    {#if target.preview_color.parametrized}
                        {@const color = target.preview_color}
                        <div class="grid grid-cols-2 gap-3">
                            {#each colorChannels[color.type] as channel (channel.key)}
                                <ExprInput
                                    label={channel.label}
                                    unit={channel.unit}
                                    info={colorChannel(color, channel.key)}
                                    commit={(expression) =>
                                        patchColor(target, { [channel.key]: expression })} />
                            {/each}
                        </div>
                    {/if}
                </section>

                {#if users.length}
                    <p class="text-muted text-xs">Used by {users.join(', ')}.</p>
                {/if}
            </div>
        {:else}
            <p class="text-muted p-5">Select a material, or create one.</p>
        {/if}
    </div>
</div>

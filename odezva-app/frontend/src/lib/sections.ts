import type { IconifyIcon } from '@iconify/svelte';
import settings from '@iconify-icons/lucide/settings';
import palette from '@iconify-icons/lucide/palette';
import ruler from '@iconify-icons/lucide/ruler-dimension-line';
import boxes from '@iconify-icons/lucide/boxes';
import elements from '@iconify-icons/lucide/zap';
import activity from '@iconify-icons/lucide/activity';
import radio from '@iconify-icons/lucide/radio-tower';
import scan from '@iconify-icons/lucide/scan-line';
import sliders from '@iconify-icons/lucide/sliders-horizontal';
import repeat from '@iconify-icons/lucide/repeat';
import target from '@iconify-icons/lucide/target';
import play from '@iconify-icons/lucide/play';
import chart from '@iconify-icons/lucide/chart-line';

/**
 * The editors of a project, in navigation order; parameters are a tab of
 * the bottom panel, to be at hand in every section. `geometry` marks those
 * where the geometry strip helps: what they edit is drawn there.
 */
export const sections = [
    { id: 'project', label: 'Project', icon: settings },
    { id: 'materials', geometry: true, label: 'Materials', icon: palette },
    { id: 'domain', geometry: true, label: 'Domain', icon: ruler },
    { id: 'geometry', geometry: true, label: 'Geometry', icon: boxes },
    { id: 'elements', geometry: true, label: 'Elements', icon: elements },
    { id: 'signals', label: 'Signals', icon: activity },
    { id: 'excitations', geometry: true, label: 'Excitations', icon: radio },
    { id: 'outputs', geometry: true, label: 'Outputs', icon: scan },
    { id: 'setups', label: 'Setups', icon: sliders },
    { id: 'sweeps', label: 'Sweeps', icon: repeat },
    { id: 'optimizations', label: 'Optimizations', icon: target },
    { id: 'jobs', label: 'Jobs', icon: play },
    { id: 'results', label: 'Results', icon: chart }
] as const satisfies readonly {
    id: string;
    label: string;
    icon: IconifyIcon;
    geometry?: boolean;
}[];

export type SectionId = (typeof sections)[number]['id'];

export function isSection(id: string): id is SectionId {
    return sections.some((section) => section.id === id);
}

/** Whether a section shows the geometry strip. */
export function showsGeometry(id: string | undefined): boolean {
    return sections.some((section) => section.id === id && 'geometry' in section);
}

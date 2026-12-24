/** Geometry tags as the GUI shows them: each node's own, a board's layers' and nets' among them. */

import type { ProjectDetails, TagInfo } from '$lib/generated/editor/models';
import { tagsFrom } from '$lib/tags';

/** Every tag, in order, with the nodes that carry it. */
export const tagsOf = (details: ProjectDetails): TagInfo[] => tagsFrom(details);

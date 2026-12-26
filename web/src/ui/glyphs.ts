// Interface icons in SVG, drawn in the main page only: the paths are in glyph-paths.ts (data only). The isolated frame draws no SVG.
// The bubbles placed in the world keep the pixel icons (art/characters/icons.ts): same metaphors, different material.
import { hashString } from '../art/pixel.ts';
import { GLYPHS, toolGlyph, toolTintOf, type GlyphName, type Stroke } from './glyph-paths.ts';

export { toolGlyph, type GlyphName };

const NS = 'http://www.w3.org/2000/svg';

/** A decorative SVG icon: the accessible name is carried by the button that contains it. */
export function glyph(name: GlyphName, cls = 'gl'): SVGSVGElement {
  const svg = document.createElementNS(NS, 'svg');
  svg.setAttribute('class', cls);
  svg.setAttribute('viewBox', '0 0 20 20');
  svg.setAttribute('aria-hidden', 'true');
  svg.setAttribute('focusable', 'false');
  svg.setAttribute('fill', 'none');
  svg.setAttribute('stroke', 'currentColor');
  svg.setAttribute('stroke-width', '1.5');
  svg.setAttribute('stroke-linecap', 'round');
  svg.setAttribute('stroke-linejoin', 'round');
  svg.dataset.glyph = name;
  for (const s of GLYPHS[name] as Stroke[]) {
    const p = document.createElementNS(NS, 'path');
    if (typeof s === 'string') p.setAttribute('d', s);
    else { p.setAttribute('d', s.fill); p.setAttribute('fill', 'currentColor'); p.setAttribute('stroke', 'none'); }
    svg.append(p);
  }
  return svg;
}

/** Replaces a container's icon if it changed (no work when nothing moves). */
export function setGlyph(host: Element, name: GlyphName, cls = 'gl'): void {
  const cur = host.querySelector('svg');
  if (cur instanceof SVGSVGElement && cur.dataset.glyph === name) return;
  const next = glyph(name, cls);
  if (cur !== null) cur.replaceWith(next); else host.prepend(next);
}

const MCP_TINTS = ['rose', 'sky', 'mint', 'lilac', 'amber', 'peach'];
/** Each MCP server gets a stable tint: two neighbouring servers are not mistaken for each other. */
export const toolTint = (icon: string, server?: string | null): string =>
  icon === 'mcp' && server != null && server !== '' ? MCP_TINTS[hashString(server) % MCP_TINTS.length] : toolTintOf(icon);

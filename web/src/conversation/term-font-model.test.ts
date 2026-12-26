import { describe, expect, it } from 'vitest';
import { DEFAULT_SIZE, defaultFont, FONT_CHOICES, fontFamily, fontSize, offeredFonts, stepSize } from './term-font-model.ts';

describe('the terminals\' font', () => {
  it('draws a chosen font with the Mac\'s monospace behind it, else the interface\'s own', () => {
    expect(fontFamily('jetbrains-mono', 'ui-monospace')).toBe('"JetBrains Mono", Menlo, monospace');
    expect(fontFamily('', 'ui-monospace, Menlo')).toBe('ui-monospace, Menlo');
    expect(fontFamily('nope', 'X')).toBe('X');
  });

  it('keeps ids the engine accepts', () => {
    for (const c of FONT_CHOICES) expect(c.id).toMatch(/^[a-z0-9-]{1,32}$/);
    expect(new Set(FONT_CHOICES.map((c) => c.id)).size).toBe(FONT_CHOICES.length);
  });

  it('offers the Mac\'s fonts always, the others when installed', () => {
    const offered = offeredFonts((family) => family.includes('Fira'));
    expect(offered.filter((c) => c.system !== true).map((c) => c.id)).toEqual(['fira-code', 'fira-code-nf']);
    expect(offered.some((c) => c.id === 'menlo')).toBe(true);
  });

  it('draws Maple Mono by default where the Mac has it, else SF Mono', () => {
    expect(defaultFont(offeredFonts((family) => family.includes('Maple'))).id).toBe('maple-mono');
    expect(defaultFont(offeredFonts(() => false)).id).toBe('sf-mono');
    expect(fontFamily('sf-mono', 'X')).toBe('ui-monospace, "SF Mono", Menlo, monospace');
  });

  it('sizes in whole pixels between 10 and 20, the default otherwise', () => {
    expect(fontSize(0)).toBe(DEFAULT_SIZE);
    expect(fontSize(14)).toBe(14);
    expect(fontSize(40)).toBe(DEFAULT_SIZE);
    expect(stepSize(0, 1)).toBe(13);
    expect(stepSize(0, -1)).toBe(12);
    expect(stepSize(20, 1)).toBe(20);
    expect(stepSize(10, -1)).toBe(10);
  });
});

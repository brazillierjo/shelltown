import { describe, expect, it } from 'vitest';
import { labelsFor, middleCut } from './fit-select.ts';

const upTo = (n: number) => (s: string): boolean => [...s].length <= n;

describe('a label cut to fit a select', () => {
  it('is unchanged when it fits', () => {
    expect(middleCut('atlas  …/work/atlas', upTo(40))).toBe('atlas  …/work/atlas');
  });
  it('keeps its start and its end, cut in the middle', () => {
    const cut = middleCut('customer-onboarding-service  …/clients/customer-onboarding-service', upTo(24));
    expect([...cut].length).toBeLessThanOrEqual(24);
    expect(cut.startsWith('customer-onb')).toBe(true);
    expect(cut.endsWith('ng-service')).toBe(true);
    expect(cut).toContain('…');
  });
  it('drops the spaces next to the cut', () => {
    expect(middleCut('abcd    wxyz', upTo(9))).not.toMatch(/ …|… /);
  });
  it('keeps at least the ellipsis when nothing fits', () => {
    expect(middleCut('abcdef', () => false)).toBe('…');
  });
});

// One character is 10 px wide: enough to follow a select through its fits.
const width = (s: string): number => [...s].length * 10;
const widest = (labels: string[]): number => Math.max(...labels.map(width));

describe('the labels of a select', () => {
  const statuses = ['To do', 'In progress', 'Done'];
  const folders = ['customer-onboarding-service  …/clients/customer-onboarding-service', 'atlas  …/work/atlas'];

  it('stay whole in a select that is as wide as its longest label', () => {
    expect(labelsFor(statuses, statuses, widest(statuses), undefined, false, width)).toEqual(statuses);
  });
  it('are cut when the select is narrower than its longest label', () => {
    const cut = labelsFor(folders, folders, 240, undefined, false, width);
    expect(cut).not.toBeNull();
    expect(widest(cut ?? [])).toBeLessThan(240);
    expect(cut?.[1]).toBe('atlas  …/work/atlas');
  });
  it('are left alone when the select only shrank to the labels it was given', () => {
    const cut = labelsFor(folders, folders, 240, undefined, false, width) ?? [];
    // The select has no width of its own: it is now as wide as its cut labels. Cutting again would never end.
    expect(labelsFor(folders, cut, widest(cut), 240, true, width)).toBeNull();
  });
  it('are cut again when the select really gets narrower, and get their length back when it widens', () => {
    const cut = labelsFor(folders, folders, 240, undefined, false, width) ?? [];
    const narrower = labelsFor(folders, cut, 160, 240, true, width);
    expect(widest(narrower ?? [])).toBeLessThan(160);
    expect(labelsFor(folders, cut, 800, 240, true, width)).toEqual(folders);
  });
});

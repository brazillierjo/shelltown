import { describe, expect, it } from 'vitest';
import { escapeLeftToTarget, frameSendsEscape, reviewEscape, wallClosesOn, type EscapeTarget } from './escape-model.ts';

const at = (o: Partial<EscapeTarget>): EscapeTarget => ({ inTerminal: false, textField: false, inPanel: false, ownsEscape: false, ...o });

describe('Escape with a conversation open', () => {
  it('belongs to any terminal first: the dock shell keeps it (vim, less, fzf)', () => {
    expect(escapeLeftToTarget(at({ inTerminal: true, textField: true }))).toBe(true);
    expect(escapeLeftToTarget(at({ inTerminal: true, inPanel: true, textField: true }))).toBe(true);
  });
  it('belongs to a text field outside the panel (the dock browser address, a dialog field)', () => {
    expect(escapeLeftToTarget(at({ textField: true }))).toBe(true);
  });
  it('belongs to the rename field of the title, which cancels the rename', () => {
    expect(escapeLeftToTarget(at({ textField: true, inPanel: true, ownsEscape: true }))).toBe(true);
  });
  it('closes a layer from the panel own fields that pass it on (its search, the persona role)', () => {
    expect(escapeLeftToTarget(at({ textField: true, inPanel: true }))).toBe(false);
  });
  it('closes a layer from a button or the page', () => {
    expect(escapeLeftToTarget(at({}))).toBe(false);
    expect(escapeLeftToTarget(at({ inPanel: true }))).toBe(false);
  });
});

describe('Escape and the terminals wall', () => {
  it('closes it wherever the focus is', () => {
    expect(wallClosesOn({ shiftKey: false, defaultPrevented: false }, { textField: false })).toBe(true);
  });
  it('leaves a field, Shift+Escape and a key a layer above used alone', () => {
    expect(wallClosesOn({ shiftKey: false, defaultPrevented: false }, { textField: true })).toBe(false);
    expect(wallClosesOn({ shiftKey: true, defaultPrevented: false }, { textField: false })).toBe(false);
    expect(wallClosesOn({ shiftKey: false, defaultPrevented: true }, { textField: false })).toBe(false);
  });
});

describe('Escape in the review', () => {
  const back = (v: boolean) => () => v;
  it('goes up one level at a time in Changes: the selection, then the file, then the panel', () => {
    expect(reviewEscape({ tab: 'files', selected: true, fileOpen: true, deliverableBack: back(false) })).toBe('selection');
    expect(reviewEscape({ tab: 'files', selected: false, fileOpen: true, deliverableBack: back(false) })).toBe('file');
    expect(reviewEscape({ tab: 'files', selected: false, fileOpen: false, deliverableBack: back(false) })).toBe('close');
  });
  it('lets the deliverables step up before the panel closes', () => {
    expect(reviewEscape({ tab: 'deliverables', selected: false, fileOpen: false, deliverableBack: back(true) })).toBe('deliverable');
    expect(reviewEscape({ tab: 'deliverables', selected: true, fileOpen: true, deliverableBack: back(false) })).toBe('close');
  });
  it('closes from the checks and the pull requests', () => {
    expect(reviewEscape({ tab: 'checks', selected: true, fileOpen: true, deliverableBack: back(true) })).toBe('close');
    expect(reviewEscape({ tab: 'pulls', selected: false, fileOpen: false, deliverableBack: back(true) })).toBe('close');
  });
  it('is never sent to the page twice: the review frame leaves it to its view', () => {
    expect(frameSendsEscape('review')).toBe(false);
    expect(frameSendsEscape('journal')).toBe(true);
    expect(frameSendsEscape(null)).toBe(true);
  });
});

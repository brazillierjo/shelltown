import { describe, expect, it } from 'vitest';
import { InstructionDrafts, draftKey } from './instruction-draft-model.ts';

const file = { text: '# Rules\n', digest: 'd1' };

describe('unsaved instruction edits', () => {
  it('survive a redraw of the panel, over the version they were typed on', () => {
    const drafts = new InstructionDrafts();
    const key = draftKey('claude_project_instructions', 'prj_1');
    drafts.edit(key, '# Rules\nNo force push.\n', file);
    // The panel draws again and reads the file again.
    expect(drafts.shown(key, file)).toEqual({ text: '# Rules\nNo force push.\n', digest: 'd1', draft: true });
    // Read again after the file changed elsewhere: the draft stays, over its own version (the engine says the file moved).
    expect(drafts.shown(key, { text: 'other', digest: 'd2' }).digest).toBe('d1');
  });
  it('end once the file says the same (written through the notch, or typed back)', () => {
    const drafts = new InstructionDrafts();
    const key = draftKey('claude_user_instructions', 'prj_1');
    drafts.edit(key, 'new', file);
    expect(drafts.shown(key, { text: 'new', digest: 'd2' })).toEqual({ text: 'new', digest: 'd2', draft: false });
    drafts.edit(key, 'x', file);
    drafts.edit(key, file.text, file);
    expect(drafts.shown(key, file).draft).toBe(false);
  });
  it('keeps the file chosen in each project\'s editor, and a project file per project', () => {
    const drafts = new InstructionDrafts();
    drafts.place('prj_1', 'codex_project_instructions', true);
    drafts.edit(draftKey('codex_project_instructions', 'prj_1'), 'typed', file);
    expect(drafts.editor('prj_1')).toEqual({ target: 'codex_project_instructions', open: true });
    expect(drafts.editor('prj_2')).toBeUndefined();
    expect(draftKey('claude_project_instructions', 'prj_1')).not.toBe(draftKey('claude_project_instructions', 'prj_2'));
    expect(draftKey('claude_user_instructions', 'prj_1')).toBe(draftKey('claude_user_instructions', 'prj_2'));
  });
  it('opens the editor again by itself only while its file has a draft, and never after the panel closed', () => {
    const drafts = new InstructionDrafts();
    const key = draftKey('claude_project_instructions', 'prj_1');
    drafts.place('prj_1', 'claude_project_instructions', true);
    // Opened, nothing typed: a redraw leaves it closed (and reads nothing).
    expect(drafts.editor('prj_1')).toEqual({ target: 'claude_project_instructions', open: false });
    drafts.edit(key, 'typed', file);
    expect(drafts.editor('prj_1')?.open).toBe(true);
    // Typed back to the file: the draft is over, so is the reopening.
    drafts.edit(key, file.text, file);
    expect(drafts.editor('prj_1')?.open).toBe(false);
    drafts.edit(key, 'typed', file);
    drafts.closeEditors();
    expect(drafts.editor('prj_1')).toBeUndefined();
    expect(drafts.shown(key, file).draft).toBe(true);
  });
});

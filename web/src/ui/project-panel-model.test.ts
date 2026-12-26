import { describe, expect, it } from 'vitest';
import { panelProject, projectOfSession } from './project-panel-model.ts';

describe('the project a project panel shows', () => {
  it('opened from a conversation without a project: none, never another project\'s notes', () => {
    expect(projectOfSession('ses_1', 'prj_other', null)).toBeNull();
    expect(panelProject({ own: false, sessionId: 'ses_1', projectId: null, options: ['prj_other'] })).toBeNull();
  });
  it('opened from a conversation of a project: that project', () => {
    expect(projectOfSession('ses_1', 'prj_other', 'prj_1')).toBe('prj_1');
    expect(panelProject({ own: false, sessionId: 'ses_1', projectId: 'prj_1', options: ['prj_other', 'prj_1'] })).toBe('prj_1');
  });
  it('opened from a conversation whose project is not listed: none, never the first project of the list', () => {
    expect(panelProject({ own: false, sessionId: 'ses_1', projectId: 'prj_gone', options: ['prj_other'] })).toBeNull();
  });
  it('opened from its button: the project chosen last, or the first', () => {
    expect(projectOfSession(null, 'prj_2', undefined)).toBe('prj_2');
    expect(panelProject({ own: false, sessionId: null, projectId: 'prj_2', options: ['prj_1', 'prj_2'] })).toBe('prj_2');
    expect(panelProject({ own: false, sessionId: null, projectId: null, options: ['prj_1', 'prj_2'] })).toBe('prj_1');
    expect(panelProject({ own: false, sessionId: null, projectId: 'gone', options: ['prj_1'] })).toBe('prj_1');
  });
  it('keeps the person\'s own configuration when the panel offers it', () => {
    expect(panelProject({ own: true, sessionId: null, projectId: null, options: ['prj_1'] })).toBeNull();
  });
});

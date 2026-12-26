import { describe, expect, it } from 'vitest';
import { refocusKey } from './persona-focus-model.ts';

const c = (key: string, disabled = false) => ({ key, disabled });

describe('the focus in "Customize the agent"', () => {
  it('stays on the control chosen once the choices are drawn again', () => {
    expect(refocusKey('style:cap', [c('style:short'), c('style:cap'), c('acc:none')])).toBe('style:cap');
    expect(refocusKey('skin:3', [c('skin:0'), c('skin:3')])).toBe('skin:3');
  });
  it('goes to its group when the control cannot take it any more', () => {
    expect(refocusKey('desk:plant', [c('desk:mug'), c('desk:plant', true)])).toBe('desk:mug');
    expect(refocusKey('tie:4', [c('tie:0'), c('tie:1')])).toBe('tie:0');
  });
  it('takes nothing when nothing in the panel had it', () => {
    expect(refocusKey(null, [c('style:cap')])).toBeNull();
    expect(refocusKey('acc:x', [c('style:cap')])).toBeNull();
  });
});

import { describe as suite, expect, it } from 'vitest';
import type { OpenOption } from '../../../shared/protocol/protocol.d.ts';
import { describe } from './open-in.ts';
import { P, type PKey } from './page-strings.ts';

const o = (target: OpenOption['target'], way: OpenOption['way'], stopFirst = false): OpenOption => ({ target, way, stopFirst });

suite('"Open in…" menu', () => {
  it('each option has its label and explanation, and copying is not confused with resuming', () => {
    expect(describe(o('terminal', 'resume'))).toEqual({ label: 'openTerminal', hint: 'openHintResume' });
    expect(describe(o('terminal', 'copy'))).toEqual({ label: 'openCopy', hint: 'openHintCopy' });
    expect(describe(o('desktop', 'resume'))).toEqual({ label: 'openDesktop', hint: 'openHintResume' });
    expect(describe(o('editor', 'folder'))).toEqual({ label: 'openEditor', hint: 'openHintEditor' });
  });
  it('a session running under Shelltown says it will be stopped first', () => {
    expect(describe(o('terminal', 'resume', true))).toEqual({ label: 'openStopTerminal', hint: 'openHintStop' });
    expect(describe(o('desktop', 'resume', true))).toEqual({ label: 'openStopDesktop', hint: 'openHintStop' });
  });
  it('all the texts exist', () => {
    const keys: PKey[] = ['openIn', 'openTerminal', 'openDesktop', 'openCopy', 'openStopTerminal', 'openStopDesktop', 'openHintResume', 'openHintCopy', 'openHintStop', 'openEditor', 'openHintEditor', 'openDone', 'openStopping', 'openTwoWriters', 'openFailed'];
    for (const k of keys) expect(P(k), k).toBeTruthy();
  });
});

import { describe, expect, it } from 'vitest';
import { browserView, toAddress } from './browser-model.ts';

describe('toAddress', () => {
  it('takes http for this Mac and local names, https for the rest', () => {
    expect(toAddress('localhost:5173')).toBe('http://localhost:5173/');
    expect(toAddress('127.0.0.1:8000/docs')).toBe('http://127.0.0.1:8000/docs');
    expect(toAddress('mac-mini.local:3000')).toBe('http://mac-mini.local:3000/');
    expect(toAddress('developer.apple.com/documentation')).toBe('https://developer.apple.com/documentation');
    expect(toAddress('  https://claude.ai/artifact/abc  ')).toBe('https://claude.ai/artifact/abc');
    expect(toAddress('http://localhost:5173/#/x')).toBe('http://localhost:5173/#/x');
  });
  it('refuses what is no web address', () => {
    for (const bad of ['', '   ', 'file:///etc/passwd', 'javascript:alert(1)', 'shelltown://app/index.html', 'data:text/html,hi', 'two words', 'nodot', 'ftp://example.com']) {
      expect(toAddress(bad)).toBeNull();
    }
  });
});

describe('browserView', () => {
  it('keeps the host\'s report as bounded text, without control or direction characters', () => {
    const v = browserView({ type: 'browser', url: 'http://localhost:5173/', title: 'App‮\u0007 x'.padEnd(400, 'y'), canGoBack: true, canGoForward: 'yes', loading: true });
    expect(v).toMatchObject({ url: 'http://localhost:5173/', canGoBack: true, canGoForward: false, loading: true });
    expect(v?.title.startsWith('App x')).toBe(true);
    expect(v?.title.length).toBe(300);
    expect(browserView({ type: 'motion' })).toBeNull();
    expect(browserView({ type: 'browser', url: 42 })).toMatchObject({ url: '', title: '', failure: null });
  });
  it('keeps a known failure only', () => {
    expect(browserView({ type: 'browser', url: 'http://localhost:9/', failure: 'connect' })?.failure).toBe('connect');
    expect(browserView({ type: 'browser', failure: 'crashed' })?.failure).toBe('crashed');
    for (const bad of ['<b>x</b>', 'Connect', 42, null, undefined]) expect(browserView({ type: 'browser', failure: bad })?.failure).toBeNull();
  });
});

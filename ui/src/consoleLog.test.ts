import { describe, expect, it } from 'vitest';
import { classifyLogLine, reconnectDelayMs } from './consoleLog';

describe('classifyLogLine', () => {
  it('detects panel system messages', () => {
    expect(classifyLogLine('[Sistema] Conexión WebSocket establecida.')).toBe('system');
  });

  it('detects echoed commands', () => {
    expect(classifyLogLine('> list')).toBe('command');
  });

  it('detects warnings and errors from game logs', () => {
    expect(classifyLogLine("[12:06:40 WARN]: Can't keep up!")).toBe('warn');
    expect(classifyLogLine('[12:06:41 ERROR]: Crash')).toBe('error');
    expect(classifyLogLine('java.lang.IllegalStateException: boom')).toBe('error');
  });

  it('leaves regular lines untouched', () => {
    expect(classifyLogLine('[12:04:38 INFO]: Done (5.214s)!')).toBe('plain');
  });
});

describe('reconnectDelayMs', () => {
  it('grows exponentially and caps at ten seconds', () => {
    expect(reconnectDelayMs(0, 0)).toBe(1000);
    expect(reconnectDelayMs(1, 0)).toBe(1500);
    expect(reconnectDelayMs(20, 0)).toBe(10000);
  });

  it('adds the jitter on top of the base delay', () => {
    expect(reconnectDelayMs(0, 250)).toBe(1250);
  });
});

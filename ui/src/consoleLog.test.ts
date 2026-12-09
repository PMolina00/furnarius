import { beforeEach, describe, expect, it } from 'vitest';
import {
  CLOSE_MESSAGE_TOO_BIG,
  CLOSE_OUTPUT_ENDED,
  CONSOLE_STALE_AFTER_MS,
  classifyLogLine,
  closedConsoleMessage,
  connectionBadge,
  consoleCommandError,
  consoleSocketUrl,
  inputErrorMessage,
  isRetryableConsoleFailure,
  MAX_CONSOLE_COMMAND_BYTES,
  parseControlMessage,
  reconnectDelayMs,
  shouldAutoReconnect,
} from './consoleLog';
import { locale } from './i18n';

// The expected strings below are the Spanish ones; the English locale is covered in i18n.test.ts.
beforeEach(() => {
  locale.value = 'es';
});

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

describe('consoleSocketUrl', () => {
  it('builds a ws:// URL with the ticket for plain http pages', () => {
    expect(consoleSocketUrl({ protocol: 'http:', host: 'h:8080' }, 'u-1', 'abc')).toBe(
      'ws://h:8080/api/ws/servers/u-1/console?ticket=abc',
    );
  });

  it('uses wss:// on https pages', () => {
    expect(consoleSocketUrl({ protocol: 'https:', host: 'panel.example' }, 'u-1', 'abc')).toBe(
      'wss://panel.example/api/ws/servers/u-1/console?ticket=abc',
    );
  });

  it('percent-encodes the server uuid and the ticket', () => {
    expect(consoleSocketUrl({ protocol: 'http:', host: 'h' }, 'a/b', 'x y')).toBe(
      'ws://h/api/ws/servers/a%2Fb/console?ticket=x%20y',
    );
  });

  it('never puts a session token in the URL', () => {
    const url = consoleSocketUrl({ protocol: 'https:', host: 'h' }, 'u-1', 'abc');
    expect(url).not.toContain('token=');
  });
});

describe('isRetryableConsoleFailure', () => {
  it('retries network errors, timeouts, rate limits and server errors', () => {
    for (const status of [undefined, 408, 429, 500, 502, 503]) {
      expect(isRetryableConsoleFailure(status), String(status)).toBe(true);
    }
  });

  it('gives up on permanent client errors', () => {
    for (const status of [400, 401, 403, 404]) {
      expect(isRetryableConsoleFailure(status), String(status)).toBe(false);
    }
  });
});

describe('parseControlMessage', () => {
  it('recognizes the heartbeat frame', () => {
    expect(parseControlMessage('{"type":"heartbeat"}')).toEqual({ type: 'heartbeat' });
  });

  it('ignores unknown or malformed frames', () => {
    for (const text of ['{"type":"other"}', 'not json', 'null', '[]', '{"kind":"heartbeat"}']) {
      expect(parseControlMessage(text)).toBeNull();
    }
  });
});

describe('input_error frames', () => {
  it('parses every known code', () => {
    for (const code of ['too_long', 'invalid_characters', 'not_enabled', 'unavailable']) {
      expect(parseControlMessage(`{"type":"input_error","code":"${code}"}`)).toEqual({ type: 'input_error', code });
    }
  });

  it('keeps the frame but drops an unknown or missing code', () => {
    for (const text of ['{"type":"input_error","code":"boom"}', '{"type":"input_error"}', '{"type":"input_error","code":7}']) {
      expect(parseControlMessage(text)).toEqual({ type: 'input_error', code: null });
    }
  });
});

describe('consoleCommandError', () => {
  it('counts bytes, not characters', () => {
    expect(consoleCommandError('ñ'.repeat(MAX_CONSOLE_COMMAND_BYTES / 2))).toBeNull();
    expect(consoleCommandError('ñ'.repeat(MAX_CONSOLE_COMMAND_BYTES / 2) + 'a')).toBe('too_long');
  });

  it('refuses control characters but allows tab', () => {
    expect(consoleCommandError('say \u0003')).toBe('invalid_characters');
    expect(consoleCommandError('a\nb')).toBe('invalid_characters');
    expect(consoleCommandError('a\tb')).toBeNull();
  });
});

describe('inputErrorMessage', () => {
  it('has a distinct message per code and asks to redeploy when input is not enabled', () => {
    const codes = ['too_long', 'invalid_characters', 'not_enabled', 'unavailable'] as const;
    const messages = codes.map((code) => inputErrorMessage(code));
    expect(new Set(messages).size).toBe(codes.length);
    expect(inputErrorMessage('not_enabled')).toContain('Vuelve a desplegarlo');
  });
});

describe('permission revoked close', () => {
  it('does not reconnect and explains why', () => {
    expect(shouldAutoReconnect(4003)).toBe(false);
    expect(shouldAutoReconnect(1006)).toBe(true);
    expect(closedConsoleMessage(4003)).toContain('permiso');
    expect(closedConsoleMessage(4001)).not.toContain('permiso');
  });
});

describe('message too big close', () => {
  it('does not reconnect and explains the limit', () => {
    expect(CLOSE_MESSAGE_TOO_BIG).toBe(1009);
    expect(shouldAutoReconnect(1009)).toBe(false);
    expect(closedConsoleMessage(1009)).toContain('8 KiB');
    for (const code of [1006, 1011]) expect(shouldAutoReconnect(code)).toBe(true);
  });
});

describe('shouldAutoReconnect', () => {
  it('reconnects after ordinary closes', () => {
    for (const code of [1000, 1005, 1006, 1011]) expect(shouldAutoReconnect(code)).toBe(true);
  });

  /** Regression: reconnecting to a stopped container replays the last lines and closes again, forever. */
  it('does not reconnect after the output ended', () => {
    expect(shouldAutoReconnect(4001)).toBe(false);
    expect(shouldAutoReconnect(CLOSE_OUTPUT_ENDED)).toBe(false);
  });

  it('keeps the client constants in step with the server heartbeat', () => {
    expect(CLOSE_OUTPUT_ENDED).toBe(4001);
    expect(CONSOLE_STALE_AFTER_MS).toBe(3 * 15_000);
  });
});

describe('connectionBadge', () => {
  it('keeps the labels and tones of every connection state', () => {
    expect(connectionBadge('connected', 0)).toEqual({ tone: 'ok', label: 'Conectado' });
    expect(connectionBadge('connecting', 0)).toEqual({ tone: 'info', label: 'Conectando…' });
    expect(connectionBadge('reconnecting', 3)).toEqual({ tone: 'info', label: 'Reconectando · intento 3' });
    expect(connectionBadge('ended', 0)).toEqual({ tone: 'idle', label: 'Salida finalizada' });
    expect(connectionBadge('disconnected', 0)).toEqual({ tone: 'err', label: 'Desconectado' });
  });
});

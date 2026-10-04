import type { StatusTone } from './serverStatus';

export type LogLineKind = 'system' | 'command' | 'error' | 'warn' | 'plain';

const ERROR_PATTERN = /\b(ERROR|SEVERE|FATAL)\b|Exception/;
const WARN_PATTERN = /\bWARN(ING)?\b/;

export function classifyLogLine(line: string): LogLineKind {
  if (line.startsWith('[Sistema]')) return 'system';
  if (line.startsWith('> ')) return 'command';
  if (ERROR_PATTERN.test(line)) return 'error';
  if (WARN_PATTERN.test(line)) return 'warn';
  return 'plain';
}

export function reconnectDelayMs(attempt: number, jitterMs: number): number {
  const baseDelay = Math.min(1000 * Math.pow(1.5, attempt), 10000);
  return baseDelay + jitterMs;
}

/** Console WebSocket URL for a single-use ticket; the session token never goes into a URL. */
export function consoleSocketUrl(location: Pick<Location, 'protocol' | 'host'>, uuid: string, ticket: string): string {
  const protocol = location.protocol === 'https:' ? 'wss:' : 'ws:';
  return `${protocol}//${location.host}/api/ws/servers/${encodeURIComponent(uuid)}/console?ticket=${encodeURIComponent(ticket)}`;
}

/** Whether opening the console is worth retrying: network errors (no status), timeouts, rate limits and server
 *  errors are transient; any other 4xx (expired session, missing permission, deleted server) is permanent. */
export function isRetryableConsoleFailure(status: number | undefined): boolean {
  if (status === undefined) return true;
  return status === 408 || status === 429 || status >= 500;
}

/** Close code the server sends when the container's output ended (stopped or removed). */
export const CLOSE_OUTPUT_ENDED = 4001;
/** The server sends a heartbeat every 15 s; three missed heartbeats mean the connection is dead. */
export const CONSOLE_STALE_AFTER_MS = 45_000;

/** Close code the server sends when the user lost the console permission. */
export const CLOSE_PERMISSION_REVOKED = 4003;
/** Standard close code the server sends when a client message exceeds its size limit. */
export const CLOSE_MESSAGE_TOO_BIG = 1009;
/** Longest command in bytes; the server refuses more (containers with a TTY cap a line at 4095 bytes). */
export const MAX_CONSOLE_COMMAND_BYTES = 2048;

export type ConsoleInputErrorCode = 'too_long' | 'invalid_characters' | 'not_enabled' | 'unavailable';

export type ConsoleControlMessage = { type: 'heartbeat' } | { type: 'input_error'; code: ConsoleInputErrorCode | null };

const INPUT_ERROR_CODES: readonly string[] = ['too_long', 'invalid_characters', 'not_enabled', 'unavailable'];

function isInputErrorCode(value: unknown): value is ConsoleInputErrorCode {
  return typeof value === 'string' && INPUT_ERROR_CODES.includes(value);
}

/** Parses a server text frame; unknown or malformed frames return null and are ignored (never shown as log lines). */
export function parseControlMessage(text: string): ConsoleControlMessage | null {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return null;
  }
  if (typeof value === 'object' && value !== null && 'type' in value && value.type === 'heartbeat') {
    return { type: 'heartbeat' };
  }
  if (typeof value === 'object' && value !== null && 'type' in value && value.type === 'input_error') {
    const code = 'code' in value ? value.code : undefined;
    return { type: 'input_error', code: isInputErrorCode(code) ? code : null };
  }
  return null;
}

/** Checks a command with the server's rules so it is refused before it is sent; null means it is valid. Control
 *  characters (except tab) are refused because they would be read as extra lines or terminal escape sequences. */
export function consoleCommandError(command: string): 'too_long' | 'invalid_characters' | null {
  if (new TextEncoder().encode(command).length > MAX_CONSOLE_COMMAND_BYTES) return 'too_long';
  if (Array.from(command).some((char) => char !== '\t' && /\p{Cc}/u.test(char))) return 'invalid_characters';
  return null;
}

const INPUT_ERROR_MESSAGES: Record<ConsoleInputErrorCode, string> = {
  too_long: `[Sistema] El comando supera el máximo de ${MAX_CONSOLE_COMMAND_BYTES} bytes y no se envió.`,
  invalid_characters: '[Sistema] El comando contiene caracteres de control y no se envió.',
  not_enabled:
    '[Sistema] Este servidor se creó sin entrada de comandos. Vuelve a desplegarlo para poder enviar comandos.',
  unavailable:
    '[Sistema] No se pudo entregar el comando. Comprueba que el servidor esté en ejecución e inténtalo de nuevo.',
};

/** Console line shown to the user when a command was not delivered; an unknown code gets the generic message. */
export function inputErrorMessage(code: ConsoleInputErrorCode | null): string {
  return INPUT_ERROR_MESSAGES[code ?? 'unavailable'];
}

/** Whether a closed console should reconnect on its own: not after the output ended, the permission was revoked
 *  or the server refused an oversized message (a new session would not change that). */
export function shouldAutoReconnect(closeCode: number): boolean {
  return closeCode !== CLOSE_OUTPUT_ENDED && closeCode !== CLOSE_PERMISSION_REVOKED && closeCode !== CLOSE_MESSAGE_TOO_BIG;
}

/** Console line explaining why a console closed without reconnecting. */
export function closedConsoleMessage(closeCode: number): string {
  if (closeCode === CLOSE_PERMISSION_REVOKED) return '[Sistema] Ya no tienes permiso para usar la consola.';
  if (closeCode === CLOSE_MESSAGE_TOO_BIG) {
    return '[Sistema] La consola se cerró porque se envió un mensaje demasiado grande (máximo 8 KiB). Pulsa "Reconectar" para abrir otra sesión.';
  }
  return '[Sistema] El servidor dejó de emitir salida (detenido o eliminado).';
}

export type ConnectionState = 'connecting' | 'connected' | 'reconnecting' | 'disconnected' | 'ended';

export function connectionBadge(state: ConnectionState, attempt: number): { tone: StatusTone; label: string } {
  switch (state) {
    case 'connected':
      return { tone: 'ok', label: 'Conectado' };
    case 'connecting':
      return { tone: 'info', label: 'Conectando…' };
    case 'reconnecting':
      return { tone: 'info', label: `Reconectando · intento ${attempt}` };
    case 'disconnected':
      return { tone: 'err', label: 'Desconectado' };
    case 'ended':
      return { tone: 'idle', label: 'Salida finalizada' };
  }
}

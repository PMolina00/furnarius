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

export type ConsoleControlMessage = { type: 'heartbeat' };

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
  return null;
}

/** Whether a closed console should reconnect on its own: not after the container's output ended. */
export function shouldAutoReconnect(closeCode: number): boolean {
  return closeCode !== CLOSE_OUTPUT_ENDED;
}

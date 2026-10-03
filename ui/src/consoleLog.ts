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

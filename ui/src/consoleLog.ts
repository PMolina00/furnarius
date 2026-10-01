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

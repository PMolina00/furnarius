import { useEffect, useRef, useState } from 'preact/hooks';
import { ApiError, api } from '../api';
import {
  CONSOLE_STALE_AFTER_MS,
  classifyLogLine,
  closedConsoleMessage,
  consoleCommandError,
  consoleSocketUrl,
  inputErrorMessage,
  isRetryableConsoleFailure,
  type LogLineKind,
  parseControlMessage,
  reconnectDelayMs,
  shouldAutoReconnect,
} from '../consoleLog';
import { errorMessage } from '../format';
import type { StatusTone } from '../serverStatus';
import { authToken, consoleActiveServer, templatesById } from '../state';
import { StatusBadge } from './Badges';
import { Button } from './Button';
import { Modal } from './Modal';

type ConnectionState = 'connecting' | 'connected' | 'reconnecting' | 'disconnected' | 'ended';

const MAX_LOG_LINES = 800;
const MAX_JITTER_MS = 500;
const STICK_TO_BOTTOM_THRESHOLD_PX = 48;

const LINE_CLASSES: Record<LogLineKind, string> = {
  system: 'text-info',
  command: 'text-accent',
  error: 'text-err',
  warn: 'text-warn',
  plain: 'text-fg-2',
};

function connectionBadge(state: ConnectionState, attempt: number): { tone: StatusTone; label: string } {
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

export function ConsoleModal() {
  const server = consoleActiveServer.value;
  const [logs, setLogs] = useState<string[]>([]);
  const [command, setCommand] = useState('');
  const [connection, setConnection] = useState<ConnectionState>('disconnected');
  const [attempt, setAttempt] = useState(0);
  const socketRef = useRef<WebSocket | null>(null);
  const reconnectRef = useRef<(() => void) | null>(null);
  const logRef = useRef<HTMLDivElement>(null);
  const stickToBottomRef = useRef(true);
  const historyRef = useRef<string[]>([]);
  const historyIndexRef = useRef(-1);

  const appendLines = (lines: string[]) => setLogs((previous) => [...previous, ...lines].slice(-MAX_LOG_LINES));

  useEffect(() => {
    if (!server || !authToken.value) return;

    let disposed = false;
    let reconnectAttempt = 0;
    let reconnectTimer: ReturnType<typeof setTimeout> | undefined;
    let watchdogTimer: ReturnType<typeof setTimeout> | undefined;

    setLogs([`[Sistema] Conectando a la consola en vivo de '${server.name}'...`]);
    stickToBottomRef.current = true;

    const scheduleReconnect = () => {
      setConnection('disconnected');
      const delay = reconnectDelayMs(reconnectAttempt, Math.random() * MAX_JITTER_MS);
      reconnectAttempt += 1;
      appendLines([
        `[Sistema] WebSocket desconectado. Reintentando en ${(delay / 1000).toFixed(1)}s (Intento ${reconnectAttempt})...`,
      ]);
      reconnectTimer = setTimeout(() => void connect(), delay);
    };

    // A fresh single-use ticket is requested for every attempt, so the session token never goes into a URL.
    const connect = async () => {
      if (disposed) return;
      setConnection(reconnectAttempt > 0 ? 'reconnecting' : 'connecting');
      setAttempt(reconnectAttempt);

      let ticket: string;
      try {
        ({ ticket } = await api.createConsoleTicket(server.uuid));
      } catch (error) {
        if (disposed) return;
        const status = error instanceof ApiError ? error.status : undefined;
        if (isRetryableConsoleFailure(status)) {
          scheduleReconnect();
        } else {
          setConnection('disconnected');
          appendLines([`[Sistema] No se pudo abrir la consola: ${errorMessage(error, 'error desconocido')}`]);
        }
        return;
      }
      if (disposed) return;

      const socket = new WebSocket(consoleSocketUrl(window.location, server.uuid, ticket));
      socket.binaryType = 'arraybuffer';
      const decoder = new TextDecoder('utf-8');

      // Browsers never expose ping frames, so the server's heartbeat text frames are the only sign of life; a
      // silent connection is closed here, which goes through onclose into the normal backoff reconnect.
      const armWatchdog = () => {
        clearTimeout(watchdogTimer);
        watchdogTimer = setTimeout(() => socket.close(), CONSOLE_STALE_AFTER_MS);
      };

      socket.onopen = () => {
        armWatchdog();
        reconnectAttempt = 0;
        setConnection('connected');
        appendLines(['[Sistema] Conexión WebSocket establecida. Transmisión binaria activa.']);
      };

      socket.onmessage = (event: MessageEvent<ArrayBuffer | string>) => {
        if (typeof event.data === 'string') {
          // Text frames are control messages, never log output.
          const message = parseControlMessage(event.data);
          if (message?.type === 'heartbeat') armWatchdog();
          if (message?.type === 'input_error') {
            // Any server frame proves the connection is alive.
            armWatchdog();
            appendLines([inputErrorMessage(message.code)]);
          }
          return;
        }
        armWatchdog();
        const text = decoder.decode(event.data);
        appendLines(text.split('\n').filter((line) => line.trim().length > 0));
      };

      socket.onclose = (event) => {
        clearTimeout(watchdogTimer);
        if (disposed) return;
        if (!shouldAutoReconnect(event.code)) {
          setConnection('ended');
          appendLines([closedConsoleMessage(event.code)]);
          return;
        }
        scheduleReconnect();
      };

      socket.onerror = () => socket.close();
      socketRef.current = socket;
    };

    reconnectRef.current = () => {
      reconnectAttempt = 0;
      void connect();
    };
    void connect();

    return () => {
      disposed = true;
      reconnectRef.current = null;
      clearTimeout(reconnectTimer);
      clearTimeout(watchdogTimer);
      socketRef.current?.close();
      socketRef.current = null;
    };
  }, [server]);

  useEffect(() => {
    const element = logRef.current;
    if (element && stickToBottomRef.current) element.scrollTop = element.scrollHeight;
  }, [logs]);

  if (!server) return null;

  const close = () => (consoleActiveServer.value = null);
  const badge = connectionBadge(connection, attempt);
  const template = templatesById.value.get(server.template_id);

  const handleScroll = () => {
    const element = logRef.current;
    if (!element) return;
    // Auto-scroll pauses while the user reads older output and resumes at the bottom.
    stickToBottomRef.current = element.scrollHeight - element.scrollTop - element.clientHeight < STICK_TO_BOTTOM_THRESHOLD_PX;
  };

  const sendCommand = (event: Event) => {
    event.preventDefault();
    const trimmed = command.trim();
    const socket = socketRef.current;
    if (!trimmed || !socket || socket.readyState !== WebSocket.OPEN) return;

    // The text stays in the input so the user can shorten or fix it.
    const problem = consoleCommandError(trimmed);
    if (problem) {
      appendLines([inputErrorMessage(problem)]);
      return;
    }

    socket.send(trimmed);
    historyRef.current = [...historyRef.current, trimmed];
    historyIndexRef.current = -1;
    stickToBottomRef.current = true;
    appendLines([`> ${trimmed}`]);
    setCommand('');
  };

  const browseHistory = (event: KeyboardEvent) => {
    const history = historyRef.current;
    if (history.length === 0 || (event.key !== 'ArrowUp' && event.key !== 'ArrowDown')) return;
    event.preventDefault();

    const current = historyIndexRef.current === -1 ? history.length : historyIndexRef.current;
    const next = event.key === 'ArrowUp' ? Math.max(0, current - 1) : current + 1;
    if (next >= history.length) {
      historyIndexRef.current = -1;
      setCommand('');
    } else {
      historyIndexRef.current = next;
      setCommand(history[next]);
    }
  };

  return (
    <Modal
      title={server.name}
      description={`${template?.name ?? server.template_id} · :${server.port} · ${server.uuid.slice(0, 8)}`}
      width="xl"
      bare
      onClose={close}
      headerExtra={
        <>
          <StatusBadge tone={badge.tone} label={badge.label} />
          {connection === 'ended' && (
            <Button variant="ghost" onClick={() => reconnectRef.current?.()}>
              Reconectar
            </Button>
          )}
          <Button variant="ghost" onClick={() => setLogs([])}>
            Limpiar
          </Button>
        </>
      }
    >
      <div
        ref={logRef}
        onScroll={handleScroll}
        className="h-[60vh] select-text overflow-y-auto bg-console px-4 py-3 font-mono text-xs leading-relaxed"
      >
        {logs.map((line, index) => (
          <div key={index} className={`whitespace-pre-wrap break-all ${LINE_CLASSES[classifyLogLine(line)]}`}>
            {line}
          </div>
        ))}
      </div>
      <form onSubmit={sendCommand} className="flex items-center gap-2 border-t border-line-soft bg-surface px-3 py-2.5">
        <span className="pl-1 font-mono text-sm font-bold text-accent" aria-hidden="true">
          ›
        </span>
        <input
          value={command}
          onInput={(event) => setCommand(event.currentTarget.value)}
          onKeyDown={browseHistory}
          aria-label="Comando para el servidor"
          placeholder="Escribe un comando (help, list, say…) · ↑↓ historial"
          autoComplete="off"
          spellcheck={false}
          className="h-9 flex-1 rounded-field border border-line bg-sunken px-3 font-mono text-[12.5px] text-fg placeholder:text-muted focus:border-accent focus:outline-none"
        />
        <Button variant="primary" type="submit" size="md" disabled={connection !== 'connected'}>
          Enviar
        </Button>
      </form>
    </Modal>
  );
}

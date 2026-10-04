import { useEffect, useRef, useState } from 'preact/hooks';
import { ApiError, api } from './api';
import {
  CONSOLE_STALE_AFTER_MS,
  type ConnectionState,
  closedConsoleMessage,
  consoleCommandError,
  consoleSocketUrl,
  inputErrorMessage,
  isRetryableConsoleFailure,
  parseControlMessage,
  reconnectDelayMs,
  shouldAutoReconnect,
} from './consoleLog';
import { errorMessage } from './format';
import { authToken } from './state';

const MAX_LOG_LINES = 800;
const MAX_JITTER_MS = 500;
const STICK_TO_BOTTOM_THRESHOLD_PX = 48;

/**
 * Live console of one server: ticket-authenticated WebSocket with backoff reconnects, a watchdog for silent
 * connections, command history and stick-to-bottom scrolling. Keyed on the uuid so a refreshed server object
 * never reconnects the socket; `onEnded` fires when the output ended and no reconnect will happen.
 */
export function useConsoleSession(uuid: string | null, name: string, onEnded?: () => void) {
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
  // Read through refs so a new callback or a rename never restarts the connection.
  const onEndedRef = useRef(onEnded);
  onEndedRef.current = onEnded;
  const nameRef = useRef(name);
  nameRef.current = name;

  const appendLines = (lines: string[]) => setLogs((previous) => [...previous, ...lines].slice(-MAX_LOG_LINES));

  useEffect(() => {
    if (!uuid || !authToken.value) return;

    let disposed = false;
    let reconnectAttempt = 0;
    let reconnectTimer: ReturnType<typeof setTimeout> | undefined;
    let watchdogTimer: ReturnType<typeof setTimeout> | undefined;

    setLogs([`[Sistema] Conectando a la consola en vivo de '${nameRef.current}'...`]);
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
        ({ ticket } = await api.createConsoleTicket(uuid));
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

      const socket = new WebSocket(consoleSocketUrl(window.location, uuid, ticket));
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
          onEndedRef.current?.();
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
  }, [uuid]);

  useEffect(() => {
    const element = logRef.current;
    if (element && stickToBottomRef.current) element.scrollTop = element.scrollHeight;
  }, [logs]);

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

  return {
    logs,
    connection,
    attempt,
    command,
    setCommand,
    sendCommand,
    browseHistory,
    clear: () => setLogs([]),
    reconnect: () => reconnectRef.current?.(),
    logRef,
    handleScroll,
  };
}

export type ConsoleSession = ReturnType<typeof useConsoleSession>;

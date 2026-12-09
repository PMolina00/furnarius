import { classifyLogLine, connectionBadge, type LogLineKind } from '../consoleLog';
import type { ConsoleSession } from '../consoleSession';
import { msg } from '../i18n';
import { StatusBadge } from './Badges';
import { Button } from './Button';

const LINE_CLASSES: Record<LogLineKind, string> = {
  system: 'text-info',
  command: 'text-accent',
  error: 'text-err',
  warn: 'text-warn',
  plain: 'text-fg-2',
};

/** Connection badge plus the reconnect / clear actions of a console. */
export function ConsoleToolbar({ session }: { session: ConsoleSession }) {
  const badge = connectionBadge(session.connection, session.attempt);
  return (
    <>
      <StatusBadge tone={badge.tone} label={badge.label} />
      {session.connection === 'ended' && (
        <Button variant="ghost" onClick={session.reconnect}>
          {msg().consolePanel.reconnect}
        </Button>
      )}
      <Button variant="ghost" onClick={session.clear}>
        {msg().consolePanel.clear}
      </Button>
    </>
  );
}

/** Log output and command input of a console; the caller picks the output height. */
export function ConsoleView({ session, heightClass }: { session: ConsoleSession; heightClass: string }) {
  return (
    <>
      <div
        ref={session.logRef}
        onScroll={session.handleScroll}
        className={`${heightClass} select-text overflow-y-auto bg-console px-4 py-3 font-mono text-xs leading-relaxed`}
      >
        {session.logs.map((line, index) => (
          <div key={index} className={`whitespace-pre-wrap break-all ${LINE_CLASSES[classifyLogLine(line)]}`}>
            {line}
          </div>
        ))}
      </div>
      <form
        onSubmit={session.sendCommand}
        className="flex items-center gap-2 border-t border-line-soft bg-surface px-3 py-2.5"
      >
        <span className="pl-1 font-mono text-sm font-bold text-accent" aria-hidden="true">
          ›
        </span>
        <input
          value={session.command}
          onInput={(event) => session.setCommand(event.currentTarget.value)}
          onKeyDown={session.browseHistory}
          aria-label={msg().consolePanel.commandLabel}
          placeholder={msg().consolePanel.commandPlaceholder}
          autoComplete="off"
          spellcheck={false}
          className="h-9 flex-1 rounded-field border border-line bg-sunken px-3 font-mono text-[12.5px] text-fg placeholder:text-muted focus:border-accent focus:outline-none"
        />
        <Button variant="primary" type="submit" size="md" disabled={session.connection !== 'connected'}>
          {msg().consolePanel.send}
        </Button>
      </form>
    </>
  );
}

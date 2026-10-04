import { useConsoleSession } from '../consoleSession';
import { consoleActiveServer, templatesById } from '../state';
import { ConsoleToolbar, ConsoleView } from './ConsolePanel';
import { Modal } from './Modal';

export function ConsoleModal() {
  const server = consoleActiveServer.value;
  const session = useConsoleSession(server?.uuid ?? null, server?.name ?? '');

  if (!server) return null;

  const template = templatesById.value.get(server.template_id);

  return (
    <Modal
      title={server.name}
      description={`${template?.name ?? server.template_id} · :${server.port} · ${server.uuid.slice(0, 8)}`}
      width="xl"
      bare
      onClose={() => (consoleActiveServer.value = null)}
      headerExtra={<ConsoleToolbar session={session} />}
    >
      <ConsoleView session={session} heightClass="h-[60vh]" />
    </Modal>
  );
}

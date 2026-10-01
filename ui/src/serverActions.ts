import { api } from './api';
import { requestConfirmation, showToast } from './feedback';
import { errorMessage } from './format';
import type { ServerAction } from './serverStatus';
import { pendingActions, refreshServers } from './state';
import type { GameServer } from './types';

interface ActionSpec {
  run: (uuid: string) => Promise<unknown>;
  success: string;
  failure: string;
}

const ACTIONS: Record<ServerAction, ActionSpec> = {
  start: { run: api.startServer, success: 'Servidor iniciado', failure: 'No se pudo iniciar el servidor' },
  stop: { run: api.stopServer, success: 'Servidor detenido', failure: 'No se pudo detener el servidor' },
  restart: { run: api.restartServer, success: 'Servidor reiniciado', failure: 'No se pudo reiniciar el servidor' },
  delete: { run: api.deleteServer, success: 'Servidor eliminado', failure: 'No se pudo eliminar el servidor' },
};

function setPendingAction(uuid: string, action: ServerAction | null): void {
  const next = { ...pendingActions.value };
  if (action) {
    next[uuid] = action;
  } else {
    delete next[uuid];
  }
  pendingActions.value = next;
}

function confirmDeletion(server: GameServer): Promise<boolean> {
  return requestConfirmation({
    title: `¿Eliminar ${server.name}?`,
    message: 'Se detiene y se destruye su contenedor. Esta acción no se puede deshacer.',
    confirmLabel: 'Eliminar servidor',
    typeToConfirm: server.name,
  });
}

export async function runServerAction(server: GameServer, action: ServerAction): Promise<void> {
  if (action === 'delete' && !(await confirmDeletion(server))) return;

  const spec = ACTIONS[action];
  setPendingAction(server.uuid, action);
  try {
    await spec.run(server.uuid);
    await refreshServers();
    showToast('success', spec.success, server.name);
  } catch (error) {
    showToast('error', spec.failure, errorMessage(error, server.name));
  } finally {
    setPendingAction(server.uuid, null);
  }
}

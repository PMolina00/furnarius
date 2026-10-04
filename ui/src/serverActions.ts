import { api } from './api';
import { requestConfirmationWithOption, showToast, type ConfirmationResult } from './feedback';
import { errorMessage } from './format';
import type { ServerAction } from './serverStatus';
import { pendingActions, refreshServers } from './state';
import type { GameServer } from './types';

interface ActionSpec {
  run: (uuid: string, deleteData: boolean) => Promise<unknown>;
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

function confirmDeletion(server: GameServer): Promise<ConfirmationResult> {
  return requestConfirmationWithOption({
    title: `¿Eliminar ${server.name}?`,
    message:
      'Se detiene y se destruye su contenedor. Los datos del mundo se conservan salvo que marques la opción. Esta acción no se puede deshacer.',
    confirmLabel: 'Eliminar servidor',
    typeToConfirm: server.name,
    option: {
      label: 'Borrar también los datos del mundo',
      warning: 'Los archivos del mundo se borrarán de forma permanente.',
    },
  });
}

/** Success toast of a deletion; tells the user when the requested data removal could not happen. */
export function deletionToast(requested: boolean, dataDeleted: boolean): { title: string; detail?: string } {
  if (requested && dataDeleted) return { title: 'Servidor y datos del mundo eliminados' };
  if (requested) {
    return {
      title: ACTIONS.delete.success,
      detail: 'No se encontraron datos del mundo que borrar: el contenedor ya no existía.',
    };
  }
  return { title: ACTIONS.delete.success };
}

export async function runServerAction(server: GameServer, action: ServerAction): Promise<void> {
  let deleteData = false;
  if (action === 'delete') {
    const decision = await confirmDeletion(server);
    if (!decision.confirmed) return;
    deleteData = decision.optionChecked;
  }

  const spec = ACTIONS[action];
  setPendingAction(server.uuid, action);
  try {
    const result = await spec.run(server.uuid, deleteData);
    await refreshServers();
    if (action === 'delete') {
      const toast = deletionToast(deleteData, isDataDeleted(result));
      showToast('success', toast.title, toast.detail ?? server.name);
    } else {
      showToast('success', spec.success, server.name);
    }
  } catch (error) {
    showToast('error', spec.failure, errorMessage(error, server.name));
  } finally {
    setPendingAction(server.uuid, null);
  }
}

function isDataDeleted(result: unknown): boolean {
  return typeof result === 'object' && result !== null && 'data_deleted' in result && result.data_deleted === true;
}

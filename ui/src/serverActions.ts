import { api } from './api';
import { requestConfirmationWithOption, showToast, type ConfirmationResult } from './feedback';
import { errorMessage } from './format';
import { msg } from './i18n';
import type { ServerAction } from './serverStatus';
import { pendingActions, refreshServers } from './state';
import type { GameServer } from './types';

interface ActionSpec {
  run: (uuid: string, deleteData: boolean) => Promise<unknown>;
  success: string;
  failure: string;
}

function actionSpec(action: ServerAction): ActionSpec {
  const m = msg().actions;
  switch (action) {
    case 'start':
      return { run: api.startServer, success: m.startSuccess, failure: m.startFailure };
    case 'stop':
      return { run: api.stopServer, success: m.stopSuccess, failure: m.stopFailure };
    case 'restart':
      return { run: api.restartServer, success: m.restartSuccess, failure: m.restartFailure };
    case 'delete':
      return { run: api.deleteServer, success: m.deleteSuccess, failure: m.deleteFailure };
  }
}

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
  const m = msg().actions;
  return requestConfirmationWithOption({
    title: m.deleteTitle(server.name),
    message: m.deleteMessage,
    confirmLabel: m.deleteConfirm,
    typeToConfirm: server.name,
    option: {
      label: m.deleteDataOption,
      warning: m.deleteDataWarning,
    },
  });
}

/** Success toast of a deletion; tells the user when the requested data removal could not happen. */
export function deletionToast(requested: boolean, dataDeleted: boolean): { title: string; detail?: string } {
  const m = msg().actions;
  if (requested && dataDeleted) return { title: m.deletedWithData };
  if (requested) return { title: m.deleteSuccess, detail: m.noDataToDelete };
  return { title: m.deleteSuccess };
}

export async function runServerAction(server: GameServer, action: ServerAction): Promise<void> {
  let deleteData = false;
  if (action === 'delete') {
    const decision = await confirmDeletion(server);
    if (!decision.confirmed) return;
    deleteData = decision.optionChecked;
  }

  const spec = actionSpec(action);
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

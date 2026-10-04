import { useEffect, useState } from 'preact/hooks';
import { api } from '../api';
import { showToast } from '../feedback';
import { errorMessage } from '../format';
import { changedResources, lowersMemoryWhileRunning, memoryError } from '../resources';
import { refreshServers, templates } from '../state';
import type { GameServer } from '../types';
import { Icon } from './Icon';
import { ResourceFields } from './ResourceFields';

/** Form state and submit for the memory/CPU limits of one server; shared by the modal and the detail tab. */
export function useResourcesEditor(server: GameServer | null, onSaved?: () => void) {
  const [memoryMb, setMemoryMb] = useState(0);
  const [cpuShares, setCpuShares] = useState(0);
  const [error, setError] = useState<string | undefined>();
  const [saving, setSaving] = useState(false);

  const uuid = server?.uuid;
  const storedMemoryMb = server?.memory_mb;
  const storedCpuShares = server?.cpu_shares;

  // Keyed on the stored values, not the object: a list refresh must not wipe an edit in progress.
  useEffect(() => {
    if (storedMemoryMb === undefined || storedCpuShares === undefined) return;
    setMemoryMb(storedMemoryMb);
    setCpuShares(storedCpuShares);
    setError(undefined);
  }, [uuid, storedMemoryMb, storedCpuShares]);

  const template = server ? templates.value.find((candidate) => candidate.id === server.template_id) : undefined;
  const changes = server ? changedResources(server, memoryMb, cpuShares) : null;

  const submit = async (event: Event) => {
    event.preventDefault();
    if (!server) return;
    const problem = memoryError(memoryMb, template);
    setError(problem);
    if (problem || !changes) return;

    setSaving(true);
    try {
      await api.updateServerResources(server.uuid, changes);
      await refreshServers();
      onSaved?.();
      showToast('success', 'Recursos actualizados');
    } catch (failure) {
      showToast('error', 'No se pudieron actualizar los recursos', errorMessage(failure, 'Error al aplicar los límites'));
    } finally {
      setSaving(false);
    }
  };

  return { server, template, memoryMb, setMemoryMb, cpuShares, setCpuShares, error, saving, changes, submit };
}

export type ResourcesEditor = ReturnType<typeof useResourcesEditor>;

export function ResourcesEditorBody({ editor, idPrefix }: { editor: ResourcesEditor; idPrefix: string }) {
  return (
    <>
      <ResourceFields
        idPrefix={idPrefix}
        template={editor.template}
        memoryMb={editor.memoryMb}
        onMemoryChange={editor.setMemoryMb}
        cpuShares={editor.cpuShares}
        onCpuChange={editor.setCpuShares}
        error={editor.error}
      />
      {editor.server && lowersMemoryWhileRunning(editor.server, editor.memoryMb) && (
        <div className="flex gap-2.5 rounded-card border border-warn/35 bg-warn/5 p-3 text-xs leading-relaxed text-fg-2">
          <Icon name="alert" className="mt-0.5 h-4 w-4 text-warn" />
          <p>Reducir la memoria con el servidor en marcha puede detener el juego si ya usa más.</p>
        </div>
      )}
    </>
  );
}

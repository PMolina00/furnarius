import { useEffect, useState } from 'preact/hooks';
import { api } from '../api';
import { showToast } from '../feedback';
import { errorMessage } from '../format';
import { changedResources, lowersMemoryWhileRunning, memoryError } from '../resources';
import { refreshServers, resourcesActiveServer, templates } from '../state';
import { Button } from './Button';
import { Icon } from './Icon';
import { Modal } from './Modal';
import { ResourceFields } from './ResourceFields';

const FORM_ID = 'edit-resources-form';

function closeModal(): void {
  resourcesActiveServer.value = null;
}

export function EditResourcesModal() {
  const server = resourcesActiveServer.value;

  const [memoryMb, setMemoryMb] = useState(0);
  const [cpuShares, setCpuShares] = useState(0);
  const [error, setError] = useState<string | undefined>();
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (!server) return;
    setMemoryMb(server.memory_mb);
    setCpuShares(server.cpu_shares);
    setError(undefined);
  }, [server]);

  if (!server) return null;

  const template = templates.value.find((candidate) => candidate.id === server.template_id);
  const changes = changedResources(server, memoryMb, cpuShares);

  const handleSubmit = async (event: Event) => {
    event.preventDefault();
    const problem = memoryError(memoryMb, template);
    setError(problem);
    if (problem || !changes) return;

    setSaving(true);
    try {
      await api.updateServerResources(server.uuid, changes);
      await refreshServers();
      closeModal();
      showToast('success', 'Recursos actualizados');
    } catch (failure) {
      showToast('error', 'No se pudieron actualizar los recursos', errorMessage(failure, 'Error al aplicar los límites'));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal
      title={`Editar recursos · ${server.name}`}
      description="Los límites se aplican al contenedor sin recrearlo; si está detenido, al próximo inicio."
      width="lg"
      onClose={closeModal}
      footer={
        <>
          <Button variant="ghost" onClick={closeModal}>
            Cancelar
          </Button>
          <Button variant="primary" type="submit" form={FORM_ID} busy={saving} disabled={saving || !changes}>
            Guardar
          </Button>
        </>
      }
    >
      <form id={FORM_ID} onSubmit={handleSubmit} className="flex flex-col gap-4" noValidate>
        <ResourceFields
          idPrefix="edit"
          template={template}
          memoryMb={memoryMb}
          onMemoryChange={setMemoryMb}
          cpuShares={cpuShares}
          onCpuChange={setCpuShares}
          error={error}
        />
        {lowersMemoryWhileRunning(server, memoryMb) && (
          <div className="flex gap-2.5 rounded-card border border-warn/35 bg-warn/5 p-3 text-xs leading-relaxed text-fg-2">
            <Icon name="alert" className="mt-0.5 h-4 w-4 text-warn" />
            <p>Reducir la memoria con el servidor en marcha puede detener el juego si ya usa más.</p>
          </div>
        )}
      </form>
    </Modal>
  );
}

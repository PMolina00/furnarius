import { resourcesActiveServer } from '../state';
import { Button } from './Button';
import { Modal } from './Modal';
import { ResourcesEditorBody, useResourcesEditor } from './ResourcesEditor';

const FORM_ID = 'edit-resources-form';

function closeModal(): void {
  resourcesActiveServer.value = null;
}

export function EditResourcesModal() {
  const server = resourcesActiveServer.value;
  const editor = useResourcesEditor(server, closeModal);

  if (!server) return null;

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
          <Button variant="primary" type="submit" form={FORM_ID} busy={editor.saving} disabled={editor.saving || !editor.changes}>
            Guardar
          </Button>
        </>
      }
    >
      <form id={FORM_ID} onSubmit={editor.submit} className="flex flex-col gap-4" noValidate>
        <ResourcesEditorBody editor={editor} idPrefix="edit" />
      </form>
    </Modal>
  );
}

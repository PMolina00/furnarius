import { msg } from '../i18n';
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
      title={msg().resources.editTitle(server.name)}
      description={msg().resources.editDescription}
      width="lg"
      onClose={closeModal}
      footer={
        <>
          <Button variant="ghost" onClick={closeModal}>
            {msg().common.cancel}
          </Button>
          <Button variant="primary" type="submit" form={FORM_ID} busy={editor.saving} disabled={editor.saving || !editor.changes}>
            {msg().resources.save}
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

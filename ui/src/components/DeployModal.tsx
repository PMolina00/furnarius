import { useEffect, useState } from 'preact/hooks';
import { api } from '../api';
import { showToast } from '../feedback';
import {
  additionalPortsHint,
  archLabel,
  CPU_PRIORITY_PRESETS,
  cpuPriorityLabel,
  emulationLabel,
  errorMessage,
  formatMemory,
} from '../format';
import { closeDeployModal, deployRequest, refreshServers, systemInfo, templates } from '../state';
import type { GameTemplate, ResolvedTemplateView } from '../types';
import { Button } from './Button';
import { Field, inputClasses, INPUT_CLASSES } from './Field';
import { Icon } from './Icon';
import { Modal } from './Modal';
import { Segmented, type SegmentedOption } from './Segmented';

const FORM_ID = 'deploy-server-form';
const MAX_PORT = 65535;

interface FormErrors {
  name?: string;
  port?: string;
  memory?: string;
}

function cpuOptions(template: GameTemplate | undefined): SegmentedOption<number>[] {
  const values: number[] = [...CPU_PRIORITY_PRESETS];
  if (template && !values.includes(template.resources.cpu_shares)) values.push(template.resources.cpu_shares);
  return values.map((shares) => ({ value: shares, label: cpuPriorityLabel(shares), hint: String(shares) }));
}

function portHint(template: GameTemplate | undefined): string | undefined {
  const primary = template?.ports[0];
  if (!template || !primary) return undefined;
  return [`Protocolo ${primary.protocol.toUpperCase()}`, additionalPortsHint(template.ports.length)]
    .filter((part): part is string => part !== undefined)
    .join(' · ');
}

function validate(name: string, port: number, memoryMb: number, template: GameTemplate | undefined): FormErrors {
  const errors: FormErrors = {};
  if (!name.trim()) errors.name = 'Ponle un nombre a la instancia.';
  if (!Number.isInteger(port) || port < 1 || port > MAX_PORT) errors.port = `Usa un puerto entre 1 y ${MAX_PORT}.`;
  if (template && memoryMb < template.resources.min_memory_mb) {
    errors.memory = `La plantilla exige al menos ${template.resources.min_memory_mb} MB.`;
  }
  return errors;
}

function ArchitectureNotice({ resolved }: { resolved: ResolvedTemplateView }) {
  const hostArch = archLabel(systemInfo.value?.host_arch);
  return resolved.is_emulated ? (
    <div className="flex gap-2.5 rounded-card border border-warn/35 bg-warn/5 p-3 text-xs leading-relaxed text-fg-2">
      <Icon name="alert" className="mt-0.5 h-4 w-4 text-warn" />
      <div>
        <p className="font-semibold text-warn">
          Se ejecuta con {emulationLabel(resolved.emulation_layer)} sobre {hostArch}
          {resolved.tso_weakened && ' · TSO relajado'}
        </p>
        <p>La imagen es x86_64: funciona emulada y usa más CPU que una imagen nativa.</p>
        <p className="mt-1 truncate font-mono text-[11px] text-muted">{resolved.active_docker_image}</p>
      </div>
    </div>
  ) : (
    <div className="flex gap-2.5 rounded-card border border-ok/30 bg-ok/5 p-3 text-xs leading-relaxed text-fg-2">
      <Icon name="check" className="mt-0.5 h-4 w-4 text-ok" />
      <div className="min-w-0">
        <p className="font-semibold text-ok">Ejecución nativa en {hostArch}</p>
        <p className="truncate font-mono text-[11px] text-muted">{resolved.active_docker_image}</p>
      </div>
    </div>
  );
}

export function DeployModal() {
  const request = deployRequest.value;
  const availableTemplates = templates.value;

  const [templateId, setTemplateId] = useState('');
  const [name, setName] = useState('');
  const [port, setPort] = useState(0);
  const [memoryMb, setMemoryMb] = useState(0);
  const [cpuShares, setCpuShares] = useState(1024);
  const [resolved, setResolved] = useState<ResolvedTemplateView | null>(null);
  const [errors, setErrors] = useState<FormErrors>({});
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (!request) return;
    setTemplateId(request.templateId ?? availableTemplates[0]?.id ?? '');
    setErrors({});
  }, [request, availableTemplates]);

  useEffect(() => {
    const template = availableTemplates.find((candidate) => candidate.id === templateId);
    if (!template) return;

    setName(`Mi Servidor de ${template.name}`);
    setPort(template.ports[0]?.port ?? 25565);
    setMemoryMb(template.resources.default_memory_mb);
    setCpuShares(template.resources.cpu_shares);
    setResolved(null);

    let cancelled = false;
    api
      .getTemplate(template.id)
      .then((view) => !cancelled && setResolved(view))
      .catch(() => !cancelled && setResolved(null));
    return () => {
      cancelled = true;
    };
  }, [templateId, availableTemplates]);

  if (!request) return null;

  const template = availableTemplates.find((candidate) => candidate.id === templateId);

  const handleSubmit = async (event: Event) => {
    event.preventDefault();
    const validationErrors = validate(name, port, memoryMb, template);
    setErrors(validationErrors);
    if (Object.keys(validationErrors).length > 0) return;

    setSubmitting(true);
    try {
      const created = await api.createServer({
        name: name.trim(),
        template_id: templateId,
        port,
        memory_mb: memoryMb,
        cpu_shares: cpuShares,
      });
      await refreshServers();
      closeDeployModal();
      showToast('success', 'Servidor creado', `${created.name} queda detenido hasta que lo inicies.`);
    } catch (error) {
      showToast('error', 'No se pudo crear el servidor', errorMessage(error, 'Error al desplegar el contenedor'));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      title="Nuevo servidor"
      description="El contenedor se crea con límites estrictos de RAM y CPU."
      width="lg"
      onClose={closeDeployModal}
      footer={
        <>
          <Button variant="ghost" onClick={closeDeployModal}>
            Cancelar
          </Button>
          <Button variant="primary" type="submit" form={FORM_ID} icon="plus" busy={submitting} disabled={!template}>
            {submitting ? 'Creando contenedor…' : 'Crear servidor'}
          </Button>
        </>
      }
    >
      <form id={FORM_ID} onSubmit={handleSubmit} className="flex flex-col gap-4" noValidate>
        <Field htmlFor="deploy-template" label="Plantilla">
          <select
            id="deploy-template"
            value={templateId}
            onChange={(event) => setTemplateId(event.currentTarget.value)}
            className={INPUT_CLASSES}
          >
            {availableTemplates.map((candidate) => (
              <option key={candidate.id} value={candidate.id}>
                {candidate.name}
              </option>
            ))}
          </select>
        </Field>

        {resolved && <ArchitectureNotice resolved={resolved} />}

        <div className="grid gap-4 sm:grid-cols-[1fr_140px]">
          <Field htmlFor="deploy-name" label="Nombre de la instancia" error={errors.name}>
            <input
              id="deploy-name"
              value={name}
              onInput={(event) => setName(event.currentTarget.value)}
              className={inputClasses(Boolean(errors.name))}
            />
          </Field>
          <Field
            htmlFor="deploy-port"
            label="Puerto del host"
            error={errors.port}
            hint={portHint(template)}
          >
            <input
              id="deploy-port"
              type="number"
              inputMode="numeric"
              value={port}
              onInput={(event) => setPort(Number(event.currentTarget.value))}
              className={`${inputClasses(Boolean(errors.port))} font-mono`}
            />
          </Field>
        </div>

        <Field
          htmlFor="deploy-memory"
          label="Límite duro de RAM (MB)"
          error={errors.memory}
          hint={template && `Mínimo de la plantilla: ${template.resources.min_memory_mb} MB · ${formatMemory(memoryMb)} asignados`}
        >
          <input
            id="deploy-memory"
            type="number"
            inputMode="numeric"
            step={256}
            min={template?.resources.min_memory_mb}
            value={memoryMb}
            onInput={(event) => setMemoryMb(Number(event.currentTarget.value))}
            className={`${inputClasses(Boolean(errors.memory))} font-mono`}
          />
        </Field>

        <div className="flex flex-col gap-1.5">
          <span className="text-xs font-semibold text-fg-2">Prioridad de CPU (CPU shares)</span>
          <Segmented ariaLabel="Prioridad de CPU" options={cpuOptions(template)} value={cpuShares} onChange={setCpuShares} />
        </div>
      </form>
    </Modal>
  );
}

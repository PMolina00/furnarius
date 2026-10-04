import type { ComponentChildren } from 'preact';
import {
  DEPLOY_STEP_LABELS,
  DEPLOY_STEPS,
  canJumpTo,
  deployFieldId,
  envField,
  userSuppliedVariables,
  type DeployDraft,
  type DeployErrors,
  type DeployStep,
} from '../deployWizard';
import { additionalPortsHint, archLabel, cpuPriorityLabel, emulationLabel, formatMemory } from '../format';
import { systemInfo } from '../state';
import type { CreateServerPayload, GameTemplate, ResolvedTemplateView } from '../types';
import { Field, inputClasses } from './Field';
import { Icon } from './Icon';
import { InfoCard, InfoRow } from './InfoCard';
import { ResourceFields } from './ResourceFields';

/** Id the modal focuses when the step changes, so screen readers announce where the user is. */
export const STEP_HEADING_ID = 'deploy-step-heading';

function portHint(template: GameTemplate | undefined): string | undefined {
  const primary = template?.ports[0];
  if (!template || !primary) return undefined;
  return [`Protocolo ${primary.protocol.toUpperCase()}`, additionalPortsHint(template.ports.length)]
    .filter((part): part is string => part !== undefined)
    .join(' · ');
}

function StepHeading({ children }: { children: ComponentChildren }) {
  return (
    <h3 id={STEP_HEADING_ID} tabIndex={-1} className="text-sm font-bold text-fg focus:outline-none">
      {children}
    </h3>
  );
}

interface DeployStepIndicatorProps {
  current: DeployStep;
  /** Blocks jumping back while a deploy is in flight. */
  disabled: boolean;
  onJump: (step: DeployStep) => void;
}

export function DeployStepIndicator({ current, disabled, onJump }: DeployStepIndicatorProps) {
  return (
    <ol aria-label="Pasos del despliegue" className="mb-4 flex items-center gap-2 text-xs">
      {DEPLOY_STEPS.map((step, index) => {
        const isCurrent = step === current;
        const isDone = canJumpTo(step, current);
        const content = (
          <>
            <span
              className={`flex h-5 w-5 flex-none items-center justify-center rounded-full border text-[11px] font-bold ${
                isCurrent ? 'border-accent bg-accent text-accent-ink' : isDone ? 'border-ok text-ok' : 'border-line text-muted'
              }`}
            >
              {isDone ? <Icon name="check" className="h-3 w-3" /> : index + 1}
            </span>
            <span className={isCurrent ? 'font-semibold text-fg' : isDone ? 'text-fg-2' : 'text-muted'}>
              {DEPLOY_STEP_LABELS[step]}
            </span>
            {isDone && <span className="sr-only">(completado)</span>}
          </>
        );
        return (
          <li key={step} aria-current={isCurrent ? 'step' : undefined} className="flex flex-1 items-center">
            {isDone ? (
              <button
                type="button"
                disabled={disabled}
                onClick={() => onJump(step)}
                className="flex items-center gap-2 rounded-field hover:text-fg disabled:cursor-not-allowed disabled:opacity-40"
              >
                {content}
              </button>
            ) : (
              <span className="flex items-center gap-2">{content}</span>
            )}
          </li>
        );
      })}
    </ol>
  );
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

interface GameStepProps {
  templates: GameTemplate[];
  draft: DeployDraft;
  errors: DeployErrors;
  resolved: ResolvedTemplateView | null;
  onTemplateChange: (templateId: string) => void;
  onNameChange: (name: string) => void;
  onEnvChange: (key: string, value: string) => void;
}

export function GameStep({ templates, draft, errors, resolved, onTemplateChange, onNameChange, onEnvChange }: GameStepProps) {
  const template = templates.find((candidate) => candidate.id === draft.templateId);
  return (
    <>
      <StepHeading>Elige el juego</StepHeading>
      <Field htmlFor={deployFieldId('template')} label="Plantilla" error={errors.template}>
        <select
          id={deployFieldId('template')}
          value={draft.templateId}
          onChange={(event) => onTemplateChange(event.currentTarget.value)}
          className={inputClasses(Boolean(errors.template))}
        >
          {templates.map((candidate) => (
            <option key={candidate.id} value={candidate.id}>
              {candidate.name}
            </option>
          ))}
        </select>
      </Field>
      {resolved && <ArchitectureNotice resolved={resolved} />}
      <Field htmlFor={deployFieldId('name')} label="Nombre de la instancia" error={errors.name}>
        <input
          id={deployFieldId('name')}
          value={draft.name}
          onInput={(event) => onNameChange(event.currentTarget.value)}
          className={inputClasses(Boolean(errors.name))}
        />
      </Field>
      {template &&
        userSuppliedVariables(template).map(([key, variable]) => (
          <Field key={key} htmlFor={deployFieldId(envField(key))} label={key} error={errors[envField(key)]} hint={variable.description}>
            <input
              id={deployFieldId(envField(key))}
              type={variable.secret ? 'password' : 'text'}
              autoComplete={variable.secret ? 'new-password' : 'off'}
              value={draft.environment[key] ?? ''}
              onInput={(event) => onEnvChange(key, event.currentTarget.value)}
              className={inputClasses(Boolean(errors[envField(key)]))}
            />
          </Field>
        ))}
    </>
  );
}

interface ResourcesStepProps {
  template: GameTemplate | undefined;
  draft: DeployDraft;
  errors: DeployErrors;
  onPortChange: (port: number) => void;
  onMemoryChange: (memoryMb: number) => void;
  onCpuChange: (cpuShares: number) => void;
}

export function ResourcesStep({ template, draft, errors, onPortChange, onMemoryChange, onCpuChange }: ResourcesStepProps) {
  return (
    <>
      <StepHeading>Puerto y recursos</StepHeading>
      <Field htmlFor={deployFieldId('port')} label="Puerto del host" error={errors.port} hint={portHint(template)}>
        <input
          id={deployFieldId('port')}
          type="number"
          inputMode="numeric"
          value={draft.port}
          onInput={(event) => onPortChange(Number(event.currentTarget.value))}
          className={`${inputClasses(Boolean(errors.port))} font-mono`}
        />
      </Field>
      <ResourceFields
        idPrefix="deploy"
        template={template}
        memoryMb={draft.memoryMb}
        onMemoryChange={onMemoryChange}
        cpuShares={draft.cpuShares}
        onCpuChange={onCpuChange}
        error={errors.memory}
      />
    </>
  );
}

interface ReviewStepProps {
  payload: CreateServerPayload;
  template: GameTemplate | undefined;
  resolved: ResolvedTemplateView | null;
}

export function ReviewStep({ payload, template, resolved }: ReviewStepProps) {
  const hint = portHint(template);
  return (
    <>
      <StepHeading>Revisa antes de crear</StepHeading>
      <InfoCard title="Resumen" icon="info">
        <InfoRow label="Plantilla">
          {template?.name} ({payload.template_id})
        </InfoRow>
        {resolved && <InfoRow label="Imagen">{resolved.active_docker_image}</InfoRow>}
        {resolved && (
          <InfoRow label="Ejecución">
            {resolved.is_emulated ? `Emulada (${emulationLabel(resolved.emulation_layer)})` : 'Nativa'}
          </InfoRow>
        )}
        <InfoRow label="Nombre">{payload.name}</InfoRow>
        <InfoRow label="Puerto del host">
          {payload.port}
          {hint && ` · ${hint}`}
        </InfoRow>
        <InfoRow label="RAM">{formatMemory(payload.memory_mb ?? 0)}</InfoRow>
        <InfoRow label="CPU">
          {cpuPriorityLabel(payload.cpu_shares ?? 0)} ({payload.cpu_shares})
        </InfoRow>
        {template &&
          userSuppliedVariables(template).map(([key, variable]) => (
            <InfoRow key={key} label={key}>
              {variable.secret ? '••••••' : (payload.environment?.[key] ?? '')}
            </InfoRow>
          ))}
      </InfoCard>
      <p className="text-xs text-muted">Las demás variables de entorno usan los valores por defecto de la plantilla.</p>
    </>
  );
}

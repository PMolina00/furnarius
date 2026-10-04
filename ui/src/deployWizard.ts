import { ApiError } from './api';
import { errorMessage } from './format';
import { memoryError } from './resources';
import type { CreateServerPayload, GameTemplate } from './types';

export const DEPLOY_STEPS = ['game', 'resources', 'review'] as const;
export type DeployStep = (typeof DEPLOY_STEPS)[number];

export const DEPLOY_STEP_LABELS: Record<DeployStep, string> = {
  game: 'Juego',
  resources: 'Recursos',
  review: 'Revisión',
};

export interface DeployDraft {
  templateId: string;
  name: string;
  port: number;
  memoryMb: number;
  cpuShares: number;
}

export type DeployField = 'template' | 'name' | 'port' | 'memory';
export type DeployErrors = Partial<Record<DeployField, string>>;

export const DEPLOY_FIELD_IDS: Record<DeployField, string> = {
  template: 'deploy-template',
  name: 'deploy-name',
  port: 'deploy-port',
  memory: 'deploy-memory',
};

const MAX_PORT = 65535;
const FIELD_ORDER: DeployField[] = ['template', 'name', 'port', 'memory'];

/** Same limit the backend enforces, counted in code points so emoji count once. */
export const MAX_SERVER_NAME_CHARS = 64;

export function serverNameError(name: string): string | undefined {
  const trimmed = name.trim();
  if (!trimmed) return 'Ponle un nombre a la instancia.';
  if ([...trimmed].length > MAX_SERVER_NAME_CHARS) return `Máximo ${MAX_SERVER_NAME_CHARS} caracteres.`;
  if (/\p{Cc}/u.test(trimmed)) return 'El nombre no puede contener caracteres de control.';
  return undefined;
}

export function portError(port: number): string | undefined {
  return Number.isInteger(port) && port >= 1 && port <= MAX_PORT ? undefined : `Usa un puerto entre 1 y ${MAX_PORT}.`;
}

export function defaultName(template: GameTemplate): string {
  return `Mi Servidor de ${template.name}`;
}

export function draftForTemplate(template: GameTemplate): DeployDraft {
  return {
    templateId: template.id,
    name: defaultName(template),
    // Templates always declare a port; the fallback only keeps the field numeric.
    port: template.ports[0]?.port ?? 25565,
    memoryMb: template.resources.default_memory_mb,
    cpuShares: template.resources.cpu_shares,
  };
}

/** Fills an empty draft once templates are available; a draft that already has a template is never replaced. */
export function initialDraft(current: DeployDraft, templates: GameTemplate[], requestedId?: string): DeployDraft {
  if (current.templateId) return current;
  const initial = templates.find((candidate) => candidate.id === requestedId) ?? templates[0];
  return initial ? draftForTemplate(initial) : current;
}

/** Switching game resets the resources to the new defaults but keeps a name the user typed. */
export function applyTemplate(draft: DeployDraft, previous: GameTemplate | undefined, next: GameTemplate): DeployDraft {
  const fresh = draftForTemplate(next);
  const keepsTypedName = previous !== undefined && draft.name !== defaultName(previous);
  return keepsTypedName ? { ...fresh, name: draft.name } : fresh;
}

export function stepErrors(step: DeployStep, draft: DeployDraft, template: GameTemplate | undefined): DeployErrors {
  const errors: DeployErrors = {};
  if (step === 'game' || step === 'review') {
    if (!template) errors.template = 'Elige una plantilla.';
    const nameProblem = serverNameError(draft.name);
    if (nameProblem) errors.name = nameProblem;
  }
  if (step === 'resources' || step === 'review') {
    const portProblem = portError(draft.port);
    if (portProblem) errors.port = portProblem;
    const memoryProblem = memoryError(draft.memoryMb, template);
    if (memoryProblem) errors.memory = memoryProblem;
  }
  return errors;
}

export function firstInvalidStep(draft: DeployDraft, template: GameTemplate | undefined): DeployStep | null {
  return DEPLOY_STEPS.find((step) => Object.keys(stepErrors(step, draft, template)).length > 0) ?? null;
}

export function firstErrorField(errors: DeployErrors): DeployField | null {
  return FIELD_ORDER.find((field) => errors[field] !== undefined) ?? null;
}

export function nextStep(step: DeployStep): DeployStep | null {
  return DEPLOY_STEPS[DEPLOY_STEPS.indexOf(step) + 1] ?? null;
}

export function previousStep(step: DeployStep): DeployStep | null {
  return DEPLOY_STEPS[DEPLOY_STEPS.indexOf(step) - 1] ?? null;
}

/** Only earlier steps are reachable by clicking the indicator; later ones need validation through "Siguiente". */
export function canJumpTo(target: DeployStep, current: DeployStep): boolean {
  return DEPLOY_STEPS.indexOf(target) < DEPLOY_STEPS.indexOf(current);
}

/** The single source for both the review and the request body, so the user sees exactly what is sent. */
export function buildCreatePayload(draft: DeployDraft): CreateServerPayload {
  return {
    name: draft.name.trim(),
    template_id: draft.templateId,
    port: draft.port,
    memory_mb: draft.memoryMb,
    cpu_shares: draft.cpuShares,
  };
}

export interface DeployFailure {
  step: DeployStep;
  field?: DeployField;
  message: string;
}

/** Places a deploy error on the step that can fix it. */
export function deployFailure(error: unknown, port: number): DeployFailure {
  const detail = errorMessage(error, 'error desconocido');
  if (error instanceof ApiError) {
    switch (error.status) {
      case 409:
        return { step: 'resources', field: 'port', message: `El puerto ${port} ya lo usa otro servidor.` };
      case 404:
        return { step: 'game', field: 'template', message: 'La plantilla ya no existe. Elige otra.' };
      case 403:
        return { step: 'review', message: 'Tu rol no permite crear servidores.' };
      case 502:
      case 504:
        return { step: 'review', message: `Docker no pudo crear el contenedor: ${detail}` };
      case 400:
        return { step: 'review', message: `El panel rechazó los datos: ${detail}` };
    }
  }
  return { step: 'review', message: `No se pudo crear el servidor: ${detail}` };
}

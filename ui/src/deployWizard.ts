import { ApiError } from './api';
import { errorMessage } from './format';
import { memoryError } from './resources';
import type { CreateServerPayload, EnvVariable, GameTemplate } from './types';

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
  /** Values typed for the variables the template leaves to the user, by variable name. */
  environment: Record<string, string>;
}

type FixedDeployField = 'template' | 'name' | 'port' | 'memory';
export type EnvField = `env:${string}`;
export type DeployField = FixedDeployField | EnvField;
export type DeployErrors = Partial<Record<DeployField, string>>;

export function envField(key: string): EnvField {
  return `env:${key}`;
}

function isEnvField(field: string): field is EnvField {
  return field.startsWith('env:');
}

const FIXED_FIELD_IDS: Record<FixedDeployField, string> = {
  template: 'deploy-template',
  name: 'deploy-name',
  port: 'deploy-port',
  memory: 'deploy-memory',
};

export function deployFieldId(field: DeployField): string {
  return isEnvField(field) ? `deploy-env-${field.slice('env:'.length)}` : FIXED_FIELD_IDS[field];
}

const MAX_PORT = 65535;
const FIELDS_BEFORE_ENV: DeployField[] = ['template', 'name'];
const FIELDS_AFTER_ENV: DeployField[] = ['port', 'memory'];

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
    // 0 is not a valid port, so a template without ports is blocked by validation instead of getting a guessed one.
    port: template.ports[0]?.port ?? 0,
    memoryMb: template.resources.default_memory_mb,
    cpuShares: template.resources.cpu_shares,
    environment: {},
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

/** The value that accepts an agreement variable; the backend accepts nothing else. */
export const AGREEMENT_ACCEPTED = 'TRUE';

/** Agreements (such as a game EULA) are always shown, even if a template gave them a default: only the user accepts. */
export function isAgreement(variable: EnvVariable): boolean {
  return variable.agreement_url !== undefined;
}

/** Variables the template leaves to the user (required without a default, or agreements), sorted for a stable form order. */
export function userSuppliedVariables(template: GameTemplate): Array<[string, EnvVariable]> {
  return Object.entries(template.environment)
    .filter(([, variable]) => isAgreement(variable) || (variable.required && variable.default === ''))
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
}

export function envValueError(value: string, variable: EnvVariable): string | undefined {
  if (isAgreement(variable)) {
    return value === AGREEMENT_ACCEPTED ? undefined : 'Tienes que leer y aceptar el acuerdo para desplegar este juego.';
  }
  if (value.trim() === '') return variable.required ? 'Este campo es obligatorio.' : undefined;
  // Code points, like the backend counts characters.
  if (variable.min_length !== undefined && [...value].length < variable.min_length) {
    return `Mínimo ${variable.min_length} caracteres.`;
  }
  return undefined;
}

export function stepErrors(step: DeployStep, draft: DeployDraft, template: GameTemplate | undefined): DeployErrors {
  const errors: DeployErrors = {};
  if (step === 'game' || step === 'review') {
    if (!template) errors.template = 'Elige una plantilla.';
    const nameProblem = serverNameError(draft.name);
    if (nameProblem) errors.name = nameProblem;
    if (template) {
      if (template.ports.length === 0) errors.template = 'Esta plantilla no declara puertos.';
      for (const [key, variable] of userSuppliedVariables(template)) {
        const problem = envValueError(draft.environment[key] ?? '', variable);
        if (problem) errors[envField(key)] = problem;
      }
    }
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
  const envFields = Object.keys(errors).filter(isEnvField).sort();
  const order = [...FIELDS_BEFORE_ENV, ...envFields, ...FIELDS_AFTER_ENV];
  return order.find((field) => errors[field] !== undefined) ?? null;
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
  const payload: CreateServerPayload = {
    name: draft.name.trim(),
    template_id: draft.templateId,
    port: draft.port,
    memory_mb: draft.memoryMb,
    cpu_shares: draft.cpuShares,
  };
  // Omitted when empty so templates without user-supplied variables send exactly what they did before.
  if (Object.keys(draft.environment).length > 0) payload.environment = draft.environment;
  return payload;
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

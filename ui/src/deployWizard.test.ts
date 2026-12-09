import { beforeEach, describe, expect, it } from 'vitest';
import { ApiError } from './api';
import {
  AGREEMENT_ACCEPTED,
  applyTemplate,
  buildCreatePayload,
  canJumpTo,
  defaultName,
  deployFailure,
  draftForTemplate,
  envValueError,
  firstErrorField,
  firstInvalidStep,
  initialDraft,
  isAgreement,
  nextStep,
  portError,
  previousStep,
  serverNameError,
  stepErrors,
  userSuppliedVariables,
  type DeployDraft,
} from './deployWizard';
import type { EnvVariable, GameTemplate } from './types';
import { locale } from './i18n';

// The expected strings below are the Spanish ones; the English locale is covered in i18n.test.ts.
beforeEach(() => {
  locale.value = 'es';
});

function template(overrides: { id?: string; name?: string; port?: number; minMemoryMb?: number; defaultMemoryMb?: number } = {}): GameTemplate {
  return {
    id: overrides.id ?? 'valheim',
    name: overrides.name ?? 'Valheim',
    description: '',
    images: {},
    ports: [{ port: overrides.port ?? 2456, protocol: 'udp', description: '' }],
    environment: {},
    resources: {
      min_memory_mb: overrides.minMemoryMb ?? 2048,
      default_memory_mb: overrides.defaultMemoryMb ?? 4096,
      cpu_shares: 1024,
    },
  } as unknown as GameTemplate;
}

function draft(overrides: Partial<DeployDraft> = {}): DeployDraft {
  return { templateId: 'valheim', name: 'Mi mundo', port: 2456, memoryMb: 4096, cpuShares: 1024, environment: {}, ...overrides };
}

describe('serverNameError', () => {
  it('rejects a blank name', () => {
    expect(serverNameError('   ')).toBe('Ponle un nombre a la instancia.');
  });

  it('counts code points, so 64 emoji pass and 65 do not', () => {
    expect(serverNameError('😀'.repeat(64))).toBeUndefined();
    expect(serverNameError('😀'.repeat(65))).toBe('Máximo 64 caracteres.');
  });

  it('rejects control characters', () => {
    expect(serverNameError('mi\u0007servidor')).toBe('El nombre no puede contener caracteres de control.');
  });
});

describe('portError', () => {
  it('accepts only integers from 1 to 65535', () => {
    for (const port of [0, 65536, 1.5]) expect(portError(port)).toBeDefined();
    expect(portError(1)).toBeUndefined();
    expect(portError(65535)).toBeUndefined();
  });
});

describe('stepErrors', () => {
  it('the game step ignores port and memory problems', () => {
    const errors = stepErrors('game', draft({ name: '', port: 0, memoryMb: 1 }), undefined);
    expect(Object.keys(errors).sort()).toEqual(['name', 'template']);
  });

  it('the resources step reports memory under the template minimum and not the name', () => {
    const errors = stepErrors('resources', draft({ name: '', memoryMb: 512 }), template());
    expect(errors.memory).toBe('La plantilla exige al menos 2048 MB.');
    expect(errors.name).toBeUndefined();
    expect(errors.port).toBeUndefined();
  });

  it('the review is the union and the first invalid step is game before resources', () => {
    const bad = draft({ name: '', port: 0 });
    expect(Object.keys(stepErrors('review', bad, template())).sort()).toEqual(['name', 'port']);
    expect(firstInvalidStep(bad, template())).toBe('game');
    expect(firstInvalidStep(draft({ port: 0 }), template())).toBe('resources');
    expect(firstInvalidStep(draft(), template())).toBeNull();
  });
});

describe('step navigation', () => {
  it('focuses the first error field in form order', () => {
    expect(firstErrorField({ memory: 'm', name: 'n' })).toBe('name');
    expect(firstErrorField({})).toBeNull();
  });

  it('has no step past the ends and only jumps backwards', () => {
    expect(previousStep('game')).toBeNull();
    expect(nextStep('review')).toBeNull();
    expect(nextStep('game')).toBe('resources');
    expect(canJumpTo('review', 'resources')).toBe(false);
    expect(canJumpTo('game', 'review')).toBe(true);
  });
});

describe('applyTemplate', () => {
  const previous = template();
  const next = template({ id: 'minecraft', name: 'Minecraft', port: 25565, defaultMemoryMb: 2048, minMemoryMb: 1024 });

  it('replaces the default name along with the resources', () => {
    const result = applyTemplate(draftForTemplate(previous), previous, next);
    expect(result).toEqual({ ...draftForTemplate(next), name: defaultName(next) });
  });

  it('keeps a typed name but resets the resources', () => {
    const result = applyTemplate(draft({ name: 'Mi mundo', port: 9999, memoryMb: 8192 }), previous, next);
    expect(result).toEqual({ ...draftForTemplate(next), name: 'Mi mundo' });
  });
});

describe('buildCreatePayload', () => {
  it('trims the name, maps every field and sends no environment', () => {
    const payload = buildCreatePayload(draft({ name: '  Mi mundo  ', port: 2457, memoryMb: 3072, cpuShares: 2048 }));
    expect(payload).toEqual({ name: 'Mi mundo', template_id: 'valheim', port: 2457, memory_mb: 3072, cpu_shares: 2048 });
    expect('environment' in payload).toBe(false);
  });
});

describe('deployFailure', () => {
  it('a port conflict goes back to the resources step on the port field', () => {
    const failure = deployFailure(new ApiError('taken', 409), 2456);
    expect(failure).toMatchObject({ step: 'resources', field: 'port' });
    expect(failure.message).toContain('2456');
  });

  it('a missing template goes back to the game step on the template field', () => {
    expect(deployFailure(new ApiError('gone', 404), 1)).toMatchObject({ step: 'game', field: 'template' });
  });

  it('a rejected payload stays on the review with the server detail', () => {
    const failure = deployFailure(new ApiError('puerto fuera de rango', 400), 1);
    expect(failure.step).toBe('review');
    expect(failure.message).toContain('puerto fuera de rango');
  });

  it('maps permission and Docker failures', () => {
    expect(deployFailure(new ApiError('x', 403), 1)).toMatchObject({ step: 'review', message: 'Tu rol no permite crear servidores.' });
    for (const status of [502, 504]) {
      const failure = deployFailure(new ApiError('sin socket', status), 1);
      expect(failure.step).toBe('review');
      expect(failure.message).toBe('Docker no pudo crear el contenedor: sin socket');
    }
  });

  it('a non-API error becomes a generic message on the review', () => {
    const failure = deployFailure(new TypeError('Failed to fetch'), 1);
    expect(failure).toEqual({ step: 'review', message: 'No se pudo crear el servidor: Failed to fetch' });
  });
});

describe('initialDraft', () => {
  const empty = draft({ templateId: '', name: '' });

  it('stays empty while there are no templates', () => {
    expect(initialDraft(empty, [])).toBe(empty);
  });

  it('picks up the first template once the list arrives', () => {
    expect(initialDraft(empty, [template()])).toEqual(draftForTemplate(template()));
  });

  it('prefers the requested template when it exists', () => {
    const other = template({ id: 'minecraft', name: 'Minecraft', port: 25565 });
    expect(initialDraft(empty, [template(), other], 'minecraft').templateId).toBe('minecraft');
  });

  it('never replaces a draft the user already has', () => {
    const edited = draft({ name: 'Editado' });
    expect(initialDraft(edited, [template({ id: 'minecraft' })])).toBe(edited);
  });
});

function variable(overrides: Partial<EnvVariable> = {}): EnvVariable {
  return { default: '', description: '', required: true, secret: false, ...overrides };
}

function templateWithEnvironment(environment: Record<string, EnvVariable>): GameTemplate {
  return { ...template(), environment };
}

describe('templates without ports', () => {
  it('yield port 0 and a template error instead of a guessed port', () => {
    const portless = { ...template(), ports: [] } as GameTemplate;
    const created = draftForTemplate(portless);
    expect(created.port).toBe(0);
    expect(stepErrors('game', created, portless).template).toBe('Esta plantilla no declara puertos.');
    expect(stepErrors('game', draftForTemplate(template()), template()).template).toBeUndefined();
  });
});

describe('userSuppliedVariables', () => {
  it('keeps only required variables without a default, sorted by name', () => {
    const t = templateWithEnvironment({
      ZETA: variable(),
      ALPHA: variable({ min_length: 5, secret: true }),
      WITH_DEFAULT: variable({ default: 'x' }),
      OPTIONAL: variable({ required: false }),
    });
    expect(userSuppliedVariables(t).map(([key]) => key)).toEqual(['ALPHA', 'ZETA']);
  });
});

describe('envValueError', () => {
  it('rejects blank values, counts code points for the minimum and accepts enough characters', () => {
    const password = variable({ min_length: 5 });
    expect(envValueError('   ', password)).toBe('Este campo es obligatorio.');
    expect(envValueError('abcd', password)).toBe('Mínimo 5 caracteres.');
    expect(envValueError('ñññññ', password)).toBeUndefined();
    expect(envValueError('😀😀😀😀😀', password)).toBeUndefined();
  });
});

describe('environment in the wizard', () => {
  const t = templateWithEnvironment({ SERVER_PASS: variable({ min_length: 5, secret: true }) });

  it('the game step blocks a missing variable and the payload carries it only when present', () => {
    const missing = stepErrors('game', draft(), t);
    expect(missing['env:SERVER_PASS']).toBe('Este campo es obligatorio.');
    expect(firstErrorField(missing)).toBe('env:SERVER_PASS');
    expect(firstInvalidStep(draft(), t)).toBe('game');

    const short = stepErrors('game', draft({ environment: { SERVER_PASS: 'abcd' } }), t);
    expect(short['env:SERVER_PASS']).toBe('Mínimo 5 caracteres.');

    const valid = draft({ environment: { SERVER_PASS: 'abcde' } });
    expect(stepErrors('game', valid, t)['env:SERVER_PASS']).toBeUndefined();
    expect(buildCreatePayload(valid).environment).toEqual({ SERVER_PASS: 'abcde' });
    expect('environment' in buildCreatePayload(draft())).toBe(false);
  });

  it('switching template resets the typed variables', () => {
    const previous = template();
    const next = template({ id: 'minecraft', name: 'Minecraft' });
    const result = applyTemplate(draft({ environment: { SERVER_PASS: 'abcde' } }), previous, next);
    expect(result.environment).toEqual({});
  });
});

describe('third-party agreements (Minecraft EULA)', () => {
  const eula = variable({ agreement_url: 'https://www.minecraft.net/en-us/eula' });

  it('an agreement is shown to the user even when a template gives it a default', () => {
    const t = templateWithEnvironment({ EULA: variable({ ...eula, default: 'TRUE' }), OTHER: variable({ default: 'x' }) });
    expect(userSuppliedVariables(t).map(([key]) => key)).toEqual(['EULA']);
    expect(isAgreement(eula)).toBe(true);
    expect(isAgreement(variable())).toBe(false);
  });

  it('the deploy is blocked until the user accepts explicitly, and the payload carries the acceptance', () => {
    const t = templateWithEnvironment({ EULA: eula });
    const notAccepted = stepErrors('game', draft(), t);
    expect(notAccepted['env:EULA']).toBe('Tienes que leer y aceptar el acuerdo para desplegar este juego.');
    expect(firstInvalidStep(draft(), t)).toBe('game');
    for (const refused of ['', 'true', 'yes', 'FALSE']) {
      expect(envValueError(refused, eula)).toBeDefined();
    }

    const accepted = draft({ environment: { EULA: AGREEMENT_ACCEPTED } });
    expect(stepErrors('review', accepted, t)['env:EULA']).toBeUndefined();
    expect(buildCreatePayload(accepted).environment).toEqual({ EULA: 'TRUE' });
  });

  it('a new draft never starts with the agreement accepted', () => {
    const t = templateWithEnvironment({ EULA: variable({ ...eula, default: 'TRUE' }) });
    expect(draftForTemplate(t).environment).toEqual({});
  });
});

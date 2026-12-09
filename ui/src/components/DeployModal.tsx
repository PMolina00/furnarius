import { useEffect, useState } from 'preact/hooks';
import { api } from '../api';
import {
  DEPLOY_STEPS,
  applyTemplate,
  buildCreatePayload,
  deployFieldId,
  envField,
  deployFailure,
  deployStepLabel,
  initialDraft,
  firstErrorField,
  firstInvalidStep,
  nextStep,
  previousStep,
  stepErrors,
  type DeployDraft,
  type DeployErrors,
  type DeployField,
  type DeployFailure,
  type DeployStep,
} from '../deployWizard';
import { showToast } from '../feedback';
import { msg } from '../i18n';
import { closeDeployModal, deployRequest, refreshServers, refreshTemplates, templates } from '../state';
import type { ResolvedTemplateView } from '../types';
import { Button } from './Button';
import { DeployStepIndicator, GameStep, ResourcesStep, ReviewStep, STEP_HEADING_ID } from './DeployWizardSteps';
import { Modal } from './Modal';

const FORM_ID = 'deploy-server-form';

const EMPTY_DRAFT: DeployDraft = { templateId: '', name: '', port: 0, memoryMb: 0, cpuShares: 1024, environment: {} };

/** Where keyboard focus goes after the next render: an invalid field, or the step heading. */
interface FocusRequest {
  field?: DeployField;
}

export function DeployModal() {
  const request = deployRequest.value;
  const availableTemplates = templates.value;

  const [step, setStep] = useState<DeployStep>('game');
  const [draft, setDraft] = useState<DeployDraft>(EMPTY_DRAFT);
  const [errors, setErrors] = useState<DeployErrors>({});
  const [failure, setFailure] = useState<DeployFailure | null>(null);
  const [resolved, setResolved] = useState<ResolvedTemplateView | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [focusRequest, setFocusRequest] = useState<FocusRequest | null>(null);

  const template = availableTemplates.find((candidate) => candidate.id === draft.templateId);
  const templateKnown = template !== undefined;

  // Keyed on the request only: a templates refresh while the modal is open must not wipe the draft.
  useEffect(() => {
    if (!request) return;
    setDraft(EMPTY_DRAFT);
    setStep('game');
    setErrors({});
    setFailure(null);
    setSubmitting(false);
    setFocusRequest(null);
  }, [request]);

  // Also covers a modal opened before the template list arrived; never replaces an existing draft.
  useEffect(() => {
    if (!request) return;
    setDraft((current) => initialDraft(current, availableTemplates, request.templateId));
  }, [request, availableTemplates]);

  useEffect(() => {
    setResolved(null);
    if (!draft.templateId || !templateKnown) return;
    let cancelled = false;
    api
      .getTemplate(draft.templateId)
      .then((view) => !cancelled && setResolved(view))
      .catch(() => !cancelled && setResolved(null));
    return () => {
      cancelled = true;
    };
  }, [draft.templateId, templateKnown]);

  useEffect(() => {
    if (!focusRequest) return;
    const targetId = focusRequest.field ? deployFieldId(focusRequest.field) : STEP_HEADING_ID;
    document.getElementById(targetId)?.focus();
  }, [focusRequest]);

  if (!request) return null;

  const goTo = (target: DeployStep, field?: DeployField) => {
    setStep(target);
    setFocusRequest({ field });
  };

  const editDraft = (changes: Partial<DeployDraft>, field: DeployField) => {
    setDraft((current) => ({ ...current, ...changes }));
    setErrors((current) => ({ ...current, [field]: undefined }));
    setFailure(null);
  };

  const editEnvironment = (key: string, value: string) => {
    setDraft((current) => ({ ...current, environment: { ...current.environment, [key]: value } }));
    setErrors((current) => ({ ...current, [envField(key)]: undefined }));
    setFailure(null);
  };

  const changeTemplate = (templateId: string) => {
    const next = availableTemplates.find((candidate) => candidate.id === templateId);
    if (!next) return;
    setDraft((current) => applyTemplate(current, template, next));
    setErrors({});
    setFailure(null);
  };

  const jumpBack = (target: DeployStep) => {
    setErrors({});
    setFailure(null);
    goTo(target);
  };

  const deploy = async () => {
    setFailure(null);
    setSubmitting(true);
    try {
      const created = await api.createServer(buildCreatePayload(draft));
      await refreshServers();
      closeDeployModal();
      showToast('success', msg().wizard.created, msg().wizard.createdDetail(created.name));
    } catch (error) {
      const result = deployFailure(error, draft.port);
      if (result.step === 'game') void refreshTemplates();
      setFailure(result);
      setErrors(result.field ? { [result.field]: result.message } : {});
      goTo(result.step, result.field);
    } finally {
      setSubmitting(false);
    }
  };

  const handleSubmit = (event: Event) => {
    event.preventDefault();
    if (submitting) return;

    if (step === 'review') {
      const invalidStep = firstInvalidStep(draft, template);
      if (invalidStep) {
        const invalid = stepErrors(invalidStep, draft, template);
        setErrors(invalid);
        goTo(invalidStep, firstErrorField(invalid) ?? undefined);
        return;
      }
      void deploy();
      return;
    }

    const invalid = stepErrors(step, draft, template);
    setErrors(invalid);
    const invalidField = firstErrorField(invalid);
    if (invalidField) {
      setFocusRequest({ field: invalidField });
      return;
    }
    const following = nextStep(step);
    if (following) goTo(following);
  };

  const previous = previousStep(step);
  const isReview = step === 'review';
  const bannerMessage = isReview && failure && failure.field === undefined ? failure.message : undefined;
  const m = msg().wizard;

  return (
    <Modal
      title={m.title}
      description={m.stepOf(DEPLOY_STEPS.indexOf(step) + 1, DEPLOY_STEPS.length, deployStepLabel(step))}
      width="lg"
      onClose={closeDeployModal}
      footer={
        <>
          <Button variant="ghost" onClick={closeDeployModal}>
            {msg().common.cancel}
          </Button>
          {previous && (
            <Button variant="secondary" disabled={submitting} onClick={() => jumpBack(previous)}>
              {m.back}
            </Button>
          )}
          <Button
            variant="primary"
            type="submit"
            form={FORM_ID}
            icon={isReview ? 'plus' : undefined}
            busy={submitting}
            disabled={!template}
          >
            {isReview ? (submitting ? m.creating : m.create) : m.next}
          </Button>
        </>
      }
    >
      <DeployStepIndicator current={step} disabled={submitting} onJump={jumpBack} />
      <form id={FORM_ID} onSubmit={handleSubmit} className="flex flex-col gap-4" noValidate>
        {step === 'game' && (
          <GameStep
            templates={availableTemplates}
            draft={draft}
            errors={errors}
            resolved={resolved}
            onTemplateChange={changeTemplate}
            onNameChange={(name) => editDraft({ name }, 'name')}
            onEnvChange={editEnvironment}
          />
        )}
        {step === 'resources' && (
          <ResourcesStep
            template={template}
            draft={draft}
            errors={errors}
            onPortChange={(port) => editDraft({ port }, 'port')}
            onMemoryChange={(memoryMb) => editDraft({ memoryMb }, 'memory')}
            onCpuChange={(cpuShares) => setDraft((current) => ({ ...current, cpuShares }))}
          />
        )}
        {isReview && <ReviewStep payload={buildCreatePayload(draft)} template={template} resolved={resolved} />}
        {bannerMessage && (
          <p role="alert" className="rounded-card border border-err/30 bg-err/10 p-3 text-xs text-err">
            {bannerMessage}
          </p>
        )}
      </form>
    </Modal>
  );
}

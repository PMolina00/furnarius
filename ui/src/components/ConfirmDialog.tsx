import { useEffect, useState } from 'preact/hooks';
import { pendingConfirmation, settleConfirmation } from '../feedback';
import { msg } from '../i18n';
import { Button } from './Button';
import { Field, INPUT_CLASSES } from './Field';
import { Icon } from './Icon';
import { Modal } from './Modal';

export function ConfirmDialog() {
  const request = pendingConfirmation.value;
  const [typedText, setTypedText] = useState('');
  const [optionChecked, setOptionChecked] = useState(false);

  useEffect(() => {
    setTypedText('');
    setOptionChecked(false);
  }, [request]);

  if (!request) return null;

  const canConfirm = !request.typeToConfirm || typedText === request.typeToConfirm;
  const cancel = () => settleConfirmation(false);
  const confirm = () => {
    if (canConfirm) settleConfirmation(true, optionChecked);
  };

  return (
    <Modal
      title={request.title}
      width="sm"
      onClose={cancel}
      footer={
        <>
          <Button variant="ghost" onClick={cancel}>
            {msg().common.cancel}
          </Button>
          <Button variant="danger-solid" disabled={!canConfirm} onClick={confirm}>
            {request.confirmLabel}
          </Button>
        </>
      }
    >
      <div className="flex gap-3">
        <span className="grid h-9 w-9 flex-none place-items-center rounded-full bg-err/15 text-err">
          <Icon name="alert" />
        </span>
        <div className="flex min-w-0 flex-1 flex-col gap-3">
          <p className="text-[13px] leading-relaxed text-fg-2">{request.message}</p>
          {request.typeToConfirm && (
            <Field
              htmlFor="confirm-text"
              label={
                <>
                  {msg().dialogs.typeToConfirmBefore} <span className="font-mono text-fg">{request.typeToConfirm}</span>{' '}
                  {msg().dialogs.typeToConfirmAfter}
                </>
              }
            >
              <input
                id="confirm-text"
                autoFocus
                autoComplete="off"
                value={typedText}
                onInput={(event) => setTypedText(event.currentTarget.value)}
                onKeyDown={(event) => {
                  if (event.key === 'Enter') confirm();
                }}
                className={INPUT_CLASSES}
              />
            </Field>
          )}
          {request.option && (
            <div className="flex flex-col gap-2">
              <label htmlFor="confirm-option" className="flex cursor-pointer items-center gap-2 text-[13px] text-fg">
                <input
                  id="confirm-option"
                  type="checkbox"
                  checked={optionChecked}
                  onChange={(event) => setOptionChecked(event.currentTarget.checked)}
                />
                {request.option.label}
              </label>
              {optionChecked && (
                <p className="flex items-start gap-2 text-xs text-warn">
                  <Icon name="alert" className="mt-0.5 h-4 w-4 flex-none" />
                  {request.option.warning}
                </p>
              )}
            </div>
          )}
        </div>
      </div>
    </Modal>
  );
}

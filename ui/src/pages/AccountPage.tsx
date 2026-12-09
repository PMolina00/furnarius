import { useState } from 'preact/hooks';
import { api } from '../api';
import { Tag } from '../components/Badges';
import { Button } from '../components/Button';
import { Field, inputClasses } from '../components/Field';
import { LanguageSwitcher } from '../components/LanguageSwitcher';
import { PageHeader } from '../components/PageHeader';
import { showToast } from '../feedback';
import { errorMessage, roleLabel } from '../format';
import { msg } from '../i18n';
import { currentUser, logout } from '../state';
import { MIN_PASSWORD_LENGTH, passwordError } from '../validation';

interface PasswordErrors {
  current?: string;
  next?: string;
  confirm?: string;
}

function ChangePasswordForm({ userId }: { userId: number }) {
  const [currentPassword, setCurrentPassword] = useState('');
  const [newPassword, setNewPassword] = useState('');
  const [confirmPassword, setConfirmPassword] = useState('');
  const [errors, setErrors] = useState<PasswordErrors>({});
  const [submitting, setSubmitting] = useState(false);
  const m = msg().account;

  const handleSubmit = async (event: Event) => {
    event.preventDefault();
    const nextErrors: PasswordErrors = {
      current: !currentPassword ? msg().account.currentMissing : undefined,
      next: passwordError(newPassword) ?? undefined,
      confirm: newPassword !== confirmPassword ? msg().account.mismatch : undefined,
    };
    setErrors(nextErrors);
    if (nextErrors.current || nextErrors.next || nextErrors.confirm) return;

    setSubmitting(true);
    try {
      await api.changePassword(userId, {
        current_password: currentPassword,
        new_password: newPassword,
      });
      showToast('success', msg().account.passwordUpdated);
      setCurrentPassword('');
      setNewPassword('');
      setConfirmPassword('');
    } catch (error) {
      showToast('error', msg().account.passwordFailed, errorMessage(error, msg().account.tryAgain));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <form onSubmit={handleSubmit} noValidate className="flex flex-col gap-4 rounded-card border border-line-soft bg-surface p-4">
      <h2 className="text-sm font-bold text-fg">{m.changePassword}</h2>
      <Field htmlFor="current-password" label={m.currentPassword} error={errors.current}>
        <input
          id="current-password"
          type="password"
          autoComplete="current-password"
          value={currentPassword}
          onInput={(event) => setCurrentPassword(event.currentTarget.value)}
          className={inputClasses(Boolean(errors.current))}
        />
      </Field>
      <Field htmlFor="new-password" label={m.newPassword} error={errors.next} hint={msg().common.minChars(MIN_PASSWORD_LENGTH)}>
        <input
          id="new-password"
          type="password"
          autoComplete="new-password"
          value={newPassword}
          onInput={(event) => setNewPassword(event.currentTarget.value)}
          className={inputClasses(Boolean(errors.next))}
        />
      </Field>
      <Field htmlFor="confirm-password" label={m.confirmPassword} error={errors.confirm}>
        <input
          id="confirm-password"
          type="password"
          autoComplete="new-password"
          value={confirmPassword}
          onInput={(event) => setConfirmPassword(event.currentTarget.value)}
          className={inputClasses(Boolean(errors.confirm))}
        />
      </Field>
      <Button variant="primary" type="submit" busy={submitting} className="self-start">
        {m.savePassword}
      </Button>
    </form>
  );
}

export function AccountPage() {
  const user = currentUser.value;
  if (!user) return null;

  return (
    <>
      <PageHeader title={msg().account.title} subtitle={msg().account.subtitle} />
      <div className="grid max-w-3xl items-start gap-4 p-4 md:grid-cols-[minmax(0,1fr)_minmax(0,1.3fr)] md:px-6 md:py-5">
        <section className="flex flex-col gap-3 rounded-card border border-line-soft bg-surface p-4">
          <div className="flex items-center gap-3">
            <span className="grid h-11 w-11 place-items-center rounded-full bg-line text-sm font-bold uppercase text-fg-2">
              {user.username.slice(0, 2)}
            </span>
            <div className="leading-tight">
              <p className="text-[15px] font-bold text-fg">{user.username}</p>
              <div className="mt-1">
                <Tag tone={user.role === 'admin' ? 'accent' : 'info'}>{roleLabel(user.role)}</Tag>
              </div>
            </div>
          </div>
          <Button variant="danger" icon="logout" className="self-start" onClick={logout}>
            {msg().account.logout}
          </Button>
          <LanguageSwitcher className="border-t border-line-soft pt-3" />
        </section>
        {/* Admins can reset passwords without the current one (backend rule in change_password_handler). */}
        <ChangePasswordForm userId={user.id} />
      </div>
    </>
  );
}

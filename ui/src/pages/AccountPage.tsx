import { useState } from 'preact/hooks';
import { api } from '../api';
import { Tag } from '../components/Badges';
import { Button } from '../components/Button';
import { Field, inputClasses } from '../components/Field';
import { PageHeader } from '../components/PageHeader';
import { showToast } from '../feedback';
import { errorMessage, roleLabel } from '../format';
import { currentUser, isAdmin, logout } from '../state';
import { MIN_PASSWORD_LENGTH, passwordError } from '../validation';

interface PasswordErrors {
  current?: string;
  next?: string;
  confirm?: string;
}

function ChangePasswordForm({ userId, requiresCurrent }: { userId: number; requiresCurrent: boolean }) {
  const [currentPassword, setCurrentPassword] = useState('');
  const [newPassword, setNewPassword] = useState('');
  const [confirmPassword, setConfirmPassword] = useState('');
  const [errors, setErrors] = useState<PasswordErrors>({});
  const [submitting, setSubmitting] = useState(false);

  const handleSubmit = async (event: Event) => {
    event.preventDefault();
    const nextErrors: PasswordErrors = {
      current: requiresCurrent && !currentPassword ? 'Ingresa tu contraseña actual.' : undefined,
      next: passwordError(newPassword) ?? undefined,
      confirm: newPassword !== confirmPassword ? 'Las contraseñas no coinciden.' : undefined,
    };
    setErrors(nextErrors);
    if (nextErrors.current || nextErrors.next || nextErrors.confirm) return;

    setSubmitting(true);
    try {
      await api.changePassword(userId, {
        current_password: currentPassword || undefined,
        new_password: newPassword,
      });
      showToast('success', 'Contraseña actualizada');
      setCurrentPassword('');
      setNewPassword('');
      setConfirmPassword('');
    } catch (error) {
      showToast('error', 'No se pudo cambiar la contraseña', errorMessage(error, 'Inténtalo de nuevo.'));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <form onSubmit={handleSubmit} noValidate className="flex flex-col gap-4 rounded-card border border-line-soft bg-surface p-4">
      <h2 className="text-sm font-bold text-fg">Cambiar contraseña</h2>
      {requiresCurrent && (
        <Field htmlFor="current-password" label="Contraseña actual" error={errors.current}>
          <input
            id="current-password"
            type="password"
            autoComplete="current-password"
            value={currentPassword}
            onInput={(event) => setCurrentPassword(event.currentTarget.value)}
            className={inputClasses(Boolean(errors.current))}
          />
        </Field>
      )}
      <Field htmlFor="new-password" label="Nueva contraseña" error={errors.next} hint={`Mínimo ${MIN_PASSWORD_LENGTH} caracteres.`}>
        <input
          id="new-password"
          type="password"
          autoComplete="new-password"
          value={newPassword}
          onInput={(event) => setNewPassword(event.currentTarget.value)}
          className={inputClasses(Boolean(errors.next))}
        />
      </Field>
      <Field htmlFor="confirm-password" label="Confirmar nueva contraseña" error={errors.confirm}>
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
        Guardar contraseña
      </Button>
    </form>
  );
}

export function AccountPage() {
  const user = currentUser.value;
  if (!user) return null;

  return (
    <>
      <PageHeader title="Mi cuenta" subtitle="Sesión y contraseña" />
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
            Cerrar sesión
          </Button>
        </section>
        {/* Admins can reset passwords without the current one (backend rule in change_password_handler). */}
        <ChangePasswordForm userId={user.id} requiresCurrent={!isAdmin.value} />
      </div>
    </>
  );
}

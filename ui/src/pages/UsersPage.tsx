import { useEffect, useState } from 'preact/hooks';
import { api } from '../api';
import { Tag } from '../components/Badges';
import { Button, IconButton } from '../components/Button';
import { EmptyState } from '../components/EmptyState';
import { Field, inputClasses } from '../components/Field';
import { PageHeader } from '../components/PageHeader';
import { Segmented, type SegmentedOption } from '../components/Segmented';
import { requestConfirmation, showToast } from '../feedback';
import { errorMessage, formatDate, roleLabel } from '../format';
import { msg } from '../i18n';
import { currentUser, isAdmin, refreshUsers, usersList } from '../state';
import type { UserListItem } from '../types';
import { passwordError } from '../validation';

type Role = 'admin' | 'editor';

function roleOptions(): SegmentedOption<Role>[] {
  return [
    { value: 'editor', label: roleLabel('editor') },
    { value: 'admin', label: roleLabel('admin') },
  ];
}

async function deleteUser(user: UserListItem): Promise<void> {
  const m = msg().users;
  const confirmed = await requestConfirmation({
    title: m.deleteTitle(user.username),
    message: m.deleteMessage,
    confirmLabel: m.deleteConfirm,
  });
  if (!confirmed) return;
  try {
    await api.deleteUser(user.id);
    await refreshUsers();
    showToast('success', msg().users.deleted, user.username);
  } catch (error) {
    showToast('error', msg().users.deleteFailed, errorMessage(error, user.username));
  }
}

function UsersTable({ users, selfId }: { users: UserListItem[]; selfId: number | undefined }) {
  const m = msg().users;
  return (
    <div className="overflow-hidden rounded-card border border-line-soft bg-sunken">
      <div className="grid h-9 grid-cols-[minmax(0,1.6fr)_minmax(0,1fr)_minmax(0,1fr)_40px] items-center gap-3 px-3.5 font-mono text-[10.5px] font-semibold uppercase tracking-[0.08em] text-muted">
        <span>{m.columnUser}</span>
        <span>{m.columnRole}</span>
        <span className="hidden sm:block">{m.columnCreated}</span>
        <span />
      </div>
      {users.map((user) => {
        const isSelf = user.id === selfId;
        return (
          <div
            key={user.id}
            className="grid min-h-[56px] grid-cols-[minmax(0,1.6fr)_minmax(0,1fr)_minmax(0,1fr)_40px] items-center gap-3 border-t border-line-soft px-3.5 py-2"
          >
            <div className="flex min-w-0 items-center gap-2.5">
              <span className="grid h-8 w-8 flex-none place-items-center rounded-full bg-line text-[11px] font-bold uppercase text-fg-2">
                {user.username.slice(0, 2)}
              </span>
              <div className="min-w-0 leading-tight">
                <p className="truncate text-[13.5px] font-semibold text-fg">{user.username}</p>
                {isSelf && <p className="text-[11.5px] text-muted">{m.you}</p>}
              </div>
            </div>
            <div>
              <Tag tone={user.role === 'admin' ? 'accent' : 'info'}>{roleLabel(user.role)}</Tag>
            </div>
            <p className="hidden font-mono text-[12px] text-muted sm:block">{formatDate(user.created_at)}</p>
            <div className="flex justify-end">
              {!isSelf && (
                <IconButton icon="trash" label={m.deleteUser(user.username)} className="hover:text-err" onClick={() => deleteUser(user)} />
              )}
            </div>
          </div>
        );
      })}
    </div>
  );
}

function CreateUserForm() {
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [role, setRole] = useState<Role>('editor');
  const [errors, setErrors] = useState<{ username?: string; password?: string }>({});
  const [submitting, setSubmitting] = useState(false);
  const m = msg().users;

  const handleSubmit = async (event: Event) => {
    event.preventDefault();
    const nextErrors = {
      username: username.trim() ? undefined : msg().users.usernameMissing,
      password: passwordError(password) ?? undefined,
    };
    setErrors(nextErrors);
    if (nextErrors.username || nextErrors.password) return;

    setSubmitting(true);
    try {
      await api.createUser({ username: username.trim(), password, role });
      await refreshUsers();
      showToast('success', msg().users.created, `${username.trim()} · ${roleLabel(role)}`);
      setUsername('');
      setPassword('');
    } catch (error) {
      showToast('error', msg().users.createFailed, errorMessage(error, username.trim()));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <form onSubmit={handleSubmit} noValidate className="flex flex-col gap-4 rounded-card border border-line-soft bg-surface p-4">
      <h2 className="text-sm font-bold text-fg">{m.newUser}</h2>
      <Field htmlFor="new-user-name" label={m.username} error={errors.username}>
        <input
          id="new-user-name"
          autoComplete="off"
          value={username}
          onInput={(event) => setUsername(event.currentTarget.value)}
          placeholder={m.usernamePlaceholder}
          className={inputClasses(Boolean(errors.username))}
        />
      </Field>
      <Field htmlFor="new-user-password" label={m.password} error={errors.password}>
        <input
          id="new-user-password"
          type="password"
          autoComplete="new-password"
          value={password}
          onInput={(event) => setPassword(event.currentTarget.value)}
          className={inputClasses(Boolean(errors.password))}
        />
      </Field>
      <div className="flex flex-col gap-1.5">
        <span className="text-xs font-semibold text-fg-2">{m.role}</span>
        <Segmented ariaLabel={m.role} options={roleOptions()} value={role} onChange={setRole} />
        <p className="text-[11.5px] leading-relaxed text-muted">
          {m.roleHelp}
        </p>
      </div>
      <Button variant="primary" type="submit" icon="plus" busy={submitting}>
        {m.create}
      </Button>
    </form>
  );
}

export function UsersPage() {
  const admin = isAdmin.value;
  const m = msg().users;

  useEffect(() => {
    if (admin) refreshUsers();
  }, [admin]);

  if (!admin) {
    return (
      <>
        <PageHeader title={m.title} />
        <EmptyState icon="users" title={m.adminOnlyTitle} description={m.adminOnlyDescription} />
      </>
    );
  }

  const users = usersList.value;

  return (
    <>
      <PageHeader title={m.title} subtitle={m.subtitle(users.length)} />
      <div className="grid items-start gap-4 p-4 md:px-6 md:py-5 lg:grid-cols-[minmax(0,1fr)_320px]">
        <UsersTable users={users} selfId={currentUser.value?.id} />
        <CreateUserForm />
      </div>
    </>
  );
}

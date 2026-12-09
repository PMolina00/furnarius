import { useState } from 'preact/hooks';
import { api } from '../api';
import { Button } from '../components/Button';
import { Field, INPUT_CLASSES } from '../components/Field';
import { Icon } from '../components/Icon';
import { LanguageSwitcher } from '../components/LanguageSwitcher';
import { errorMessage } from '../format';
import { msg } from '../i18n';
import { loginSuccess } from '../state';

export function LoginPage() {
  const [username, setUsername] = useState('admin');
  const [password, setPassword] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const m = msg().login;

  const handleSubmit = async (event: Event) => {
    event.preventDefault();
    setError(null);
    setSubmitting(true);
    try {
      const response = await api.login({ username, password });
      await loginSuccess(response.token, response.user);
    } catch (loginError) {
      setError(errorMessage(loginError, msg().login.authError));
      setSubmitting(false);
    }
  };

  return (
    <main className="grid min-h-dvh place-items-center bg-[radial-gradient(circle_at_50%_0%,rgb(var(--accent)/0.12),transparent_55%)] p-4">
      <form onSubmit={handleSubmit} className="flex w-full max-w-[340px] flex-col gap-4 rounded-dialog border border-line-soft bg-surface p-6 shadow-2xl shadow-black/40">
        <div className="flex items-center gap-3 pb-1">
          <span className="grid h-10 w-10 place-items-center rounded-[10px] bg-accent text-accent-ink">
            <Icon name="nest" className="h-5 w-5" />
          </span>
          <div className="leading-tight">
            <h1 className="text-base font-bold text-fg">Furnarius</h1>
            <p className="text-xs text-muted">{m.subtitle}</p>
          </div>
        </div>

        {error && (
          <p role="alert" className="flex items-center gap-2 rounded-field border border-err/30 bg-err/10 px-3 py-2 text-xs text-err">
            <Icon name="alert" className="h-4 w-4" />
            {error}
          </p>
        )}

        <Field htmlFor="login-user" label={m.username}>
          <input
            id="login-user"
            required
            autoComplete="username"
            value={username}
            onInput={(event) => setUsername(event.currentTarget.value)}
            className={INPUT_CLASSES}
          />
        </Field>
        <Field htmlFor="login-password" label={m.password}>
          <input
            id="login-password"
            type="password"
            required
            autoFocus
            autoComplete="current-password"
            value={password}
            onInput={(event) => setPassword(event.currentTarget.value)}
            className={INPUT_CLASSES}
          />
        </Field>

        <Button variant="primary" size="lg" type="submit" busy={submitting} className="w-full">
          {submitting ? m.submitting : m.submit}
        </Button>

        <p className="flex gap-2 border-t border-line-soft pt-3 text-[11.5px] leading-relaxed text-muted">
          <Icon name="key" className="mt-0.5 h-3.5 w-3.5" />
          <span>
            {m.firstAccess} <span className="font-mono text-fg-2">data/initial_credentials.txt</span>. {m.regenerate}{' '}
            <span className="font-mono text-fg-2">furnarius reset-password</span>
          </span>
        </p>

        <LanguageSwitcher className="justify-end" />
      </form>
    </main>
  );
}

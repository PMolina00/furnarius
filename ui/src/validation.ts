// Mirrors the minimum the backend accepts when creating users or changing passwords.
export const MIN_PASSWORD_LENGTH = 4;

export function passwordError(password: string): string | null {
  return password.length < MIN_PASSWORD_LENGTH ? `Mínimo ${MIN_PASSWORD_LENGTH} caracteres.` : null;
}

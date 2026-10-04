// Mirrors the backend policy for every password it sets (characters = Unicode code points, like the server).
export const MIN_PASSWORD_LENGTH = 12;
export const MAX_PASSWORD_LENGTH = 128;

export function passwordError(password: string): string | null {
  const length = [...password].length;
  if (length < MIN_PASSWORD_LENGTH) return `Mínimo ${MIN_PASSWORD_LENGTH} caracteres.`;
  if (length > MAX_PASSWORD_LENGTH) return `Máximo ${MAX_PASSWORD_LENGTH} caracteres.`;
  return null;
}

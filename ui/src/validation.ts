import { msg } from './i18n';

// Mirrors the backend policy for every password it sets (characters = Unicode code points, like the server).
export const MIN_PASSWORD_LENGTH = 12;
const MAX_PASSWORD_LENGTH = 128;

export function passwordError(password: string): string | null {
  const length = [...password].length;
  if (length < MIN_PASSWORD_LENGTH) return msg().common.minChars(MIN_PASSWORD_LENGTH);
  if (length > MAX_PASSWORD_LENGTH) return msg().common.maxChars(MAX_PASSWORD_LENGTH);
  return null;
}

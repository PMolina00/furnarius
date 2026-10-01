import { describe, expect, it } from 'vitest';
import { matchRoute, ROUTE_PATHS } from './router';

describe('matchRoute', () => {
  it('sends the root path to the servers list', () => {
    expect(matchRoute('/')).toEqual({ name: 'servers' });
  });

  it('resolves every declared section', () => {
    for (const [name, path] of Object.entries(ROUTE_PATHS)) {
      expect(matchRoute(path)).toEqual({ name });
    }
  });

  it('ignores trailing slashes', () => {
    expect(matchRoute('/usuarios/')).toEqual({ name: 'users' });
  });

  it('flags unknown paths as not found', () => {
    expect(matchRoute('/no-existe')).toEqual({ name: 'not-found' });
  });
});

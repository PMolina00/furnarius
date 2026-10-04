import { describe, expect, it } from 'vitest';
import { matchRoute, navSection, ROUTE_PATHS, serverDetailPath } from './router';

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

describe('server detail route', () => {
  it('T1 resolves /servidores/<uuid> with or without a trailing slash', () => {
    expect(matchRoute('/servidores/abc')).toEqual({ name: 'server-detail', uuid: 'abc' });
    expect(matchRoute('/servidores/abc/')).toEqual({ name: 'server-detail', uuid: 'abc' });
  });

  it('T2 decodes the uuid and treats malformed encoding as not found', () => {
    expect(matchRoute('/servidores/a%20b')).toEqual({ name: 'server-detail', uuid: 'a b' });
    expect(matchRoute('/servidores/%E0%A4%A')).toEqual({ name: 'not-found' });
  });

  it('T3 rejects extra segments and keeps the list route', () => {
    expect(matchRoute('/servidores/a/b')).toEqual({ name: 'not-found' });
    expect(matchRoute('/servidores')).toEqual({ name: 'servers' });
  });

  it('T4 round-trips a uuid that needs encoding', () => {
    expect(matchRoute(serverDetailPath('u 1/x'))).toEqual({ name: 'server-detail', uuid: 'u 1/x' });
  });

  it('T5 keeps Servidores active for the detail page and uses the own name otherwise', () => {
    expect(navSection({ name: 'server-detail', uuid: 'abc' })).toBe('servers');
    expect(navSection({ name: 'system' })).toBe('system');
    expect(navSection({ name: 'not-found' })).toBe('not-found');
  });
});

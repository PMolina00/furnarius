// Captures the README screenshots from a running Furnarius panel with headless Chromium.
//
// Login, templates and the UI itself come from the real daemon; the server list and system information are
// replaced with invented demo data in the browser, so no game container or Docker daemon is needed and no real
// host, user or game data can end up in an image. Run it through `run.sh`, which starts a throwaway daemon.
import { mkdir } from 'node:fs/promises';
import { chromium } from 'playwright';

const baseUrl = process.env.FURNARIUS_URL ?? 'http://127.0.0.1:8098';
const password = process.env.FURNARIUS_PASSWORD;
const outDir = process.env.SCREENSHOT_DIR ?? 'docs/screenshots';
if (!password) {
  throw new Error('FURNARIUS_PASSWORD must hold the admin password of the throwaway daemon');
}

const created = '2026-11-02T18:30:00Z';
const demoServer = (overrides) => ({
  id: 1,
  uuid: '00000000-0000-4000-8000-000000000001',
  name: 'Demo',
  template_id: 'minecraft-paper',
  container_id: 'demo',
  status: 'running',
  exit_code: null,
  port: 25565,
  ports: [{ host_port: 25565, container_port: 25565, protocol: 'tcp' }],
  memory_mb: 4096,
  cpu_shares: 1024,
  environment: { EULA: 'TRUE', VERSION: '26.2', MEMORY: '3G' },
  created_at: created,
  updated_at: created,
  docker_status: 'running',
  running: true,
  is_emulated: false,
  ...overrides,
});

const servers = [
  demoServer({ id: 1, name: 'Survival Island' }),
  demoServer({
    id: 2,
    uuid: '00000000-0000-4000-8000-000000000002',
    name: 'Viking Outpost',
    template_id: 'valheim',
    port: 2456,
    ports: [
      { host_port: 2456, container_port: 2456, protocol: 'udp' },
      { host_port: 2457, container_port: 2457, protocol: 'udp' },
    ],
    memory_mb: 6144,
    cpu_shares: 2048,
    environment: { SERVER_NAME: 'Viking Outpost', SERVER_PASS: null, PUID: '1000' },
  }),
  demoServer({
    id: 3,
    uuid: '00000000-0000-4000-8000-000000000003',
    name: 'Creative Builds',
    port: 25566,
    ports: [{ host_port: 25566, container_port: 25565, protocol: 'tcp' }],
    memory_mb: 2048,
    status: 'stopped',
    docker_status: 'exited',
    exit_code: 0,
    running: false,
  }),
  demoServer({
    id: 4,
    uuid: '00000000-0000-4000-8000-000000000004',
    name: 'Weekend Event',
    port: 25567,
    ports: [{ host_port: 25567, container_port: 25565, protocol: 'tcp' }],
    status: 'stopped',
    docker_status: 'exited',
    exit_code: 1,
    running: false,
  }),
];

const systemInfo = {
  host_arch: 'x86_64',
  x86_emulation_supported: false,
  kernel_arch: 'x86_64',
  os: 'linux',
  docker: { connected: true, version: '28.0.0', api_version: '1.48', os: 'linux', arch: 'x86_64' },
};

const json = (body) => ({ status: 200, contentType: 'application/json', body: JSON.stringify(body) });

const browser = await chromium.launch();
try {
  // An English browser and no saved preference, so the UI starts in its default language.
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, colorScheme: 'dark', locale: 'en-US' });

  await page.route('**/api/servers', (route) =>
    route.request().method() === 'GET' ? route.fulfill(json(servers)) : route.continue(),
  );
  await page.route('**/api/servers/*', (route) => {
    const uuid = new URL(route.request().url()).pathname.split('/').pop();
    const server = servers.find((candidate) => candidate.uuid === uuid);
    return route.request().method() === 'GET' && server ? route.fulfill(json(server)) : route.continue();
  });
  await page.route('**/api/system', (route) => route.fulfill(json(systemInfo)));
  await page.route('**/api/health', (route) => route.fulfill(json({ status: 'healthy' })));

  await mkdir(outDir, { recursive: true });

  await page.goto(baseUrl);
  await page.fill('#login-user', 'admin');
  await page.fill('#login-password', password);
  await page.click('button[type="submit"]');
  await page.getByText('Survival Island').first().waitFor();
  await page.screenshot({ path: `${outDir}/servers.png` });

  await page.goto(`${baseUrl}/servidores/${servers[1].uuid}`);
  await page.getByText('Viking Outpost').first().waitFor();
  await page.screenshot({ path: `${outDir}/server-detail.png` });

  await page.goto(`${baseUrl}/plantillas`);
  await page.getByText('Valheim').first().waitFor();
  await page.screenshot({ path: `${outDir}/templates.png` });

  await page.goto(`${baseUrl}/servidores`);
  await page.getByText('Survival Island').first().waitFor();
  await page.getByRole('button', { name: /New server/ }).first().click();
  await page.getByRole('dialog').waitFor();
  // The Minecraft template shows the explicit EULA acceptance step.
  await page.selectOption('#deploy-template', 'minecraft-paper');
  await page.getByText('EULA').first().waitFor();
  await page.screenshot({ path: `${outDir}/deploy-wizard.png` });
} finally {
  await browser.close();
}

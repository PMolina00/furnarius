import type { ComponentChildren } from 'preact';
import { useState } from 'preact/hooks';
import { StatusBadge } from '../components/Badges';
import { Button } from '../components/Button';
import { Icon, type IconName } from '../components/Icon';
import { PageHeader } from '../components/PageHeader';
import { archLabel } from '../format';
import { healthInfo, refreshSystem, systemInfo } from '../state';

function InfoCard({ title, icon, children }: { title: string; icon: IconName; children: ComponentChildren }) {
  return (
    <section className="rounded-card border border-line-soft bg-surface p-4">
      <h2 className="mb-2 flex items-center gap-2 text-sm font-bold text-fg">
        <Icon name={icon} className="h-4 w-4 text-accent" />
        {title}
      </h2>
      <dl>{children}</dl>
    </section>
  );
}

function InfoRow({ label, children }: { label: string; children: ComponentChildren }) {
  return (
    <div className="flex items-center justify-between gap-4 border-t border-line-soft py-2 text-[13px]">
      <dt className="text-muted">{label}</dt>
      <dd className="min-w-0 truncate text-right font-mono text-[12px] text-fg-2">{children}</dd>
    </div>
  );
}

export function SystemPage() {
  const system = systemInfo.value;
  const health = healthInfo.value;
  const docker = system?.docker;
  const [refreshing, setRefreshing] = useState(false);

  const refresh = async () => {
    setRefreshing(true);
    await refreshSystem();
    setRefreshing(false);
  };

  return (
    <>
      <PageHeader
        title="Sistema"
        subtitle="Host, motor Docker y versión del panel"
        actions={
          <Button icon="restart" busy={refreshing} onClick={refresh}>
            Actualizar
          </Button>
        }
      />
      <div className="grid gap-3 p-4 md:px-6 md:py-5 lg:grid-cols-3">
        <InfoCard title="Host" icon="system">
          <InfoRow label="Arquitectura">{archLabel(system?.host_arch)}</InfoRow>
          <InfoRow label="Kernel">{system?.kernel_arch ?? '—'}</InfoRow>
          <InfoRow label="Sistema operativo">{system?.os ?? '—'}</InfoRow>
          <InfoRow label="Emulación x86_64">{system?.x86_emulation_supported ? 'FEX-Emu disponible' : 'No necesaria'}</InfoRow>
        </InfoCard>

        <InfoCard title="Docker" icon="box">
          <InfoRow label="Estado">
            {docker?.connected ? <StatusBadge tone="ok" label="Conectado" /> : <StatusBadge tone="warn" label="Sin conexión" />}
          </InfoRow>
          <InfoRow label="Versión">{docker?.version ?? '—'}</InfoRow>
          <InfoRow label="API">{docker?.api_version ?? '—'}</InfoRow>
          <InfoRow label="Plataforma">{docker?.os ? `${docker.os}/${docker.arch ?? '?'}` : '—'}</InfoRow>
          {docker?.error && <InfoRow label="Error">{docker.error}</InfoRow>}
        </InfoCard>

        <InfoCard title="Panel" icon="servers">
          <InfoRow label="Daemon">
            {health ? (
              <StatusBadge tone={health.status === 'healthy' ? 'ok' : 'warn'} label={health.status === 'healthy' ? 'Saludable' : 'Degradado'} />
            ) : (
              <StatusBadge tone="err" label="Sin respuesta" />
            )}
          </InfoRow>
          <InfoRow label="Versión de la UI">{__APP_VERSION__}</InfoRow>
          <InfoRow label="Requiere emulación">{system?.x86_emulation_supported ? 'Sí' : 'No'}</InfoRow>
        </InfoCard>
      </div>
    </>
  );
}

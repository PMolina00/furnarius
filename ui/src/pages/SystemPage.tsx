import { useState } from 'preact/hooks';
import { StatusBadge } from '../components/Badges';
import { Button } from '../components/Button';
import { InfoCard, InfoRow } from '../components/InfoCard';
import { PageHeader } from '../components/PageHeader';
import { archLabel } from '../format';
import { msg } from '../i18n';
import { healthInfo, refreshSystem, systemInfo } from '../state';

export function SystemPage() {
  const system = systemInfo.value;
  const health = healthInfo.value;
  const docker = system?.docker;
  const [refreshing, setRefreshing] = useState(false);
  const m = msg().system;

  const refresh = async () => {
    setRefreshing(true);
    await refreshSystem();
    setRefreshing(false);
  };

  return (
    <>
      <PageHeader
        title={m.title}
        subtitle={m.subtitle}
        actions={
          <Button icon="restart" busy={refreshing} onClick={refresh}>
            {m.refresh}
          </Button>
        }
      />
      <div className="grid gap-3 p-4 md:px-6 md:py-5 lg:grid-cols-3">
        <InfoCard title={m.host} icon="system">
          <InfoRow label={m.architecture}>{archLabel(system?.host_arch)}</InfoRow>
          <InfoRow label="Kernel">{system?.kernel_arch ?? '—'}</InfoRow>
          <InfoRow label={m.os}>{system?.os ?? '—'}</InfoRow>
          <InfoRow label={m.emulation}>{system?.x86_emulation_supported ? m.fexAvailable : m.notNeeded}</InfoRow>
        </InfoCard>

        <InfoCard title="Docker" icon="box">
          <InfoRow label={m.status}>
            {docker?.connected ? <StatusBadge tone="ok" label={m.connected} /> : <StatusBadge tone="warn" label={m.disconnected} />}
          </InfoRow>
          <InfoRow label={m.version}>{docker?.version ?? '—'}</InfoRow>
          <InfoRow label="API">{docker?.api_version ?? '—'}</InfoRow>
          <InfoRow label={m.platform}>{docker?.os ? `${docker.os}/${docker.arch ?? '?'}` : '—'}</InfoRow>
          {docker?.error && <InfoRow label={m.error}>{docker.error}</InfoRow>}
        </InfoCard>

        <InfoCard title={m.panel} icon="servers">
          <InfoRow label="Daemon">
            {health ? (
              <StatusBadge tone={health.status === 'healthy' ? 'ok' : 'warn'} label={health.status === 'healthy' ? m.healthy : m.degraded} />
            ) : (
              <StatusBadge tone="err" label={m.noResponse} />
            )}
          </InfoRow>
          <InfoRow label={m.uiVersion}>{__APP_VERSION__}</InfoRow>
        </InfoCard>
      </div>
    </>
  );
}

import { Tag } from '../components/Badges';
import { Button } from '../components/Button';
import { EmptyState } from '../components/EmptyState';
import { Monogram } from '../components/Monogram';
import { PageHeader } from '../components/PageHeader';
import { archLabel, cpuPriorityLabel, emulationLabel, formatMemory, isArmArch } from '../format';
import { openDeployModal, systemInfo, templates } from '../state';
import type { GameTemplate } from '../types';

function executionOnHost(template: GameTemplate, hostArch: string | undefined): { label: string; emulated: boolean } {
  const emulation = template.emulation;
  if (isArmArch(hostArch) && emulation?.required_on_arm64) {
    const tso = emulation.tso_enabled ? '' : ' · TSO relajado';
    return { label: `${emulationLabel(emulation.layer)}${tso}`, emulated: true };
  }
  return { label: `Nativo en ${archLabel(hostArch)}`, emulated: false };
}

function DetailRow({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-baseline justify-between gap-3 border-t border-line-soft py-1.5 text-xs">
      <dt className="text-muted">{label}</dt>
      <dd className="truncate text-right font-mono text-[11.5px] text-fg-2">{value}</dd>
    </div>
  );
}

function TemplateCard({ template, hostArch }: { template: GameTemplate; hostArch: string | undefined }) {
  const execution = executionOnHost(template, hostArch);
  const ports = template.ports.map((port) => `${port.port}/${port.protocol}`).join(' · ');

  return (
    <article className="flex flex-col gap-3 rounded-card border border-line-soft bg-surface p-4">
      <header className="flex items-start gap-3">
        <Monogram name={template.name} large />
        <div className="min-w-0 flex-1">
          <h2 className="truncate text-sm font-bold text-fg">{template.name}</h2>
          <div className="mt-1 flex flex-wrap gap-1.5">
            {template.category && <Tag>{template.category}</Tag>}
            <Tag tone={execution.emulated ? 'warn' : 'neutral'}>{execution.label}</Tag>
          </div>
        </div>
      </header>
      <p className="line-clamp-2 text-[12.5px] leading-relaxed text-muted">{template.description}</p>
      <dl>
        <DetailRow label="Imagen nativa" value={archLabel(template.architecture_native)} />
        <DetailRow label="Puertos" value={ports || '—'} />
        <DetailRow
          label="RAM"
          value={`${formatMemory(template.resources.default_memory_mb)} (mín. ${formatMemory(template.resources.min_memory_mb)})`}
        />
        <DetailRow
          label="CPU"
          value={`${cpuPriorityLabel(template.resources.cpu_shares)} · ${template.resources.cpu_shares}`}
        />
      </dl>
      <Button variant="secondary" icon="plus" className="mt-auto" onClick={() => openDeployModal(template.id)}>
        Desplegar
      </Button>
    </article>
  );
}

export function TemplatesPage() {
  const list = templates.value;
  const hostArch = systemInfo.value?.host_arch;

  return (
    <>
      <PageHeader title="Plantillas" subtitle={`${list.length} disponibles · cargadas desde templates/`} />
      <div className="p-4 md:px-6 md:py-5">
        {list.length === 0 ? (
          <EmptyState icon="templates" title="No hay plantillas" description="Agrega archivos YAML en la carpeta templates/ del daemon." />
        ) : (
          <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
            {list.map((template) => (
              <TemplateCard key={template.id} template={template} hostArch={hostArch} />
            ))}
          </div>
        )}
      </div>
    </>
  );
}

import { formatMemory } from '../format';
import { msg } from '../i18n';
import { cpuOptions } from '../resources';
import type { GameTemplate } from '../types';
import { Field, inputClasses } from './Field';
import { Segmented } from './Segmented';

interface ResourceFieldsProps {
  /** Prefix for the input ids, so two forms never share one. */
  idPrefix: string;
  template: GameTemplate | undefined;
  memoryMb: number;
  onMemoryChange: (memoryMb: number) => void;
  cpuShares: number;
  onCpuChange: (cpuShares: number) => void;
  /** Shown as a field error after a failed submit. */
  error?: string;
}

/** Hard memory limit and CPU priority inputs shared by the deploy and edit forms. */
export function ResourceFields({
  idPrefix,
  template,
  memoryMb,
  onMemoryChange,
  cpuShares,
  onCpuChange,
  error,
}: ResourceFieldsProps) {
  const memoryId = `${idPrefix}-memory`;
  return (
    <>
      <Field
        htmlFor={memoryId}
        label={msg().resources.memoryLabel}
        error={error}
        hint={template && msg().resources.memoryHint(template.resources.min_memory_mb, formatMemory(memoryMb))}
      >
        <input
          id={memoryId}
          type="number"
          inputMode="numeric"
          step={256}
          min={template?.resources.min_memory_mb}
          value={memoryMb}
          onInput={(event) => onMemoryChange(Number(event.currentTarget.value))}
          className={`${inputClasses(Boolean(error))} font-mono`}
        />
      </Field>

      <div className="flex flex-col gap-1.5">
        <span className="text-xs font-semibold text-fg-2">{msg().resources.cpuLabel}</span>
        <Segmented
          ariaLabel={msg().resources.cpuAria}
          options={cpuOptions(template, cpuShares)}
          value={cpuShares}
          onChange={onCpuChange}
        />
      </div>
    </>
  );
}

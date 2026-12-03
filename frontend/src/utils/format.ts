const dateTimeFormatter = new Intl.DateTimeFormat('zh-CN', {
  year: 'numeric',
  month: '2-digit',
  day: '2-digit',
  hour: '2-digit',
  minute: '2-digit',
  second: '2-digit',
  hour12: false,
});

interface DurationInput {
  hours?: number;
  minutes?: number;
  seconds?: number;
}

interface DurationFormatLike {
  format(duration: DurationInput): string;
}

interface IntlWithDurationFormat {
  DurationFormat?: new (
    locales?: string | string[],
    options?: { style?: 'long' | 'short' | 'narrow' | 'digital' }
  ) => DurationFormatLike;
}

const DurationFormatCtor = (Intl as unknown as IntlWithDurationFormat).DurationFormat;
const durationFormatter: DurationFormatLike | null = DurationFormatCtor
  ? new DurationFormatCtor('en', { style: 'narrow' })
  : null;

export function formatDateTime(iso: string | null | undefined, fallback = '-'): string {
  if (!iso) return fallback;
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) {
    return iso.replace('T', ' ').slice(0, 19);
  }
  const parts: Record<string, string> = {};
  for (const part of dateTimeFormatter.formatToParts(d)) {
    if (part.type !== 'literal') {
      parts[part.type] = part.value;
    }
  }
  const hour = parts.hour === '24' ? '00' : parts.hour;
  return `${parts.year}-${parts.month}-${parts.day} ${hour}:${parts.minute}:${parts.second}`;
}

export function formatDuration(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return '0ms';
  if (ms < 1000) return `${Math.round(ms)}ms`;
  if (ms < 60_000) return `${(ms / 1000).toFixed(1)}s`;

  const totalSeconds = Math.floor(ms / 1000);
  const hours = Math.floor(totalSeconds / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;

  if (durationFormatter) {
    return durationFormatter.format({ hours, minutes, seconds });
  }
  const fallbackParts: string[] = [];
  if (hours > 0) fallbackParts.push(`${hours}h`);
  if (minutes > 0) fallbackParts.push(`${minutes}m`);
  if (seconds > 0 || fallbackParts.length === 0) fallbackParts.push(`${seconds}s`);
  return fallbackParts.join(' ');
}

import i18n from '../i18n';

export function regionFlag(code?: string | null): string {
  if (!code) return '';
  const upper = code.trim().toUpperCase();
  if (upper === 'OTHER' || upper.length !== 2) return '';
  const iso = upper === 'UK' ? 'GB' : upper;
  if (!/^[A-Z]{2}$/.test(iso)) return '';
  return String.fromCodePoint(iso.charCodeAt(0) + 127397, iso.charCodeAt(1) + 127397);
}

export function formatRegionDisplay(code?: string | null, name?: string | null): string {
  const flag = regionFlag(code);
  const label = name || code || '';
  if (!label) return i18n.t('common.unknown');
  return flag ? `${flag} ${label}` : label;
}

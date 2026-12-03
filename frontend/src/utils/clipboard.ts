import { message } from 'antd';
import i18n from '../i18n';

export async function copyToClipboard(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const previousFocus = document.activeElement as HTMLElement | null;
    const textarea = document.createElement('textarea');
    textarea.value = text;
    textarea.readOnly = true;
    textarea.style.cssText = 'position:fixed;inset-block-start:0;opacity:0;';
    document.body.appendChild(textarea);
    try {
      textarea.select();
      textarea.setSelectionRange(0, text.length);
      return document.execCommand('copy');
    } catch {
      return false;
    } finally {
      textarea.remove();
      if (previousFocus && typeof previousFocus.focus === 'function') {
        previousFocus.focus({ preventScroll: true });
      }
    }
  }
}

export async function copyWithMessage(text: string, label: string): Promise<boolean> {
  const ok = await copyToClipboard(text);
  if (ok) {
    message.success(i18n.t('common.copied', { label }));
  } else {
    message.error(i18n.t('common.copyFailed', { label }));
  }
  return ok;
}

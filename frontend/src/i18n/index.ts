import i18n from 'i18next';
import { initReactI18next } from 'react-i18next';
import dayjs from 'dayjs';
import 'dayjs/locale/en';
import 'dayjs/locale/zh-cn';
import en from './locales/en.json';
import zhCN from './locales/zh-CN.json';

export type SupportedLanguage = 'en' | 'zh-CN';

export const LANG_STORAGE_KEY = 'porvel_lang';

export function detectInitialLanguage(): SupportedLanguage {
  try {
    const saved = window.localStorage.getItem(LANG_STORAGE_KEY);
    if (saved === 'en' || saved === 'zh-CN') {
      return saved;
    }
  } catch {
    // ignore storage errors
  }
  if (typeof navigator !== 'undefined' && navigator.language) {
    if (navigator.language.toLowerCase().startsWith('zh')) {
      return 'zh-CN';
    }
  }
  return 'en';
}

function syncDocumentAndDayjs(lang: SupportedLanguage) {
  if (typeof document !== 'undefined') {
    document.documentElement.lang = lang;
  }
  dayjs.locale(lang === 'zh-CN' ? 'zh-cn' : 'en');
}

const initialLang = detectInitialLanguage();

void i18n.use(initReactI18next).init({
  resources: {
    en: { translation: en },
    'zh-CN': { translation: zhCN },
  },
  lng: initialLang,
  fallbackLng: 'en',
  interpolation: {
    escapeValue: false,
  },
});

syncDocumentAndDayjs(initialLang);

i18n.on('languageChanged', (lng) => {
  const normalized: SupportedLanguage = lng.startsWith('zh') ? 'zh-CN' : 'en';
  syncDocumentAndDayjs(normalized);
  try {
    window.localStorage.setItem(LANG_STORAGE_KEY, normalized);
  } catch {
    // ignore storage errors
  }
});

export function getAppLanguage(): SupportedLanguage {
  return i18n.language?.startsWith('zh') ? 'zh-CN' : 'en';
}

export function setAppLanguage(lang: SupportedLanguage): void {
  void i18n.changeLanguage(lang);
}

export function toggleAppLanguage(): void {
  setAppLanguage(getAppLanguage() === 'zh-CN' ? 'en' : 'zh-CN');
}

export default i18n;

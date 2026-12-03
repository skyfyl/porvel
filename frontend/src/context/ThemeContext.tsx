import React, { createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react';
import { theme as antdTheme } from 'antd';
import type { ThemeConfig } from 'antd';

export type ResolvedScheme = 'light' | 'dark';
export type StoredScheme = 'light' | 'dark' | null;
export type ThemeSkinId = 'nordic' | 'vercel' | 'emerald' | 'indigo';

export interface ThemeSkinMeta {
  id: ThemeSkinId;
  name: string;
  tagline: string;
  preview: {
    lightBg: string;
    darkBg: string;
    lightAccent: string;
    darkAccent: string;
  };
}

export const THEME_SKINS: readonly ThemeSkinMeta[] = [
  {
    id: 'nordic',
    name: 'Nordic Steel',
    tagline: 'Warm alabaster & obsidian graphite, low-saturation default',
    preview: {
      lightBg: '#f4f4f1',
      darkBg: '#111214',
      lightAccent: '#2e5fa8',
      darkAccent: '#3a69be',
    },
  },
  {
    id: 'vercel',
    name: 'Monochrome Zinc',
    tagline: 'High-contrast Vercel / Shadcn minimalist monochrome',
    preview: {
      lightBg: '#fafafa',
      darkBg: '#09090b',
      lightAccent: '#18181b',
      darkAccent: '#f4f4f5',
    },
  },
  {
    id: 'emerald',
    name: 'Pine Terminal',
    tagline: 'Restful pine-green accent tuned for long ops sessions',
    preview: {
      lightBg: '#f3f5f2',
      darkBg: '#0e1311',
      lightAccent: '#19694f',
      darkAccent: '#23785c',
    },
  },
  {
    id: 'indigo',
    name: 'Linear Indigo',
    tagline: 'Calm slate-blue and restrained indigo surfaces',
    preview: {
      lightBg: '#f4f6fa',
      darkBg: '#0d111a',
      lightAccent: '#4353ad',
      darkAccent: '#4b5ec2',
    },
  },
] as const;

const SCHEME_STORAGE_KEY = 'color-scheme';
const SKIN_STORAGE_KEY = 'theme-skin';
const VALID_SKINS: ReadonlySet<string> = new Set(['nordic', 'vercel', 'emerald', 'indigo']);

function getSystemScheme(): ResolvedScheme {
  if (typeof window === 'undefined' || !window.matchMedia) return 'light';
  return window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
}

function readStoredScheme(): StoredScheme {
  try {
    const val = window.localStorage.getItem(SCHEME_STORAGE_KEY);
    if (val === 'light' || val === 'dark') return val;
  } catch {
    // ignore storage errors
  }
  return null;
}

function readStoredSkin(): ThemeSkinId {
  try {
    const val = window.localStorage.getItem(SKIN_STORAGE_KEY);
    if (val && VALID_SKINS.has(val)) return val as ThemeSkinId;
  } catch {
    // ignore storage errors
  }
  return 'nordic';
}

function syncMetaColorScheme(stored: StoredScheme) {
  if (typeof document === 'undefined') return;
  let meta = document.querySelector<HTMLMetaElement>('meta[name="color-scheme"]');
  if (!meta) {
    meta = document.createElement('meta');
    meta.name = 'color-scheme';
    document.head.appendChild(meta);
  }
  meta.content = stored ?? 'light dark';
}

function syncDocumentSkin(skin: ThemeSkinId) {
  if (typeof document === 'undefined') return;
  document.documentElement.dataset.skin = skin;
}

interface SkinPaletteSpec {
  primary: string;
  primaryHover: string;
  primaryActive: string;
  onPrimary: string;
  link: string;
  linkHover: string;
  linkActive: string;
  info: string;
  infoBg: string;
  infoBorder: string;
  success: string;
  successBg: string;
  successBorder: string;
  warning: string;
  warningBg: string;
  warningBorder: string;
  error: string;
  errorBg: string;
  errorBorder: string;
  bgBase: string;
  bgLayout: string;
  bgContainer: string;
  bgElevated: string;
  bgSider: string;
  fillSecondary: string;
  fillTertiary: string;
  fillQuaternary: string;
  border: string;
  borderSecondary: string;
  text: string;
  textSecondary: string;
  textMuted: string;
  menuHoverBg: string;
  menuSelectedBg: string;
  tableHeaderBg: string;
  tableHoverBg: string;
  tableBorder: string;
  btnBg: string;
  btnBorder: string;
  btnHoverBg: string;
  btnHoverBorder: string;
  inputFocusShadow: string;
  segmentedTrack: string;
  segmentedSelectedBg: string;
  modalBg: string;
  radius: number;
}

function getSkinPalette(skin: ThemeSkinId, dark: boolean): SkinPaletteSpec {
  if (skin === 'vercel') {
    return dark
      ? {
          primary: '#f4f4f5',
          primaryHover: '#e4e4e7',
          primaryActive: '#d4d4d8',
          onPrimary: '#09090b',
          link: '#f4f4f5',
          linkHover: '#ffffff',
          linkActive: '#d4d4d8',
          info: '#a1a1aa',
          infoBg: '#18181b',
          infoBorder: '#27272a',
          success: '#34d399',
          successBg: '#102119',
          successBorder: '#1e3a2d',
          warning: '#fbbf24',
          warningBg: '#241d10',
          warningBorder: '#3d3019',
          error: '#f87171',
          errorBg: '#261416',
          errorBorder: '#452226',
          bgBase: '#09090b',
          bgLayout: '#09090b',
          bgContainer: '#111113',
          bgElevated: '#18181b',
          bgSider: '#0e0e11',
          fillSecondary: '#1c1c20',
          fillTertiary: '#202024',
          fillQuaternary: '#18181b',
          border: '#27272a',
          borderSecondary: '#222226',
          text: '#ededef',
          textSecondary: '#a1a1aa',
          textMuted: '#8a8a95',
          menuHoverBg: '#1c1c20',
          menuSelectedBg: '#222226',
          tableHeaderBg: '#18181b',
          tableHoverBg: '#1b1b1f',
          tableBorder: '#27272a',
          btnBg: '#18181b',
          btnBorder: '#2f2f35',
          btnHoverBg: '#232328',
          btnHoverBorder: '#52525b',
          inputFocusShadow: '0 0 0 2px rgba(244, 244, 245, 0.14)',
          segmentedTrack: '#18181b',
          segmentedSelectedBg: '#27272a',
          modalBg: '#141417',
          radius: 6,
        }
      : {
          primary: '#18181b',
          primaryHover: '#27272a',
          primaryActive: '#09090b',
          onPrimary: '#ffffff',
          link: '#18181b',
          linkHover: '#3f3f46',
          linkActive: '#09090b',
          info: '#3f3f46',
          infoBg: '#f4f4f5',
          infoBorder: '#e4e4e7',
          success: '#15803d',
          successBg: '#f0fdf4',
          successBorder: '#bbf7d0',
          warning: '#b45309',
          warningBg: '#fffbeb',
          warningBorder: '#fde68a',
          error: '#dc2626',
          errorBg: '#fef2f2',
          errorBorder: '#fecaca',
          bgBase: '#ffffff',
          bgLayout: '#fafafa',
          bgContainer: '#ffffff',
          bgElevated: '#ffffff',
          bgSider: '#f4f4f5',
          fillSecondary: '#f4f4f5',
          fillTertiary: '#f4f4f5',
          fillQuaternary: '#fafafa',
          border: '#e4e4e7',
          borderSecondary: '#ececef',
          text: '#09090b',
          textSecondary: '#52525b',
          textMuted: '#63636e',
          menuHoverBg: '#e9e9ec',
          menuSelectedBg: '#ffffff',
          tableHeaderBg: '#f7f7f8',
          tableHoverBg: '#f4f4f5',
          tableBorder: '#e4e4e7',
          btnBg: '#ffffff',
          btnBorder: '#d4d4d8',
          btnHoverBg: '#f4f4f5',
          btnHoverBorder: '#a1a1aa',
          inputFocusShadow: '0 0 0 2px rgba(24, 24, 27, 0.1)',
          segmentedTrack: '#ececef',
          segmentedSelectedBg: '#ffffff',
          modalBg: '#ffffff',
          radius: 6,
        };
  }

  if (skin === 'emerald') {
    return dark
      ? {
          primary: '#23785c',
          primaryHover: '#2c8f6f',
          primaryActive: '#1c634b',
          onPrimary: '#ffffff',
          link: '#5cc9a3',
          linkHover: '#7bd8b8',
          linkActive: '#44b58f',
          info: '#5cc9a3',
          infoBg: '#142420',
          infoBorder: '#213d35',
          success: '#4cc38a',
          successBg: '#152922',
          successBorder: '#234237',
          warning: '#e5b254',
          warningBg: '#292216',
          warningBorder: '#423622',
          error: '#e87474',
          errorBg: '#2c1c1e',
          errorBorder: '#4a2c30',
          bgBase: '#0e1311',
          bgLayout: '#0e1311',
          bgContainer: '#181e1c',
          bgElevated: '#202825',
          bgSider: '#131917',
          fillSecondary: '#202825',
          fillTertiary: '#242d29',
          fillQuaternary: '#1c2320',
          border: '#28332f',
          borderSecondary: '#232d29',
          text: '#e4ebe8',
          textSecondary: '#97a6a0',
          textMuted: '#869690',
          menuHoverBg: '#202926',
          menuSelectedBg: '#24312d',
          tableHeaderBg: '#202825',
          tableHoverBg: '#212a27',
          tableBorder: '#28332f',
          btnBg: '#202825',
          btnBorder: '#32403b',
          btnHoverBg: '#28332f',
          btnHoverBorder: '#445750',
          inputFocusShadow: '0 0 0 2px rgba(92, 201, 163, 0.2)',
          segmentedTrack: '#202825',
          segmentedSelectedBg: '#2c3834',
          modalBg: '#1a211e',
          radius: 7,
        }
      : {
          primary: '#19694f',
          primaryHover: '#13543f',
          primaryActive: '#0f4433',
          onPrimary: '#ffffff',
          link: '#19694f',
          linkHover: '#13543f',
          linkActive: '#0f4433',
          info: '#19694f',
          infoBg: '#edf6f2',
          infoBorder: '#cae4d9',
          success: '#1c7049',
          successBg: '#edf7f1',
          successBorder: '#cae6d6',
          warning: '#9e620a',
          warningBg: '#faf4e8',
          warningBorder: '#ecdcbb',
          error: '#c23636',
          errorBg: '#fbeeee',
          errorBorder: '#f0cfcf',
          bgBase: '#ffffff',
          bgLayout: '#f3f5f2',
          bgContainer: '#ffffff',
          bgElevated: '#ffffff',
          bgSider: '#eaeee9',
          fillSecondary: '#f1f4f0',
          fillTertiary: '#f3f5f2',
          fillQuaternary: '#f8faf7',
          border: '#dfe5df',
          borderSecondary: '#e8ede8',
          text: '#1b221f',
          textSecondary: '#4d5954',
          textMuted: '#5f6864',
          menuHoverBg: '#dfe6df',
          menuSelectedBg: '#ffffff',
          tableHeaderBg: '#f4f6f3',
          tableHoverBg: '#eff3ee',
          tableBorder: '#e2e8e2',
          btnBg: '#ffffff',
          btnBorder: '#d1dad2',
          btnHoverBg: '#f3f6f3',
          btnHoverBorder: '#b6c4b8',
          inputFocusShadow: '0 0 0 2px rgba(25, 105, 79, 0.14)',
          segmentedTrack: '#e6ebe6',
          segmentedSelectedBg: '#ffffff',
          modalBg: '#ffffff',
          radius: 7,
        };
  }

  if (skin === 'indigo') {
    return dark
      ? {
          primary: '#4b5ec2',
          primaryHover: '#5d70d4',
          primaryActive: '#3e50b0',
          onPrimary: '#ffffff',
          link: '#92a4f8',
          linkHover: '#aebcfa',
          linkActive: '#798ef2',
          info: '#7e93f0',
          infoBg: '#192033',
          infoBorder: '#2a3454',
          success: '#4cc38a',
          successBg: '#152923',
          successBorder: '#234237',
          warning: '#e5ad4e',
          warningBg: '#2b2316',
          warningBorder: '#453722',
          error: '#eb7171',
          errorBg: '#2f1d21',
          errorBorder: '#4f2d34',
          bgBase: '#0d111a',
          bgLayout: '#0d111a',
          bgContainer: '#161b26',
          bgElevated: '#1e2533',
          bgSider: '#111621',
          fillSecondary: '#1e2533',
          fillTertiary: '#232b3b',
          fillQuaternary: '#1a202e',
          border: '#273042',
          borderSecondary: '#222a3a',
          text: '#e6e9f2',
          textSecondary: '#9aa3b8',
          textMuted: '#8a94ab',
          menuHoverBg: '#1e2536',
          menuSelectedBg: '#252e45',
          tableHeaderBg: '#1e2533',
          tableHoverBg: '#202838',
          tableBorder: '#273042',
          btnBg: '#1e2533',
          btnBorder: '#313c52',
          btnHoverBg: '#262f42',
          btnHoverBorder: '#455473',
          inputFocusShadow: '0 0 0 2px rgba(146, 164, 248, 0.22)',
          segmentedTrack: '#1e2533',
          segmentedSelectedBg: '#2c364d',
          modalBg: '#191f2d',
          radius: 7,
        }
      : {
          primary: '#4353ad',
          primaryHover: '#364596',
          primaryActive: '#2c3980',
          onPrimary: '#ffffff',
          link: '#4353ad',
          linkHover: '#364596',
          linkActive: '#2c3980',
          info: '#4353ad',
          infoBg: '#eff1fa',
          infoBorder: '#d3d9f0',
          success: '#1c7249',
          successBg: '#edf7f1',
          successBorder: '#cae6d6',
          warning: '#a16207',
          warningBg: '#faf3e8',
          warningBorder: '#eddcb9',
          error: '#c43434',
          errorBg: '#fbeeee',
          errorBorder: '#f2cfcf',
          bgBase: '#ffffff',
          bgLayout: '#f4f6fa',
          bgContainer: '#ffffff',
          bgElevated: '#ffffff',
          bgSider: '#ebeff6',
          fillSecondary: '#f1f4f9',
          fillTertiary: '#f4f6fa',
          fillQuaternary: '#f8f9fc',
          border: '#dfe4ee',
          borderSecondary: '#e8ecf4',
          text: '#191d2b',
          textSecondary: '#4f576c',
          textMuted: '#616878',
          menuHoverBg: '#e1e7f2',
          menuSelectedBg: '#ffffff',
          tableHeaderBg: '#f4f6fa',
          tableHoverBg: '#eef1f8',
          tableBorder: '#e2e7f0',
          btnBg: '#ffffff',
          btnBorder: '#d1d8e6',
          btnHoverBg: '#f4f6fa',
          btnHoverBorder: '#b6c0d6',
          inputFocusShadow: '0 0 0 2px rgba(67, 83, 173, 0.14)',
          segmentedTrack: '#e6ebf4',
          segmentedSelectedBg: '#ffffff',
          modalBg: '#ffffff',
          radius: 7,
        };
  }

  // Default: 'nordic' (Warm Alabaster Light / Neutral Obsidian Graphite Dark)
  return dark
    ? {
        primary: '#3a69be',
        primaryHover: '#4c7bd1',
        primaryActive: '#315aa6',
        onPrimary: '#ffffff',
        link: '#7aa6f4',
        linkHover: '#99bcfa',
        linkActive: '#6393eb',
        info: '#6b9be8',
        infoBg: '#1c2433',
        infoBorder: '#2c3a52',
        success: '#4cc38a',
        successBg: '#1a2923',
        successBorder: '#274236',
        warning: '#e5a94c',
        warningBg: '#2b241a',
        warningBorder: '#453824',
        error: '#e86a6a',
        errorBg: '#2e1e21',
        errorBorder: '#4d2e33',
        bgBase: '#111214',
        bgLayout: '#111214',
        bgContainer: '#1b1c21',
        bgElevated: '#25272e',
        bgSider: '#16171b',
        fillSecondary: '#22242a',
        fillTertiary: '#262830',
        fillQuaternary: '#202228',
        border: '#2c2f38',
        borderSecondary: '#262932',
        text: '#e6e7eb',
        textSecondary: '#9ca0ab',
        textMuted: '#8b909e',
        menuHoverBg: '#24262e',
        menuSelectedBg: '#292c36',
        tableHeaderBg: '#22242a',
        tableHoverBg: '#24262e',
        tableBorder: '#2c2f38',
        btnBg: '#22242a',
        btnBorder: '#353945',
        btnHoverBg: '#2a2d36',
        btnHoverBorder: '#4a4f5e',
        inputFocusShadow: '0 0 0 2px rgba(122, 166, 244, 0.2)',
        segmentedTrack: '#22242a',
        segmentedSelectedBg: '#31343f',
        modalBg: '#1f2127',
        radius: 7,
      }
    : {
        primary: '#2e5fa8',
        primaryHover: '#244d8a',
        primaryActive: '#1d3f73',
        onPrimary: '#ffffff',
        link: '#2e5fa8',
        linkHover: '#244d8a',
        linkActive: '#1d3f73',
        info: '#2e5fa8',
        infoBg: '#eff4fb',
        infoBorder: '#d2e0f3',
        success: '#1f7a4c',
        successBg: '#edf7f1',
        successBorder: '#cbe8d7',
        warning: '#a16207',
        warningBg: '#faf3e8',
        warningBorder: '#eddcb9',
        error: '#c43434',
        errorBg: '#fbeeee',
        errorBorder: '#f2cfcf',
        bgBase: '#ffffff',
        bgLayout: '#f4f4f1',
        bgContainer: '#ffffff',
        bgElevated: '#ffffff',
        bgSider: '#ecece8',
        fillSecondary: '#f4f4f0',
        fillTertiary: '#f6f6f3',
        fillQuaternary: '#f9f9f7',
        border: '#e4e4df',
        borderSecondary: '#ecece7',
        text: '#1f2024',
        textSecondary: '#52525b',
        textMuted: '#65656d',
        menuHoverBg: '#e3e3de',
        menuSelectedBg: '#ffffff',
        tableHeaderBg: '#f6f6f3',
        tableHoverBg: '#f4f4f0',
        tableBorder: '#e8e8e3',
        btnBg: '#ffffff',
        btnBorder: '#dadad4',
        btnHoverBg: '#f6f6f3',
        btnHoverBorder: '#c4c4bc',
        inputFocusShadow: '0 0 0 2px rgba(46, 95, 168, 0.14)',
        segmentedTrack: '#ecece7',
        segmentedSelectedBg: '#ffffff',
        modalBg: '#ffffff',
        radius: 7,
      };
}

interface ThemeContextValue {
  resolvedScheme: ResolvedScheme;
  storedScheme: StoredScheme;
  isDark: boolean;
  skin: ThemeSkinId;
  setSkin: (skin: ThemeSkinId) => void;
  /** Two-state toggle: flips opposite of currently rendered scheme; clears storage when reverting to system */
  toggleScheme: () => void;
  /** Explicit setter for settings or command palette */
  setSchemePreference: (pref: 'system' | 'light' | 'dark') => void;
  antdThemeConfig: ThemeConfig;
}

const ThemeContext = createContext<ThemeContextValue | null>(null);

export const ThemeProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const [storedScheme, setStoredScheme] = useState<StoredScheme>(readStoredScheme);
  const [systemScheme, setSystemScheme] = useState<ResolvedScheme>(getSystemScheme);
  const [skin, setSkinState] = useState<ThemeSkinId>(readStoredSkin);

  const resolvedScheme: ResolvedScheme = storedScheme ?? systemScheme;
  const isDark = resolvedScheme === 'dark';

  useEffect(() => {
    syncMetaColorScheme(storedScheme);
  }, [storedScheme]);

  useEffect(() => {
    syncDocumentSkin(skin);
  }, [skin]);

  useEffect(() => {
    if (typeof window === 'undefined' || !window.matchMedia) return;
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    const onChange = (e: MediaQueryListEvent) => {
      setSystemScheme(e.matches ? 'dark' : 'light');
    };
    mq.addEventListener('change', onChange);
    return () => mq.removeEventListener('change', onChange);
  }, []);

  useEffect(() => {
    const onStorage = (e: StorageEvent) => {
      if (e.key === SCHEME_STORAGE_KEY) {
        setStoredScheme(e.newValue === 'light' || e.newValue === 'dark' ? e.newValue : null);
      } else if (e.key === SKIN_STORAGE_KEY && e.newValue && VALID_SKINS.has(e.newValue)) {
        setSkinState(e.newValue as ThemeSkinId);
      }
    };
    window.addEventListener('storage', onStorage);
    return () => window.removeEventListener('storage', onStorage);
  }, []);

  const persistScheme = useCallback((next: StoredScheme) => {
    setStoredScheme(next);
    try {
      if (next === null) {
        window.localStorage.removeItem(SCHEME_STORAGE_KEY);
      } else {
        window.localStorage.setItem(SCHEME_STORAGE_KEY, next);
      }
    } catch {
      // still apply in memory even if storage blocked
    }
  }, []);

  const setSkin = useCallback((next: ThemeSkinId) => {
    setSkinState(next);
    try {
      window.localStorage.setItem(SKIN_STORAGE_KEY, next);
    } catch {
      // ignore storage errors
    }
  }, []);

  const toggleScheme = useCallback(() => {
    const current = storedScheme ?? systemScheme;
    const target: ResolvedScheme = current === 'dark' ? 'light' : 'dark';
    if (target === systemScheme) {
      persistScheme(null);
    } else {
      persistScheme(target);
    }
  }, [storedScheme, systemScheme, persistScheme]);

  const setSchemePreference = useCallback(
    (pref: 'system' | 'light' | 'dark') => {
      persistScheme(pref === 'system' ? null : pref);
    },
    [persistScheme]
  );

  const antdThemeConfig = useMemo<ThemeConfig>(() => {
    const dark = resolvedScheme === 'dark';
    const p = getSkinPalette(skin, dark);
    return {
      algorithm: dark ? antdTheme.darkAlgorithm : antdTheme.defaultAlgorithm,
      token: {
        colorPrimary: p.primary,
        colorPrimaryHover: p.primaryHover,
        colorPrimaryActive: p.primaryActive,
        colorLink: p.link,
        colorLinkHover: p.linkHover,
        colorLinkActive: p.linkActive,

        colorInfo: p.info,
        colorInfoBg: p.infoBg,
        colorInfoBorder: p.infoBorder,
        colorSuccess: p.success,
        colorSuccessBg: p.successBg,
        colorSuccessBorder: p.successBorder,
        colorWarning: p.warning,
        colorWarningBg: p.warningBg,
        colorWarningBorder: p.warningBorder,
        colorError: p.error,
        colorErrorBg: p.errorBg,
        colorErrorBorder: p.errorBorder,

        colorBgBase: p.bgBase,
        colorBgLayout: p.bgLayout,
        colorBgContainer: p.bgContainer,
        colorBgElevated: p.bgElevated,
        colorFillSecondary: p.fillSecondary,
        colorFillTertiary: p.fillTertiary,
        colorFillQuaternary: p.fillQuaternary,

        colorBorder: p.border,
        colorBorderSecondary: p.borderSecondary,

        colorText: p.text,
        colorTextSecondary: p.textSecondary,
        colorTextTertiary: p.textMuted,
        colorTextPlaceholder: p.textMuted,

        borderRadius: p.radius,
        borderRadiusLG: 10,
        borderRadiusSM: 5,
        fontSize: 13,
        fontFamily:
          "-apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Inter', 'PingFang SC', 'Hiragino Sans GB', 'Microsoft YaHei', sans-serif",
        fontFamilyCode:
          "'JetBrains Mono', 'SF Mono', ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace",
      },
      components: {
        Layout: {
          bodyBg: p.bgLayout,
          headerBg: p.bgContainer,
          siderBg: p.bgSider,
          triggerBg: p.bgSider,
          headerHeight: 56,
        },
        Menu: {
          itemBg: 'transparent',
          subMenuItemBg: 'transparent',
          itemColor: p.textSecondary,
          itemHoverColor: p.text,
          itemHoverBg: p.menuHoverBg,
          itemSelectedColor: p.text,
          itemSelectedBg: p.menuSelectedBg,
          itemHeight: 36,
          itemMarginInline: 4,
          itemBorderRadius: p.radius,
        },
        Card: {
          headerBg: 'transparent',
          paddingLG: 18,
        },
        Table: {
          headerBg: p.tableHeaderBg,
          headerColor: p.textSecondary,
          rowHoverBg: p.tableHoverBg,
          borderColor: p.tableBorder,
          cellPaddingBlockSM: 8,
          cellPaddingInlineSM: 10,
        },
        Button: {
          controlHeight: 32,
          controlHeightSM: 26,
          primaryColor: p.onPrimary,
          primaryShadow: 'none',
          defaultShadow: 'none',
          dangerShadow: 'none',
          defaultBg: p.btnBg,
          defaultBorderColor: p.btnBorder,
          defaultHoverBg: p.btnHoverBg,
          defaultHoverBorderColor: p.btnHoverBorder,
          defaultHoverColor: p.text,
        },
        Input: {
          controlHeight: 32,
          activeShadow: p.inputFocusShadow,
        },
        Select: {
          controlHeight: 32,
          optionSelectedBg: p.menuSelectedBg,
          optionSelectedColor: p.text,
        },
        Tabs: {
          inkBarColor: p.primary,
          itemActiveColor: p.text,
          itemSelectedColor: p.text,
          itemHoverColor: p.text,
        },
        Segmented: {
          trackBg: p.segmentedTrack,
          itemSelectedBg: p.segmentedSelectedBg,
          itemSelectedColor: p.text,
          itemColor: p.textSecondary,
        },
        Switch: {
          colorPrimary: p.primary,
          colorPrimaryHover: p.primaryHover,
        },
        Tag: {
          borderRadiusSM: 5,
        },
        Modal: {
          contentBg: p.modalBg,
          headerBg: p.modalBg,
        },
        Drawer: {
          colorBgElevated: p.bgContainer,
        },
      },
    };
  }, [resolvedScheme, skin]);

  const value = useMemo<ThemeContextValue>(
    () => ({
      resolvedScheme,
      storedScheme,
      isDark,
      skin,
      setSkin,
      toggleScheme,
      setSchemePreference,
      antdThemeConfig,
    }),
    [resolvedScheme, storedScheme, isDark, skin, setSkin, toggleScheme, setSchemePreference, antdThemeConfig]
  );

  return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
};

export function useTheme(): ThemeContextValue {
  const ctx = useContext(ThemeContext);
  if (!ctx) throw new Error('useTheme must be used within ThemeProvider');
  return ctx;
}

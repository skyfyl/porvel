import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  ApiOutlined,
  BgColorsOutlined,
  BulbOutlined,
  CloudServerOutlined,
  ClusterOutlined,
  DashboardOutlined,
  DeploymentUnitOutlined,
  FileTextOutlined,
  GlobalOutlined,
  HeartOutlined,
  HistoryOutlined,
  ReloadOutlined,
  SearchOutlined,
  SettingOutlined,
  SyncOutlined,
  WarningOutlined,
  WifiOutlined,
} from '@ant-design/icons';
import { App as AntdApp } from 'antd';
import { useTranslation } from 'react-i18next';
import { api } from '../api/client';
import { useAppData } from '../context/AppDataContext';
import { THEME_SKINS, useTheme } from '../context/ThemeContext';
import { toggleAppLanguage } from '../i18n';
import { prefetchRoute, ROUTE_PATHS, type RoutePath } from '../routes';

interface CommandItem {
  id: string;
  group: string;
  title: string;
  desc: string;
  keywords: string;
  icon: React.ReactNode;
  shortcut?: string;
  onSelect: () => void | Promise<void>;
}

interface Props {
  open: boolean;
  onClose: () => void;
  onNavigate: (to: string) => void;
}

const ROUTE_ICONS: Record<RoutePath, React.ReactNode> = {
  '/': <DashboardOutlined />,
  '/subscriptions': <CloudServerOutlined />,
  '/nodes': <ClusterOutlined />,
  '/groups': <DeploymentUnitOutlined />,
  '/ports': <ApiOutlined />,
  '/sync-history': <HistoryOutlined />,
  '/health': <HeartOutlined />,
  '/logs': <FileTextOutlined />,
  '/settings': <SettingOutlined />,
};

export const CommandPalette: React.FC<Props> = ({ open, onClose, onNavigate }) => {
  const { t } = useTranslation();
  const { message } = AntdApp.useApp();
  const { isDark, skin, setSkin, toggleScheme } = useTheme();
  const { refreshSystemStatus, refreshSubscriptions } = useAppData();

  const [query, setQuery] = useState('');
  const [activeIdx, setActiveIdx] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  const items = useMemo<CommandItem[]>(() => {
    const groupNav = t('cmd.groupNav');
    const groupViews = t('cmd.groupViews');
    const groupOps = t('cmd.groupOps');

    const navItems: CommandItem[] = ROUTE_PATHS.map((path) => {
      const title = t(`routes.${path}.title`);
      const subtitle = t(`routes.${path}.subtitle`);
      const keywords = t(`routes.${path}.keywords`);
      return {
        id: `nav:${path}`,
        group: groupNav,
        title,
        desc: subtitle,
        keywords: `${title} ${keywords}`,
        icon: ROUTE_ICONS[path],
        onSelect: () => {
          onClose();
          onNavigate(path);
        },
      };
    });

    const quickViews: CommandItem[] = [
      {
        id: 'view:incompatible-nodes',
        group: groupViews,
        title: t('cmd.viewIncompatibleTitle'),
        desc: t('cmd.viewIncompatibleDesc'),
        keywords: 'incompatible error bug endpoint node 异常 不兼容 端点',
        icon: <WarningOutlined />,
        onSelect: () => {
          onClose();
          onNavigate('/nodes?status=INCOMPATIBLE');
        },
      },
      {
        id: 'view:udp-ports',
        group: groupViews,
        title: t('cmd.viewUdpPortsTitle'),
        desc: t('cmd.viewUdpPortsDesc'),
        keywords: 'udp ports supported 端口 支持',
        icon: <WifiOutlined />,
        onSelect: () => {
          onClose();
          onNavigate('/ports?udp=supported');
        },
      },
      {
        id: 'view:active-conns',
        group: groupViews,
        title: t('cmd.viewActiveConnsTitle'),
        desc: t('cmd.viewActiveConnsDesc'),
        keywords: 'live connections traffic 实时 连接 流量',
        icon: <FileTextOutlined />,
        onSelect: () => {
          onClose();
          onNavigate('/logs');
        },
      },
    ];

    const opsItems: CommandItem[] = [
      {
        id: 'op:reload-mihomo',
        group: groupOps,
        title: t('cmd.opReloadTitle'),
        desc: t('cmd.opReloadDesc'),
        keywords: 'reload mihomo hot 热重载 重载',
        icon: <ReloadOutlined />,
        onSelect: async () => {
          onClose();
          const hide = message.loading(t('cmd.opReloadLoading'), 0);
          try {
            await api.manualReload();
            hide();
            message.success(t('cmd.opReloadSuccess'));
            void refreshSystemStatus();
          } catch (e: unknown) {
            hide();
            message.error(e instanceof Error ? e.message : t('cmd.opReloadFail'));
          }
        },
      },
      {
        id: 'op:sync-dry-run',
        group: groupOps,
        title: t('cmd.opDryRunTitle'),
        desc: t('cmd.opDryRunDesc'),
        keywords: 'sync dry run preview upstream 同步 预检 上游源',
        icon: <SyncOutlined />,
        onSelect: async () => {
          onClose();
          try {
            const res = await api.syncAll('dry_run');
            message.info(t('cmd.opDryRunStarted', { id: res.sync_run_id.slice(0, 8) }));
            onNavigate('/sync-history');
          } catch (e: unknown) {
            message.error(e instanceof Error ? e.message : t('cmd.opDryRunFail'));
          }
        },
      },
      {
        id: 'op:refresh-cache',
        group: groupOps,
        title: t('cmd.opRefreshTitle'),
        desc: t('cmd.opRefreshDesc'),
        keywords: 'refresh status cache 刷新 状态 缓存',
        icon: <ReloadOutlined />,
        onSelect: async () => {
          onClose();
          await Promise.all([refreshSystemStatus(), refreshSubscriptions(true)]);
          message.success(t('cmd.opRefreshSuccess'));
        },
      },
      {
        id: 'op:toggle-lang',
        group: groupOps,
        title: t('cmd.opSwitchLang'),
        desc: t('cmd.opSwitchLangDesc'),
        keywords: 'language english chinese i18n en zh 语言 中文 英文',
        icon: <GlobalOutlined />,
        onSelect: () => {
          toggleAppLanguage();
          onClose();
        },
      },
      {
        id: 'op:toggle-theme',
        group: groupOps,
        title: isDark ? t('cmd.opToggleLight') : t('cmd.opToggleDark'),
        desc: t('cmd.opToggleDesc'),
        keywords: 'theme dark light appearance 主题 深色 浅色 外观',
        icon: <BulbOutlined />,
        onSelect: () => {
          toggleScheme();
          onClose();
        },
      },
      ...THEME_SKINS.map((s) => {
        const skinName = t(`theme.skins.${s.id}.name`);
        return {
          id: `skin:${s.id}`,
          group: groupOps,
          title: `${t('cmd.opSwitchSkin', { name: skinName })}${
            skin === s.id ? t('cmd.opSwitchSkinCurrent') : ''
          }`,
          desc: t(`theme.skins.${s.id}.tagline`),
          keywords: `skin theme color 皮肤 主题 配色 ${s.id} ${skinName}`,
          icon: <BgColorsOutlined />,
          onSelect: () => {
            setSkin(s.id);
            onClose();
          },
        };
      }),
    ];

    return [...navItems, ...quickViews, ...opsItems];
  }, [isDark, message, onClose, onNavigate, refreshSubscriptions, refreshSystemStatus, setSkin, skin, t, toggleScheme]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return items;
    const tokens = q.split(/\s+/).filter(Boolean);
    return items.filter((item) => {
      const hay = `${item.title} ${item.desc} ${item.keywords}`.toLowerCase();
      return tokens.every((tk) => hay.includes(tk));
    });
  }, [items, query]);

  useEffect(() => {
    if (open) {
      setQuery('');
      setActiveIdx(0);
      requestAnimationFrame(() => inputRef.current?.focus());
    }
  }, [open]);

  useEffect(() => {
    setActiveIdx(0);
  }, [query]);

  useEffect(() => {
    if (!open) return;
    const item = filtered[activeIdx];
    if (item?.id.startsWith('nav:')) {
      prefetchRoute(item.id.slice(4));
    }
  }, [open, filtered, activeIdx]);

  if (!open) return null;

  const grouped = new Map<string, Array<{ item: CommandItem; flatIdx: number }>>();
  filtered.forEach((item, flatIdx) => {
    const bucket = grouped.get(item.group) ?? [];
    bucket.push({ item, flatIdx });
    grouped.set(item.group, bucket);
  });

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      onClose();
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      if (filtered.length > 0) {
        setActiveIdx((i) => (i + 1) % filtered.length);
      }
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      if (filtered.length > 0) {
        setActiveIdx((i) => (i - 1 + filtered.length) % filtered.length);
      }
    } else if (e.key === 'Enter') {
      e.preventDefault();
      const target = filtered[activeIdx];
      if (target) {
        void target.onSelect();
      }
    }
  };

  return (
    <div
      className="sp-cmd-backdrop"
      role="presentation"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        className="sp-cmd-dialog"
        role="dialog"
        aria-modal="true"
        aria-label={t('cmd.ariaLabel')}
        onKeyDown={handleKeyDown}
      >
        <div className="sp-cmd-input-row">
          <SearchOutlined style={{ color: 'var(--sp-text-muted)', fontSize: 15 }} />
          <input
            ref={inputRef}
            className="sp-cmd-input"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={t('cmd.placeholder')}
            aria-label={t('cmd.searchAria')}
            autoComplete="off"
            spellCheck={false}
          />
          <kbd className="sp-kbd">ESC</kbd>
        </div>

        <div className="sp-cmd-list" role="listbox" aria-label={t('cmd.listAria')}>
          {filtered.length === 0 ? (
            <div
              style={{
                padding: '28px 16px',
                textAlign: 'center',
                color: 'var(--sp-text-muted)',
                fontSize: 13,
              }}
            >
              {t('cmd.empty')}
            </div>
          ) : (
            Array.from(grouped.entries()).map(([groupName, entries]) => (
              <div key={groupName}>
                <div className="sp-cmd-group-label">{groupName}</div>
                {entries.map(({ item, flatIdx }) => {
                  const isActive = flatIdx === activeIdx;
                  return (
                    <button
                      key={item.id}
                      type="button"
                      role="option"
                      aria-selected={isActive}
                      className={`sp-cmd-item${isActive ? ' sp-cmd-item--active' : ''}`}
                      onMouseEnter={() => setActiveIdx(flatIdx)}
                      onClick={() => void item.onSelect()}
                    >
                      <span className="sp-cmd-item-left">
                        <span className="sp-cmd-item-icon">{item.icon}</span>
                        <span style={{ minWidth: 0 }}>
                          <span style={{ fontWeight: 500 }}>{item.title}</span>
                          <span className="sp-cmd-item-desc" style={{ marginInlineStart: 8 }}>
                            {item.desc}
                          </span>
                        </span>
                      </span>
                      {item.shortcut && <kbd className="sp-kbd">{item.shortcut}</kbd>}
                    </button>
                  );
                })}
              </div>
            ))
          )}
        </div>

        <div className="sp-cmd-footer">
          <span>{t('cmd.footerHints')}</span>
          <span>{t('cmd.footerBrand')}</span>
        </div>
      </div>
    </div>
  );
};

import React, { useCallback, useEffect, useMemo, useState } from 'react';
import { Layout as AntLayout, Menu, Button, Tooltip, Dropdown } from 'antd';
import type { MenuProps } from 'antd';
import {
  DashboardOutlined,
  CloudServerOutlined,
  ClusterOutlined,
  DeploymentUnitOutlined,
  ApiOutlined,
  HistoryOutlined,
  HeartOutlined,
  FileTextOutlined,
  SettingOutlined,
  LogoutOutlined,
  MenuFoldOutlined,
  MenuUnfoldOutlined,
  SearchOutlined,
  SunOutlined,
  MoonOutlined,
  UserOutlined,
  BgColorsOutlined,
  CheckOutlined,
  GithubOutlined,
  ArrowRightOutlined,
} from '@ant-design/icons';
import { Link, useLocation, useNavigate } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { IS_DEMO_MODE } from '../api/client';
import { useAppData } from '../context/AppDataContext';
import { THEME_SKINS, useTheme } from '../context/ThemeContext';
import { prefetchRoute, ROUTE_PATHS, type RoutePath } from '../routes';
import { runViewTransition } from '../utils/viewTransition';
import { CommandPalette } from './CommandPalette';
import { LanguageToggle } from './LanguageToggle';

const { Header, Sider, Content } = AntLayout;
const SIDER_STORAGE_KEY = 'porvel_sider_collapsed';
const LEGACY_SIDER_STORAGE_KEY = 'sub_proxy_sider_collapsed';

function readInitialCollapsed(): boolean {
  try {
    const val = window.localStorage.getItem(SIDER_STORAGE_KEY);
    if (val !== null) return val === '1';
    return window.localStorage.getItem(LEGACY_SIDER_STORAGE_KEY) === '1';
  } catch {
    return false;
  }
}

interface Props {
  username: string;
  onLogout: () => void;
  children: React.ReactNode;
}

export const AppLayout: React.FC<Props> = ({ username, onLogout, children }) => {
  const { t } = useTranslation();
  const location = useLocation();
  const navigate = useNavigate();
  const { isDark, storedScheme, skin, setSkin, toggleScheme } = useTheme();
  const { systemStatus } = useAppData();

  const currentSkinMeta = useMemo(
    () => THEME_SKINS.find((s) => s.id === skin) ?? THEME_SKINS[0],
    [skin]
  );

  const [collapsed, setCollapsed] = useState<boolean>(readInitialCollapsed);
  const [cmdOpen, setCmdOpen] = useState(false);

  const toggleCollapsed = (next: boolean, persist = true) => {
    setCollapsed(next);
    if (persist) {
      try {
        window.localStorage.setItem(SIDER_STORAGE_KEY, next ? '1' : '0');
      } catch {
        // ignore storage errors
      }
    }
  };

  const navigateSmooth = useCallback(
    (to: string) => {
      const targetPath = to.split('?')[0];
      if (to === `${location.pathname}${location.search}`) return;
      prefetchRoute(targetPath);
      runViewTransition(() => {
        navigate(to);
      });
    },
    [location.pathname, location.search, navigate]
  );

  // Global Cmd+K / Ctrl+K shortcut for Command Palette
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        setCmdOpen((prev) => !prev);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

  const currentRoute: RoutePath = (ROUTE_PATHS as readonly string[]).includes(location.pathname)
    ? (location.pathname as RoutePath)
    : '/';

  const renderLabel = useCallback(
    (path: RoutePath, text: string) => (
      <span
        onMouseEnter={() => prefetchRoute(path)}
        onFocus={() => prefetchRoute(path)}
        style={{ display: 'inline-block', width: '100%' }}
      >
        {text}
      </span>
    ),
    []
  );

  const menuItems = useMemo<MenuProps['items']>(
    () =>
      collapsed
        ? [
            { key: '/', icon: <DashboardOutlined />, label: renderLabel('/', t('routes./.title')) },
            {
              key: '/subscriptions',
              icon: <CloudServerOutlined />,
              label: renderLabel('/subscriptions', t('routes./subscriptions.title')),
            },
            {
              key: '/nodes',
              icon: <ClusterOutlined />,
              label: renderLabel('/nodes', t('routes./nodes.title')),
            },
            {
              key: '/groups',
              icon: <DeploymentUnitOutlined />,
              label: renderLabel('/groups', t('routes./groups.title')),
            },
            {
              key: '/ports',
              icon: <ApiOutlined />,
              label: renderLabel('/ports', t('routes./ports.title')),
            },
            {
              key: '/sync-history',
              icon: <HistoryOutlined />,
              label: renderLabel('/sync-history', t('routes./sync-history.title')),
            },
            {
              key: '/health',
              icon: <HeartOutlined />,
              label: renderLabel('/health', t('routes./health.title')),
            },
            {
              key: '/logs',
              icon: <FileTextOutlined />,
              label: renderLabel('/logs', t('routes./logs.title')),
            },
            {
              key: '/settings',
              icon: <SettingOutlined />,
              label: renderLabel('/settings', t('routes./settings.title')),
            },
          ]
        : [
            {
              type: 'group',
              label: t('layout.navCore'),
              children: [
                { key: '/', icon: <DashboardOutlined />, label: renderLabel('/', t('routes./.title')) },
                {
                  key: '/subscriptions',
                  icon: <CloudServerOutlined />,
                  label: renderLabel('/subscriptions', t('routes./subscriptions.title')),
                },
                {
                  key: '/nodes',
                  icon: <ClusterOutlined />,
                  label: renderLabel('/nodes', t('routes./nodes.title')),
                },
                {
                  key: '/groups',
                  icon: <DeploymentUnitOutlined />,
                  label: renderLabel('/groups', t('routes./groups.title')),
                },
                {
                  key: '/ports',
                  icon: <ApiOutlined />,
                  label: renderLabel('/ports', t('routes./ports.title')),
                },
              ],
            },
            {
              type: 'group',
              label: t('layout.navObserve'),
              children: [
                {
                  key: '/health',
                  icon: <HeartOutlined />,
                  label: renderLabel('/health', t('routes./health.title')),
                },
                {
                  key: '/logs',
                  icon: <FileTextOutlined />,
                  label: renderLabel('/logs', t('routes./logs.title')),
                },
                {
                  key: '/sync-history',
                  icon: <HistoryOutlined />,
                  label: renderLabel('/sync-history', t('routes./sync-history.title')),
                },
                {
                  key: '/settings',
                  icon: <SettingOutlined />,
                  label: renderLabel('/settings', t('routes./settings.title')),
                },
              ],
            },
          ],
    [collapsed, renderLabel, t]
  );

  const isDegraded = systemStatus?.system_state === 'degraded';
  const mihomoRunning = systemStatus?.mihomo.running;
  const activeListeners = systemStatus?.mihomo.active_listener_count ?? 0;

  const statusDotClass = isDegraded
    ? 'sp-status-dot sp-status-dot--error'
    : mihomoRunning
    ? 'sp-status-dot sp-status-dot--ok'
    : 'sp-status-dot sp-status-dot--warn';

  const statusLabel = isDegraded
    ? t('layout.statusDegraded')
    : mihomoRunning
    ? t('layout.statusOnline', { count: activeListeners })
    : systemStatus
    ? t('layout.statusOffline')
    : t('layout.statusSyncing');

  const themeTooltip = isDark
    ? storedScheme
      ? t('theme.switchToLightSystem')
      : t('theme.switchToLight')
    : storedScheme
    ? t('theme.switchToDarkSystem')
    : t('theme.switchToDark');

  const currentSkinName = t(`theme.skins.${currentSkinMeta.id}.name`);

  return (
    <AntLayout className="sp-shell">
      <Sider
        width={224}
        collapsedWidth={64}
        theme={isDark ? 'dark' : 'light'}
        collapsible
        collapsed={collapsed}
        breakpoint="lg"
        className="sp-sider"
        onCollapse={(val, type) => {
          toggleCollapsed(val, type === 'clickTrigger');
        }}
      >
        <Tooltip title={collapsed ? t('layout.brandTitle') : undefined} placement="right">
          <Link
            to="/"
            className={`app-brand-link${collapsed ? ' app-brand-link--collapsed' : ''}`}
            aria-label={collapsed ? t('layout.brandTitle') : undefined}
            onClick={(e) => {
              if (!e.metaKey && !e.ctrlKey && !e.shiftKey && !e.altKey) {
                e.preventDefault();
                navigateSmooth('/');
              }
            }}
          >
            <span className="sp-brand-mark" aria-hidden="true">
              {t('common.brandAbbr')}
            </span>
            {!collapsed && (
              <span style={{ overflow: 'hidden', textOverflow: 'ellipsis' }}>
                <div style={{ lineHeight: 1.2 }}>{t('common.brand')}</div>
                <div className="sp-brand-sub">{t('layout.brandSub')}</div>
              </span>
            )}
          </Link>
        </Tooltip>

        <nav aria-label={t('layout.navAria')} className="sp-nav">
          <Menu
            theme={isDark ? 'dark' : 'light'}
            mode="inline"
            selectedKeys={[location.pathname]}
            items={menuItems}
            onClick={(e) => navigateSmooth(e.key)}
          />
        </nav>

        {!collapsed && systemStatus && (
          <div className="sp-sider-footer">
            <span className="sp-mono" style={{ fontSize: 11 }}>
              Mihomo {systemStatus.mihomo.version ? `v${systemStatus.mihomo.version}` : 'offline'}
            </span>
            <span className="sp-mono" style={{ fontSize: 11, color: 'var(--sp-text-muted)' }}>
              {systemStatus.lan_ip}
            </span>
          </div>
        )}
      </Sider>

      <AntLayout style={{ minWidth: 0, background: 'var(--sp-bg-canvas)' }}>
        {IS_DEMO_MODE && (
          <div className="sp-demo-banner" role="status" aria-live="polite">
            <span className="sp-demo-banner-pill">{t('demo.badge')}</span>
            <span>{t('demo.bannerText')}</span>
            <a
              href="https://github.com/skyfyl/porvel#quick-start"
              target="_blank"
              rel="noreferrer"
              className="sp-demo-banner-link"
            >
              <GithubOutlined />
              <span>{t('demo.deployCta')}</span>
              <ArrowRightOutlined style={{ fontSize: 10 }} />
            </a>
          </div>
        )}

        <Header className="sp-header">
          <div className="sp-header-left">
            <Tooltip title={collapsed ? t('layout.expandSider') : t('layout.collapseSider')}>
              <Button
                type="text"
                icon={collapsed ? <MenuUnfoldOutlined /> : <MenuFoldOutlined />}
                onClick={() => toggleCollapsed(!collapsed, true)}
                aria-label={collapsed ? t('layout.expandSider') : t('layout.collapseSider')}
                style={{ fontSize: 15, width: 34, height: 34 }}
              />
            </Tooltip>
            <h1 id="sp-page-heading" tabIndex={-1} className="sp-page-heading">
              {t(`routes.${currentRoute}.title`)}
            </h1>
            <span
              className="sp-hide-mobile"
              style={{ fontSize: 12, color: 'var(--sp-text-muted)', whiteSpace: 'nowrap' }}
            >
              {t(`routes.${currentRoute}.subtitle`)}
            </span>
          </div>

          <div className="sp-header-right">
            <button
              type="button"
              className="sp-status-pill sp-hide-mobile"
              onClick={() => navigateSmooth(isDegraded ? '/settings' : '/')}
              title={t('layout.statusTooltip')}
            >
              <span className={statusDotClass} aria-hidden="true" />
              <span className="sp-num">{statusLabel}</span>
            </button>

            <button
              type="button"
              className="sp-cmd-trigger"
              onClick={() => setCmdOpen(true)}
              aria-label={t('layout.quickJumpAria')}
            >
              <SearchOutlined />
              <span className="sp-hide-mobile">{t('layout.quickJump')}</span>
              <kbd className="sp-kbd">⌘K</kbd>
            </button>

            <LanguageToggle />

            <Dropdown
              menu={{
                items: [
                  {
                    type: 'group',
                    label: t('theme.skinGroupLabel'),
                    children: THEME_SKINS.map((item) => ({
                      key: item.id,
                      label: (
                        <span
                          style={{
                            display: 'flex',
                            alignItems: 'center',
                            justifyContent: 'space-between',
                            gap: 12,
                            minWidth: 168,
                          }}
                        >
                          <span style={{ display: 'inline-flex', alignItems: 'center', gap: 8 }}>
                            <span
                              className="sp-skin-dot"
                              style={{
                                background: isDark
                                  ? item.preview.darkAccent
                                  : item.preview.lightAccent,
                              }}
                              aria-hidden="true"
                            />
                            <span style={{ fontWeight: skin === item.id ? 600 : 400 }}>
                              {t(`theme.skins.${item.id}.name`)}
                            </span>
                          </span>
                          {skin === item.id && (
                            <CheckOutlined style={{ fontSize: 12, color: 'var(--sp-accent)' }} />
                          )}
                        </span>
                      ),
                      onClick: () => setSkin(item.id),
                    })),
                  },
                ],
              }}
              trigger={['click']}
              placement="bottomRight"
            >
              <Tooltip title={t('theme.skinTooltip', { name: currentSkinName })}>
                <Button
                  type="text"
                  icon={<BgColorsOutlined />}
                  aria-label={t('theme.skinAria', { name: currentSkinName })}
                  style={{ height: 32, paddingInline: 8, fontSize: 12 }}
                >
                  <span
                    className="sp-skin-dot"
                    style={{
                      background: isDark
                        ? currentSkinMeta.preview.darkAccent
                        : currentSkinMeta.preview.lightAccent,
                      marginInlineStart: 2,
                    }}
                    aria-hidden="true"
                  />
                </Button>
              </Tooltip>
            </Dropdown>

            <Tooltip title={themeTooltip}>
              <Button
                type="text"
                icon={isDark ? <SunOutlined /> : <MoonOutlined />}
                onClick={toggleScheme}
                aria-label={isDark ? t('theme.switchToLight') : t('theme.switchToDark')}
                style={{ width: 32, height: 32 }}
              />
            </Tooltip>

            <Dropdown
              menu={{
                items: [
                  {
                    key: 'user',
                    label: t('layout.adminLabel', { username }),
                    disabled: true,
                  },
                  { type: 'divider' },
                  {
                    key: 'settings',
                    icon: <SettingOutlined />,
                    label: t('layout.settingsSecurity'),
                    onClick: () => navigateSmooth('/settings'),
                  },
                  ...(!IS_DEMO_MODE
                    ? [
                        {
                          key: 'logout',
                          icon: <LogoutOutlined />,
                          label: t('layout.logout'),
                          danger: true,
                          onClick: onLogout,
                        },
                      ]
                    : []),
                ],
              }}
              trigger={['click']}
              placement="bottomRight"
            >
              <Button
                type="text"
                icon={<UserOutlined />}
                style={{ height: 32, paddingInline: 10, fontSize: 13 }}
                aria-label={t('layout.adminAria', { username })}
              >
                <span className="sp-hide-mobile">{username}</span>
              </Button>
            </Dropdown>
          </div>
        </Header>

        <Content className="sp-content">{children}</Content>
      </AntLayout>

      <CommandPalette
        open={cmdOpen}
        onClose={() => setCmdOpen(false)}
        onNavigate={navigateSmooth}
      />
    </AntLayout>
  );
};

import React, { Suspense, useEffect, useState } from 'react';
import { BrowserRouter, Routes, Route, Navigate, useLocation } from 'react-router-dom';
import { App as AntdApp, ConfigProvider, Spin } from 'antd';
import enUS from 'antd/locale/en_US';
import zhCN from 'antd/locale/zh_CN';
import { useTranslation } from 'react-i18next';
import { api, IS_DEMO_MODE, setOnUnauthorized } from './api/client';
import { AppLayout } from './components/Layout';
import { PageSkeleton } from './components/PageSkeleton';
import { AppDataProvider } from './context/AppDataContext';
import { ThemeProvider, useTheme } from './context/ThemeContext';
import {
  LazyDashboardPage,
  LazyGroupsPage,
  LazyHealthPage,
  LazyLoginPage,
  LazyLogsPage,
  LazyNodesPage,
  LazyPortsPage,
  LazySettingsPage,
  LazySetupWizardPage,
  LazySubscriptionsPage,
  LazySyncHistoryPage,
  ROUTE_PATHS,
  type RoutePath,
} from './routes';

const RouteTitleSync: React.FC = () => {
  const { pathname } = useLocation();
  const { t, i18n } = useTranslation();

  useEffect(() => {
    const validPath = (ROUTE_PATHS as readonly string[]).includes(pathname)
      ? (pathname as RoutePath)
      : '/';
    const pageTitle = t(`routes.${validPath}.title`);
    document.title = `${pageTitle} | ${t('common.brand')}`;
  }, [pathname, t, i18n.language]);

  return null;
};

const AppShell: React.FC = () => {
  const { t, i18n } = useTranslation();
  const { antdThemeConfig } = useTheme();
  const [checking, setChecking] = useState(!IS_DEMO_MODE);
  const [needsSetup, setNeedsSetup] = useState(false);
  const [publicHost, setPublicHost] = useState<string>('127.0.0.1');
  const [username, setUsername] = useState<string | null>(IS_DEMO_MODE ? 'demo-admin' : null);

  const antdLocale = i18n.language?.startsWith('zh') ? zhCN : enUS;

  useEffect(() => {
    if (IS_DEMO_MODE) return;
    setOnUnauthorized(() => setUsername(null));
    let cancelled = false;
    Promise.all([
      api.getSetupStatus().catch(() => null),
      api.me().catch(() => null),
    ])
      .then(([setupRes, meRes]) => {
        if (cancelled) return;
        if (setupRes?.public_host) {
          setPublicHost(setupRes.public_host);
        }
        if (setupRes?.needs_setup) {
          setNeedsSetup(true);
          setUsername(null);
        } else {
          setNeedsSetup(false);
          setUsername(meRes?.username ?? null);
        }
      })
      .finally(() => {
        if (!cancelled) setChecking(false);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    if (checking) return;
    if (needsSetup) {
      document.title = `${t('wizard.pageTitle')} | ${t('common.brand')}`;
    } else if (!username) {
      document.title = `${t('login.pageTitle')} | ${t('common.brand')}`;
    }
  }, [checking, needsSetup, username, t, i18n.language]);

  const handleLogout = async () => {
    if (IS_DEMO_MODE) return;
    await api.logout().catch(() => {});
    setUsername(null);
  };

  return (
    <ConfigProvider locale={antdLocale} theme={antdThemeConfig}>
      <AntdApp>
        {checking ? (
          <div
            style={{
              minHeight: '100dvh',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              background: 'var(--sp-bg-canvas)',
            }}
          >
            <Spin size="large" tip={t('login.verifyingSession')}>
              <div style={{ width: 140, height: 48 }} />
            </Spin>
          </div>
        ) : needsSetup ? (
          <Suspense
            fallback={
              <div
                style={{
                  minHeight: '100dvh',
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'center',
                  background: 'var(--sp-bg-canvas)',
                }}
              >
                <Spin size="large" />
              </div>
            }
          >
            <LazySetupWizardPage
              initialPublicHost={publicHost}
              onComplete={(u) => {
                setNeedsSetup(false);
                setUsername(u);
              }}
            />
          </Suspense>
        ) : !username ? (
          <Suspense
            fallback={
              <div
                style={{
                  minHeight: '100dvh',
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'center',
                  background: 'var(--sp-bg-canvas)',
                }}
              >
                <Spin size="large" />
              </div>
            }
          >
            <LazyLoginPage onSuccess={(u) => setUsername(u)} />
          </Suspense>
        ) : (
          <BrowserRouter>
            <AppDataProvider>
              <RouteTitleSync />
              <AppLayout username={username} onLogout={handleLogout}>
                <Suspense fallback={<PageSkeleton />}>
                  <Routes>
                    <Route path="/" element={<LazyDashboardPage />} />
                    <Route path="/subscriptions" element={<LazySubscriptionsPage />} />
                    <Route path="/nodes" element={<LazyNodesPage />} />
                    <Route path="/groups" element={<LazyGroupsPage />} />
                    <Route path="/ports" element={<LazyPortsPage />} />
                    <Route path="/sync-history" element={<LazySyncHistoryPage />} />
                    <Route path="/health" element={<LazyHealthPage />} />
                    <Route path="/logs" element={<LazyLogsPage />} />
                    <Route path="/settings" element={<LazySettingsPage />} />
                    <Route path="*" element={<Navigate to="/" replace />} />
                  </Routes>
                </Suspense>
              </AppLayout>
            </AppDataProvider>
          </BrowserRouter>
        )}
      </AntdApp>
    </ConfigProvider>
  );
};

export const App: React.FC = () => (
  <ThemeProvider>
    <AppShell />
  </ThemeProvider>
);

export default App;

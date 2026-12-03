import { lazy } from 'react';

export const routeLoaders = {
  '/': () => import('./pages/DashboardPage'),
  '/subscriptions': () => import('./pages/SubscriptionsPage'),
  '/nodes': () => import('./pages/NodesPage'),
  '/groups': () => import('./pages/GroupsPage'),
  '/ports': () => import('./pages/PortsPage'),
  '/sync-history': () => import('./pages/SyncHistoryPage'),
  '/health': () => import('./pages/HealthPage'),
  '/logs': () => import('./pages/LogsPage'),
  '/settings': () => import('./pages/SettingsPage'),
} as const;

export type RoutePath = keyof typeof routeLoaders;

export const ROUTE_PATHS: readonly RoutePath[] = [
  '/',
  '/subscriptions',
  '/nodes',
  '/groups',
  '/ports',
  '/sync-history',
  '/health',
  '/logs',
  '/settings',
] as const;

const prefetched = new Set<string>();

/** Warm lazy route chunk on hover/focus for zero-latency navigation */
export function prefetchRoute(path: string) {
  const cleanPath = path.split('?')[0] as RoutePath;
  if (prefetched.has(cleanPath)) return;
  const loader = routeLoaders[cleanPath];
  if (loader) {
    prefetched.add(cleanPath);
    void loader().catch(() => {
      prefetched.delete(cleanPath);
    });
  }
}

export const LazyLoginPage = lazy(() =>
  import('./pages/LoginPage').then((m) => ({ default: m.LoginPage }))
);
export const LazySetupWizardPage = lazy(() =>
  import('./pages/SetupWizardPage').then((m) => ({ default: m.SetupWizardPage }))
);
export const LazyDashboardPage = lazy(() =>
  routeLoaders['/']().then((m) => ({ default: m.DashboardPage }))
);
export const LazySubscriptionsPage = lazy(() =>
  routeLoaders['/subscriptions']().then((m) => ({ default: m.SubscriptionsPage }))
);
export const LazyNodesPage = lazy(() =>
  routeLoaders['/nodes']().then((m) => ({ default: m.NodesPage }))
);
export const LazyGroupsPage = lazy(() =>
  routeLoaders['/groups']().then((m) => ({ default: m.GroupsPage }))
);
export const LazyPortsPage = lazy(() =>
  routeLoaders['/ports']().then((m) => ({ default: m.PortsPage }))
);
export const LazySyncHistoryPage = lazy(() =>
  routeLoaders['/sync-history']().then((m) => ({ default: m.SyncHistoryPage }))
);
export const LazyHealthPage = lazy(() =>
  routeLoaders['/health']().then((m) => ({ default: m.HealthPage }))
);
export const LazyLogsPage = lazy(() =>
  routeLoaders['/logs']().then((m) => ({ default: m.LogsPage }))
);
export const LazySettingsPage = lazy(() =>
  routeLoaders['/settings']().then((m) => ({ default: m.SettingsPage }))
);

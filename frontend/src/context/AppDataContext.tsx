import React, { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import { api } from '../api/client';
import type { SubscriptionDto, SystemStatus } from '../types';

interface AppDataContextValue {
  subscriptions: SubscriptionDto[];
  systemStatus: SystemStatus | null;
  statusLoading: boolean;
  refreshSubscriptions: (force?: boolean) => Promise<SubscriptionDto[]>;
  refreshSystemStatus: () => Promise<SystemStatus | null>;
}

const AppDataContext = createContext<AppDataContextValue | null>(null);

const SUBS_TTL_MS = 60_000;

export const AppDataProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const [subscriptions, setSubscriptions] = useState<SubscriptionDto[]>([]);
  const [systemStatus, setSystemStatus] = useState<SystemStatus | null>(null);
  const [statusLoading, setStatusLoading] = useState<boolean>(false);

  const subsFetchedAtRef = useRef<number>(0);
  const subsInFlightRef = useRef<Promise<SubscriptionDto[]> | null>(null);
  const statusInFlightRef = useRef<Promise<SystemStatus | null> | null>(null);

  const refreshSubscriptions = useCallback(async (force = false): Promise<SubscriptionDto[]> => {
    const now = Date.now();
    if (!force && subsFetchedAtRef.current > 0 && now - subsFetchedAtRef.current < SUBS_TTL_MS) {
      return subscriptions;
    }
    if (subsInFlightRef.current) {
      return subsInFlightRef.current;
    }
    const req = api
      .listSubscriptions({ page: 1, page_size: 200 })
      .then((res) => {
        subsFetchedAtRef.current = Date.now();
        setSubscriptions(res.items);
        return res.items;
      })
      .catch(() => subscriptions)
      .finally(() => {
        subsInFlightRef.current = null;
      });
    subsInFlightRef.current = req;
    return req;
  }, [subscriptions]);

  const refreshSystemStatus = useCallback(async (): Promise<SystemStatus | null> => {
    if (statusInFlightRef.current) {
      return statusInFlightRef.current;
    }
    setStatusLoading(true);
    const req = api
      .getSystemStatus()
      .then((st) => {
        setSystemStatus(st);
        return st;
      })
      .catch(() => null)
      .finally(() => {
        setStatusLoading(false);
        statusInFlightRef.current = null;
      });
    statusInFlightRef.current = req;
    return req;
  }, []);

  // Warm both shared resources once in parallel after login
  useEffect(() => {
    void Promise.all([refreshSystemStatus(), refreshSubscriptions(true)]);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const value = useMemo<AppDataContextValue>(
    () => ({
      subscriptions,
      systemStatus,
      statusLoading,
      refreshSubscriptions,
      refreshSystemStatus,
    }),
    [subscriptions, systemStatus, statusLoading, refreshSubscriptions, refreshSystemStatus]
  );

  return <AppDataContext.Provider value={value}>{children}</AppDataContext.Provider>;
};

export function useAppData(): AppDataContextValue {
  const ctx = useContext(AppDataContext);
  if (!ctx) throw new Error('useAppData must be used within AppDataProvider');
  return ctx;
}

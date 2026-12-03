import React, { useEffect, useState, useCallback, useRef } from 'react';
import {
  Tag,
  Button,
  Alert,
  Popconfirm,
  Skeleton,
  Tooltip,
  App as AntdApp,
} from 'antd';
import {
  SyncOutlined,
  ReloadOutlined,
  PlayCircleOutlined,
  ArrowRightOutlined,
  CopyOutlined,
  LinkOutlined,
} from '@ant-design/icons';
import { useNavigate } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { api } from '../api/client';
import { useAppData } from '../context/AppDataContext';
import type { ConfigRevisionRow, SyncRunRow } from '../types';
import { copyWithMessage } from '../utils/clipboard';
import { formatDateTime } from '../utils/format';
import { runViewTransition } from '../utils/viewTransition';

function formatShortTime(iso: string): string {
  const full = formatDateTime(iso);
  return full.length >= 16 && full[4] === '-' ? full.slice(5, 16) : full;
}

function statusDotClass(status: string): string {
  if (status === 'succeeded' || status === 'applied') return 'sp-status-dot sp-status-dot--ok';
  if (status === 'partial' || status === 'rolled_back' || status === 'running') {
    return 'sp-status-dot sp-status-dot--warn';
  }
  return 'sp-status-dot sp-status-dot--error';
}

export const DashboardPage: React.FC = () => {
  const { t } = useTranslation();
  const { message } = AntdApp.useApp();
  const navigate = useNavigate();
  const { systemStatus: status, refreshSystemStatus, refreshSubscriptions } = useAppData();

  const [runs, setRuns] = useState<SyncRunRow[]>([]);
  const [revisions, setRevisions] = useState<ConfigRevisionRow[]>([]);
  const [loading, setLoading] = useState(true);
  const [syncing, setSyncing] = useState(false);
  const [reloading, setReloading] = useState(false);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const go = useCallback(
    (to: string) => {
      runViewTransition(() => navigate(to));
    },
    [navigate]
  );

  const loadAll = useCallback(async () => {
    setLoading(true);
    try {
      const [, r, rev] = await Promise.all([
        refreshSystemStatus(),
        api.listSyncRuns({ page: 1, page_size: 6 }),
        api.listConfigRevisions(),
      ]);
      if (!mountedRef.current) return;
      setRuns(r.items);
      setRevisions(rev.slice(0, 6));
    } catch (e: unknown) {
      if (mountedRef.current) {
        message.error(e instanceof Error ? e.message : t('dashboard.loadError'));
      }
    } finally {
      if (mountedRef.current) {
        setLoading(false);
      }
    }
  }, [message, refreshSystemStatus, t]);

  useEffect(() => {
    void loadAll();
  }, [loadAll]);

  const triggerSyncAll = async (mode: 'dry_run' | 'apply') => {
    setSyncing(true);
    try {
      const res = await api.syncAll(mode);
      message.info(t('dashboard.syncStarted', { mode, id: res.sync_run_id.slice(0, 8) }));
      for (let i = 0; i < 45; i++) {
        if (!mountedRef.current) return;
        await new Promise((r) => setTimeout(r, 1500));
        if (!mountedRef.current) return;
        const run = await api.getSyncRun(res.sync_run_id, { priority: 'low' });
        if (run.status !== 'running') {
          if (run.status === 'succeeded') {
            message.success(
              t('dashboard.syncDone', {
                mode,
                source: run.source_node_count,
                added: run.added_count,
                modified: run.modified_count,
              })
            );
          } else {
            message.warning(
              t('dashboard.syncEnded', {
                status: run.status,
                reason: run.error_message_redacted || '',
              })
            );
          }
          break;
        }
      }
      if (mountedRef.current) {
        await Promise.all([loadAll(), refreshSubscriptions(true)]);
      }
    } catch (e: unknown) {
      if (mountedRef.current) {
        message.error(e instanceof Error ? e.message : t('dashboard.syncTriggerFail'));
      }
    } finally {
      if (mountedRef.current) {
        setSyncing(false);
      }
    }
  };

  const handleReload = async () => {
    setReloading(true);
    try {
      await api.manualReload();
      message.success(t('dashboard.reloadSuccess'));
      await loadAll();
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('dashboard.reloadFail'));
    } finally {
      setReloading(false);
    }
  };

  const isDegraded = status?.system_state === 'degraded';
  const mihomoRunning = status?.mihomo.running;
  const abnormalNodes =
    (status?.counts.nodes_missing ?? 0) +
    (status?.counts.nodes_incompatible ?? 0) +
    (status?.counts.nodes_ambiguous ?? 0);
  const criticalNodes =
    (status?.counts.nodes_incompatible ?? 0) + (status?.counts.nodes_ambiguous ?? 0);
  const abnormalTarget =
    (status?.counts.nodes_incompatible ?? 0) > 0
      ? '/nodes?status=INCOMPATIBLE'
      : (status?.counts.nodes_ambiguous ?? 0) > 0
      ? '/nodes?status=IDENTITY_AMBIGUOUS'
      : (status?.counts.nodes_missing ?? 0) > 0
      ? '/nodes?status=MISSING'
      : '/nodes';

  const heroDotClass = isDegraded
    ? 'sp-status-dot sp-status-dot--error'
    : mihomoRunning
    ? 'sp-status-dot sp-status-dot--ok'
    : 'sp-status-dot sp-status-dot--warn';

  const heroStatusTitle = isDegraded
    ? t('dashboard.heroDegraded')
    : mihomoRunning
    ? t('dashboard.heroHealthy')
    : t('dashboard.heroStopped');

  return (
    <div className="sp-dash-stack">
      {isDegraded && (
        <Alert
          type="error"
          showIcon
          message={t('dashboard.degradedTitle')}
          description={t('dashboard.degradedDesc')}
          action={
            <Button size="small" danger onClick={() => go('/settings?tab=revisions')}>
              {t('dashboard.degradedAction')}
            </Button>
          }
        />
      )}

      <section className="sp-dash-hero" aria-label={t('dashboard.heroAria')}>
        {loading && !status ? (
          <Skeleton active title={{ width: '35%' }} paragraph={{ rows: 1, width: '65%' }} />
        ) : (
          <>
            <div className="sp-dash-hero-main">
              <div className="sp-dash-hero-top">
                <span className={heroDotClass} aria-hidden="true" />
                <h2 className="sp-dash-hero-title">{heroStatusTitle}</h2>
                {status?.mihomo.running && (
                  <Tag color="green" className="sp-mono" style={{ marginInlineEnd: 0 }}>
                    Mihomo v{status.mihomo.version} · PID {status.mihomo.pid || '-'}
                  </Tag>
                )}
                {status?.external_api && status.external_api.cooldown_count > 0 && (
                  <Tag
                    color="orange"
                    className="sp-num"
                    style={{ cursor: 'pointer', marginInlineEnd: 0 }}
                    onClick={() => go('/settings?tab=external_api')}
                  >
                    {t('dashboard.cooldownPorts', { count: status.external_api.cooldown_count })}
                  </Tag>
                )}
              </div>

              {status && (
                <div className="sp-dash-meta-row">
                  <span className="sp-dash-meta-item">
                    <span>{t('dashboard.lanIp')}</span>
                    <Tooltip title={t('dashboard.copyLanIpTip')}>
                      <button
                        type="button"
                        className="sp-dash-copy-btn"
                        onClick={() => void copyWithMessage(status.lan_ip, t('dashboard.lanIpLabel'))}
                      >
                        <span>{status.lan_ip}</span>
                        <CopyOutlined style={{ fontSize: 11, opacity: 0.7 }} />
                      </button>
                    </Tooltip>
                  </span>

                  <span className="sp-dash-meta-item">
                    <span>{t('dashboard.listen')}</span>
                    <code className="sp-code">{status.listen_ip}</code>
                  </span>

                  <span className="sp-dash-meta-item">
                    <span>{t('dashboard.subStore')}</span>
                    <span style={{ color: 'var(--sp-text-primary)', fontWeight: 500 }}>
                      {status.sub_store.reachable
                        ? t('dashboard.subStoreOnline')
                        : t('dashboard.subStoreDirect')}
                    </span>
                  </span>

                  {status.external_api && (
                    <span className="sp-dash-meta-item">
                      <span>{t('dashboard.externalApi')}</span>
                      <a
                        href={status.external_api.docs_url}
                        target="_blank"
                        rel="noreferrer"
                        className="sp-mono"
                        style={{ display: 'inline-flex', alignItems: 'center', gap: 4 }}
                      >
                        <span>
                          {status.external_api.enabled
                            ? status.external_api.bind_addr
                            : t('dashboard.closed')}
                        </span>
                        <LinkOutlined style={{ fontSize: 11 }} />
                      </a>
                    </span>
                  )}
                </div>
              )}
            </div>

            <div className="sp-dash-hero-actions">
              <Tooltip title={t('dashboard.refreshTip')}>
                <Button
                  icon={<ReloadOutlined />}
                  loading={loading}
                  aria-label={t('dashboard.refreshTip')}
                  onClick={() => void loadAll()}
                />
              </Tooltip>
              <Button
                icon={<PlayCircleOutlined />}
                loading={syncing}
                onClick={() => void triggerSyncAll('dry_run')}
              >
                {t('dashboard.dryRunAll')}
              </Button>
              <Popconfirm title={t('dashboard.reloadConfirm')} onConfirm={handleReload}>
                <Button loading={reloading}>{t('dashboard.hotReload')}</Button>
              </Popconfirm>
              <Popconfirm
                title={t('dashboard.syncAllConfirm')}
                onConfirm={() => void triggerSyncAll('apply')}
              >
                <Button type="primary" icon={<SyncOutlined />} loading={syncing}>
                  {t('dashboard.syncPublish')}
                </Button>
              </Popconfirm>
            </div>
          </>
        )}
      </section>

      <section className="sp-kpi-grid" aria-label={t('dashboard.kpiAria')}>
        <button type="button" className="sp-kpi-card" onClick={() => go('/subscriptions')}>
          {loading && !status ? (
            <Skeleton active title={{ width: '55%' }} paragraph={{ rows: 1, width: '40%' }} />
          ) : (
            <>
              <div className="sp-kpi-header">
                <span>{t('dashboard.kpiUpstreams')}</span>
                <ArrowRightOutlined className="sp-kpi-arrow" />
              </div>
              <div className="sp-kpi-value">
                {status?.counts.subscriptions_enabled ?? 0}
                <span className="sp-kpi-suffix">/ {status?.counts.subscriptions_total ?? 0}</span>
              </div>
              <div className="sp-kpi-meta">{t('dashboard.kpiUpstreamsMeta')}</div>
            </>
          )}
        </button>

        <button type="button" className="sp-kpi-card" onClick={() => go('/nodes?status=ACTIVE')}>
          {loading && !status ? (
            <Skeleton active title={{ width: '55%' }} paragraph={{ rows: 1, width: '40%' }} />
          ) : (
            <>
              <div className="sp-kpi-header">
                <span>{t('dashboard.kpiActiveNodes')}</span>
                <ArrowRightOutlined className="sp-kpi-arrow" />
              </div>
              <div className="sp-kpi-value sp-kpi-value--success">
                {status?.counts.nodes_active ?? 0}
              </div>
              <div className="sp-kpi-meta">{t('dashboard.kpiActiveNodesMeta')}</div>
            </>
          )}
        </button>

        <button type="button" className="sp-kpi-card" onClick={() => go('/ports')}>
          {loading && !status ? (
            <Skeleton active title={{ width: '55%' }} paragraph={{ rows: 1, width: '40%' }} />
          ) : (
            <>
              <div className="sp-kpi-header">
                <span>{t('dashboard.kpiPorts')}</span>
                <ArrowRightOutlined className="sp-kpi-arrow" />
              </div>
              <div className="sp-kpi-value">
                {status?.counts.ports_allocated ?? 0}
                <span className="sp-kpi-suffix">
                  / {(status?.counts.port_pool_capacity ?? 10000).toLocaleString()}
                </span>
              </div>
              <div className="sp-kpi-meta sp-num">
                {t('dashboard.kpiPortsMeta', {
                  count: status?.mihomo.active_listener_count ?? 0,
                })}
              </div>
            </>
          )}
        </button>

        <button type="button" className="sp-kpi-card" onClick={() => go(abnormalTarget)}>
          {loading && !status ? (
            <Skeleton active title={{ width: '55%' }} paragraph={{ rows: 1, width: '40%' }} />
          ) : (
            <>
              <div className="sp-kpi-header">
                <span>{t('dashboard.kpiAbnormal')}</span>
                <ArrowRightOutlined className="sp-kpi-arrow" />
              </div>
              <div className={`sp-kpi-value${criticalNodes > 0 ? ' sp-kpi-value--danger' : ''}`}>
                {abnormalNodes}
              </div>
              <div className="sp-kpi-meta sp-num">
                {t('dashboard.kpiAbnormalMeta', {
                  missing: status?.counts.nodes_missing ?? 0,
                  incompatible: status?.counts.nodes_incompatible ?? 0,
                  ambiguous: status?.counts.nodes_ambiguous ?? 0,
                })}
              </div>
            </>
          )}
        </button>
      </section>

      <section className="sp-activity-grid" aria-label={t('dashboard.activityAria')}>
        <div className="sp-setting-card">
          <div className="sp-setting-card-head">
            <div>
              <h3 className="sp-setting-card-title">{t('dashboard.recentSyncTitle')}</h3>
              <p className="sp-setting-card-sub">{t('dashboard.recentSyncSub')}</p>
            </div>
            <Button type="link" size="small" onClick={() => go('/sync-history')}>
              {t('dashboard.viewAll')} <ArrowRightOutlined />
            </Button>
          </div>

          {loading && runs.length === 0 ? (
            <div className="sp-setting-card-body">
              <Skeleton active paragraph={{ rows: 4 }} />
            </div>
          ) : runs.length === 0 ? (
            <div className="sp-activity-empty">{t('dashboard.noSyncRuns')}</div>
          ) : (
            <div className="sp-activity-list">
              {runs.map((r) => (
                <button
                  key={r.id}
                  type="button"
                  className="sp-activity-row"
                  onClick={() => go('/sync-history')}
                >
                  <div className="sp-activity-row-left">
                    <span className={statusDotClass(r.status)} title={r.status} />
                    <span className="sp-activity-row-title">
                      {r.subscription_name || t('dashboard.allUpstreams')}
                    </span>
                    <Tag
                      color={r.mode === 'apply' ? 'blue' : 'default'}
                      style={{ marginInlineEnd: 0, fontSize: 11, lineHeight: '18px' }}
                    >
                      {r.mode}
                    </Tag>
                  </div>
                  <div className="sp-activity-row-right">
                    <span className="sp-mono" title={t('dashboard.syncStatsTip')}>
                      {t('dashboard.syncStats', {
                        source: r.source_node_count,
                        added: r.added_count,
                        modified: r.modified_count,
                      })}
                    </span>
                    <Tooltip title={formatDateTime(r.started_at)}>
                      <time dateTime={r.started_at} className="sp-num">
                        {formatShortTime(r.started_at)}
                      </time>
                    </Tooltip>
                  </div>
                </button>
              ))}
            </div>
          )}
        </div>

        <div className="sp-setting-card">
          <div className="sp-setting-card-head">
            <div>
              <h3 className="sp-setting-card-title">{t('dashboard.recentRevTitle')}</h3>
              <p className="sp-setting-card-sub">{t('dashboard.recentRevSub')}</p>
            </div>
            <Button type="link" size="small" onClick={() => go('/settings?tab=revisions')}>
              {t('dashboard.rollbackLink')} <ArrowRightOutlined />
            </Button>
          </div>

          {loading && revisions.length === 0 ? (
            <div className="sp-setting-card-body">
              <Skeleton active paragraph={{ rows: 4 }} />
            </div>
          ) : revisions.length === 0 ? (
            <div className="sp-activity-empty">{t('dashboard.noRevisions')}</div>
          ) : (
            <div className="sp-activity-list">
              {revisions.map((rev) => (
                <button
                  key={rev.id}
                  type="button"
                  className="sp-activity-row"
                  onClick={() => go('/settings?tab=revisions')}
                >
                  <div className="sp-activity-row-left">
                    <span className={statusDotClass(rev.status)} title={rev.status} />
                    <code className="sp-code">#{rev.revision}</code>
                    <Tag
                      color={
                        rev.status === 'applied'
                          ? 'green'
                          : rev.status === 'rolled_back'
                          ? 'orange'
                          : rev.status === 'failed'
                          ? 'red'
                          : 'blue'
                      }
                      style={{ marginInlineEnd: 0, fontSize: 11, lineHeight: '18px' }}
                    >
                      {rev.status}
                    </Tag>
                  </div>
                  <div className="sp-activity-row-right">
                    <span className="sp-num">
                      {t('dashboard.revStats', {
                        nodes: rev.node_count,
                        ports: rev.listener_count,
                      })}
                    </span>
                    <Tooltip title={formatDateTime(rev.created_at)}>
                      <time dateTime={rev.created_at} className="sp-num">
                        {formatShortTime(rev.created_at)}
                      </time>
                    </Tooltip>
                  </div>
                </button>
              ))}
            </div>
          )}
        </div>
      </section>
    </div>
  );
};

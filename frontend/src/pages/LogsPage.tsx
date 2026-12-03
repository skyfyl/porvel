import React, { useEffect, useState, useCallback, useMemo } from 'react';
import {
  Card,
  Tabs,
  Table,
  Tag,
  Button,
  Space,
  Select,
  Input,
  InputNumber,
  Typography,
  Segmented,
  Alert,
  Row,
  Col,
  Statistic,
  Popconfirm,
  Modal,
  Descriptions,
  DatePicker,
  Tooltip,
  App as AntdApp,
} from 'antd';
import {
  ReloadOutlined,
  SearchOutlined,
  PauseCircleOutlined,
  PlayCircleOutlined,
  DisconnectOutlined,
  DeleteOutlined,
  EyeOutlined,
  ArrowUpOutlined,
  ArrowDownOutlined,
} from '@ant-design/icons';
import type { Dayjs } from 'dayjs';
import { useTranslation } from 'react-i18next';
import { api, ApiClientError } from '../api/client';
import type {
  ActiveConnectionDto,
  ActiveConnectionsResponse,
  AuditLogRow,
  ConnectionLogDto,
  ConnectionStatsResponse,
} from '../types';
import { formatDateTime, formatDuration } from '../utils/format';

const { RangePicker } = DatePicker;

type TimePreset = '1h' | '6h' | '24h' | '7d' | 'custom';
type HistorySort = 'closed_at_desc' | 'download_desc' | 'upload_desc' | 'duration_desc';

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let idx = 0;
  let val = bytes;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx += 1;
  }
  if (idx === 0) return `${Math.round(val)} B`;
  const decimals = val >= 100 ? 0 : val >= 10 ? 1 : 2;
  return `${val.toFixed(decimals)} ${units[idx]}`;
}

function formatSpeed(bps: number): string {
  return `${formatBytes(bps)}/s`;
}

function isAbortError(err: unknown): boolean {
  return (
    (err instanceof DOMException && err.name === 'AbortError') ||
    (err instanceof Error && err.name === 'AbortError')
  );
}

function renderTargetCell(targetHost: string, targetPort: number, targetIp: string) {
  const mainTarget = targetHost
    ? `${targetHost}:${targetPort}`
    : targetIp
    ? `${targetIp}:${targetPort}`
    : '-';
  const showIp = Boolean(targetIp && targetIp !== targetHost);
  return (
    <div style={{ lineHeight: 1.35 }}>
      <Tooltip title={mainTarget}>
        <Typography.Text
          code
          style={{
            display: 'inline-block',
            maxWidth: 230,
            overflow: 'hidden',
            textOverflow: 'ellipsis',
            whiteSpace: 'nowrap',
            verticalAlign: 'bottom',
          }}
        >
          {mainTarget}
        </Typography.Text>
      </Tooltip>
      {showIp && (
        <div>
          <Typography.Text type="secondary" style={{ fontSize: 11 }}>
            {targetIp}
          </Typography.Text>
        </div>
      )}
    </div>
  );
}

function renderExitNodeCell(displayName: string, mihomoName: string, subName: string | null) {
  const label = displayName || mihomoName || '-';
  return (
    <div style={{ lineHeight: 1.35 }}>
      <Tooltip title={mihomoName && mihomoName !== label ? `${label} (${mihomoName})` : label}>
        <Typography.Text
          style={{
            display: 'inline-block',
            maxWidth: 180,
            overflow: 'hidden',
            textOverflow: 'ellipsis',
            whiteSpace: 'nowrap',
            verticalAlign: 'bottom',
          }}
        >
          {label}
        </Typography.Text>
      </Tooltip>
      {subName && (
        <div>
          <Tag color="geekblue" style={{ fontSize: 11, lineHeight: '16px', marginTop: 2 }}>
            {subName}
          </Tag>
        </div>
      )}
    </div>
  );
}

export const LogsPage: React.FC = () => {
  const { t } = useTranslation();
  const { message } = AntdApp.useApp();
  const [activeTab, setActiveTab] = useState<string>('connections');
  const [connView, setConnView] = useState<'live' | 'history'>('live');

  const [pageVisible, setPageVisible] = useState<boolean>(
    typeof document !== 'undefined' ? !document.hidden : true
  );

  // Live connections
  const [activeData, setActiveData] = useState<ActiveConnectionsResponse | null>(null);
  const [loadingLive, setLoadingLive] = useState<boolean>(false);
  const [liveError, setLiveError] = useState<string | null>(null);
  const [livePaused, setLivePaused] = useState<boolean>(false);
  const [liveIntervalMs, setLiveIntervalMs] = useState<number>(1000);
  const [livePort, setLivePort] = useState<number | null>(null);
  const [liveSearch, setLiveSearch] = useState<string>('');
  const [closingId, setClosingId] = useState<string | null>(null);
  const [closingAll, setClosingAll] = useState<boolean>(false);

  // History connections
  const [historyItems, setHistoryItems] = useState<ConnectionLogDto[]>([]);
  const [historyTotal, setHistoryTotal] = useState<number>(0);
  const [historyPage, setHistoryPage] = useState<number>(1);
  const [historyPageSize, setHistoryPageSize] = useState<number>(50);
  const [historyStats, setHistoryStats] = useState<ConnectionStatsResponse | null>(null);
  const [loadingHistory, setLoadingHistory] = useState<boolean>(false);
  const [clearingHistory, setClearingHistory] = useState<boolean>(false);
  const [timePreset, setTimePreset] = useState<TimePreset>('24h');
  const [customRange, setCustomRange] = useState<[Dayjs | null, Dayjs | null] | null>(null);
  const [histPort, setHistPort] = useState<number | null>(null);
  const [histInboundKind, setHistInboundKind] = useState<string | undefined>(undefined);
  const [histSourceIp, setHistSourceIp] = useState<string>('');
  const [histNetwork, setHistNetwork] = useState<string | undefined>(undefined);
  const [histSearch, setHistSearch] = useState<string>('');
  const [histSort, setHistSort] = useState<HistorySort>('closed_at_desc');
  const [detailRecord, setDetailRecord] = useState<ConnectionLogDto | null>(null);

  // Runtime logs
  const [logs, setLogs] = useState<string[]>([]);
  const [logLines, setLogLines] = useState<number>(150);
  const [logKeyword, setLogKeyword] = useState<string>('');
  const [loadingLogs, setLoadingLogs] = useState<boolean>(false);

  // Audit logs
  const [audits, setAudits] = useState<AuditLogRow[]>([]);
  const [auditKeyword, setAuditKeyword] = useState<string>('');
  const [auditResultFilter, setAuditResultFilter] = useState<string | undefined>();
  const [loadingAudits, setLoadingAudits] = useState<boolean>(false);

  const renderInboundKindTag = useCallback(
    (kind: string) => {
      if (kind === 'group') return <Tag color="blue">{t('logs.kindGroup')}</Tag>;
      if (kind === 'node') return <Tag color="cyan">{t('logs.kindNode')}</Tag>;
      return <Tag>{t('logs.kindOther')}</Tag>;
    },
    [t]
  );

  const renderInboundCell = useCallback(
    (port: number, kind: string, groupName: string | null) => (
      <Space size={4} wrap>
        <Tag className="sp-mono" style={{ marginInlineEnd: 0 }}>
          :{port}
        </Tag>
        {renderInboundKindTag(kind)}
        {groupName && (
          <Typography.Text style={{ fontSize: 12 }} ellipsis={{ tooltip: groupName }}>
            {groupName}
          </Typography.Text>
        )}
      </Space>
    ),
    [renderInboundKindTag]
  );

  useEffect(() => {
    const handleVisibility = () => setPageVisible(!document.hidden);
    document.addEventListener('visibilitychange', handleVisibility);
    return () => document.removeEventListener('visibilitychange', handleVisibility);
  }, []);

  const loadActiveConnections = useCallback(
    async (manual = false, signal?: AbortSignal) => {
      if (manual) setLoadingLive(true);
      try {
        const res = await api.getActiveConnections(
          {
            port: livePort ?? undefined,
            search: liveSearch.trim() || undefined,
          },
          manual ? undefined : { priority: 'low', signal }
        );
        if (signal?.aborted) return;
        setActiveData(res);
        setLiveError(null);
      } catch (e: unknown) {
        if (signal?.aborted || isAbortError(e)) return;
        const errMsg = e instanceof Error ? e.message : t('logs.loadLiveError');
        setLiveError(errMsg);
        if (manual) message.error(errMsg);
      } finally {
        if (manual) setLoadingLive(false);
      }
    },
    [livePort, liveSearch, message, t]
  );

  useEffect(() => {
    const shouldPoll =
      activeTab === 'connections' && connView === 'live' && !livePaused && pageVisible;
    if (!shouldPoll) return;

    const controller = new AbortController();
    let pollInFlight = false;

    const runPoll = async () => {
      if (pollInFlight || controller.signal.aborted) return;
      pollInFlight = true;
      try {
        await loadActiveConnections(false, controller.signal);
      } finally {
        pollInFlight = false;
      }
    };

    void runPoll();
    const timer = window.setInterval(() => {
      void runPoll();
    }, liveIntervalMs);
    return () => {
      window.clearInterval(timer);
      controller.abort();
    };
  }, [activeTab, connView, livePaused, pageVisible, liveIntervalMs, loadActiveConnections]);

  const handleCloseConnection = useCallback(
    async (connId: string) => {
      setClosingId(connId);
      try {
        await api.closeConnection(connId);
        message.success(t('logs.connClosed'));
        void loadActiveConnections(true);
      } catch (e: unknown) {
        if (e instanceof ApiClientError && e.status === 404) {
          message.info(t('logs.connAlreadyClosed'));
          void loadActiveConnections(true);
        } else {
          message.error(e instanceof Error ? e.message : t('logs.connCloseFail'));
        }
      } finally {
        setClosingId(null);
      }
    },
    [loadActiveConnections, message, t]
  );

  const handleCloseAllConnections = async () => {
    setClosingAll(true);
    try {
      await api.closeAllConnections();
      message.success(t('logs.allClosed'));
      void loadActiveConnections(true);
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('logs.allCloseFail'));
    } finally {
      setClosingAll(false);
    }
  };

  const buildHistoryFilters = useCallback(
    (overrides?: {
      preset?: TimePreset;
      range?: [Dayjs | null, Dayjs | null] | null;
      port?: number | null;
      inboundKind?: string | undefined;
      sourceIp?: string;
      network?: string | undefined;
      search?: string;
    }) => {
      const preset = overrides && 'preset' in overrides ? overrides.preset! : timePreset;
      const range = overrides && 'range' in overrides ? overrides.range : customRange;
      const port = overrides && 'port' in overrides ? overrides.port : histPort;
      const inboundKind =
        overrides && 'inboundKind' in overrides ? overrides.inboundKind : histInboundKind;
      const sourceIp = overrides && 'sourceIp' in overrides ? overrides.sourceIp! : histSourceIp;
      const network = overrides && 'network' in overrides ? overrides.network : histNetwork;
      const search = overrides && 'search' in overrides ? overrides.search! : histSearch;

      let from: string | undefined;
      let to: string | undefined;

      if (preset === 'custom' && range && range[0] && range[1]) {
        from = range[0].toISOString();
        to = range[1].toISOString();
      } else {
        const now = new Date();
        const hours = preset === '1h' ? 1 : preset === '6h' ? 6 : preset === '7d' ? 24 * 7 : 24;
        from = new Date(now.getTime() - hours * 3600_000).toISOString();
        to = now.toISOString();
      }

      return {
        from,
        to,
        inbound_port: port ?? undefined,
        inbound_kind: inboundKind || undefined,
        source_ip: sourceIp.trim() || undefined,
        network: network || undefined,
        search: search.trim() || undefined,
      };
    },
    [timePreset, customRange, histPort, histInboundKind, histSourceIp, histNetwork, histSearch]
  );

  const loadHistoryData = useCallback(
    async (
      page = historyPage,
      pageSize = historyPageSize,
      sort = histSort,
      filterOverrides?: Parameters<typeof buildHistoryFilters>[0]
    ) => {
      setLoadingHistory(true);
      try {
        const baseFilters = buildHistoryFilters(filterOverrides);
        const [histResp, statsResp] = await Promise.all([
          api.listConnectionHistory({
            ...baseFilters,
            sort,
            page,
            page_size: pageSize,
          }),
          api.getConnectionStats(baseFilters),
        ]);
        setHistoryItems(histResp.items);
        setHistoryTotal(histResp.total);
        setHistoryPage(histResp.page);
        setHistoryPageSize(histResp.page_size);
        setHistoryStats(statsResp);
      } catch (e: unknown) {
        message.error(e instanceof Error ? e.message : t('logs.loadHistoryError'));
      } finally {
        setLoadingHistory(false);
      }
    },
    [buildHistoryFilters, historyPage, historyPageSize, histSort, message, t]
  );

  useEffect(() => {
    if (activeTab === 'connections' && connView === 'history') {
      void loadHistoryData(1, historyPageSize, histSort);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeTab, connView]);

  const handleClearHistory = async () => {
    setClearingHistory(true);
    try {
      const res = await api.clearConnectionHistory();
      message.success(
        t('logs.historyCleared', { count: res.deleted_rows.toLocaleString() })
      );
      void loadHistoryData(1, historyPageSize, histSort);
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('logs.historyClearFail'));
    } finally {
      setClearingHistory(false);
    }
  };

  const handleResetHistoryFilters = () => {
    setTimePreset('24h');
    setCustomRange(null);
    setHistPort(null);
    setHistInboundKind(undefined);
    setHistSourceIp('');
    setHistNetwork(undefined);
    setHistSearch('');
    setHistSort('closed_at_desc');
    void loadHistoryData(1, historyPageSize, 'closed_at_desc', {
      preset: '24h',
      range: null,
      port: null,
      inboundKind: undefined,
      sourceIp: '',
      network: undefined,
      search: '',
    });
  };

  const loadRuntimeLogs = useCallback(
    async (lines = logLines) => {
      setLoadingLogs(true);
      try {
        const lg = await api.getLogs(lines);
        setLogs(lg.mihomo_lines.toReversed());
      } catch (e: unknown) {
        message.error(e instanceof Error ? e.message : t('logs.loadRuntimeError'));
      } finally {
        setLoadingLogs(false);
      }
    },
    [logLines, message, t]
  );

  const loadAuditLogs = useCallback(async () => {
    setLoadingAudits(true);
    try {
      const au = await api.getAuditLogs();
      setAudits(au);
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('logs.loadAuditError'));
    } finally {
      setLoadingAudits(false);
    }
  }, [message, t]);

  useEffect(() => {
    if (activeTab === 'runtime') {
      void loadRuntimeLogs(logLines);
    }
  }, [activeTab, loadRuntimeLogs, logLines]);

  useEffect(() => {
    if (activeTab === 'audit') {
      void loadAuditLogs();
    }
  }, [activeTab, loadAuditLogs]);

  const filteredLogs = useMemo(() => {
    const kw = logKeyword.trim().toLowerCase();
    if (!kw) return logs;
    return logs.filter((line) => line.toLowerCase().includes(kw));
  }, [logs, logKeyword]);

  const auditResultOptions = useMemo(() => {
    const known = ['success', 'accepted', 'warning', 'failed'];
    const all = Array.from(new Set([...known, ...audits.map((a) => a.result).filter(Boolean)]));
    return all.map((v) => ({ value: v, label: v }));
  }, [audits]);

  const filteredAudits = useMemo(() => {
    const kw = auditKeyword.trim().toLowerCase();
    return audits.filter((row) => {
      if (auditResultFilter && row.result !== auditResultFilter) return false;
      if (!kw) return true;
      return (
        row.actor.toLowerCase().includes(kw) ||
        row.action.toLowerCase().includes(kw) ||
        row.summary_redacted.toLowerCase().includes(kw) ||
        (row.target_type && row.target_type.toLowerCase().includes(kw))
      );
    });
  }, [audits, auditKeyword, auditResultFilter]);

  const handleRefreshCurrent = () => {
    if (activeTab === 'connections') {
      if (connView === 'live') {
        void loadActiveConnections(true);
      } else {
        void loadHistoryData(historyPage, historyPageSize, histSort);
      }
    } else if (activeTab === 'runtime') {
      void loadRuntimeLogs(logLines);
    } else {
      void loadAuditLogs();
    }
  };

  const isCurrentLoading =
    activeTab === 'connections'
      ? connView === 'live'
        ? loadingLive
        : loadingHistory
      : activeTab === 'runtime'
      ? loadingLogs
      : loadingAudits;

  const liveColumns = useMemo(
    () => [
      {
        title: t('logs.colSource'),
        key: 'source',
        width: 155,
        render: (_: unknown, r: ActiveConnectionDto) => (
          <Typography.Text code style={{ fontSize: 12 }}>
            {r.source_ip}:{r.source_port}
          </Typography.Text>
        ),
      },
      {
        title: t('logs.colInbound'),
        key: 'inbound',
        width: 195,
        render: (_: unknown, r: ActiveConnectionDto) =>
          renderInboundCell(r.inbound_port, r.inbound_kind, r.group_name),
      },
      {
        title: t('logs.colTarget'),
        key: 'target',
        width: 245,
        render: (_: unknown, r: ActiveConnectionDto) =>
          renderTargetCell(r.target_host, r.target_port, r.target_ip),
      },
      {
        title: t('logs.colProtocol'),
        key: 'protocol',
        width: 115,
        render: (_: unknown, r: ActiveConnectionDto) => (
          <div style={{ lineHeight: 1.35 }}>
            <Tag color={r.network.toLowerCase() === 'udp' ? 'purple' : 'default'}>
              {r.network.toUpperCase()}
            </Tag>
            {r.inbound_type && (
              <div>
                <Typography.Text type="secondary" style={{ fontSize: 11 }}>
                  {r.inbound_type}
                </Typography.Text>
              </div>
            )}
          </div>
        ),
      },
      {
        title: t('logs.colExitNode'),
        key: 'exit_node',
        width: 195,
        render: (_: unknown, r: ActiveConnectionDto) =>
          renderExitNodeCell(r.node_display_name, r.node_mihomo_name, r.subscription_name),
      },
      {
        title: t('logs.colSpeed'),
        key: 'speed',
        width: 125,
        sorter: (a: ActiveConnectionDto, b: ActiveConnectionDto) =>
          a.download_speed_bps + a.upload_speed_bps - (b.download_speed_bps + b.upload_speed_bps),
        render: (_: unknown, r: ActiveConnectionDto) => (
          <div style={{ fontSize: 12, lineHeight: 1.4, fontVariantNumeric: 'tabular-nums' }}>
            <div style={{ color: 'var(--sp-accent)' }}>↑ {formatSpeed(r.upload_speed_bps)}</div>
            <div style={{ color: 'var(--sp-success)' }}>↓ {formatSpeed(r.download_speed_bps)}</div>
          </div>
        ),
      },
      {
        title: t('logs.colTraffic'),
        key: 'traffic',
        width: 115,
        sorter: (a: ActiveConnectionDto, b: ActiveConnectionDto) =>
          a.download_bytes + a.upload_bytes - (b.download_bytes + b.upload_bytes),
        render: (_: unknown, r: ActiveConnectionDto) => (
          <div style={{ fontSize: 12, lineHeight: 1.4, fontVariantNumeric: 'tabular-nums' }}>
            <div>↑ {formatBytes(r.upload_bytes)}</div>
            <div>↓ {formatBytes(r.download_bytes)}</div>
          </div>
        ),
      },
      {
        title: t('logs.colDuration'),
        dataIndex: 'duration_ms',
        width: 90,
        sorter: (a: ActiveConnectionDto, b: ActiveConnectionDto) => a.duration_ms - b.duration_ms,
        render: (ms: number) => (
          <span style={{ fontVariantNumeric: 'tabular-nums' }}>{formatDuration(ms)}</span>
        ),
      },
      {
        title: t('common.actions'),
        key: 'action',
        width: 76,
        fixed: 'right' as const,
        render: (_: unknown, r: ActiveConnectionDto) => (
          <Popconfirm
            title={t('logs.confirmCloseOne')}
            onConfirm={() => void handleCloseConnection(r.id)}
          >
            <Button
              type="link"
              danger
              size="small"
              loading={closingId === r.id}
              style={{ padding: 0 }}
            >
              {t('logs.btnCloseOne')}
            </Button>
          </Popconfirm>
        ),
      },
    ],
    [closingId, handleCloseConnection, renderInboundCell, t]
  );

  const historyColumns = useMemo(
    () => [
      {
        title: t('logs.colClosedAt'),
        dataIndex: 'closed_at',
        width: 155,
        render: (v: string) => (
          <time dateTime={v} style={{ fontSize: 12, fontVariantNumeric: 'tabular-nums' }}>
            {formatDateTime(v)}
          </time>
        ),
      },
      {
        title: t('logs.colDuration'),
        dataIndex: 'duration_ms',
        width: 85,
        render: (ms: number) => (
          <span style={{ fontSize: 12, fontVariantNumeric: 'tabular-nums' }}>
            {formatDuration(ms)}
          </span>
        ),
      },
      {
        title: t('logs.colSource'),
        key: 'source',
        width: 150,
        render: (_: unknown, r: ConnectionLogDto) => (
          <Typography.Text code style={{ fontSize: 12 }}>
            {r.source_ip}:{r.source_port}
          </Typography.Text>
        ),
      },
      {
        title: t('logs.colInbound'),
        key: 'inbound',
        width: 190,
        render: (_: unknown, r: ConnectionLogDto) =>
          renderInboundCell(r.inbound_port, r.inbound_kind, r.group_name),
      },
      {
        title: t('logs.colTarget'),
        key: 'target',
        width: 245,
        render: (_: unknown, r: ConnectionLogDto) =>
          renderTargetCell(r.target_host, r.target_port, r.target_ip),
      },
      {
        title: t('logs.colExitNode'),
        key: 'exit_node',
        width: 190,
        render: (_: unknown, r: ConnectionLogDto) =>
          renderExitNodeCell(r.node_display_name, r.node_mihomo_name, r.subscription_name),
      },
      {
        title: t('logs.colProtocol'),
        key: 'protocol',
        width: 110,
        render: (_: unknown, r: ConnectionLogDto) => (
          <div style={{ lineHeight: 1.35 }}>
            <Tag color={r.network.toLowerCase() === 'udp' ? 'purple' : 'default'}>
              {r.network.toUpperCase()}
            </Tag>
            {r.inbound_type && (
              <div>
                <Typography.Text type="secondary" style={{ fontSize: 11 }}>
                  {r.inbound_type}
                </Typography.Text>
              </div>
            )}
          </div>
        ),
      },
      {
        title: t('logs.colUpDown'),
        key: 'traffic',
        width: 115,
        render: (_: unknown, r: ConnectionLogDto) => (
          <div style={{ fontSize: 12, lineHeight: 1.4, fontVariantNumeric: 'tabular-nums' }}>
            <div>↑ {formatBytes(r.upload_bytes)}</div>
            <div>↓ {formatBytes(r.download_bytes)}</div>
          </div>
        ),
      },
      {
        title: t('common.actions'),
        key: 'action',
        width: 80,
        fixed: 'right' as const,
        render: (_: unknown, r: ConnectionLogDto) => (
          <Button
            type="link"
            size="small"
            icon={<EyeOutlined />}
            style={{ padding: 0 }}
            onClick={() => setDetailRecord(r)}
          >
            {t('common.detail')}
          </Button>
        ),
      },
    ],
    [renderInboundCell, t]
  );

  return (
    <Card
      className="sp-card"
      title={t('logs.cardTitle')}
      extra={
        <Button icon={<ReloadOutlined />} loading={isCurrentLoading} onClick={handleRefreshCurrent}>
          {t('logs.refreshCurrent')}
        </Button>
      }
    >
      <Tabs
        activeKey={activeTab}
        onChange={setActiveTab}
        items={[
          {
            key: 'connections',
            label: t('logs.tabConnections'),
            children: (
              <Space direction="vertical" size="middle" style={{ width: '100%' }}>
                <div
                  style={{
                    display: 'flex',
                    alignItems: 'center',
                    justifyContent: 'space-between',
                    flexWrap: 'wrap',
                    gap: 12,
                  }}
                >
                  <Segmented
                    value={connView}
                    onChange={(val) => setConnView(val as 'live' | 'history')}
                    options={[
                      {
                        label: t('logs.viewLive', {
                          count: activeData ? ` (${activeData.active_count})` : '',
                        }),
                        value: 'live',
                      },
                      { label: t('logs.viewHistory'), value: 'history' },
                    ]}
                  />
                  {connView === 'live' && activeData && (
                    <Space size="small" wrap>
                      <Tag color={livePaused ? 'default' : pageVisible ? 'processing' : 'warning'}>
                        {livePaused
                          ? t('logs.pollPaused')
                          : pageVisible
                          ? t('logs.pollActive', { sec: liveIntervalMs / 1000 })
                          : t('logs.pollBackground')}
                      </Tag>
                      <Typography.Text type="secondary" style={{ fontSize: 12 }}>
                        {t('logs.sampledAt')}
                        <time dateTime={activeData.collected_at}>
                          {formatDateTime(activeData.collected_at)}
                        </time>
                      </Typography.Text>
                    </Space>
                  )}
                </div>

                {connView === 'live' ? (
                  <Space direction="vertical" size="middle" style={{ width: '100%' }}>
                    {liveError && <Alert type="error" showIcon message={liveError} />}

                    {activeData && !activeData.mihomo_available && (
                      <Alert
                        type="warning"
                        showIcon
                        message={t('logs.mihomoUnavailableTitle')}
                        description={t('logs.mihomoUnavailableDesc')}
                      />
                    )}

                    {activeData && activeData.dropped_log_count > 0 && (
                      <Alert
                        type="warning"
                        showIcon
                        message={t('logs.droppedAlert', {
                          count: activeData.dropped_log_count.toLocaleString(),
                        })}
                      />
                    )}

                    {activeData && !activeData.collector_enabled && (
                      <Alert type="info" showIcon message={t('logs.collectorDisabledLive')} />
                    )}

                    <Row gutter={[12, 12]}>
                      <Col xs={12} sm={8} lg={4}>
                        <Card size="small" styles={{ body: { padding: '10px 14px' } }}>
                          <Statistic
                            title={t('logs.statActiveCount')}
                            value={activeData?.active_count ?? 0}
                            valueStyle={{ fontSize: 18 }}
                          />
                        </Card>
                      </Col>
                      <Col xs={12} sm={8} lg={5}>
                        <Card size="small" styles={{ body: { padding: '10px 14px' } }}>
                          <Statistic
                            title={t('logs.statUploadSpeed')}
                            value={formatSpeed(activeData?.upload_speed_bps ?? 0)}
                            prefix={<ArrowUpOutlined />}
                            valueStyle={{
                              fontSize: 18,
                              color: 'var(--sp-accent)',
                              fontVariantNumeric: 'tabular-nums',
                            }}
                          />
                        </Card>
                      </Col>
                      <Col xs={12} sm={8} lg={5}>
                        <Card size="small" styles={{ body: { padding: '10px 14px' } }}>
                          <Statistic
                            title={t('logs.statDownloadSpeed')}
                            value={formatSpeed(activeData?.download_speed_bps ?? 0)}
                            prefix={<ArrowDownOutlined />}
                            valueStyle={{
                              fontSize: 18,
                              color: 'var(--sp-success)',
                              fontVariantNumeric: 'tabular-nums',
                            }}
                          />
                        </Card>
                      </Col>
                      <Col xs={12} sm={12} lg={6}>
                        <Card size="small" styles={{ body: { padding: '10px 14px' } }}>
                          <Statistic
                            title={t('logs.statTotalTraffic')}
                            value={`${formatBytes(activeData?.upload_total_bytes ?? 0)} / ${formatBytes(
                              activeData?.download_total_bytes ?? 0
                            )}`}
                            valueStyle={{ fontSize: 16 }}
                          />
                        </Card>
                      </Col>
                      <Col xs={12} sm={12} lg={4}>
                        <Card size="small" styles={{ body: { padding: '10px 14px' } }}>
                          <Statistic
                            title={t('logs.statMemory')}
                            value={formatBytes(activeData?.mihomo_memory_bytes ?? 0)}
                            valueStyle={{ fontSize: 18 }}
                          />
                        </Card>
                      </Col>
                    </Row>

                    <search aria-label={t('logs.viewLive', { count: '' })}>
                      <Space wrap>
                        <Button
                          icon={livePaused ? <PlayCircleOutlined /> : <PauseCircleOutlined />}
                          type={livePaused ? 'primary' : 'default'}
                          onClick={() => setLivePaused((prev) => !prev)}
                        >
                          {livePaused ? t('logs.btnResume') : t('logs.btnPause')}
                        </Button>
                        <Select
                          value={liveIntervalMs}
                          style={{ width: 105 }}
                          onChange={(v) => setLiveIntervalMs(v)}
                          options={[
                            { value: 1000, label: t('logs.everySec', { s: 1 }) },
                            { value: 2000, label: t('logs.everySec', { s: 2 }) },
                            { value: 5000, label: t('logs.everySec', { s: 5 }) },
                          ]}
                        />
                        <InputNumber
                          min={1}
                          max={65535}
                          placeholder={t('logs.placeholderPort')}
                          style={{ width: 115 }}
                          value={livePort}
                          onChange={(v) => setLivePort(typeof v === 'number' ? v : null)}
                        />
                        <Input
                          allowClear
                          placeholder={t('logs.placeholderLiveSearch')}
                          enterKeyHint="search"
                          prefix={<SearchOutlined />}
                          style={{ width: 265 }}
                          value={liveSearch}
                          onChange={(e) => setLiveSearch(e.target.value)}
                        />
                        <Button
                          icon={<ReloadOutlined />}
                          loading={loadingLive}
                          onClick={() => void loadActiveConnections(true)}
                        >
                          {t('common.refresh')}
                        </Button>
                        <Popconfirm
                          title={t('logs.confirmCloseAllTitle')}
                          description={t('logs.confirmCloseAllDesc')}
                          disabled={!activeData || activeData.active_count === 0}
                          onConfirm={() => void handleCloseAllConnections()}
                        >
                          <Button
                            danger
                            icon={<DisconnectOutlined />}
                            loading={closingAll}
                            disabled={!activeData || activeData.active_count === 0}
                          >
                            {t('logs.btnCloseAll')}
                          </Button>
                        </Popconfirm>
                      </Space>
                    </search>

                    <Table<ActiveConnectionDto>
                      rowKey="id"
                      size="small"
                      loading={loadingLive && !activeData}
                      dataSource={activeData?.items ?? []}
                      columns={liveColumns}
                      scroll={{ x: 1220 }}
                      locale={{ emptyText: t('logs.liveEmpty') }}
                      pagination={{
                        defaultPageSize: 50,
                        showSizeChanger: true,
                        pageSizeOptions: ['20', '50', '100', '200'],
                        showTotal: (tot) => t('logs.liveTotal', { count: tot }),
                      }}
                    />
                  </Space>
                ) : (
                  <Space direction="vertical" size="middle" style={{ width: '100%' }}>
                    {historyStats && !historyStats.collector_enabled && (
                      <Alert
                        type="info"
                        showIcon
                        message={t('logs.collectorDisabledHistTitle')}
                        description={t('logs.collectorDisabledHistDesc')}
                      />
                    )}

                    {historyStats && historyStats.dropped_log_count > 0 && (
                      <Alert
                        type="warning"
                        showIcon
                        message={t('logs.droppedHistAlert', {
                          count: historyStats.dropped_log_count.toLocaleString(),
                        })}
                      />
                    )}

                    <Card size="small" styles={{ body: { padding: '10px 14px' } }}>
                      <Row gutter={[12, 8]}>
                        <Col xs={12} sm={8} lg={4}>
                          <Statistic
                            title={t('logs.statFilteredConns')}
                            value={historyStats?.total_connections ?? 0}
                            valueStyle={{ fontSize: 17 }}
                          />
                        </Col>
                        <Col xs={12} sm={8} lg={4}>
                          <Statistic
                            title={t('logs.statFilteredUp')}
                            value={formatBytes(historyStats?.total_upload_bytes ?? 0)}
                            valueStyle={{
                              fontSize: 17,
                              color: 'var(--sp-accent)',
                              fontVariantNumeric: 'tabular-nums',
                            }}
                          />
                        </Col>
                        <Col xs={12} sm={8} lg={4}>
                          <Statistic
                            title={t('logs.statFilteredDown')}
                            value={formatBytes(historyStats?.total_download_bytes ?? 0)}
                            valueStyle={{
                              fontSize: 17,
                              color: 'var(--sp-success)',
                              fontVariantNumeric: 'tabular-nums',
                            }}
                          />
                        </Col>
                        <Col xs={12} sm={8} lg={4}>
                          <Statistic
                            title={t('logs.statUniqueIps')}
                            value={historyStats?.unique_source_ips ?? 0}
                            valueStyle={{ fontSize: 17 }}
                          />
                        </Col>
                        <Col xs={12} sm={8} lg={4}>
                          <Statistic
                            title={t('logs.statDbRows')}
                            value={`${(historyStats?.db_total_rows ?? 0).toLocaleString()} / ${(
                              historyStats?.max_rows ?? 500000
                            ).toLocaleString()}`}
                            valueStyle={{ fontSize: 15 }}
                          />
                        </Col>
                        <Col xs={12} sm={8} lg={4}>
                          <Statistic
                            title={t('logs.statDbSize')}
                            value={formatBytes(historyStats?.db_file_size_bytes ?? 0)}
                            valueStyle={{ fontSize: 17 }}
                          />
                        </Col>
                      </Row>

                      {historyStats && (
                        <div
                          style={{
                            marginTop: 10,
                            paddingTop: 8,
                            borderTop: '1px solid var(--sp-border)',
                            display: 'flex',
                            flexWrap: 'wrap',
                            gap: 8,
                            alignItems: 'center',
                            fontSize: 12,
                          }}
                        >
                          <Tag color="blue" style={{ marginInlineEnd: 0 }}>
                            {t('logs.retentionTag', {
                              days: historyStats.retention_days,
                              max: historyStats.max_rows.toLocaleString(),
                            })}
                          </Tag>
                          {historyStats.top_sources.length > 0 && (
                            <Space size={4} wrap>
                              <Typography.Text type="secondary">{t('logs.topSources')}</Typography.Text>
                              {historyStats.top_sources.slice(0, 3).map((s) => (
                                <button
                                  key={s.source_ip}
                                  type="button"
                                  className="app-tag-button"
                                  onClick={() => {
                                    setHistSourceIp(s.source_ip);
                                    void loadHistoryData(1, historyPageSize, histSort, {
                                      sourceIp: s.source_ip,
                                    });
                                  }}
                                >
                                  {s.source_ip} ({t('logs.hits', { count: s.connections })} ·{' '}
                                  {formatBytes(s.upload_bytes + s.download_bytes)})
                                </button>
                              ))}
                            </Space>
                          )}
                          {historyStats.top_ports.length > 0 && (
                            <Space size={4} wrap>
                              <Typography.Text type="secondary">{t('logs.topPorts')}</Typography.Text>
                              {historyStats.top_ports.slice(0, 3).map((p) => (
                                <button
                                  key={p.inbound_port}
                                  type="button"
                                  className={`app-tag-button ${
                                    p.inbound_kind === 'group'
                                      ? 'app-tag-button--geekblue'
                                      : 'app-tag-button--cyan'
                                  }`}
                                  onClick={() => {
                                    setHistPort(p.inbound_port);
                                    void loadHistoryData(1, historyPageSize, histSort, {
                                      port: p.inbound_port,
                                    });
                                  }}
                                >
                                  :{p.inbound_port} {p.label} (
                                  {t('logs.hits', { count: p.connections })} ·{' '}
                                  {formatBytes(p.upload_bytes + p.download_bytes)})
                                </button>
                              ))}
                            </Space>
                          )}
                        </div>
                      )}
                    </Card>

                    <search aria-label={t('logs.viewHistory')}>
                      <Space wrap>
                        <Select<TimePreset>
                          value={timePreset}
                          style={{ width: 130 }}
                          onChange={(v) => {
                            setTimePreset(v);
                            if (v !== 'custom') {
                              setCustomRange(null);
                              void loadHistoryData(1, historyPageSize, histSort, {
                                preset: v,
                                range: null,
                              });
                            }
                          }}
                          options={[
                            { value: '1h', label: t('logs.preset1h') },
                            { value: '6h', label: t('logs.preset6h') },
                            { value: '24h', label: t('logs.preset24h') },
                            { value: '7d', label: t('logs.preset7d') },
                            { value: 'custom', label: t('logs.presetCustom') },
                          ]}
                        />
                        <RangePicker
                          showTime
                          value={customRange}
                          placeholder={[t('logs.rangeStart'), t('logs.rangeEnd')]}
                          onChange={(vals) => {
                            if (vals && vals[0] && vals[1]) {
                              setTimePreset('custom');
                              setCustomRange([vals[0], vals[1]]);
                              void loadHistoryData(1, historyPageSize, histSort, {
                                preset: 'custom',
                                range: [vals[0], vals[1]],
                              });
                            } else {
                              setCustomRange(null);
                              setTimePreset('24h');
                              void loadHistoryData(1, historyPageSize, histSort, {
                                preset: '24h',
                                range: null,
                              });
                            }
                          }}
                        />
                        <InputNumber
                          min={1}
                          max={65535}
                          placeholder={t('logs.placeholderPort')}
                          style={{ width: 110 }}
                          value={histPort}
                          onChange={(v) => setHistPort(typeof v === 'number' ? v : null)}
                        />
                        <Select
                          allowClear
                          placeholder={t('logs.placeholderKind')}
                          style={{ width: 120 }}
                          value={histInboundKind}
                          onChange={(v) => {
                            setHistInboundKind(v);
                            void loadHistoryData(1, historyPageSize, histSort, { inboundKind: v });
                          }}
                          options={[
                            { value: 'group', label: t('logs.kindGroupPort') },
                            { value: 'node', label: t('logs.kindNodePort') },
                          ]}
                        />
                        <Input
                          allowClear
                          placeholder={t('logs.placeholderSourceIp')}
                          enterKeyHint="search"
                          style={{ width: 140 }}
                          value={histSourceIp}
                          onChange={(e) => setHistSourceIp(e.target.value)}
                          onPressEnter={(e) => {
                            if (e.nativeEvent.isComposing || e.keyCode === 229) return;
                            void loadHistoryData(1, historyPageSize, histSort);
                          }}
                        />
                        <Select
                          allowClear
                          placeholder={t('logs.colProtocol')}
                          style={{ width: 96 }}
                          value={histNetwork}
                          onChange={(v) => {
                            setHistNetwork(v);
                            void loadHistoryData(1, historyPageSize, histSort, { network: v });
                          }}
                          options={[
                            { value: 'tcp', label: 'TCP' },
                            { value: 'udp', label: 'UDP' },
                          ]}
                        />
                        <Input
                          allowClear
                          placeholder={t('logs.placeholderHistSearch')}
                          enterKeyHint="search"
                          prefix={<SearchOutlined />}
                          style={{ width: 235 }}
                          value={histSearch}
                          onChange={(e) => setHistSearch(e.target.value)}
                          onPressEnter={(e) => {
                            if (e.nativeEvent.isComposing || e.keyCode === 229) return;
                            void loadHistoryData(1, historyPageSize, histSort);
                          }}
                        />
                        <Select<HistorySort>
                          value={histSort}
                          style={{ width: 145 }}
                          onChange={(v) => {
                            setHistSort(v);
                            void loadHistoryData(1, historyPageSize, v);
                          }}
                          options={[
                            { value: 'closed_at_desc', label: t('logs.sortClosedDesc') },
                            { value: 'download_desc', label: t('logs.sortDownloadDesc') },
                            { value: 'upload_desc', label: t('logs.sortUploadDesc') },
                            { value: 'duration_desc', label: t('logs.sortDurationDesc') },
                          ]}
                        />
                        <Button
                          type="primary"
                          icon={<SearchOutlined />}
                          loading={loadingHistory}
                          onClick={() => void loadHistoryData(1, historyPageSize, histSort)}
                        >
                          {t('logs.btnQuery')}
                        </Button>
                        <Button onClick={handleResetHistoryFilters}>{t('common.reset')}</Button>
                        <Popconfirm
                          title={t('logs.confirmClearHistTitle')}
                          description={t('logs.confirmClearHistDesc')}
                          onConfirm={() => void handleClearHistory()}
                        >
                          <Button danger icon={<DeleteOutlined />} loading={clearingHistory}>
                            {t('logs.btnClearHist')}
                          </Button>
                        </Popconfirm>
                      </Space>
                    </search>

                    <Table<ConnectionLogDto>
                      rowKey="id"
                      size="small"
                      loading={loadingHistory}
                      dataSource={historyItems}
                      columns={historyColumns}
                      scroll={{ x: 1220 }}
                      locale={{ emptyText: t('logs.historyEmpty') }}
                      pagination={{
                        current: historyPage,
                        pageSize: historyPageSize,
                        total: historyTotal,
                        showSizeChanger: true,
                        pageSizeOptions: ['20', '50', '100', '200'],
                        showTotal: (tot) =>
                          t('logs.historyTotal', { count: tot.toLocaleString() }),
                        onChange: (p, ps) => {
                          void loadHistoryData(p, ps, histSort);
                        },
                      }}
                    />

                    <Typography.Text type="secondary" style={{ fontSize: 12 }}>
                      {t('logs.historyFootnote')}
                    </Typography.Text>
                  </Space>
                )}

                <Modal
                  title={t('logs.detailTitle')}
                  open={Boolean(detailRecord)}
                  onCancel={() => setDetailRecord(null)}
                  footer={null}
                  width={720}
                >
                  {detailRecord && (
                    <Descriptions bordered size="small" column={2}>
                      <Descriptions.Item label={t('logs.descConnId')} span={2}>
                        <Typography.Text copyable code>
                          {detailRecord.conn_id}
                        </Typography.Text>
                      </Descriptions.Item>
                      <Descriptions.Item label={t('logs.descStartedAt')}>
                        <time dateTime={detailRecord.started_at}>
                          {formatDateTime(detailRecord.started_at)}
                        </time>
                      </Descriptions.Item>
                      <Descriptions.Item label={t('logs.descClosedAt')}>
                        <time dateTime={detailRecord.closed_at}>
                          {formatDateTime(detailRecord.closed_at)}
                        </time>
                      </Descriptions.Item>
                      <Descriptions.Item label={t('logs.descDuration')}>
                        {formatDuration(detailRecord.duration_ms)} (
                        {detailRecord.duration_ms.toLocaleString()} ms)
                      </Descriptions.Item>
                      <Descriptions.Item label={t('logs.descRecordId')}>
                        #{detailRecord.id}
                      </Descriptions.Item>
                      <Descriptions.Item label={t('logs.descSourceAddr')}>
                        <code>
                          {detailRecord.source_ip}:{detailRecord.source_port}
                        </code>
                      </Descriptions.Item>
                      <Descriptions.Item label={t('logs.descInbound')}>
                        {renderInboundCell(
                          detailRecord.inbound_port,
                          detailRecord.inbound_kind,
                          detailRecord.group_name
                        )}
                      </Descriptions.Item>
                      <Descriptions.Item label={t('logs.descNetType')}>
                        <Space size={4}>
                          <Tag
                            color={detailRecord.network.toLowerCase() === 'udp' ? 'purple' : 'default'}
                          >
                            {detailRecord.network.toUpperCase()}
                          </Tag>
                          <span>{detailRecord.inbound_type || '-'}</span>
                        </Space>
                      </Descriptions.Item>
                      <Descriptions.Item label={t('logs.descTargetAddr')}>
                        <code>
                          {detailRecord.target_host}:{detailRecord.target_port}
                        </code>
                      </Descriptions.Item>
                      <Descriptions.Item label={t('logs.descTargetIp')}>
                        <code>{detailRecord.target_ip || '-'}</code>
                      </Descriptions.Item>
                      <Descriptions.Item label={t('logs.descExitNode')}>
                        <Space size={4} wrap>
                          <span>
                            {detailRecord.node_display_name || detailRecord.node_mihomo_name}
                          </span>
                          {detailRecord.subscription_name && (
                            <Tag color="geekblue">{detailRecord.subscription_name}</Tag>
                          )}
                        </Space>
                      </Descriptions.Item>
                      <Descriptions.Item label={t('logs.descMihomoName')} span={2}>
                        <code>{detailRecord.node_mihomo_name || '-'}</code>
                      </Descriptions.Item>
                      <Descriptions.Item label={t('logs.descUpload')}>
                        {formatBytes(detailRecord.upload_bytes)} (
                        {detailRecord.upload_bytes.toLocaleString()} B)
                      </Descriptions.Item>
                      <Descriptions.Item label={t('logs.descDownload')}>
                        {formatBytes(detailRecord.download_bytes)} (
                        {detailRecord.download_bytes.toLocaleString()} B)
                      </Descriptions.Item>
                      <Descriptions.Item label={t('logs.descChains')} span={2}>
                        {detailRecord.chains.length > 0 ? (
                          <Space size={[4, 4]} wrap>
                            {detailRecord.chains.map((hop, idx) => (
                              <React.Fragment key={`${hop}-${idx}`}>
                                <Tag>{hop}</Tag>
                                {idx < detailRecord.chains.length - 1 && (
                                  <Typography.Text type="secondary">→</Typography.Text>
                                )}
                              </React.Fragment>
                            ))}
                          </Space>
                        ) : (
                          '-'
                        )}
                      </Descriptions.Item>
                    </Descriptions>
                  )}
                </Modal>
              </Space>
            ),
          },
          {
            key: 'runtime',
            label: t('logs.tabRuntime'),
            children: (
              <Space direction="vertical" size="middle" style={{ width: '100%' }}>
                <search aria-label={t('logs.tabRuntime')}>
                  <Space wrap>
                    <span>{t('logs.runtimeLinesLabel')}</span>
                    <Select
                      value={logLines}
                      style={{ width: 130 }}
                      onChange={(v) => setLogLines(v)}
                      options={[
                        { value: 100, label: t('logs.lastLines', { n: 100 }) },
                        { value: 150, label: t('logs.lastLines', { n: 150 }) },
                        { value: 300, label: t('logs.lastLines', { n: 300 }) },
                        { value: 500, label: t('logs.lastLines', { n: 500 }) },
                      ]}
                    />
                    <Input
                      allowClear
                      placeholder={t('logs.runtimeFilterPlaceholder')}
                      enterKeyHint="search"
                      prefix={<SearchOutlined />}
                      style={{ width: 260 }}
                      value={logKeyword}
                      onChange={(e) => setLogKeyword(e.target.value)}
                    />
                    <Button
                      icon={<ReloadOutlined />}
                      loading={loadingLogs}
                      onClick={() => void loadRuntimeLogs(logLines)}
                    >
                      {t('logs.runtimeRefresh')}
                    </Button>
                    <Typography.Text type="secondary">
                      {t('logs.runtimeCount', { shown: filteredLogs.length, total: logs.length })}
                    </Typography.Text>
                  </Space>
                </search>
                <pre
                  className="app-dark-log"
                  tabIndex={0}
                  role="region"
                  aria-label={t('logs.tabRuntime')}
                >
                  <code>
                    {filteredLogs.length
                      ? filteredLogs.join('\n')
                      : logs.length
                      ? t('logs.runtimeNoMatch')
                      : t('logs.runtimeEmpty')}
                  </code>
                </pre>
              </Space>
            ),
          },
          {
            key: 'audit',
            label: t('logs.tabAudit'),
            children: (
              <Space direction="vertical" size="middle" style={{ width: '100%' }}>
                <search aria-label={t('logs.tabAudit')}>
                  <Space wrap>
                    <Input
                      allowClear
                      placeholder={t('logs.auditSearchPlaceholder')}
                      enterKeyHint="search"
                      prefix={<SearchOutlined />}
                      style={{ width: 280 }}
                      value={auditKeyword}
                      onChange={(e) => setAuditKeyword(e.target.value)}
                    />
                    <Select
                      allowClear
                      placeholder={t('logs.auditFilterResult')}
                      style={{ width: 140 }}
                      value={auditResultFilter}
                      onChange={setAuditResultFilter}
                      options={auditResultOptions}
                    />
                    <Button
                      icon={<ReloadOutlined />}
                      loading={loadingAudits}
                      onClick={() => void loadAuditLogs()}
                    >
                      {t('logs.auditRefresh')}
                    </Button>
                  </Space>
                </search>
                <Table
                  rowKey="id"
                  loading={loadingAudits}
                  dataSource={filteredAudits}
                  size="small"
                  pagination={{ pageSize: 20 }}
                  columns={[
                    {
                      title: t('logs.colTime'),
                      dataIndex: 'created_at',
                      width: 155,
                      render: (v: string) => (
                        <time dateTime={v} className="sp-num">
                          {formatDateTime(v)}
                        </time>
                      ),
                    },
                    { title: t('logs.colActor'), dataIndex: 'actor', width: 100 },
                    {
                      title: t('logs.colAction'),
                      dataIndex: 'action',
                      width: 185,
                      render: (a: string) => <Tag>{a}</Tag>,
                    },
                    {
                      title: t('logs.colResult'),
                      dataIndex: 'result',
                      width: 90,
                      render: (r: string) => (
                        <Tag color={r === 'failed' ? 'red' : r === 'warning' ? 'orange' : 'green'}>
                          {r}
                        </Tag>
                      ),
                    },
                    { title: t('logs.colSummary'), dataIndex: 'summary_redacted', ellipsis: true },
                  ]}
                />
              </Space>
            ),
          },
        ]}
      />
    </Card>
  );
};

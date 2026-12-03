import React, { useEffect, useState, useCallback, useMemo, useRef } from 'react';
import {
  Card,
  Table,
  Space,
  Select,
  Input,
  Tag,
  Switch,
  Button,
  Dropdown,
  Drawer,
  Descriptions,
  Timeline,
  Popconfirm,
  Tooltip,
  App as AntdApp,
} from 'antd';
import {
  ReloadOutlined,
  EyeOutlined,
  ThunderboltOutlined,
  CopyOutlined,
  DownOutlined,
  WifiOutlined,
  ClearOutlined,
  SearchOutlined,
} from '@ant-design/icons';
import { useSearchParams } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { api } from '../api/client';
import { UdpBadge } from '../components/UdpBadge';
import { useAppData } from '../context/AppDataContext';
import type { NodeDto, NodeHistoryRow, RegionOptionDto } from '../types';
import { copyWithMessage } from '../utils/clipboard';
import { formatDateTime } from '../utils/format';
import { formatRegionDisplay, regionFlag } from '../utils/region';

const STATUS_COLORS: Record<string, string> = {
  ACTIVE: 'green',
  MISSING: 'orange',
  DELETED: 'default',
  INCOMPATIBLE: 'red',
  IDENTITY_AMBIGUOUS: 'purple',
};

function isAbortError(err: unknown): boolean {
  return (
    (err instanceof DOMException && err.name === 'AbortError') ||
    (err instanceof Error && err.name === 'AbortError')
  );
}

export const NodesPage: React.FC = () => {
  const { t } = useTranslation();
  const { message } = AntdApp.useApp();
  const { subscriptions: subs } = useAppData();
  const [searchParams, setSearchParams] = useSearchParams();

  const [nodes, setNodes] = useState<NodeDto[]>([]);
  const [total, setTotal] = useState(0);
  const [page, setPage] = useState<number>(() => Number(searchParams.get('page')) || 1);
  const [pageSize, setPageSize] = useState<number>(() => Number(searchParams.get('ps')) || 30);
  const [regions, setRegions] = useState<RegionOptionDto[]>([]);
  const [subFilter, setSubFilter] = useState<string | undefined>(() => searchParams.get('sub') || undefined);
  const [regionFilter, setRegionFilter] = useState<string | undefined>(() => searchParams.get('region') || undefined);
  const [protoFilter, setProtoFilter] = useState<string | undefined>(() => searchParams.get('proto') || undefined);
  const [udpFilter, setUdpFilter] = useState<string | undefined>(() => searchParams.get('udp') || undefined);
  const [statusFilter, setStatusFilter] = useState<string | undefined>(() => searchParams.get('status') || undefined);
  const [enabledFilter, setEnabledFilter] = useState<boolean | undefined>(() => {
    const raw = searchParams.get('enabled');
    return raw === 'true' ? true : raw === 'false' ? false : undefined;
  });
  const [sortOrder, setSortOrder] = useState<string>(() => searchParams.get('sort') || 'port_asc');
  const [searchInput, setSearchInput] = useState<string>(() => searchParams.get('q') || '');
  const [search, setSearch] = useState<string>(() => searchParams.get('q') || '');
  const [loading, setLoading] = useState(false);
  const [selectedRowKeys, setSelectedRowKeys] = useState<React.Key[]>([]);
  const [togglingIds, setTogglingIds] = useState<Record<string, boolean>>({});

  const [detailNode, setDetailNode] = useState<NodeDto | null>(null);
  const [history, setHistory] = useState<NodeHistoryRow[]>([]);
  const [checkingId, setCheckingId] = useState<string | null>(null);
  const [batchChecking, setBatchChecking] = useState(false);
  const [batchUdpChecking, setBatchUdpChecking] = useState(false);

  const abortRef = useRef<AbortController | null>(null);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      if (searchInput !== search) {
        setSearch(searchInput);
        setPage(1);
      }
    }, 300);
    return () => window.clearTimeout(timer);
  }, [searchInput, search]);

  useEffect(() => {
    const next = new URLSearchParams();
    if (subFilter) next.set('sub', subFilter);
    if (regionFilter) next.set('region', regionFilter);
    if (protoFilter) next.set('proto', protoFilter);
    if (udpFilter) next.set('udp', udpFilter);
    if (statusFilter) next.set('status', statusFilter);
    if (enabledFilter !== undefined) next.set('enabled', String(enabledFilter));
    if (sortOrder !== 'port_asc') next.set('sort', sortOrder);
    if (search) next.set('q', search);
    if (page > 1) next.set('page', String(page));
    if (pageSize !== 30) next.set('ps', String(pageSize));
    setSearchParams(next, { replace: true });
  }, [
    subFilter,
    regionFilter,
    protoFilter,
    udpFilter,
    statusFilter,
    enabledFilter,
    sortOrder,
    search,
    page,
    pageSize,
    setSearchParams,
  ]);

  const activeFilterCount = useMemo(
    () =>
      [
        subFilter,
        regionFilter,
        protoFilter,
        udpFilter,
        statusFilter,
        enabledFilter !== undefined ? 'enabled' : undefined,
        search,
      ].filter(Boolean).length,
    [subFilter, regionFilter, protoFilter, udpFilter, statusFilter, enabledFilter, search]
  );

  const loadRegions = useCallback(async () => {
    try {
      const list = await api.listNodeRegions(subFilter);
      setRegions(list);
    } catch {
      // ignore non-fatal region list error
    }
  }, [subFilter]);

  const loadNodes = useCallback(async () => {
    abortRef.current?.abort();
    const controller = new AbortController();
    abortRef.current = controller;

    setLoading(true);
    try {
      const res = await api.listNodes(
        {
          subscription_id: subFilter,
          protocol: protoFilter,
          region: regionFilter,
          udp: udpFilter,
          status: statusFilter,
          enabled: enabledFilter,
          sort: sortOrder,
          search: search || undefined,
          page,
          page_size: pageSize,
        },
        { signal: controller.signal }
      );
      if (controller.signal.aborted) return;
      setNodes(res.items);
      setTotal(res.total);
    } catch (e: unknown) {
      if (isAbortError(e)) return;
      message.error(e instanceof Error ? e.message : t('nodes.loadError'));
    } finally {
      if (!controller.signal.aborted) {
        setLoading(false);
      }
    }
  }, [
    subFilter,
    protoFilter,
    regionFilter,
    udpFilter,
    statusFilter,
    enabledFilter,
    sortOrder,
    search,
    page,
    pageSize,
    message,
    t,
  ]);

  useEffect(() => {
    void loadRegions();
  }, [loadRegions]);

  useEffect(() => {
    void loadNodes();
    return () => {
      abortRef.current?.abort();
    };
  }, [loadNodes]);

  const handleResetFilters = () => {
    setSubFilter(undefined);
    setRegionFilter(undefined);
    setProtoFilter(undefined);
    setUdpFilter(undefined);
    setStatusFilter(undefined);
    setEnabledFilter(undefined);
    setSortOrder('port_asc');
    setSearchInput('');
    setSearch('');
    setPage(1);
  };

  const handleToggle = async (node: NodeDto, enabled: boolean) => {
    setTogglingIds((prev) => ({ ...prev, [node.id]: true }));
    setNodes((prev) => prev.map((n) => (n.id === node.id ? { ...n, enabled } : n)));
    try {
      await api.patchNode(node.id, { enabled, apply_now: true });
      message.success(
        t('nodes.toggled', {
          name: node.display_name,
          state: enabled ? t('common.enabled') : t('common.disabled'),
        })
      );
    } catch (e: unknown) {
      setNodes((prev) => prev.map((n) => (n.id === node.id ? { ...n, enabled: !enabled } : n)));
      message.error(e instanceof Error ? e.message : t('nodes.toggleError'));
    } finally {
      setTogglingIds((prev) => {
        const next = { ...prev };
        delete next[node.id];
        return next;
      });
    }
  };

  const handleResolveAmbiguous = async (node: NodeDto, resolve_status: 'ACTIVE' | 'DELETED') => {
    try {
      await api.patchNode(node.id, { resolve_status, apply_now: true });
      message.success(
        resolve_status === 'ACTIVE'
          ? t('nodes.resolvedActive', { name: node.display_name })
          : t('nodes.resolvedDeleted', { name: node.display_name })
      );
      void loadNodes();
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('nodes.resolveError'));
    }
  };

  const handleBatch = async (enabled: boolean) => {
    if (!selectedRowKeys.length) return;
    try {
      await api.batchUpdateNodes(selectedRowKeys.map(String), enabled, true);
      message.success(
        t('nodes.batchDone', {
          action: enabled ? t('common.enabled') : t('common.disabled'),
          count: selectedRowKeys.length,
        })
      );
      setSelectedRowKeys([]);
      void loadNodes();
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('nodes.batchError'));
    }
  };

  const openDetail = async (node: NodeDto) => {
    setDetailNode(node);
    setHistory([]);
    try {
      const h = await api.getNodeHistory(node.id);
      setHistory(h);
    } catch {
      setHistory([]);
    }
  };

  const handleHealthCheck = async (node: NodeDto, checkEgress = true) => {
    setCheckingId(node.id);
    try {
      const res = await api.healthCheckNode(node.id, checkEgress);
      if (res.proxy_status === 'proxy_connectivity_ok') {
        const udpText = res.udp_ok === true ? 'UDP ✓' : res.udp_ok === false ? 'UDP ✗' : '';
        const extra = [
          udpText,
          res.egress_region ? t('nodes.checkRegion', { region: res.egress_region }) : '',
          res.egress_ip ? t('nodes.checkIp', { ip: res.egress_ip }) : '',
        ]
          .filter(Boolean)
          .join(', ');
        message.success(
          t('nodes.checkPass', {
            name: node.display_name,
            latency: res.latency_ms ?? 0,
            extra: extra ? ` · ${extra}` : '',
          })
        );
      } else {
        message.warning(
          t('nodes.checkResult', {
            listener: res.listener_status,
            proxy: res.proxy_status,
            error: res.error_message_redacted || '',
          })
        );
      }
      await Promise.all([loadNodes(), loadRegions()]);
      if (detailNode?.id === node.id) {
        const refreshed = await api.getNode(node.id).catch(() => null);
        if (refreshed) setDetailNode(refreshed);
      }
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('nodes.checkFail'));
    } finally {
      setCheckingId(null);
    }
  };

  const currentPageRunnableIds = useMemo(
    () => nodes.filter((n) => n.status === 'ACTIVE' && n.enabled && n.local_port).map((n) => n.id),
    [nodes]
  );

  const handleBatchHealthCheck = async (nodeIds?: string[]) => {
    if (nodeIds && nodeIds.length === 0) {
      message.warning(t('nodes.noRunnable'));
      return;
    }
    setBatchChecking(true);
    try {
      const res = await api.batchHealthCheck({
        node_ids: nodeIds,
        subscription_id: nodeIds ? undefined : subFilter,
        limit: nodeIds ? undefined : 50,
        check_egress: true,
      });
      message.success(
        t('nodes.batchCheckDone', {
          checked: res.checked,
          ok: res.proxy_ok_count,
          udp: res.udp_ok_count ?? 0,
          failed: res.proxy_failed_count,
        })
      );
      await Promise.all([loadNodes(), loadRegions()]);
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('nodes.batchCheckError'));
    } finally {
      setBatchChecking(false);
    }
  };

  const handleBatchUdpCheck = async (opts: { nodeIds?: string[]; onlyUntested?: boolean }) => {
    if (opts.nodeIds && opts.nodeIds.length === 0) {
      message.warning(t('nodes.noRunnableUdp'));
      return;
    }
    setBatchUdpChecking(true);
    try {
      const res = await api.batchUdpCheck({
        node_ids: opts.nodeIds,
        subscription_id: opts.nodeIds ? undefined : subFilter,
        only_untested: opts.onlyUntested,
        limit: opts.nodeIds ? undefined : 300,
      });
      const skipText =
        res.skipped_count > 0 ? t('nodes.batchUdpSkip', { count: res.skipped_count }) : '';
      message.success(
        t('nodes.batchUdpDone', {
          checked: res.checked,
          ok: res.udp_ok_count,
          failed: res.udp_failed_count,
          skip: skipText,
        })
      );
      await loadNodes();
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('nodes.batchUdpError'));
    } finally {
      setBatchUdpChecking(false);
    }
  };

  return (
    <Space direction="vertical" size="middle" style={{ width: '100%' }}>
      <Card
        className="sp-card"
        title={
          <Space size={8} wrap>
            <span>{t('nodes.cardTitle')}</span>
            <Tag className="sp-num" style={{ fontWeight: 500 }}>
              {t('nodes.totalTag', { count: total })}
            </Tag>
            <span className="app-muted-text" style={{ fontSize: 12, fontWeight: 400 }}>
              {t('nodes.redactedNote')}
            </span>
          </Space>
        }
        extra={
          <Space wrap size={8}>
            <Dropdown
              menu={{
                items: [
                  {
                    key: 'page_udp',
                    label: t('nodes.udpMenuPage', { count: currentPageRunnableIds.length }),
                    disabled: currentPageRunnableIds.length === 0,
                    onClick: () => void handleBatchUdpCheck({ nodeIds: currentPageRunnableIds }),
                  },
                  {
                    key: 'untested_udp',
                    label: subFilter ? t('nodes.udpMenuUntestedSub') : t('nodes.udpMenuUntestedAll'),
                    onClick: () => void handleBatchUdpCheck({ onlyUntested: true }),
                  },
                  {
                    key: 'all_udp',
                    label: subFilter ? t('nodes.udpMenuAllSub') : t('nodes.udpMenuAll'),
                    onClick: () => void handleBatchUdpCheck({ onlyUntested: false }),
                  },
                ],
              }}
            >
              <Button icon={<WifiOutlined />} loading={batchUdpChecking}>
                {t('nodes.btnBatchUdp')} <DownOutlined />
              </Button>
            </Dropdown>
            <Dropdown
              menu={{
                items: [
                  {
                    key: 'page_full',
                    label: t('nodes.checkMenuPage', { count: currentPageRunnableIds.length }),
                    disabled: currentPageRunnableIds.length === 0,
                    onClick: () => void handleBatchHealthCheck(currentPageRunnableIds),
                  },
                  {
                    key: 'global_50',
                    label: subFilter ? t('nodes.checkMenuSub50') : t('nodes.checkMenuAll50'),
                    onClick: () => void handleBatchHealthCheck(),
                  },
                ],
              }}
            >
              <Button icon={<ThunderboltOutlined />} loading={batchChecking}>
                {t('nodes.btnBatchCheck')} <DownOutlined />
              </Button>
            </Dropdown>
            <Button
              icon={<ReloadOutlined />}
              loading={loading}
              onClick={() => {
                void loadNodes();
                void loadRegions();
              }}
            >
              {t('common.refresh')}
            </Button>
          </Space>
        }
      >
        <search aria-label={t('nodes.filterAria')} className="sp-toolbar">
          <div className="sp-toolbar-filters">
            <Input
              allowClear
              prefix={<SearchOutlined style={{ color: 'var(--sp-text-muted)' }} />}
              placeholder={t('nodes.searchPlaceholder')}
              enterKeyHint="search"
              style={{ width: 240 }}
              value={searchInput}
              onChange={(e) => setSearchInput(e.target.value)}
            />
            <Select
              allowClear
              placeholder={t('nodes.filterUpstream')}
              style={{ width: 160 }}
              value={subFilter}
              onChange={(v) => {
                setSubFilter(v);
                setPage(1);
              }}
              options={subs.map((s) => ({ value: s.id, label: `[${s.short_code}] ${s.name}` }))}
            />
            <Select
              allowClear
              placeholder={t('nodes.filterRegion')}
              style={{ width: 145 }}
              value={regionFilter}
              onChange={(v) => {
                setRegionFilter(v);
                setPage(1);
              }}
              options={regions.map((r) => ({
                value: r.code,
                label: `${regionFlag(r.code) ? `${regionFlag(r.code)} ` : ''}${r.name} (${r.count})`,
              }))}
            />
            <Select
              allowClear
              placeholder={t('nodes.filterProtocol')}
              style={{ width: 112 }}
              value={protoFilter}
              onChange={(v) => {
                setProtoFilter(v);
                setPage(1);
              }}
              options={[
                'http',
                'socks5',
                'ss',
                'ssr',
                'vmess',
                'vless',
                'trojan',
                'hysteria2',
                'tuic',
                'anytls',
                'wireguard',
              ].map((p) => ({
                value: p,
                label: p,
              }))}
            />
            <Select
              allowClear
              placeholder={t('nodes.filterUdp')}
              style={{ width: 135 }}
              value={udpFilter}
              onChange={(v) => {
                setUdpFilter(v);
                setPage(1);
              }}
              options={[
                { value: 'supported', label: t('nodes.udpSupported') },
                { value: 'unsupported', label: t('nodes.udpUnsupported') },
                { value: 'untested', label: t('nodes.udpUntested') },
              ]}
            />
            <Select
              allowClear
              placeholder={t('nodes.filterStatus')}
              style={{ width: 145 }}
              value={statusFilter}
              onChange={(v) => {
                setStatusFilter(v);
                setPage(1);
              }}
              options={['ACTIVE', 'MISSING', 'INCOMPATIBLE', 'IDENTITY_AMBIGUOUS', 'DELETED'].map(
                (s) => ({
                  value: s,
                  label: s,
                })
              )}
            />
            <Select
              allowClear
              placeholder={t('nodes.filterEnabled')}
              style={{ width: 105 }}
              value={enabledFilter === undefined ? undefined : enabledFilter ? 'true' : 'false'}
              onChange={(v) => {
                setEnabledFilter(v === undefined ? undefined : v === 'true');
                setPage(1);
              }}
              options={[
                { value: 'true', label: t('common.enabled') },
                { value: 'false', label: t('common.disabled') },
              ]}
            />
          </div>
          <div className="sp-toolbar-actions">
            <Select
              style={{ width: 130 }}
              value={sortOrder}
              onChange={(v) => {
                setSortOrder(v);
                setPage(1);
              }}
              options={[
                { value: 'port_asc', label: t('nodes.sortPortAsc') },
                { value: 'port_desc', label: t('nodes.sortPortDesc') },
                { value: 'name_asc', label: t('nodes.sortNameAsc') },
                { value: 'protocol_asc', label: t('nodes.sortProtoAsc') },
                { value: 'updated_desc', label: t('nodes.sortUpdatedDesc') },
              ]}
            />
            {activeFilterCount > 0 && (
              <Button size="small" icon={<ClearOutlined />} onClick={handleResetFilters}>
                {t('nodes.resetFilters', { count: activeFilterCount })}
              </Button>
            )}
          </div>
        </search>

        {selectedRowKeys.length > 0 && (
          <div className="sp-selection-bar">
            <Space wrap>
              <span>{t('nodes.selectedCount', { count: selectedRowKeys.length })}</span>
              <Button
                size="small"
                type="primary"
                icon={<WifiOutlined />}
                loading={batchUdpChecking}
                onClick={() => void handleBatchUdpCheck({ nodeIds: selectedRowKeys.map(String) })}
              >
                {t('nodes.btnTestSelectedUdp')}
              </Button>
              <Button
                size="small"
                icon={<ThunderboltOutlined />}
                loading={batchChecking}
                onClick={() => void handleBatchHealthCheck(selectedRowKeys.map(String))}
              >
                {t('nodes.btnProbeSelected')}
              </Button>
              <Popconfirm
                title={t('nodes.confirmBatchEnable', { count: selectedRowKeys.length })}
                onConfirm={() => void handleBatch(true)}
              >
                <Button size="small">{t('nodes.btnBatchEnable')}</Button>
              </Popconfirm>
              <Popconfirm
                title={t('nodes.confirmBatchDisable', { count: selectedRowKeys.length })}
                onConfirm={() => void handleBatch(false)}
              >
                <Button size="small" danger>
                  {t('nodes.btnBatchDisable')}
                </Button>
              </Popconfirm>
            </Space>
            <Button size="small" type="link" onClick={() => setSelectedRowKeys([])}>
              {t('nodes.btnClearSelection')}
            </Button>
          </div>
        )}

        <Table
          rowKey="id"
          loading={loading}
          dataSource={nodes}
          size="small"
          scroll={{ x: 1480 }}
          rowSelection={{
            selectedRowKeys,
            onChange: setSelectedRowKeys,
            preserveSelectedRowKeys: true,
          }}
          pagination={{
            current: page,
            pageSize,
            total,
            showSizeChanger: true,
            showTotal: (tot) => t('common.totalCount', { count: tot }),
            pageSizeOptions: [20, 30, 50, 100],
            onChange: (p, ps) => {
              setPage(p);
              setPageSize(ps);
            },
          }}
          columns={[
            {
              title: t('nodes.colUpstream'),
              width: 145,
              render: (_: unknown, r: NodeDto) => (
                <Tag color="geekblue">
                  {r.subscription_short_code} · {r.subscription_name}
                </Tag>
              ),
            },
            {
              title: t('nodes.colName'),
              dataIndex: 'display_name',
              width: 215,
              ellipsis: true,
              render: (v: string) => <span style={{ fontWeight: 500 }}>{v}</span>,
            },
            {
              title: t('nodes.colRegion'),
              width: 135,
              ellipsis: true,
              render: (_: unknown, r: NodeDto) => {
                if (!r.region_code && !r.region_name) {
                  return <span className="app-muted-text">{t('common.unknown')}</span>;
                }
                const tip =
                  r.region_source === 'geoip'
                    ? t('nodes.regionGeoipTip', { code: r.region_code || '-' })
                    : t('nodes.regionNameTip', { code: r.region_code || '-' });
                return (
                  <Tooltip title={tip}>
                    <Tag color={r.region_source === 'geoip' ? 'blue' : 'default'}>
                      {formatRegionDisplay(r.region_code, r.region_name)}
                    </Tag>
                  </Tooltip>
                );
              },
            },
            {
              title: t('nodes.colEgressIp'),
              dataIndex: 'latest_egress_ip',
              width: 165,
              render: (ip: string | null, r: NodeDto) => {
                if (!ip) return <span className="app-muted-text">{t('common.untested')}</span>;
                const ts = r.egress_checked_at || r.latest_checked_at;
                return (
                  <Space size={4}>
                    <Tooltip
                      title={
                        ts
                          ? t('nodes.egressIpTip', { time: formatDateTime(ts) })
                          : t('nodes.egressIpTipSimple')
                      }
                    >
                      <code className="sp-code">{ip}</code>
                    </Tooltip>
                    <Button
                      type="text"
                      size="small"
                      className="app-icon-btn"
                      aria-label={t('nodes.copyIpAria', { ip })}
                      icon={<CopyOutlined />}
                      onClick={() => void copyWithMessage(ip, t('nodes.copyIpLabel', { ip }))}
                      style={{ padding: '0 4px' }}
                    />
                  </Space>
                );
              },
            },
            {
              title: t('nodes.colProtocol'),
              dataIndex: 'protocol',
              width: 90,
              render: (p: string) => (
                <Tag color="cyan" className="sp-mono">
                  {p}
                </Tag>
              ),
            },
            {
              title: t('nodes.colUdp'),
              width: 105,
              render: (_: unknown, r: NodeDto) => (
                <UdpBadge
                  udpOk={r.udp_ok}
                  udpConfigured={r.udp_configured}
                  udpCheckedAt={r.udp_checked_at}
                />
              ),
            },
            {
              title: t('nodes.colServer'),
              width: 185,
              ellipsis: true,
              render: (_: unknown, r: NodeDto) => (
                <span className="sp-mono" style={{ fontSize: 12 }}>
                  {r.server}:{r.server_port}
                </span>
              ),
            },
            {
              title: t('nodes.colLocalPort'),
              dataIndex: 'local_port',
              width: 100,
              render: (port: number | null, r: NodeDto) =>
                port ? (
                  <Tag color={r.port_status === 'allocated' ? 'blue' : 'orange'} className="sp-mono">
                    {port}
                  </Tag>
                ) : (
                  <span className="app-muted-text">-</span>
                ),
            },
            {
              title: t('nodes.colStatus'),
              dataIndex: 'status',
              width: 120,
              render: (s: string, r: NodeDto) => (
                <Tooltip title={r.incompatible_reason || undefined}>
                  <Tag color={STATUS_COLORS[s] || 'default'}>{s}</Tag>
                </Tooltip>
              ),
            },
            {
              title: t('nodes.colLastCheck'),
              width: 130,
              render: (_: unknown, r: NodeDto) => {
                if (!r.latest_proxy_status) {
                  return <span className="app-muted-text">{t('common.untested')}</span>;
                }
                if (r.latest_proxy_status === 'proxy_connectivity_ok') {
                  return (
                    <Tag color="green" className="sp-num">
                      OK · {r.latest_latency_ms}ms
                    </Tag>
                  );
                }
                return <Tag color="red">{r.latest_proxy_status}</Tag>;
              },
            },
            {
              title: t('nodes.colEnabled'),
              width: 72,
              render: (_: unknown, r: NodeDto) => (
                <Switch
                  size="small"
                  checked={r.enabled}
                  loading={Boolean(togglingIds[r.id])}
                  disabled={r.status !== 'ACTIVE'}
                  onChange={(v) => void handleToggle(r, v)}
                />
              ),
            },
            {
              title: t('common.actions'),
              width: 180,
              fixed: 'right',
              render: (_: unknown, r: NodeDto) => (
                <Space size={6}>
                  <Button size="small" icon={<EyeOutlined />} onClick={() => void openDetail(r)}>
                    {t('common.detail')}
                  </Button>
                  {r.status === 'IDENTITY_AMBIGUOUS' ? (
                    <Popconfirm
                      title={t('nodes.confirmActivateTitle', { name: r.display_name })}
                      onConfirm={() => void handleResolveAmbiguous(r, 'ACTIVE')}
                    >
                      <Button size="small" type="primary">
                        {t('nodes.btnConfirmActivate')}
                      </Button>
                    </Popconfirm>
                  ) : (
                    <Button
                      size="small"
                      icon={<ThunderboltOutlined />}
                      loading={checkingId === r.id}
                      disabled={!r.local_port || r.status !== 'ACTIVE' || !r.enabled}
                      onClick={() => void handleHealthCheck(r, true)}
                    >
                      {t('nodes.btnProbe')}
                    </Button>
                  )}
                </Space>
              ),
            },
          ]}
        />
      </Card>

      <Drawer
        title={
          detailNode
            ? t('nodes.drawerTitle', { name: detailNode.display_name })
            : t('nodes.drawerTitleDefault')
        }
        width={600}
        open={!!detailNode}
        onClose={() => setDetailNode(null)}
        extra={
          detailNode &&
          detailNode.local_port && (
            <Button
              type="primary"
              size="small"
              loading={checkingId === detailNode.id}
              onClick={() => void handleHealthCheck(detailNode, true)}
            >
              {t('nodes.btnProbeEgress')}
            </Button>
          )
        }
      >
        {detailNode && (
          <Space direction="vertical" size="middle" style={{ width: '100%' }}>
            <Descriptions bordered size="small" column={1}>
              <Descriptions.Item label={t('nodes.descUpstream')}>
                [{detailNode.subscription_short_code}] {detailNode.subscription_name}
              </Descriptions.Item>
              <Descriptions.Item label={t('nodes.descRegion')}>
                {detailNode.region_code || detailNode.region_name ? (
                  <Space size={6}>
                    <Tag color={detailNode.region_source === 'geoip' ? 'blue' : 'default'}>
                      {formatRegionDisplay(detailNode.region_code, detailNode.region_name)}
                    </Tag>
                    {detailNode.region_code && (
                      <code className="sp-code" style={{ fontSize: 11 }}>
                        {detailNode.region_code}
                      </code>
                    )}
                    <span className="app-muted-text" style={{ fontSize: 12 }}>
                      (
                      {detailNode.region_source === 'geoip'
                        ? t('nodes.regionSourceGeoip')
                        : t('nodes.regionSourceName')}
                      )
                    </span>
                  </Space>
                ) : (
                  <span className="app-muted-text">{t('common.unknown')}</span>
                )}
              </Descriptions.Item>
              <Descriptions.Item label={t('nodes.descEgressIp')}>
                {detailNode.latest_egress_ip ? (
                  <Space>
                    <code className="sp-code">{detailNode.latest_egress_ip}</code>
                    <Button
                      size="small"
                      className="app-icon-btn"
                      aria-label={t('nodes.copyIpAria', { ip: detailNode.latest_egress_ip })}
                      icon={<CopyOutlined />}
                      onClick={() =>
                        void copyWithMessage(
                          detailNode.latest_egress_ip!,
                          t('nodes.copyIpLabel', { ip: detailNode.latest_egress_ip! })
                        )
                      }
                    />
                    {(() => {
                      const checkedAt = detailNode.egress_checked_at || detailNode.latest_checked_at;
                      return checkedAt ? (
                        <span className="app-muted-text" style={{ fontSize: 12 }}>
                          {t('nodes.checkedAtPrefix')}
                          <time dateTime={checkedAt}>{formatDateTime(checkedAt)}</time>
                        </span>
                      ) : null;
                    })()}
                  </Space>
                ) : (
                  <span className="app-muted-text">{t('nodes.egressUntestedHint')}</span>
                )}
              </Descriptions.Item>
              <Descriptions.Item label={t('nodes.descMihomoName')}>
                <code className="sp-code">{detailNode.mihomo_name}</code>
              </Descriptions.Item>
              <Descriptions.Item label={t('nodes.descLocalPort')}>
                <span className="sp-mono">
                  {detailNode.local_port ?? t('nodes.portUnallocated')}
                </span>
              </Descriptions.Item>
              <Descriptions.Item label={t('nodes.descProtocolServer')}>
                <span className="sp-mono">
                  {detailNode.protocol} · {detailNode.server}:{detailNode.server_port}
                </span>
              </Descriptions.Item>
              <Descriptions.Item label={t('nodes.descUdpSupport')}>
                <Space wrap size={6}>
                  <UdpBadge
                    udpOk={detailNode.udp_ok}
                    udpConfigured={detailNode.udp_configured}
                    udpCheckedAt={detailNode.udp_checked_at}
                  />
                  <span className="app-muted-text" style={{ fontSize: 12 }}>
                    {t('nodes.udpDeclared', {
                      state: detailNode.udp_configured
                        ? t('nodes.udpDeclaredOn')
                        : t('nodes.udpDeclaredOff'),
                    })}
                    {detailNode.udp_checked_at ? (
                      <>
                        {t('nodes.udpTestedAt')}
                        <time dateTime={detailNode.udp_checked_at}>
                          {formatDateTime(detailNode.udp_checked_at)}
                        </time>
                      </>
                    ) : (
                      t('nodes.udpNotTested')
                    )}
                  </span>
                </Space>
              </Descriptions.Item>
              <Descriptions.Item label={t('nodes.descFingerprint')}>
                <code className="sp-code" style={{ fontSize: 11 }}>
                  {detailNode.config_fingerprint}
                </code>
              </Descriptions.Item>
              <Descriptions.Item label={t('nodes.descLogicalKey')}>
                <code className="sp-code" style={{ fontSize: 11 }}>
                  {detailNode.logical_key}
                </code>
              </Descriptions.Item>
              <Descriptions.Item label={t('nodes.descConfigSummary')}>
                <pre
                  className="app-code-pre"
                  style={{ maxHeight: 200 }}
                  tabIndex={0}
                  role="region"
                  aria-label={t('nodes.descConfigSummary')}
                >
                  <code>{JSON.stringify(detailNode.config_summary, null, 2)}</code>
                </pre>
              </Descriptions.Item>
              {detailNode.incompatible_reason && (
                <Descriptions.Item label={t('nodes.descIncompatibleReason')}>
                  <Tag color="red">{detailNode.incompatible_reason}</Tag>
                </Descriptions.Item>
              )}
            </Descriptions>

            <Card className="sp-card" title={t('nodes.historyTitle')} size="small">
              {history.length === 0 ? (
                <span className="app-muted-text">{t('nodes.noHistory')}</span>
              ) : (
                <Timeline
                  items={history.map((h) => ({
                    children: (
                      <div>
                        <strong>{h.event_type}</strong>{' '}
                        <time
                          dateTime={h.created_at}
                          className="app-muted-text sp-num"
                          style={{ fontSize: 12 }}
                        >
                          {formatDateTime(h.created_at)}
                        </time>
                        <div style={{ fontSize: 12 }}>
                          {h.details_redacted || `${h.old_status || '-'} -> ${h.new_status || '-'}`}
                        </div>
                      </div>
                    ),
                  }))}
                />
              )}
            </Card>
          </Space>
        )}
      </Drawer>
    </Space>
  );
};

import React, { useEffect, useState, useCallback, useMemo, useRef } from 'react';
import {
  Card,
  Table,
  Space,
  Select,
  Input,
  Tag,
  Button,
  Modal,
  InputNumber,
  Checkbox,
  Typography,
  Descriptions,
  Tooltip,
  App as AntdApp,
} from 'antd';
import {
  KeyOutlined,
  CopyOutlined,
  ThunderboltOutlined,
  SwapOutlined,
  ReloadOutlined,
  CheckCircleOutlined,
  ClearOutlined,
  SearchOutlined,
} from '@ant-design/icons';
import { useSearchParams } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { api } from '../api/client';
import { UdpBadge } from '../components/UdpBadge';
import { useAppData } from '../context/AppDataContext';
import type { PortCredentialsDto, PortDto } from '../types';
import { formatRegionDisplay } from '../utils/region';
import { copyWithMessage } from '../utils/clipboard';

function isAbortError(err: unknown): boolean {
  return (
    (err instanceof DOMException && err.name === 'AbortError') ||
    (err instanceof Error && err.name === 'AbortError')
  );
}

export const PortsPage: React.FC = () => {
  const { t } = useTranslation();
  const { message } = AntdApp.useApp();
  const { subscriptions: subs } = useAppData();
  const [searchParams, setSearchParams] = useSearchParams();

  const [ports, setPorts] = useState<PortDto[]>([]);
  const [total, setTotal] = useState(0);
  const [page, setPage] = useState<number>(() => Number(searchParams.get('page')) || 1);
  const [pageSize, setPageSize] = useState<number>(() => Number(searchParams.get('ps')) || 30);
  const [subFilter, setSubFilter] = useState<string | undefined>(() => searchParams.get('sub') || undefined);
  const [statusFilter, setStatusFilter] = useState<string | undefined>(() => searchParams.get('status') || undefined);
  const [udpFilter, setUdpFilter] = useState<string | undefined>(() => searchParams.get('udp') || undefined);
  const [searchInput, setSearchInput] = useState<string>(() => searchParams.get('q') || '');
  const [search, setSearch] = useState<string>(() => searchParams.get('q') || '');
  const [loading, setLoading] = useState(false);

  const [credsModal, setCredsModal] = useState<PortCredentialsDto | null>(null);
  const [reassignTarget, setReassignTarget] = useState<PortDto | null>(null);
  const [newPort, setNewPort] = useState<number>(20000);
  const [confirmReassign, setConfirmReassign] = useState(false);
  const [testingPort, setTestingPort] = useState<number | null>(null);
  const [batchTesting, setBatchTesting] = useState(false);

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
    if (statusFilter) next.set('status', statusFilter);
    if (udpFilter) next.set('udp', udpFilter);
    if (search) next.set('q', search);
    if (page > 1) next.set('page', String(page));
    if (pageSize !== 30) next.set('ps', String(pageSize));
    setSearchParams(next, { replace: true });
  }, [subFilter, statusFilter, udpFilter, search, page, pageSize, setSearchParams]);

  const activeFilterCount = useMemo(
    () => [subFilter, statusFilter, udpFilter, search].filter(Boolean).length,
    [subFilter, statusFilter, udpFilter, search]
  );

  const load = useCallback(async () => {
    abortRef.current?.abort();
    const controller = new AbortController();
    abortRef.current = controller;

    setLoading(true);
    try {
      const res = await api.listPorts(
        {
          subscription_id: subFilter,
          status: statusFilter,
          udp: udpFilter,
          search: search || undefined,
          page,
          page_size: pageSize,
        },
        { signal: controller.signal }
      );
      if (controller.signal.aborted) return;
      setPorts(res.items);
      setTotal(res.total);
    } catch (e: unknown) {
      if (isAbortError(e)) return;
      message.error(e instanceof Error ? e.message : t('ports.loadError'));
    } finally {
      if (!controller.signal.aborted) {
        setLoading(false);
      }
    }
  }, [subFilter, statusFilter, udpFilter, search, page, pageSize, message, t]);

  useEffect(() => {
    void load();
    return () => {
      abortRef.current?.abort();
    };
  }, [load]);

  const handleResetFilters = () => {
    setSubFilter(undefined);
    setStatusFilter(undefined);
    setUdpFilter(undefined);
    setSearchInput('');
    setSearch('');
    setPage(1);
  };

  const handleReveal = async (port: number) => {
    try {
      const creds = await api.revealPortCredentials(port);
      setCredsModal(creds);
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('ports.credsError'));
    }
  };

  const handleTest = async (port: number) => {
    setTestingPort(port);
    try {
      const res = await api.testPort(port);
      if (res.proxy_connectivity_ok) {
        const udpText = res.udp_ok === true ? 'UDP ✓' : res.udp_ok === false ? 'UDP ✗' : '';
        const extra = [
          udpText,
          res.egress_region ? t('nodes.checkRegion', { region: res.egress_region }) : '',
          res.egress_ip ? t('nodes.checkIp', { ip: res.egress_ip }) : '',
        ]
          .filter(Boolean)
          .join(' · ');
        message.success(
          t('ports.testPass', {
            port,
            latency: res.latency_ms ?? 0,
            extra: extra ? ` · ${extra}` : '',
          })
        );
      } else {
        message.warning(
          t('ports.testWarn', {
            port,
            listener: res.listener_up ? 'UP' : 'DOWN',
            http: res.http_ok ? 'OK' : 'FAIL',
            socks5: res.socks5_ok ? 'OK' : 'FAIL',
            error: res.error_message || '',
          })
        );
      }
      void load();
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('ports.testFail'));
    } finally {
      setTestingPort(null);
    }
  };

  const handleBatchTest = async () => {
    setBatchTesting(true);
    try {
      const res = await api.batchTestPorts();
      message.success(t('ports.batchTestDone', { up: res.up_count, total: res.total }));
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('ports.batchTestFail'));
    } finally {
      setBatchTesting(false);
    }
  };

  const handleReassign = async () => {
    if (!reassignTarget) return;
    if (!confirmReassign) {
      message.warning(t('ports.reassignNeedConfirm'));
      return;
    }
    try {
      await api.reassignPort(reassignTarget.port, newPort, true);
      message.success(
        t('ports.reassignSuccess', { oldPort: reassignTarget.port, newPort })
      );
      setReassignTarget(null);
      setConfirmReassign(false);
      void load();
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('ports.reassignFail'));
    }
  };

  return (
    <Space direction="vertical" size="middle" style={{ width: '100%' }}>
      <Card
        className="sp-card"
        title={
          <Space size={8}>
            <span>{t('ports.cardTitle')}</span>
            <Tag className="sp-num" style={{ fontWeight: 500 }}>
              {t('ports.totalTag', { count: total })}
            </Tag>
          </Space>
        }
        extra={
          <Space size={8}>
            <Button icon={<CheckCircleOutlined />} loading={batchTesting} onClick={handleBatchTest}>
              {t('ports.btnBatchTest')}
            </Button>
            <Button icon={<ReloadOutlined />} loading={loading} onClick={() => void load()}>
              {t('common.refresh')}
            </Button>
          </Space>
        }
      >
        <search aria-label={t('ports.filterAria')} className="sp-toolbar">
          <div className="sp-toolbar-filters">
            <Input
              allowClear
              prefix={<SearchOutlined style={{ color: 'var(--sp-text-muted)' }} />}
              placeholder={t('ports.searchPlaceholder')}
              enterKeyHint="search"
              style={{ width: 245 }}
              value={searchInput}
              onChange={(e) => setSearchInput(e.target.value)}
            />
            <Select
              allowClear
              placeholder={t('ports.filterUpstream')}
              style={{ width: 165 }}
              value={subFilter}
              onChange={(v) => {
                setSubFilter(v);
                setPage(1);
              }}
              options={subs.map((s) => ({ value: s.id, label: `[${s.short_code}] ${s.name}` }))}
            />
            <Select
              allowClear
              placeholder={t('ports.filterStatus')}
              style={{ width: 120 }}
              value={statusFilter}
              onChange={(v) => {
                setStatusFilter(v);
                setPage(1);
              }}
              options={['allocated', 'reserved', 'conflict'].map((s) => ({ value: s, label: s }))}
            />
            <Select
              allowClear
              placeholder={t('ports.filterUdp')}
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
          </div>
          {activeFilterCount > 0 && (
            <div className="sp-toolbar-actions">
              <Button size="small" icon={<ClearOutlined />} onClick={handleResetFilters}>
                {t('ports.resetFilters', { count: activeFilterCount })}
              </Button>
            </div>
          )}
        </search>

        <Table
          rowKey="port"
          loading={loading}
          dataSource={ports}
          size="small"
          scroll={{ x: 1280 }}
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
              title: t('ports.colPort'),
              dataIndex: 'port',
              width: 105,
              render: (p: number, r: PortDto) => (
                <Tag
                  color={r.port_kind === 'group' ? 'purple' : 'blue'}
                  className="sp-mono"
                  style={{ fontSize: 13, fontWeight: 600 }}
                >
                  {p}
                </Tag>
              ),
            },
            {
              title: t('ports.colStatus'),
              dataIndex: 'status',
              width: 95,
              render: (s: string) => (
                <Tag color={s === 'allocated' ? 'green' : s === 'reserved' ? 'orange' : 'red'}>
                  {s}
                </Tag>
              ),
            },
            {
              title: t('ports.colTarget'),
              render: (_: unknown, r: PortDto) =>
                r.port_kind === 'group' ? (
                  <Space direction="vertical" size={0}>
                    <span>
                      <Tag color="purple">{t('ports.groupPortTag')}</Tag>
                      <strong>{r.group_name || '-'}</strong>
                    </span>
                    <span className="app-muted-text" style={{ fontSize: 12 }}>
                      {t('ports.groupMode', { mode: r.group_type || '-' })}
                    </span>
                  </Space>
                ) : (
                  <Space direction="vertical" size={0}>
                    <Space size={4} wrap>
                      <Tag>{r.subscription_name || '-'}</Tag>
                      <strong>{r.node_display_name || '-'}</strong>
                      <UdpBadge
                        udpOk={r.udp_ok}
                        udpConfigured={r.udp_configured}
                        udpCheckedAt={r.udp_checked_at}
                        compact
                      />
                    </Space>
                    <span className="app-muted-text sp-mono" style={{ fontSize: 11 }}>
                      {r.node_protocol || '-'} · {r.node_mihomo_name || ''}
                    </span>
                  </Space>
                ),
            },
            {
              title: t('ports.colRegionIp'),
              width: 180,
              render: (_: unknown, r: PortDto) => (
                <Space direction="vertical" size={2}>
                  {r.region_code || r.region_name ? (
                    <Tag
                      color={r.region_source === 'geoip' ? 'blue' : 'default'}
                      style={{ marginInlineEnd: 0 }}
                    >
                      {formatRegionDisplay(r.region_code, r.region_name)}
                    </Tag>
                  ) : (
                    <span className="app-muted-text" style={{ fontSize: 12 }}>
                      {t('ports.unknownRegion')}
                    </span>
                  )}
                  {r.latest_egress_ip ? (
                    <Space size={4}>
                      <code className="sp-code">{r.latest_egress_ip}</code>
                      <Tooltip title={t('ports.copyIpTip')}>
                        <Button
                          type="text"
                          size="small"
                          className="app-icon-btn"
                          aria-label={t('nodes.copyIpAria', { ip: r.latest_egress_ip })}
                          icon={<CopyOutlined />}
                          onClick={() =>
                            void copyWithMessage(
                              r.latest_egress_ip!,
                              t('nodes.copyIpLabel', { ip: r.latest_egress_ip! })
                            )
                          }
                          style={{ padding: '0 4px' }}
                        />
                      </Tooltip>
                    </Space>
                  ) : (
                    <span className="app-muted-text" style={{ fontSize: 12 }}>
                      {t('ports.ipUntested')}
                    </span>
                  )}
                </Space>
              ),
            },
            {
              title: t('ports.colAddress'),
              width: 235,
              render: (_: unknown, r: PortDto) => {
                const formatHostPort = (host: string, port: number) =>
                  host.includes(':') ? `[${host}]:${port}` : `${host}:${port}`;
                const isWildcard = !r.listen_ip || r.listen_ip === '0.0.0.0' || r.listen_ip === '::';
                const isLoopback = r.listen_ip === '127.0.0.1' || r.listen_ip === '::1';
                if (isWildcard) {
                  const localAddr = `127.0.0.1:${r.port}`;
                  const lanAddr = formatHostPort(r.lan_ip, r.port);
                  return (
                    <Space direction="vertical" size={2} style={{ fontSize: 12 }}>
                      <Space size={4}>
                        <span className="app-muted-text">{t('ports.labelLocal')}</span>
                        <code className="sp-code">{localAddr}</code>
                        <Tooltip title={`${t('common.copy')} ${localAddr}`}>
                          <Button
                            type="text"
                            size="small"
                            className="app-icon-btn"
                            aria-label={`${t('common.copy')} ${localAddr}`}
                            icon={<CopyOutlined />}
                            onClick={() => void copyWithMessage(localAddr, t('ports.copyLocalAddr'))}
                          />
                        </Tooltip>
                      </Space>
                      <Space size={4}>
                        <span className="app-muted-text">{t('ports.labelLan')}</span>
                        <code className="sp-code">{lanAddr}</code>
                        <Tooltip title={`${t('common.copy')} ${lanAddr}`}>
                          <Button
                            type="text"
                            size="small"
                            className="app-icon-btn"
                            aria-label={`${t('common.copy')} ${lanAddr}`}
                            icon={<CopyOutlined />}
                            onClick={() => void copyWithMessage(lanAddr, t('ports.copyLanAddr'))}
                          />
                        </Tooltip>
                      </Space>
                    </Space>
                  );
                }
                const bindAddr = formatHostPort(r.listen_ip, r.port);
                return (
                  <Space direction="vertical" size={2} style={{ fontSize: 12 }}>
                    <Space size={4}>
                      <span className="app-muted-text">
                        {isLoopback ? t('ports.labelLocal') : t('ports.labelListen')}
                      </span>
                      <code className="sp-code">{bindAddr}</code>
                      <Tooltip title={`${t('common.copy')} ${bindAddr}`}>
                        <Button
                          type="text"
                          size="small"
                          className="app-icon-btn"
                          aria-label={`${t('common.copy')} ${bindAddr}`}
                          icon={<CopyOutlined />}
                          onClick={() => void copyWithMessage(bindAddr, t('ports.copyListenAddr'))}
                        />
                      </Tooltip>
                    </Space>
                    <span className="app-muted-text" style={{ fontSize: 11 }}>
                      {isLoopback ? t('ports.loopbackOnly') : t('ports.boundIpOnly')}
                    </span>
                  </Space>
                );
              },
            },
            {
              title: t('ports.colAuth'),
              width: 95,
              render: (_: unknown, r: PortDto) =>
                r.auth_enabled ? (
                  <Tag color="gold">{t('ports.authRequired')}</Tag>
                ) : (
                  <Tag color="green">{t('ports.authNone')}</Tag>
                ),
            },
            {
              title: t('ports.colConnectivity'),
              width: 135,
              render: (_: unknown, r: PortDto) => {
                if (!r.latest_proxy_status) {
                  return <span className="app-muted-text">{t('common.untested')}</span>;
                }
                return r.latest_proxy_status === 'proxy_connectivity_ok' ? (
                  <Tag color="green" className="sp-num">
                    {t('ports.dualOk', { ms: r.latest_latency_ms ?? 0 })}
                  </Tag>
                ) : (
                  <Tag color="red">{r.latest_proxy_status}</Tag>
                );
              },
            },
            {
              title: t('common.actions'),
              width: 260,
              fixed: 'right',
              render: (_: unknown, r: PortDto) => (
                <Space size={6}>
                  <Button
                    size="small"
                    type="primary"
                    icon={<KeyOutlined />}
                    onClick={() => void handleReveal(r.port)}
                  >
                    {t('ports.btnCopyConn')}
                  </Button>
                  <Button
                    size="small"
                    icon={<ThunderboltOutlined />}
                    loading={testingPort === r.port}
                    onClick={() => void handleTest(r.port)}
                  >
                    {t('ports.btnTest')}
                  </Button>
                  <Button
                    size="small"
                    icon={<SwapOutlined />}
                    disabled={!r.node_id}
                    onClick={() => {
                      setReassignTarget(r);
                      setNewPort(r.port + 1);
                      setConfirmReassign(false);
                    }}
                  >
                    {t('ports.btnReassign')}
                  </Button>
                </Space>
              ),
            },
          ]}
        />
      </Card>

      <Modal
        title={t('ports.credsModalTitle', { port: credsModal?.port })}
        open={!!credsModal}
        footer={<Button onClick={() => setCredsModal(null)}>{t('common.close')}</Button>}
        onCancel={() => setCredsModal(null)}
        width={680}
      >
        {credsModal &&
          (() => {
            const listenIp = credsModal.listen_ip || '';
            const authEnabled = credsModal.auth_enabled !== false;
            const isWildcard = !listenIp || listenIp === '0.0.0.0' || listenIp === '::';
            const isLoopback = listenIp === '127.0.0.1' || listenIp === '::1';
            const primaryLabelPrefix =
              isWildcard || isLoopback ? t('ports.labelLocal') : t('ports.labelListen');
            return (
              <Descriptions bordered size="small" column={1}>
                <Descriptions.Item label={t('ports.credsAuth')}>
                  {authEnabled ? (
                    <Tag color="gold">{t('ports.credsAuthOn')}</Tag>
                  ) : (
                    <Tag color="green">{t('ports.credsAuthOff')}</Tag>
                  )}
                </Descriptions.Item>
                {authEnabled && (
                  <>
                    <Descriptions.Item label={t('ports.credsUsername')}>
                      <Space>
                        <code className="sp-code">{credsModal.username}</code>
                        <Button
                          size="small"
                          className="app-icon-btn"
                          aria-label={t('ports.credsUsername')}
                          icon={<CopyOutlined />}
                          onClick={() =>
                            void copyWithMessage(credsModal.username, t('ports.credsUsername'))
                          }
                        />
                      </Space>
                    </Descriptions.Item>
                    <Descriptions.Item label={t('ports.credsPassword')}>
                      <Space>
                        <code className="sp-code">{credsModal.password}</code>
                        <Button
                          size="small"
                          className="app-icon-btn"
                          aria-label={t('ports.credsPassword')}
                          icon={<CopyOutlined />}
                          onClick={() =>
                            void copyWithMessage(credsModal.password, t('ports.credsPassword'))
                          }
                        />
                      </Space>
                    </Descriptions.Item>
                  </>
                )}
                <Descriptions.Item label={t('ports.credsLocalHttp', { prefix: primaryLabelPrefix })}>
                  <Space>
                    <Typography.Text code>{credsModal.local_http_url}</Typography.Text>
                    <Button
                      size="small"
                      className="app-icon-btn"
                      aria-label={t('ports.credsLocalHttp', { prefix: primaryLabelPrefix })}
                      icon={<CopyOutlined />}
                      onClick={() =>
                        void copyWithMessage(credsModal.local_http_url, `${primaryLabelPrefix} HTTP`)
                      }
                    />
                  </Space>
                </Descriptions.Item>
                <Descriptions.Item
                  label={t('ports.credsLocalSocks5', { prefix: primaryLabelPrefix })}
                >
                  <Space>
                    <Typography.Text code>{credsModal.local_socks5_url}</Typography.Text>
                    <Button
                      size="small"
                      className="app-icon-btn"
                      aria-label={t('ports.credsLocalSocks5', { prefix: primaryLabelPrefix })}
                      icon={<CopyOutlined />}
                      onClick={() =>
                        void copyWithMessage(
                          credsModal.local_socks5_url,
                          `${primaryLabelPrefix} SOCKS5`
                        )
                      }
                    />
                  </Space>
                </Descriptions.Item>
                {isWildcard && (
                  <>
                    <Descriptions.Item label={t('ports.credsLanHttp')}>
                      <Space>
                        <Typography.Text code>{credsModal.lan_http_url}</Typography.Text>
                        <Button
                          size="small"
                          className="app-icon-btn"
                          aria-label={t('ports.credsLanHttp')}
                          icon={<CopyOutlined />}
                          onClick={() => void copyWithMessage(credsModal.lan_http_url, 'LAN HTTP')}
                        />
                      </Space>
                    </Descriptions.Item>
                    <Descriptions.Item label={t('ports.credsLanSocks5')}>
                      <Space>
                        <Typography.Text code>{credsModal.lan_socks5_url}</Typography.Text>
                        <Button
                          size="small"
                          className="app-icon-btn"
                          aria-label={t('ports.credsLanSocks5')}
                          icon={<CopyOutlined />}
                          onClick={() =>
                            void copyWithMessage(credsModal.lan_socks5_url, 'LAN SOCKS5')
                          }
                        />
                      </Space>
                    </Descriptions.Item>
                  </>
                )}
                {isLoopback && (
                  <Descriptions.Item label={t('ports.credsLanAccess')}>
                    <Tag color="default">{t('ports.credsLanDisabled', { ip: listenIp })}</Tag>
                  </Descriptions.Item>
                )}
                <Descriptions.Item label={t('ports.credsCurlHttp')}>
                  <Space>
                    <code className="sp-code" style={{ fontSize: 11 }}>
                      {credsModal.curl_http_example}
                    </code>
                    <Button
                      size="small"
                      className="app-icon-btn"
                      aria-label={t('ports.credsCurlHttp')}
                      icon={<CopyOutlined />}
                      onClick={() =>
                        void copyWithMessage(credsModal.curl_http_example, 'curl HTTP')
                      }
                    />
                  </Space>
                </Descriptions.Item>
                <Descriptions.Item label={t('ports.credsCurlSocks5')}>
                  <Space>
                    <code className="sp-code" style={{ fontSize: 11 }}>
                      {credsModal.curl_socks5_example}
                    </code>
                    <Button
                      size="small"
                      className="app-icon-btn"
                      aria-label={t('ports.credsCurlSocks5')}
                      icon={<CopyOutlined />}
                      onClick={() =>
                        void copyWithMessage(credsModal.curl_socks5_example, 'curl SOCKS5')
                      }
                    />
                  </Space>
                </Descriptions.Item>
              </Descriptions>
            );
          })()}
      </Modal>

      <Modal
        title={t('ports.reassignTitle', { port: reassignTarget?.port })}
        open={!!reassignTarget}
        onOk={() => void handleReassign()}
        onCancel={() => setReassignTarget(null)}
        okText={t('ports.reassignOk')}
        cancelText={t('common.cancel')}
      >
        <Space direction="vertical" style={{ width: '100%' }}>
          <div>{t('ports.reassignNode', { name: reassignTarget?.node_display_name || '-' })}</div>
          <div>
            {t('ports.reassignNewPort')}{' '}
            <InputNumber
              min={1024}
              max={65535}
              value={newPort}
              onChange={(v) => setNewPort(v || 20000)}
            />
          </div>
          <Checkbox
            checked={confirmReassign}
            onChange={(e) => setConfirmReassign(e.target.checked)}
          >
            {t('ports.reassignCheckbox')}
          </Checkbox>
        </Space>
      </Modal>
    </Space>
  );
};

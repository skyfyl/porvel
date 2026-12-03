import React, { useCallback, useEffect, useMemo, useState } from 'react';
import {
  Alert,
  App as AntdApp,
  Button,
  Card,
  Descriptions,
  Drawer,
  Popconfirm,
  Space,
  Switch,
  Table,
  Tag,
  Tooltip,
  Typography,
} from 'antd';
import {
  CopyOutlined,
  DeleteOutlined,
  EditOutlined,
  EyeOutlined,
  PlusOutlined,
  ReloadOutlined,
  ThunderboltOutlined,
} from '@ant-design/icons';
import { useTranslation } from 'react-i18next';
import { api } from '../api/client';
import { getGroupTypeMeta, GroupEditorDrawer } from '../components/GroupEditorDrawer';
import { UdpBadge } from '../components/UdpBadge';
import { useAppData } from '../context/AppDataContext';
import type {
  GroupDelayTestResp,
  GroupDetailDto,
  GroupRuntimeDto,
  NodeDto,
  ProxyGroupDto,
  RegionOptionDto,
} from '../types';
import { copyWithMessage } from '../utils/clipboard';

export const GroupsPage: React.FC = () => {
  const { t } = useTranslation();
  const { message } = AntdApp.useApp();
  const { subscriptions: subs, refreshSystemStatus } = useAppData();
  const groupTypeMeta = useMemo(() => getGroupTypeMeta(t), [t]);

  const [groups, setGroups] = useState<ProxyGroupDto[]>([]);
  const [loading, setLoading] = useState(false);
  const [togglingIds, setTogglingIds] = useState<Record<string, boolean>>({});
  const [regions, setRegions] = useState<RegionOptionDto[]>([]);
  const [allNodes, setAllNodes] = useState<NodeDto[]>([]);

  const [editorOpen, setEditorOpen] = useState(false);
  const [editingGroup, setEditingGroup] = useState<ProxyGroupDto | null>(null);

  const [detailOpen, setDetailOpen] = useState(false);
  const [detailGroup, setDetailGroup] = useState<GroupDetailDto | null>(null);
  const [runtime, setRuntime] = useState<GroupRuntimeDto | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const [testingGroupId, setTestingGroupId] = useState<string | null>(null);
  const [lastDelayTest, setLastDelayTest] = useState<GroupDelayTestResp | null>(null);

  const loadGroups = useCallback(async () => {
    setLoading(true);
    try {
      const data = await api.listGroups();
      setGroups(data);
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('groups.loadError'));
    } finally {
      setLoading(false);
    }
  }, [message, t]);

  const loadMetadata = useCallback(async () => {
    try {
      const [regRes, nodeRes] = await Promise.all([
        api.listNodeRegions(),
        api.listNodes({ status: 'ACTIVE', enabled: true, page: 1, page_size: 500 }),
      ]);
      setRegions(regRes);
      setAllNodes(nodeRes.items);
    } catch {
      // Non-fatal metadata load
    }
  }, []);

  useEffect(() => {
    void loadGroups();
    void loadMetadata();
  }, [loadGroups, loadMetadata]);

  const openCreateDrawer = () => {
    setEditingGroup(null);
    setEditorOpen(true);
  };

  const openEditDrawer = (grp: ProxyGroupDto) => {
    setEditingGroup(grp);
    setEditorOpen(true);
  };

  const handleToggleEnabled = async (grp: ProxyGroupDto, enabled: boolean) => {
    setTogglingIds((prev) => ({ ...prev, [grp.id]: true }));
    setGroups((prev) => prev.map((g) => (g.id === grp.id ? { ...g, enabled } : g)));
    try {
      await api.updateGroup(grp.id, { enabled });
      message.success(
        t('groups.toggled', {
          name: grp.name,
          state: enabled ? t('common.enabled') : t('common.disabled'),
        })
      );
      void refreshSystemStatus();
    } catch (e: unknown) {
      setGroups((prev) => prev.map((g) => (g.id === grp.id ? { ...g, enabled: !enabled } : g)));
      message.error(e instanceof Error ? e.message : t('groups.toggleError'));
    } finally {
      setTogglingIds((prev) => {
        const next = { ...prev };
        delete next[grp.id];
        return next;
      });
    }
  };

  const handleDelete = async (grp: ProxyGroupDto) => {
    try {
      const res = await api.deleteGroup(grp.id);
      message.success(
        t('groups.deleted', {
          name: grp.name,
          portSuffix: res.released_port
            ? t('groups.deletedPortSuffix', { port: res.released_port })
            : '',
        })
      );
      if (detailGroup?.id === grp.id) {
        setDetailOpen(false);
      }
      void loadGroups();
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('groups.deleteError'));
    }
  };

  const fetchDetailAndRuntime = useCallback(
    async (groupId: string) => {
      setDetailLoading(true);
      try {
        const [det, rt] = await Promise.all([
          api.getGroup(groupId),
          api.getGroupRuntime(groupId).catch(() => null),
        ]);
        setDetailGroup(det);
        setRuntime(rt);
      } catch (e: unknown) {
        message.error(e instanceof Error ? e.message : t('groups.detailError'));
      } finally {
        setDetailLoading(false);
      }
    },
    [message, t]
  );

  const openDetailDrawer = (grp: ProxyGroupDto) => {
    setLastDelayTest(null);
    setDetailOpen(true);
    void fetchDetailAndRuntime(grp.id);
  };

  useEffect(() => {
    if (!detailOpen || !detailGroup?.id) return;
    const gid = detailGroup.id;
    let timer: number | null = null;
    let activeController: AbortController | null = null;

    const abortInFlight = () => {
      if (activeController) {
        activeController.abort();
        activeController = null;
      }
    };

    const pollOnce = () => {
      abortInFlight();
      const controller = new AbortController();
      activeController = controller;
      api
        .getGroupRuntime(gid, { signal: controller.signal, priority: 'low' })
        .then((rt) => {
          if (!controller.signal.aborted) {
            setRuntime(rt);
          }
        })
        .catch(() => {});
    };

    const startPolling = () => {
      if (timer !== null) return;
      timer = window.setInterval(pollOnce, 10000);
    };

    const stopPolling = () => {
      if (timer !== null) {
        window.clearInterval(timer);
        timer = null;
      }
      abortInFlight();
    };

    const handleVisibilityChange = () => {
      if (document.hidden) {
        stopPolling();
      } else {
        pollOnce();
        startPolling();
      }
    };

    if (!document.hidden) {
      startPolling();
    }
    document.addEventListener('visibilitychange', handleVisibilityChange);

    return () => {
      document.removeEventListener('visibilitychange', handleVisibilityChange);
      stopPolling();
    };
  }, [detailOpen, detailGroup?.id]);

  const handleDelayTest = async (grp: { id: string; name: string; group_type?: string }) => {
    setTestingGroupId(grp.id);
    try {
      const res = await api.delayTestGroup(grp.id);
      setLastDelayTest(res);
      const extra = res.now_display_name
        ? t('groups.delayCurrent', { name: res.now_display_name })
        : grp.group_type === 'load-balance'
        ? t('groups.delayLb')
        : '';
      message.success(
        t('groups.delayDone', {
          name: grp.name,
          alive: res.alive_count,
          tested: res.tested_count,
          extra,
        })
      );
      void loadGroups();
      if (detailOpen && detailGroup?.id === grp.id) {
        void fetchDetailAndRuntime(grp.id);
      }
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('groups.delayFail'));
    } finally {
      setTestingGroupId(null);
    }
  };

  return (
    <Space direction="vertical" size="middle" style={{ width: '100%' }}>
      <Card
        className="sp-card"
        title={t('groups.cardTitle')}
        extra={
          <Space>
            <Button icon={<ReloadOutlined />} onClick={() => void loadGroups()} loading={loading}>
              {t('common.refresh')}
            </Button>
            <Button type="primary" icon={<PlusOutlined />} onClick={openCreateDrawer}>
              {t('groups.createBtn')}
            </Button>
          </Space>
        }
      >
        <Alert
          type="info"
          showIcon
          style={{ marginBottom: 16 }}
          message={t('groups.infoBanner')}
        />

        <Table
          rowKey="id"
          loading={loading}
          dataSource={groups}
          size="small"
          scroll={{ x: 1200 }}
          pagination={false}
          locale={{ emptyText: t('groups.emptyTable') }}
          columns={[
            {
              title: t('groups.colName'),
              dataIndex: 'name',
              width: 190,
              render: (name: string, r: ProxyGroupDto) => (
                <Space direction="vertical" size={0}>
                  <Space size={6}>
                    <Typography.Link strong onClick={() => openDetailDrawer(r)}>
                      {name}
                    </Typography.Link>
                    {r.is_empty && <Tag color="error">{t('groups.emptyTag')}</Tag>}
                  </Space>
                  <Typography.Text type="secondary" style={{ fontSize: 12 }}>
                    {r.description || r.mihomo_name}
                  </Typography.Text>
                </Space>
              ),
            },
            {
              title: t('groups.colMode'),
              dataIndex: 'group_type',
              width: 175,
              render: (gt: string, r: ProxyGroupDto) => {
                const meta = groupTypeMeta[gt] || { label: gt, color: 'default', desc: '' };
                return (
                  <Space direction="vertical" size={0}>
                    <Tag color={meta.color}>{meta.label}</Tag>
                    {gt === 'load-balance' && r.lb_strategy && (
                      <Typography.Text type="secondary" style={{ fontSize: 11 }}>
                        {r.lb_strategy}
                      </Typography.Text>
                    )}
                    {gt === 'url-test' && (
                      <Typography.Text type="secondary" style={{ fontSize: 11 }}>
                        {t('groups.urlTestMeta', {
                          interval: r.interval_secs,
                          tol: r.tolerance_ms,
                          fails: r.max_failed_times,
                        })}
                      </Typography.Text>
                    )}
                  </Space>
                );
              },
            },
            {
              title: t('groups.colPortAddr'),
              width: 220,
              render: (_: unknown, r: ProxyGroupDto) =>
                r.port ? (
                  <Space direction="vertical" size={2}>
                    <Space size={4}>
                      <Tag color="purple" className="sp-mono" style={{ fontSize: 13 }}>
                        {r.port}
                      </Tag>
                      {r.local_http_proxy && (
                        <Tooltip title={t('groups.copyHttpTip', { url: r.local_http_proxy })}>
                          <Button
                            size="small"
                            type="link"
                            icon={<CopyOutlined />}
                            onClick={() => void copyWithMessage(r.local_http_proxy!, 'HTTP Proxy')}
                          >
                            HTTP
                          </Button>
                        </Tooltip>
                      )}
                      {r.local_socks5_proxy && (
                        <Tooltip title={t('groups.copySocksTip', { url: r.local_socks5_proxy })}>
                          <Button
                            size="small"
                            type="link"
                            icon={<CopyOutlined />}
                            onClick={() =>
                              void copyWithMessage(r.local_socks5_proxy!, 'SOCKS5 Proxy')
                            }
                          >
                            SOCKS5
                          </Button>
                        </Tooltip>
                      )}
                    </Space>
                    {r.lan_http_proxy && (
                      <Typography.Text type="secondary" className="sp-mono" style={{ fontSize: 11 }}>
                        LAN: {r.lan_http_proxy}
                      </Typography.Text>
                    )}
                  </Space>
                ) : (
                  '-'
                ),
            },
            {
              title: t('groups.colMembers'),
              width: 95,
              render: (_: unknown, r: ProxyGroupDto) => (
                <Space direction="vertical" size={0}>
                  <strong className="sp-num">{r.member_count}</strong>
                  {r.runtime_alive_count !== null && (
                    <Typography.Text type="secondary" style={{ fontSize: 11 }}>
                      {t('groups.aliveCount', { count: r.runtime_alive_count })}
                    </Typography.Text>
                  )}
                </Space>
              ),
            },
            {
              title: t('groups.colRuntime'),
              width: 245,
              render: (_: unknown, r: ProxyGroupDto) => {
                if (!r.enabled) {
                  return <Tag>{t('common.disabled')}</Tag>;
                }
                if (!r.mihomo_available) {
                  return <Tag color="warning">{t('groups.controllerUnreachable')}</Tag>;
                }
                if (r.is_empty) {
                  return <Tag color="error">{t('groups.emptyReject')}</Tag>;
                }
                if (r.group_type === 'load-balance') {
                  if (r.runtime_alive_count !== null && r.runtime_alive_count > 0) {
                    return (
                      <Space direction="vertical" size={2}>
                        <Tag color="purple" style={{ width: 'fit-content' }}>
                          {t('groups.lbActive', { count: r.runtime_alive_count })}
                        </Tag>
                        <Typography.Text type="secondary" style={{ fontSize: 11 }}>
                          {t('groups.lbMeta', {
                            strategy: r.lb_strategy || 'consistent-hashing',
                          })}
                        </Typography.Text>
                      </Space>
                    );
                  }
                  if (r.runtime_alive_count === 0) {
                    return (
                      <Space direction="vertical" size={2}>
                        <Tag color="error" style={{ width: 'fit-content' }}>
                          {t('groups.lbNoneAlive')}
                        </Tag>
                        <Typography.Text type="secondary" style={{ fontSize: 11 }}>
                          {t('groups.lbAllUnreachable')}
                        </Typography.Text>
                      </Space>
                    );
                  }
                  return <Typography.Text type="secondary">{t('groups.waitingProbe')}</Typography.Text>;
                }
                if (!r.runtime_now_display_name) {
                  return <Typography.Text type="secondary">{t('groups.waitingProbe')}</Typography.Text>;
                }
                return (
                  <Space direction="vertical" size={0}>
                    <Typography.Text ellipsis style={{ maxWidth: 220 }} strong>
                      {r.runtime_now_display_name}
                    </Typography.Text>
                    {r.runtime_now_delay_ms !== null && (
                      <Tag color="green" className="sp-num" style={{ width: 'fit-content' }}>
                        {r.runtime_now_delay_ms} ms
                      </Tag>
                    )}
                  </Space>
                );
              },
            },
            {
              title: t('nodes.colEnabled'),
              width: 75,
              render: (_: unknown, r: ProxyGroupDto) => (
                <Switch
                  size="small"
                  checked={r.enabled}
                  loading={Boolean(togglingIds[r.id])}
                  onChange={(checked) => void handleToggleEnabled(r, checked)}
                />
              ),
            },
            {
              title: t('common.actions'),
              width: 230,
              fixed: 'right',
              render: (_: unknown, r: ProxyGroupDto) => (
                <Space size={4}>
                  <Button size="small" icon={<EyeOutlined />} onClick={() => openDetailDrawer(r)}>
                    {t('common.detail')}
                  </Button>
                  <Button
                    size="small"
                    icon={<ThunderboltOutlined />}
                    loading={testingGroupId === r.id}
                    disabled={!r.enabled || r.is_empty}
                    onClick={() => void handleDelayTest(r)}
                  >
                    {t('groups.btnTest')}
                  </Button>
                  <Button
                    size="small"
                    className="app-icon-btn"
                    aria-label={t('groups.editAria', { name: r.name })}
                    icon={<EditOutlined />}
                    onClick={() => openEditDrawer(r)}
                  />
                  <Popconfirm
                    title={t('groups.deleteConfirmTitle', { name: r.name })}
                    description={t('groups.deleteConfirmDesc')}
                    onConfirm={() => void handleDelete(r)}
                    okText={t('common.delete')}
                    cancelText={t('common.cancel')}
                  >
                    <Button
                      size="small"
                      danger
                      className="app-icon-btn"
                      aria-label={t('groups.deleteAria', { name: r.name })}
                      icon={<DeleteOutlined />}
                    />
                  </Popconfirm>
                </Space>
              ),
            },
          ]}
        />
      </Card>

      <GroupEditorDrawer
        open={editorOpen}
        editingGroup={editingGroup}
        regions={regions}
        subscriptions={subs}
        allNodes={allNodes}
        onClose={() => setEditorOpen(false)}
        onSaved={() => {
          void loadGroups();
          void refreshSystemStatus();
        }}
      />

      <Drawer
        title={
          detailGroup
            ? t('groups.detailTitle', { name: detailGroup.name })
            : t('groups.detailTitleDefault')
        }
        open={detailOpen}
        onClose={() => setDetailOpen(false)}
        width={780}
        extra={
          detailGroup && (
            <Space>
              <Button
                icon={<ReloadOutlined />}
                onClick={() => void fetchDetailAndRuntime(detailGroup.id)}
                loading={detailLoading}
              >
                {t('groups.btnRefreshStatus')}
              </Button>
              <Button
                type="primary"
                icon={<ThunderboltOutlined />}
                loading={testingGroupId === detailGroup.id}
                disabled={!detailGroup.enabled || detailGroup.is_empty}
                onClick={() => void handleDelayTest(detailGroup)}
              >
                {t('groups.btnTestNow')}
              </Button>
            </Space>
          )
        }
      >
        {detailGroup && (
          <Space direction="vertical" size="middle" style={{ width: '100%' }}>
            <Descriptions bordered size="small" column={2}>
              <Descriptions.Item label={t('groups.descMode')}>
                <Tag color={groupTypeMeta[detailGroup.group_type]?.color || 'default'}>
                  {groupTypeMeta[detailGroup.group_type]?.label || detailGroup.group_type}
                </Tag>
              </Descriptions.Item>
              <Descriptions.Item label={t('groups.descPort')}>
                {detailGroup.port ? (
                  <Tag color="purple" className="sp-mono">
                    {detailGroup.port}
                  </Tag>
                ) : (
                  '-'
                )}
              </Descriptions.Item>
              <Descriptions.Item label={t('groups.descLocalHttp')}>
                {detailGroup.local_http_proxy ? (
                  <Space size={4}>
                    <code>{detailGroup.local_http_proxy}</code>
                    <Button
                      size="small"
                      type="link"
                      className="app-icon-btn"
                      aria-label={t('groups.descLocalHttp')}
                      icon={<CopyOutlined />}
                      onClick={() =>
                        void copyWithMessage(detailGroup.local_http_proxy!, 'HTTP Proxy')
                      }
                    />
                  </Space>
                ) : (
                  '-'
                )}
              </Descriptions.Item>
              <Descriptions.Item label={t('groups.descLocalSocks5')}>
                {detailGroup.local_socks5_proxy ? (
                  <Space size={4}>
                    <code>{detailGroup.local_socks5_proxy}</code>
                    <Button
                      size="small"
                      type="link"
                      className="app-icon-btn"
                      aria-label={t('groups.descLocalSocks5')}
                      icon={<CopyOutlined />}
                      onClick={() =>
                        void copyWithMessage(detailGroup.local_socks5_proxy!, 'SOCKS5 Proxy')
                      }
                    />
                  </Space>
                ) : (
                  '-'
                )}
              </Descriptions.Item>
              <Descriptions.Item label={t('groups.descTestUrl')} span={2}>
                <code>{detailGroup.test_url}</code>
              </Descriptions.Item>
              <Descriptions.Item label={t('groups.descTestParams')} span={2}>
                {t('groups.paramsSummary', {
                  interval: detailGroup.interval_secs,
                  timeout: detailGroup.timeout_ms,
                  tol:
                    detailGroup.group_type === 'url-test'
                      ? ` · ±${detailGroup.tolerance_ms}ms`
                      : '',
                  lb:
                    detailGroup.group_type === 'load-balance' && detailGroup.lb_strategy
                      ? ` · ${detailGroup.lb_strategy}`
                      : '',
                  fails: detailGroup.max_failed_times,
                  lazy: detailGroup.lazy ? t('groups.lazyOn') : t('groups.lazyOff'),
                })}
              </Descriptions.Item>
              <Descriptions.Item label={t('groups.descRuntime')} span={2}>
                {detailGroup.is_empty ? (
                  <Tag color="error">{t('groups.emptyReject')}</Tag>
                ) : detailGroup.group_type === 'load-balance' ? (
                  (() => {
                    const totalMembers = runtime?.members.length ?? detailGroup.member_count;
                    const alive = runtime
                      ? runtime.members.filter((m) => m.alive).length
                      : detailGroup.runtime_alive_count;
                    if (alive !== null && alive > 0) {
                      return (
                        <Space wrap>
                          <Tag color="purple">{t('groups.lbDetailTag')}</Tag>
                          <span>
                            {t('groups.lbDetailDesc', {
                              alive,
                              total: totalMembers,
                              strategy: detailGroup.lb_strategy || 'consistent-hashing',
                            })}
                          </span>
                        </Space>
                      );
                    }
                    if (alive === 0) {
                      return (
                        <Tag color="error">
                          {t('groups.lbDetailZero', { total: totalMembers })}
                        </Tag>
                      );
                    }
                    return (
                      <Typography.Text type="secondary">{t('groups.waitingProbe')}</Typography.Text>
                    );
                  })()
                ) : runtime?.now_display_name ? (
                  <Space>
                    <Tag color="green">{t('groups.currentEgressTag')}</Tag>
                    <strong>{runtime.now_display_name}</strong>
                    {runtime.now_delay_ms !== null && (
                      <Tag className="sp-num">{runtime.now_delay_ms} ms</Tag>
                    )}
                  </Space>
                ) : (
                  <Typography.Text type="secondary">{t('groups.noCurrentHint')}</Typography.Text>
                )}
              </Descriptions.Item>
            </Descriptions>

            {detailGroup.is_empty && (
              <Alert type="warning" showIcon message={t('groups.emptyAlert')} />
            )}
            {runtime?.all_failed && (
              <Alert type="error" showIcon message={t('groups.allFailedAlert')} />
            )}
            {detailGroup.warnings.length > 0 && (
              <Alert type="warning" showIcon message={detailGroup.warnings.join('; ')} />
            )}
            {lastDelayTest && (
              <Alert
                type="success"
                showIcon
                message={
                  detailGroup.group_type === 'load-balance'
                    ? t('groups.manualDelayLb', {
                        alive: lastDelayTest.alive_count,
                        tested: lastDelayTest.tested_count,
                      })
                    : t('groups.manualDelaySingle', {
                        alive: lastDelayTest.alive_count,
                        tested: lastDelayTest.tested_count,
                        now: lastDelayTest.now_display_name || '-',
                      })
                }
              />
            )}

            <Card
              size="small"
              title={t('groups.runtimeTableTitle', {
                count: runtime?.members.length ?? detailGroup.members.length,
              })}
            >
              <Table
                rowKey="mihomo_name"
                size="small"
                loading={detailLoading}
                dataSource={runtime?.members || []}
                pagination={{ pageSize: 15, size: 'small' }}
                locale={{ emptyText: t('groups.runtimeEmpty') }}
                columns={[
                  {
                    title: t('groups.colNode'),
                    dataIndex: 'display_name',
                    render: (name: string, m) => (
                      <Space>
                        {m.is_current && <Tag color="green">{t('groups.currentTag')}</Tag>}
                        <span>{name}</span>
                        <UdpBadge udpOk={m.udp_ok} udpConfigured={m.udp_configured} compact />
                      </Space>
                    ),
                  },
                  {
                    title: t('groups.colUpstream'),
                    dataIndex: 'subscription_name',
                    width: 140,
                    render: (s: string | null) => s || '-',
                  },
                  {
                    title: t('common.status'),
                    width: 85,
                    render: (_: unknown, m) => (
                      <Tag color={m.alive ? 'success' : 'error'}>
                        {m.alive ? t('groups.aliveTag') : t('groups.deadTag')}
                      </Tag>
                    ),
                  },
                  {
                    title: t('groups.colDelay'),
                    dataIndex: 'last_delay_ms',
                    width: 95,
                    render: (d: number | null) => (
                      <span className="sp-num">{d !== null ? `${d} ms` : '-'}</span>
                    ),
                  },
                ]}
              />
            </Card>
          </Space>
        )}
      </Drawer>
    </Space>
  );
};

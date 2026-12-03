import React, { useEffect, useState, useCallback } from 'react';
import {
  Card,
  Row,
  Col,
  Table,
  Tag,
  Button,
  Space,
  Select,
  InputNumber,
  Checkbox,
  Skeleton,
  App as AntdApp,
} from 'antd';
import { ThunderboltOutlined, ReloadOutlined } from '@ant-design/icons';
import { useTranslation } from 'react-i18next';
import { api } from '../api/client';
import { useAppData } from '../context/AppDataContext';
import type { NodeHealthCheckRow } from '../types';
import { formatRegionDisplay } from '../utils/region';
import { formatDateTime } from '../utils/format';

export const HealthPage: React.FC = () => {
  const { t } = useTranslation();
  const { message } = AntdApp.useApp();
  const { subscriptions: subs } = useAppData();

  const [summary, setSummary] = useState<{
    total_nodes: number;
    active_runnable_nodes: number;
    latest_listener_up: number;
    latest_proxy_ok: number;
    latest_proxy_failed: number;
    udp_ok_count?: number;
    udp_failed_count?: number;
    avg_latency_ms: number | null;
  } | null>(null);
  const [checks, setChecks] = useState<NodeHealthCheckRow[]>([]);
  const [subFilter, setSubFilter] = useState<string | undefined>();
  const [limit, setLimit] = useState<number>(15);
  const [checkEgress, setCheckEgress] = useState(true);
  const [loading, setLoading] = useState(false);
  const [running, setRunning] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const [s, c] = await Promise.all([api.getHealthSummary(), api.listHealthChecks(100)]);
      setSummary(s);
      setChecks(c);
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('health.loadError'));
    } finally {
      setLoading(false);
    }
  }, [message, t]);

  useEffect(() => {
    void load();
  }, [load]);

  const runBatch = async () => {
    setRunning(true);
    try {
      const res = await api.batchHealthCheck({
        subscription_id: subFilter,
        limit,
        check_egress: checkEgress,
      });
      message.success(
        t('health.batchDone', {
          checked: res.checked,
          ok: res.proxy_ok_count,
          udp: res.udp_ok_count ?? 0,
          failed: res.proxy_failed_count,
        })
      );
      void load();
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('health.batchError'));
    } finally {
      setRunning(false);
    }
  };

  return (
    <Space direction="vertical" size="middle" style={{ width: '100%' }}>
      <Row gutter={[16, 16]}>
        <Col xs={12} md={4}>
          <div className="sp-kpi-card sp-kpi-card--static">
            {loading && !summary ? (
              <Skeleton active title={{ width: '60%' }} paragraph={{ rows: 1, width: '40%' }} />
            ) : (
              <>
                <div className="sp-kpi-header">{t('health.kpiRunnable')}</div>
                <div className="sp-kpi-value">{summary?.active_runnable_nodes ?? 0}</div>
              </>
            )}
          </div>
        </Col>
        <Col xs={12} md={5}>
          <div className="sp-kpi-card sp-kpi-card--static">
            {loading && !summary ? (
              <Skeleton active title={{ width: '60%' }} paragraph={{ rows: 1, width: '40%' }} />
            ) : (
              <>
                <div className="sp-kpi-header">{t('health.kpiListenerUp')}</div>
                <div className="sp-kpi-value sp-kpi-value--accent">
                  {summary?.latest_listener_up ?? 0}
                </div>
              </>
            )}
          </div>
        </Col>
        <Col xs={12} md={5}>
          <div className="sp-kpi-card sp-kpi-card--static">
            {loading && !summary ? (
              <Skeleton active title={{ width: '60%' }} paragraph={{ rows: 1, width: '40%' }} />
            ) : (
              <>
                <div className="sp-kpi-header">{t('health.kpiDualOk')}</div>
                <div className="sp-kpi-value sp-kpi-value--success">
                  {summary?.latest_proxy_ok ?? 0}
                </div>
              </>
            )}
          </div>
        </Col>
        <Col xs={12} md={5}>
          <div className="sp-kpi-card sp-kpi-card--static">
            {loading && !summary ? (
              <Skeleton active title={{ width: '60%' }} paragraph={{ rows: 1, width: '40%' }} />
            ) : (
              <>
                <div className="sp-kpi-header">{t('health.kpiUdpOk')}</div>
                <div className="sp-kpi-value sp-kpi-value--purple">
                  {summary?.udp_ok_count ?? 0}
                  {summary?.udp_failed_count ? (
                    <span className="sp-kpi-suffix">
                      {t('health.kpiUdpFailSuffix', { count: summary.udp_failed_count })}
                    </span>
                  ) : null}
                </div>
              </>
            )}
          </div>
        </Col>
        <Col xs={12} md={5}>
          <div className="sp-kpi-card sp-kpi-card--static">
            {loading && !summary ? (
              <Skeleton active title={{ width: '60%' }} paragraph={{ rows: 1, width: '40%' }} />
            ) : (
              <>
                <div className="sp-kpi-header">{t('health.kpiAvgLatency')}</div>
                <div className="sp-kpi-value">
                  {summary?.avg_latency_ms ?? '-'}
                  {summary?.avg_latency_ms != null && <span className="sp-kpi-suffix">ms</span>}
                </div>
              </>
            )}
          </div>
        </Col>
      </Row>

      <Card
        className="sp-card"
        title={t('health.cardTitle')}
        extra={
          <Button icon={<ReloadOutlined />} loading={loading} onClick={() => void load()}>
            {t('common.refresh')}
          </Button>
        }
      >
        <div className="sp-toolbar">
          <div className="sp-toolbar-filters">
            <Select
              allowClear
              placeholder={t('health.filterUpstream')}
              style={{ width: 175 }}
              value={subFilter}
              onChange={setSubFilter}
              options={subs.map((s) => ({ value: s.id, label: `[${s.short_code}] ${s.name}` }))}
            />
            <Space size={6}>
              <span className="app-muted-text" style={{ fontSize: 12 }}>
                {t('health.sampleLimit')}
              </span>
              <InputNumber
                min={1}
                max={300}
                value={limit}
                onChange={(v) => setLimit(v || 15)}
                style={{ width: 76 }}
              />
            </Space>
            <Checkbox checked={checkEgress} onChange={(e) => setCheckEgress(e.target.checked)}>
              {t('health.checkEgress')}
            </Checkbox>
          </div>
          <div className="sp-toolbar-actions">
            <Button
              type="primary"
              icon={<ThunderboltOutlined />}
              loading={running}
              onClick={runBatch}
            >
              {t('health.btnRunBatch')}
            </Button>
          </div>
        </div>

        <Table
          rowKey="id"
          loading={loading}
          dataSource={checks}
          size="small"
          scroll={{ x: 1180 }}
          pagination={{
            pageSize: 20,
            showTotal: (tot) => t('common.totalCount', { count: tot }),
          }}
          columns={[
            {
              title: t('health.colNodeId'),
              dataIndex: 'node_id',
              width: 105,
              render: (v: string) => <code className="sp-code">{v.slice(0, 8)}</code>,
            },
            {
              title: t('health.colListener'),
              dataIndex: 'listener_status',
              width: 120,
              render: (s: string) => <Tag color={s === 'listener_up' ? 'blue' : 'red'}>{s}</Tag>,
            },
            {
              title: t('health.colProxyStatus'),
              dataIndex: 'proxy_status',
              width: 165,
              render: (s: string) => (
                <Tag
                  color={
                    s === 'proxy_connectivity_ok'
                      ? 'green'
                      : s === 'proxy_partial'
                      ? 'orange'
                      : 'red'
                  }
                >
                  {s}
                </Tag>
              ),
            },
            {
              title: t('health.colProtocols'),
              width: 215,
              render: (_: unknown, r: NodeHealthCheckRow) => (
                <Space size={4}>
                  <Tag color={r.http_ok ? 'green' : 'red'}>HTTP {r.http_ok ? '✓' : '✗'}</Tag>
                  <Tag color={r.socks5_ok ? 'green' : 'red'}>S5 {r.socks5_ok ? '✓' : '✗'}</Tag>
                  {r.udp_ok === true ? (
                    <Tag color="purple">UDP ✓</Tag>
                  ) : r.udp_ok === false ? (
                    <Tag color="red">UDP ✗</Tag>
                  ) : (
                    <Tag>UDP -</Tag>
                  )}
                </Space>
              ),
            },
            {
              title: t('health.colLatency'),
              dataIndex: 'latency_ms',
              width: 85,
              render: (v: number | null) => (
                <span className="sp-num">{v != null ? `${v}ms` : '-'}</span>
              ),
            },
            {
              title: t('health.colEgressRegion'),
              width: 130,
              render: (_: unknown, r: NodeHealthCheckRow) =>
                r.egress_country_code || r.egress_region ? (
                  <Tag color="blue">
                    {formatRegionDisplay(r.egress_country_code, r.egress_region)}
                  </Tag>
                ) : (
                  '-'
                ),
            },
            {
              title: t('health.colEgressIp'),
              dataIndex: 'egress_ip',
              width: 140,
              render: (v: string | null) => (v ? <code className="sp-code">{v}</code> : '-'),
            },
            { title: t('health.colTarget'), dataIndex: 'test_target', ellipsis: true },
            { title: t('health.colError'), dataIndex: 'error_message_redacted', ellipsis: true },
            {
              title: t('health.colCheckedAt'),
              dataIndex: 'checked_at',
              width: 155,
              render: (v: string) => (
                <time dateTime={v} className="sp-num">
                  {formatDateTime(v)}
                </time>
              ),
            },
          ]}
        />
      </Card>
    </Space>
  );
};

import React, { useEffect, useState, useCallback } from 'react';
import { Card, Table, Tag, Space, Select, Button, Modal, Descriptions, App as AntdApp } from 'antd';
import { ReloadOutlined, EyeOutlined } from '@ant-design/icons';
import { useTranslation } from 'react-i18next';
import { api } from '../api/client';
import { useAppData } from '../context/AppDataContext';
import type { SyncRunRow } from '../types';
import { formatDateTime } from '../utils/format';

function formatDiffSummary(raw: string): string {
  try {
    return JSON.stringify(JSON.parse(raw), null, 2);
  } catch {
    return raw;
  }
}

export const SyncHistoryPage: React.FC = () => {
  const { t } = useTranslation();
  const { message } = AntdApp.useApp();
  const { subscriptions: subs } = useAppData();
  const [runs, setRuns] = useState<SyncRunRow[]>([]);
  const [total, setTotal] = useState(0);
  const [page, setPage] = useState(1);
  const [subFilter, setSubFilter] = useState<string | undefined>();
  const [loading, setLoading] = useState(false);
  const [detail, setDetail] = useState<SyncRunRow | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const res = await api.listSyncRuns({ subscription_id: subFilter, page, page_size: 20 });
      setRuns(res.items);
      setTotal(res.total);
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('syncHistory.loadError'));
    } finally {
      setLoading(false);
    }
  }, [message, subFilter, page, t]);

  useEffect(() => {
    void load();
  }, [load]);

  return (
    <Space direction="vertical" size="middle" style={{ width: '100%' }}>
      <Card
        className="sp-card"
        title={t('syncHistory.cardTitle')}
        extra={
          <Space>
            <Select
              allowClear
              placeholder={t('syncHistory.filterUpstream')}
              style={{ width: 180 }}
              value={subFilter}
              onChange={(v) => {
                setSubFilter(v);
                setPage(1);
              }}
              options={subs.map((s) => ({ value: s.id, label: `[${s.short_code}] ${s.name}` }))}
            />
            <Button icon={<ReloadOutlined />} onClick={() => void load()}>
              {t('common.refresh')}
            </Button>
          </Space>
        }
      >
        <Table
          rowKey="id"
          loading={loading}
          dataSource={runs}
          size="small"
          scroll={{ x: 960 }}
          pagination={{ current: page, pageSize: 20, total, onChange: setPage }}
          columns={[
            {
              title: t('syncHistory.colUpstream'),
              render: (_: unknown, r: SyncRunRow) =>
                r.subscription_name || <Tag color="purple">{t('syncHistory.allUpstreamsTag')}</Tag>,
            },
            { title: t('syncHistory.colTrigger'), dataIndex: 'trigger_type', width: 95 },
            {
              title: t('syncHistory.colMode'),
              dataIndex: 'mode',
              width: 85,
              render: (m: string) => <Tag color={m === 'apply' ? 'blue' : 'default'}>{m}</Tag>,
            },
            {
              title: t('syncHistory.colStatus'),
              dataIndex: 'status',
              width: 100,
              render: (s: string) => (
                <Tag
                  color={
                    s === 'succeeded'
                      ? 'green'
                      : s === 'partial'
                      ? 'orange'
                      : s === 'running'
                      ? 'processing'
                      : 'red'
                  }
                >
                  {s}
                </Tag>
              ),
            },
            { title: t('syncHistory.colSource'), dataIndex: 'source_node_count', width: 75 },
            {
              title: t('syncHistory.colDelta'),
              render: (_: unknown, r: SyncRunRow) => (
                <Space size={4} wrap>
                  <Tag color="green">+{r.added_count}</Tag>
                  <Tag color="blue">~{r.modified_count}</Tag>
                  <Tag>{t('syncHistory.tagRen', { n: r.renamed_count })}</Tag>
                  <Tag color="orange">{t('syncHistory.tagMiss', { n: r.missing_count })}</Tag>
                  <Tag color="cyan">{t('syncHistory.tagRec', { n: r.recovered_count })}</Tag>
                  <Tag>{t('syncHistory.tagDel', { n: r.deleted_count })}</Tag>
                  {r.incompatible_count > 0 && (
                    <Tag color="red">{t('syncHistory.tagIncompat', { n: r.incompatible_count })}</Tag>
                  )}
                  {r.ambiguous_count > 0 && (
                    <Tag color="purple">{t('syncHistory.tagAmbig', { n: r.ambiguous_count })}</Tag>
                  )}
                </Space>
              ),
            },
            {
              title: t('syncHistory.colStartedAt'),
              dataIndex: 'started_at',
              width: 155,
              render: (v: string) => (
                <time dateTime={v} className="sp-num">
                  {formatDateTime(v)}
                </time>
              ),
            },
            {
              title: t('common.actions'),
              width: 85,
              render: (_: unknown, r: SyncRunRow) => (
                <Button size="small" icon={<EyeOutlined />} onClick={() => setDetail(r)}>
                  {t('common.detail')}
                </Button>
              ),
            },
          ]}
        />
      </Card>

      <Modal
        title={t('syncHistory.modalTitle', { id: detail?.id.slice(0, 8) || '' })}
        open={!!detail}
        width={680}
        footer={<Button onClick={() => setDetail(null)}>{t('common.close')}</Button>}
        onCancel={() => setDetail(null)}
      >
        {detail && (
          <Descriptions bordered size="small" column={1}>
            <Descriptions.Item label={t('syncHistory.descRunId')}>
              <code className="sp-code">{detail.id}</code>
            </Descriptions.Item>
            <Descriptions.Item label={t('syncHistory.descScope')}>
              {detail.subscription_name || t('syncHistory.scopeAll')}
            </Descriptions.Item>
            <Descriptions.Item label={t('syncHistory.descModeStatus')}>
              {detail.mode} / {detail.status}
            </Descriptions.Item>
            <Descriptions.Item label={t('syncHistory.descWindow')}>
              <time dateTime={detail.started_at}>{formatDateTime(detail.started_at)}</time> ~{' '}
              {detail.finished_at ? (
                <time dateTime={detail.finished_at}>{formatDateTime(detail.finished_at)}</time>
              ) : (
                t('common.running')
              )}
            </Descriptions.Item>
            {detail.error_code && (
              <Descriptions.Item label={t('syncHistory.descError')}>
                <Tag color="red">{detail.error_code}</Tag> {detail.error_message_redacted}
              </Descriptions.Item>
            )}
            {detail.config_revision_id && (
              <Descriptions.Item label={t('syncHistory.descRevision')}>
                <code className="sp-code">{detail.config_revision_id}</code>
              </Descriptions.Item>
            )}
            {detail.diff_summary_json && (
              <Descriptions.Item label={t('syncHistory.descDiff')}>
                <pre
                  className="app-code-pre"
                  style={{ maxHeight: 280 }}
                  tabIndex={0}
                  role="region"
                  aria-label={t('syncHistory.descDiff')}
                >
                  <code>{formatDiffSummary(detail.diff_summary_json)}</code>
                </pre>
              </Descriptions.Item>
            )}
          </Descriptions>
        )}
      </Modal>
    </Space>
  );
};

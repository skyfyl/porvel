import React, { useEffect, useState, useCallback, useRef } from 'react';
import {
  Card,
  Table,
  Button,
  Space,
  Tag,
  Switch,
  Modal,
  Form,
  Input,
  InputNumber,
  Select,
  Radio,
  Popconfirm,
  Descriptions,
  Tooltip,
  Alert,
  App as AntdApp,
} from 'antd';
import {
  PlusOutlined,
  SyncOutlined,
  ExperimentOutlined,
  EditOutlined,
  DeleteOutlined,
  ReloadOutlined,
  UploadOutlined,
} from '@ant-design/icons';
import { useTranslation } from 'react-i18next';
import { api } from '../api/client';
import { useAppData } from '../context/AppDataContext';
import type { FetchTestResult, StaticParsePreviewResp, SubscriptionDto } from '../types';
import { formatDateTime } from '../utils/format';

export const SubscriptionsPage: React.FC = () => {
  const { t } = useTranslation();
  const { message } = AntdApp.useApp();
  const { refreshSubscriptions, refreshSystemStatus } = useAppData();
  const [items, setItems] = useState<SubscriptionDto[]>([]);
  const [total, setTotal] = useState(0);
  const [page, setPage] = useState(1);
  const [loading, setLoading] = useState(false);
  const [modalOpen, setModalOpen] = useState(false);
  const [editing, setEditing] = useState<SubscriptionDto | null>(null);
  const [testResult, setTestResult] = useState<{ name: string; result: FetchTestResult } | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [togglingId, setTogglingId] = useState<string | null>(null);
  const [form] = Form.useForm();

  // Static proxy list live preview state
  const [staticPreview, setStaticPreview] = useState<StaticParsePreviewResp | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const fileInputRef = useRef<HTMLInputElement>(null);

  const watchedSourceType = Form.useWatch('source_type', form) || 'direct_yaml';
  const watchedRef = Form.useWatch('sub_store_ref', form) || '';
  const watchedDefaultProto = (Form.useWatch('static_default_protocol', form) || 'http') as
    | 'http'
    | 'socks5';

  const load = useCallback(
    async (p = page) => {
      setLoading(true);
      try {
        const res = await api.listSubscriptions({ page: p, page_size: 20 });
        setItems(res.items);
        setTotal(res.total);
      } catch (e: unknown) {
        message.error(e instanceof Error ? e.message : t('subscriptions.loadError'));
      } finally {
        setLoading(false);
      }
    },
    [message, page, t]
  );

  useEffect(() => {
    void load(page);
  }, [load, page]);

  // Debounced server preview for static_list textarea
  useEffect(() => {
    if (!modalOpen || watchedSourceType !== 'static_list') {
      setStaticPreview(null);
      return;
    }
    const trimmed = String(watchedRef || '').trim();
    if (!trimmed) {
      setStaticPreview(null);
      return;
    }
    const timer = window.setTimeout(() => {
      setPreviewLoading(true);
      api
        .parseStaticPreview(trimmed, watchedDefaultProto)
        .then((res) => setStaticPreview(res))
        .catch(() => setStaticPreview(null))
        .finally(() => setPreviewLoading(false));
    }, 320);
    return () => window.clearTimeout(timer);
  }, [modalOpen, watchedSourceType, watchedRef, watchedDefaultProto]);

  const openCreate = () => {
    setEditing(null);
    setStaticPreview(null);
    form.resetFields();
    form.setFieldsValue({
      source_type: 'direct_yaml',
      static_default_protocol: 'http',
      output_format: 'mihomo',
      enabled: true,
      sync_interval_minutes: 360,
    });
    setModalOpen(true);
  };

  const openEdit = (row: SubscriptionDto) => {
    setEditing(row);
    setStaticPreview(null);
    form.setFieldsValue({
      name: row.name,
      source_type: row.source_type,
      static_default_protocol: row.static_default_protocol || 'http',
      sub_store_ref: '',
      sync_interval_minutes: row.sync_interval_minutes,
      enabled: row.enabled,
    });
    setModalOpen(true);
  };

  const handleFileImport = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    try {
      const text = await file.text();
      form.setFieldValue('sub_store_ref', text);
      const lineCount = text.split(/\r?\n/).filter((l) => l.trim()).length;
      message.success(t('subscriptions.fileImported', { name: file.name, lines: lineCount }));
    } catch {
      message.error(t('subscriptions.fileReadError'));
    } finally {
      e.target.value = '';
    }
  };

  const handleSave = async () => {
    try {
      const values = await form.validateFields();
      if (editing) {
        const payload: Partial<{
          name: string;
          sub_store_ref: string;
          source_type: string;
          static_default_protocol: 'http' | 'socks5';
          enabled: boolean;
          sync_interval_minutes: number;
        }> = {
          name: values.name,
          source_type: values.source_type,
          sync_interval_minutes: values.sync_interval_minutes ?? 360,
          enabled: values.enabled,
        };
        if (values.source_type === 'static_list') {
          payload.static_default_protocol = values.static_default_protocol || 'http';
        }
        if (values.sub_store_ref && values.sub_store_ref.trim()) {
          payload.sub_store_ref = values.sub_store_ref.trim();
        }
        await api.updateSubscription(editing.id, payload);
        message.success(t('subscriptions.updated'));
      } else {
        await api.createSubscription({
          name: values.name,
          source_type: values.source_type,
          sub_store_ref: values.sub_store_ref.trim(),
          static_default_protocol:
            values.source_type === 'static_list'
              ? values.static_default_protocol || 'http'
              : undefined,
          sync_interval_minutes: values.sync_interval_minutes ?? 360,
          enabled: values.enabled,
        });
        message.success(t('subscriptions.created'));
      }
      setModalOpen(false);
      await Promise.all([load(), refreshSubscriptions(true), refreshSystemStatus()]);
    } catch (e: unknown) {
      if (e instanceof Error && e.message) {
        message.error(e.message);
      }
    }
  };

  const handleTest = async (row: SubscriptionDto) => {
    setBusyId(row.id);
    try {
      const res = await api.testSubscription(row.id);
      setTestResult({ name: row.name, result: res });
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('subscriptions.testFail'));
    } finally {
      setBusyId(null);
    }
  };

  const handleSync = async (row: SubscriptionDto, mode: 'dry_run' | 'apply', forceApply = false) => {
    setBusyId(row.id);
    try {
      const res = await api.syncSubscription(row.id, mode, forceApply);
      message.info(
        t('subscriptions.syncStarted', {
          name: row.name,
          mode,
          force: forceApply ? t('subscriptions.forceSuffix') : '',
        })
      );
      for (let i = 0; i < 40; i++) {
        await new Promise((r) => setTimeout(r, 1200));
        const run = await api.getSyncRun(res.sync_run_id, { priority: 'low' });
        if (run.status !== 'running') {
          if (run.status === 'succeeded') {
            message.success(
              t('subscriptions.syncSuccess', {
                name: row.name,
                mode,
                source: run.source_node_count,
                added: run.added_count,
                modified: run.modified_count,
                renamed: run.renamed_count,
                missing: run.missing_count,
              })
            );
          } else {
            message.error(
              t('subscriptions.syncFailed', {
                name: row.name,
                reason: run.error_message_redacted || run.error_code,
              })
            );
          }
          break;
        }
      }
      await Promise.all([load(), refreshSubscriptions(true), refreshSystemStatus()]);
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('subscriptions.syncError'));
    } finally {
      setBusyId(null);
    }
  };

  const handleToggleEnabled = async (row: SubscriptionDto, enabled: boolean) => {
    setTogglingId(row.id);
    setItems((prev) => prev.map((it) => (it.id === row.id ? { ...it, enabled } : it)));
    try {
      await api.updateSubscription(row.id, { enabled });
      message.success(
        enabled
          ? t('subscriptions.enabledMsg', { name: row.name })
          : t('subscriptions.disabledMsg', { name: row.name })
      );
      await Promise.all([refreshSubscriptions(true), refreshSystemStatus()]);
    } catch (e: unknown) {
      setItems((prev) => prev.map((it) => (it.id === row.id ? { ...it, enabled: !enabled } : it)));
      message.error(e instanceof Error ? e.message : t('subscriptions.toggleError'));
    } finally {
      setTogglingId(null);
    }
  };

  const handleDelete = async (row: SubscriptionDto) => {
    try {
      await api.deleteSubscription(row.id);
      message.success(t('subscriptions.deletedMsg', { name: row.name }));
      await Promise.all([load(), refreshSubscriptions(true), refreshSystemStatus()]);
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('subscriptions.deleteError'));
    }
  };

  const renderSourceTypeTag = (r: SubscriptionDto) => {
    if (r.source_type === 'static_list') {
      return (
        <Space size={4} wrap>
          <Tag color="purple">{t('subscriptions.typeStaticList')}</Tag>
          {r.static_default_protocol && (
            <Tag className="sp-mono" style={{ fontSize: 11 }}>
              {r.static_default_protocol.toUpperCase()}
            </Tag>
          )}
        </Space>
      );
    }
    if (r.source_type === 'sub_store') {
      return <Tag color="cyan">{t('subscriptions.typeSubStore')}</Tag>;
    }
    return <Tag color="blue">{t('subscriptions.typeDirectYaml')}</Tag>;
  };

  const isStaticMode = watchedSourceType === 'static_list';

  return (
    <Space direction="vertical" size="middle" style={{ width: '100%' }}>
      <Card
        className="sp-card"
        title={t('subscriptions.cardTitle')}
        extra={
          <Space>
            <Button icon={<ReloadOutlined />} onClick={() => void load()}>
              {t('common.refresh')}
            </Button>
            <Button type="primary" icon={<PlusOutlined />} onClick={openCreate}>
              {t('subscriptions.addBtn')}
            </Button>
          </Space>
        }
      >
        <Table
          rowKey="id"
          loading={loading}
          dataSource={items}
          scroll={{ x: 1080 }}
          pagination={{ current: page, pageSize: 20, total, onChange: setPage }}
          columns={[
            {
              title: t('subscriptions.colUpstream'),
              render: (_: unknown, r: SubscriptionDto) => (
                <Space direction="vertical" size={0}>
                  <Space>
                    <Tag color="geekblue">{r.short_code}</Tag>
                    <strong>{r.name}</strong>
                    {r.source_type === 'static_list' && typeof r.static_line_count === 'number' && (
                      <Tag className="sp-num" style={{ fontSize: 11 }}>
                        {t('subscriptions.staticEntryCount', { count: r.static_line_count })}
                      </Tag>
                    )}
                  </Space>
                  <span className="app-muted-text sp-mono" style={{ fontSize: 12 }}>
                    {r.sub_store_ref_redacted}
                  </span>
                </Space>
              ),
            },
            {
              title: t('subscriptions.colSourceType'),
              dataIndex: 'source_type',
              width: 185,
              render: (_: string, r: SubscriptionDto) => renderSourceTypeTag(r),
            },
            {
              title: t('subscriptions.colEnabled'),
              dataIndex: 'enabled',
              width: 80,
              render: (en: boolean, r: SubscriptionDto) => (
                <Popconfirm
                  title={
                    en
                      ? t('subscriptions.toggleConfirmDisable', { name: r.name })
                      : t('subscriptions.toggleConfirmEnable', { name: r.name })
                  }
                  onConfirm={() => void handleToggleEnabled(r, !en)}
                >
                  <Switch checked={en} loading={togglingId === r.id} />
                </Popconfirm>
              ),
            },
            {
              title: t('subscriptions.colEndpointsPorts'),
              width: 155,
              render: (_: unknown, r: SubscriptionDto) => (
                <span className="sp-num">
                  {t('subscriptions.activePortsCell', {
                    active: r.active_node_count,
                    ports: r.allocated_port_count,
                  })}
                </span>
              ),
            },
            {
              title: t('subscriptions.colInterval'),
              dataIndex: 'sync_interval_minutes',
              width: 120,
              render: (m: number, r: SubscriptionDto) =>
                r.source_type === 'static_list' ? (
                  <span className="app-muted-text">{t('subscriptions.staticManualOnly')}</span>
                ) : (
                  <span className="sp-num">{t('common.minutes', { count: m })}</span>
                ),
            },
            {
              title: t('subscriptions.colSyncStatus'),
              render: (_: unknown, r: SubscriptionDto) => (
                <Space direction="vertical" size={2}>
                  <span>
                    {t('subscriptions.lastSuccess')}
                    {r.last_success_at ? (
                      <time dateTime={r.last_success_at} className="sp-num">
                        {formatDateTime(r.last_success_at)}
                      </time>
                    ) : (
                      t('common.never')
                    )}
                  </span>
                  {r.last_error_message && (
                    <Tooltip title={r.last_error_message}>
                      <Tag color="red">
                        {t('subscriptions.errorTag', { code: r.last_error_code })}
                      </Tag>
                    </Tooltip>
                  )}
                </Space>
              ),
            },
            {
              title: t('common.actions'),
              width: 310,
              fixed: 'right',
              render: (_: unknown, r: SubscriptionDto) => (
                <Space wrap size="small">
                  <Button
                    size="small"
                    icon={<ExperimentOutlined />}
                    loading={busyId === r.id}
                    onClick={() => void handleTest(r)}
                  >
                    {t('subscriptions.btnTest')}
                  </Button>
                  <Button
                    size="small"
                    loading={busyId === r.id}
                    onClick={() => void handleSync(r, 'dry_run')}
                  >
                    {t('subscriptions.btnDryRun')}
                  </Button>
                  <Button
                    size="small"
                    type="primary"
                    icon={<SyncOutlined />}
                    loading={busyId === r.id}
                    onClick={() => void handleSync(r, 'apply')}
                  >
                    {t('subscriptions.btnSync')}
                  </Button>
                  {(r.last_error_code === 'SUDDEN_DROP_PROTECTED' ||
                    r.last_error_code === 'EMPTY_RESULT_PROTECTED') && (
                    <Popconfirm
                      title={t('subscriptions.forceConfirmTitle', { name: r.name })}
                      description={r.last_error_message || t('subscriptions.forceConfirmDesc')}
                      onConfirm={() => void handleSync(r, 'apply', true)}
                    >
                      <Button size="small" danger loading={busyId === r.id}>
                        {t('subscriptions.btnForceApply')}
                      </Button>
                    </Popconfirm>
                  )}
                  <Button
                    size="small"
                    className="app-icon-btn"
                    aria-label={t('subscriptions.editAria', { name: r.name })}
                    icon={<EditOutlined />}
                    onClick={() => openEdit(r)}
                  />
                  <Popconfirm
                    title={t('subscriptions.deleteConfirmTitle', { name: r.name })}
                    description={t('subscriptions.deleteConfirmDesc', {
                      active: r.active_node_count,
                      ports: r.allocated_port_count,
                    })}
                    onConfirm={() => void handleDelete(r)}
                  >
                    <Button
                      size="small"
                      danger
                      className="app-icon-btn"
                      aria-label={t('subscriptions.deleteAria', { name: r.name })}
                      icon={<DeleteOutlined />}
                    />
                  </Popconfirm>
                </Space>
              ),
            },
          ]}
        />
      </Card>

      <Modal
        title={
          editing
            ? t('subscriptions.modalEditTitle', { name: editing.name })
            : t('subscriptions.modalCreateTitle')
        }
        open={modalOpen}
        width={isStaticMode ? 640 : 520}
        onOk={() => void handleSave()}
        onCancel={() => setModalOpen(false)}
        okText={t('common.save')}
        cancelText={t('common.cancel')}
      >
        <Form form={form} layout="vertical">
          <Form.Item
            name="name"
            label={t('subscriptions.fieldName')}
            rules={[{ required: true, message: t('subscriptions.fieldNameRequired') }]}
          >
            <Input placeholder={t('subscriptions.fieldNamePlaceholder')} />
          </Form.Item>

          <Form.Item name="source_type" label={t('subscriptions.fieldSourceType')}>
            <Select
              options={[
                { value: 'direct_yaml', label: t('subscriptions.optDirectYaml') },
                { value: 'static_list', label: t('subscriptions.optStaticList') },
                { value: 'sub_store', label: t('subscriptions.optSubStore') },
              ]}
            />
          </Form.Item>

          {isStaticMode ? (
            <>
              <div className="sp-static-editor-bar">
                <Form.Item
                  name="static_default_protocol"
                  label={t('subscriptions.fieldDefaultProtocol')}
                  style={{ marginBottom: 0 }}
                >
                  <Radio.Group
                    size="small"
                    optionType="button"
                    options={[
                      { label: 'HTTP', value: 'http' },
                      { label: 'SOCKS5', value: 'socks5' },
                    ]}
                  />
                </Form.Item>
                <input
                  ref={fileInputRef}
                  type="file"
                  accept=".txt,.csv,text/plain"
                  style={{ display: 'none' }}
                  onChange={handleFileImport}
                />
                <Button
                  size="small"
                  icon={<UploadOutlined />}
                  onClick={() => fileInputRef.current?.click()}
                >
                  {t('subscriptions.importFileBtn')}
                </Button>
              </div>

              <Form.Item
                name="sub_store_ref"
                label={
                  editing ? t('subscriptions.fieldStaticEdit') : t('subscriptions.fieldStaticCreate')
                }
                rules={
                  editing
                    ? []
                    : [{ required: true, message: t('subscriptions.fieldStaticRequired') }]
                }
                style={{ marginBottom: 8 }}
              >
                <Input.TextArea
                  className="sp-mono"
                  rows={6}
                  spellCheck={false}
                  autoCorrect="off"
                  autoCapitalize="none"
                  placeholder={t('subscriptions.fieldStaticPlaceholder')}
                />
              </Form.Item>

              <div className="sp-static-preview-box" style={{ marginBottom: 14 }}>
                {!String(watchedRef || '').trim() ? (
                  <span style={{ color: 'var(--sp-text-secondary)' }}>
                    {t('subscriptions.previewEmptyHint')}
                  </span>
                ) : previewLoading ? (
                  <span style={{ color: 'var(--sp-text-secondary)' }}>
                    {t('subscriptions.previewParsing')}
                  </span>
                ) : staticPreview ? (
                  <>
                    <div className="sp-static-preview-head">
                      <Space size={6} wrap>
                        <Tag color={staticPreview.valid_count > 0 ? 'green' : 'default'}>
                          {t('subscriptions.previewSummary', { valid: staticPreview.valid_count })}
                        </Tag>
                        {staticPreview.invalid_lines.length > 0 && (
                          <Tag color="red">
                            {t('subscriptions.previewInvalid', {
                              count: staticPreview.invalid_lines.length,
                            })}
                          </Tag>
                        )}
                        {Object.entries(staticPreview.protocols).map(([proto, count]) => (
                          <Tag key={proto} color="cyan" className="sp-mono">
                            {proto}: {count}
                          </Tag>
                        ))}
                      </Space>
                    </div>
                    {staticPreview.invalid_lines.length > 0 && (
                      <ul className="sp-static-error-list">
                        {staticPreview.invalid_lines.slice(0, 6).map((err) => (
                          <li key={`${err.line}-${err.reason}`}>
                            {t('subscriptions.previewLineError', {
                              line: err.line,
                              reason: err.reason,
                            })}
                          </li>
                        ))}
                      </ul>
                    )}
                  </>
                ) : null}
              </div>

              <p style={{ margin: '0 0 12px', fontSize: 12, color: 'var(--sp-text-secondary)' }}>
                {t('subscriptions.fieldIntervalStaticNote')}
              </p>
            </>
          ) : (
            <>
              <Form.Item
                name="sub_store_ref"
                label={
                  editing ? t('subscriptions.fieldRefEdit') : t('subscriptions.fieldRefCreate')
                }
                rules={
                  editing ? [] : [{ required: true, message: t('subscriptions.fieldRefRequired') }]
                }
              >
                <Input.TextArea
                  rows={2}
                  spellCheck={false}
                  autoCorrect="off"
                  autoCapitalize="none"
                  placeholder={t('subscriptions.fieldRefPlaceholder')}
                />
              </Form.Item>
              <Form.Item name="sync_interval_minutes" label={t('subscriptions.fieldInterval')}>
                <InputNumber min={5} max={10080} style={{ width: '100%' }} />
              </Form.Item>
            </>
          )}

          <Form.Item name="enabled" label={t('subscriptions.fieldEnabled')} valuePropName="checked">
            <Switch />
          </Form.Item>
        </Form>
      </Modal>

      <Modal
        title={t('subscriptions.testModalTitle', { name: testResult?.name || '' })}
        open={!!testResult}
        footer={<Button onClick={() => setTestResult(null)}>{t('common.close')}</Button>}
        onCancel={() => setTestResult(null)}
      >
        {testResult && (
          <Space direction="vertical" style={{ width: '100%' }}>
            <Alert
              type={testResult.result.ok ? 'success' : 'error'}
              showIcon
              message={
                testResult.result.ok
                  ? t('subscriptions.testPass')
                  : t('subscriptions.testFailTitle', { code: testResult.result.error_code })
              }
              description={testResult.result.error_message || undefined}
            />
            <Descriptions bordered size="small" column={1}>
              <Descriptions.Item label={t('subscriptions.testRedactedUrl')}>
                <span className="sp-mono">{testResult.result.resolved_url_redacted}</span>
              </Descriptions.Item>
              <Descriptions.Item label={t('subscriptions.testHttpStatus')}>
                {testResult.result.http_status ?? '-'}
              </Descriptions.Item>
              <Descriptions.Item label={t('subscriptions.testByteSize')}>
                {testResult.result.byte_size} bytes
              </Descriptions.Item>
              <Descriptions.Item label={t('subscriptions.testProxyCount')}>
                {testResult.result.proxy_count}
              </Descriptions.Item>
              <Descriptions.Item label={t('subscriptions.testProtocols')}>
                <Space wrap>
                  {Object.entries(testResult.result.protocols).map(([k, v]) => (
                    <Tag key={k} color="blue" className="sp-mono">
                      {k}: {v}
                    </Tag>
                  ))}
                </Space>
              </Descriptions.Item>
            </Descriptions>
          </Space>
        )}
      </Modal>
    </Space>
  );
};

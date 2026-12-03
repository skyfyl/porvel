import React, { useEffect, useState, useCallback, useMemo } from 'react';
import {
  Form,
  Input,
  InputNumber,
  Button,
  Space,
  Table,
  Tag,
  Popconfirm,
  Select,
  Switch,
  Segmented,
  Row,
  Col,
  Skeleton,
  App as AntdApp,
} from 'antd';
import {
  SaveOutlined,
  RollbackOutlined,
  KeyOutlined,
  ReloadOutlined,
  ApiOutlined,
  CheckOutlined,
  GlobalOutlined,
  SyncOutlined,
  SafetyCertificateOutlined,
  HistoryOutlined,
  BgColorsOutlined,
  LinkOutlined,
} from '@ant-design/icons';
import { useSearchParams } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { api } from '../api/client';
import { useAppData } from '../context/AppDataContext';
import { THEME_SKINS, useTheme } from '../context/ThemeContext';
import { getAppLanguage, setAppLanguage, type SupportedLanguage } from '../i18n';
import type { ConfigRevisionRow, CooldownEntryDto, SystemSettings, SystemStatus } from '../types';
import { formatDateTime } from '../utils/format';

type SettingsSection =
  | 'network'
  | 'sync'
  | 'external_api'
  | 'security'
  | 'revisions'
  | 'appearance';

const VALID_SECTIONS: ReadonlySet<string> = new Set([
  'network',
  'sync',
  'external_api',
  'security',
  'revisions',
  'appearance',
]);

function resolveSection(raw: string | null): SettingsSection {
  if (!raw || raw === 'general') return 'network';
  return VALID_SECTIONS.has(raw) ? (raw as SettingsSection) : 'network';
}

export const SettingsPage: React.FC = () => {
  const { t, i18n } = useTranslation();
  const { message } = AntdApp.useApp();
  const [searchParams, setSearchParams] = useSearchParams();
  const { refreshSystemStatus } = useAppData();
  const { storedScheme, resolvedScheme, isDark, skin, setSkin, setSchemePreference } = useTheme();

  const currentLang: SupportedLanguage = i18n.language?.startsWith('zh')
    ? 'zh-CN'
    : getAppLanguage();

  const section = resolveSection(searchParams.get('tab'));

  const [settings, setSettings] = useState<SystemSettings | null>(null);
  const [loading, setLoading] = useState(true);
  const [revisions, setRevisions] = useState<ConfigRevisionRow[]>([]);
  const [cooldowns, setCooldowns] = useState<CooldownEntryDto[]>([]);
  const [extInfo, setExtInfo] = useState<SystemStatus['external_api'] | null>(null);

  const [savingKey, setSavingKey] = useState<string | null>(null);
  const [changingPw, setChangingPw] = useState(false);
  const [rotatingCreds, setRotatingCreds] = useState(false);

  const [networkForm] = Form.useForm();
  const [portsForm] = Form.useForm();
  const [syncForm] = Form.useForm();
  const [healthForm] = Form.useForm();
  const [connLogForm] = Form.useForm();
  const [extForm] = Form.useForm();
  const [pwForm] = Form.useForm();

  const syncFormsFromSettings = useCallback(
    (s: SystemSettings) => {
      networkForm.setFieldsValue({
        listen_ip: s.listen_ip,
        lan_ip: s.lan_ip,
      });
      portsForm.setFieldsValue({
        port_pool_start: s.port_pool_start,
        port_pool_end: s.port_pool_end,
        group_port_pool_start: s.group_port_pool_start,
        group_port_pool_end: s.group_port_pool_end,
      });
      syncForm.setFieldsValue({
        default_sync_interval_minutes: s.default_sync_interval_minutes,
        delete_grace_hours: s.delete_grace_hours,
        drop_protection_threshold_pct: s.drop_protection_threshold_pct,
        sub_store_base_url: s.sub_store_base_url,
      });
      healthForm.setFieldsValue({
        health_check_interval_minutes: s.health_check_interval_minutes,
        health_check_target: s.health_check_target,
        backup_keep_count: s.backup_keep_count,
        log_retention_days: s.log_retention_days,
      });
      connLogForm.setFieldsValue({
        connection_log_enabled: s.connection_log_enabled,
        connection_log_ignore_internal: s.connection_log_ignore_internal,
        connection_log_retention_days: s.connection_log_retention_days,
        connection_log_max_rows: s.connection_log_max_rows,
        connection_log_sample_interval_ms: s.connection_log_sample_interval_ms,
      });
      extForm.setFieldsValue({
        external_api_enabled: s.external_api_enabled,
        external_api_expose_proxy_credentials: s.external_api_expose_proxy_credentials,
        external_api_ip_whitelist: s.external_api_ip_whitelist,
        external_api_failure_threshold: s.external_api_failure_threshold,
        external_api_cooldown_base_secs: s.external_api_cooldown_base_secs,
        external_api_cooldown_max_secs: s.external_api_cooldown_max_secs,
      });
    },
    [networkForm, portsForm, syncForm, healthForm, connLogForm, extForm]
  );

  const loadAll = useCallback(async () => {
    setLoading(true);
    try {
      const [s, rev, cd, st] = await Promise.all([
        api.getSettings(),
        api.listConfigRevisions(),
        api.listExternalCooldowns(),
        api.getSystemStatus(),
      ]);
      setSettings(s);
      syncFormsFromSettings(s);
      setRevisions(rev);
      setCooldowns(cd);
      setExtInfo(st.external_api ?? null);
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('settings.loadError'));
    } finally {
      setLoading(false);
    }
  }, [message, syncFormsFromSettings, t]);

  useEffect(() => {
    void loadAll();
  }, [loadAll]);

  useEffect(() => {
    if (settings) {
      syncFormsFromSettings(settings);
    }
  }, [section, settings, syncFormsFromSettings]);

  const setSection = (next: SettingsSection) => {
    setSearchParams(next === 'network' ? {} : { tab: next }, { replace: true });
  };

  const patchSettings = async (
    key: string,
    payload: Partial<SystemSettings>,
    successMsg: string
  ) => {
    setSavingKey(key);
    try {
      const updated = await api.updateSettings(payload);
      setSettings(updated);
      syncFormsFromSettings(updated);
      message.success(successMsg);
      await Promise.all([
        refreshSystemStatus(),
        api
          .getSystemStatus()
          .then((st) => setExtInfo(st.external_api ?? null))
          .catch(() => {}),
      ]);
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('settings.saveError'));
    } finally {
      setSavingKey(null);
    }
  };

  const handleClearCooldown = async (port: number | 'all') => {
    try {
      const res = await api.clearExternalCooldown(port);
      message.success(t('settings.clearCooldownSuccess', { count: res.cleared_count }));
      await loadAll();
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('settings.clearCooldownFail'));
    }
  };

  const handleRollback = async (rev: ConfigRevisionRow) => {
    try {
      await api.rollbackConfigRevision(rev.id);
      message.success(t('settings.rollbackSuccess', { rev: rev.revision }));
      await Promise.all([loadAll(), refreshSystemStatus()]);
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('settings.rollbackFail'));
    }
  };

  const handleChangePw = async (vals: { old_password: string; new_password: string }) => {
    setChangingPw(true);
    try {
      await api.changePassword(vals.old_password, vals.new_password);
      message.success(t('settings.pwUpdated'));
      pwForm.resetFields();
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('settings.pwUpdateFail'));
    } finally {
      setChangingPw(false);
    }
  };

  const handleRotateProxyCreds = async () => {
    setRotatingCreds(true);
    try {
      const res = await api.rotateProxyCredentials();
      message.success(t('settings.rotatedCreds', { rev: res.revision }));
      await loadAll();
    } catch (e: unknown) {
      message.error(e instanceof Error ? e.message : t('settings.rotateFail'));
    } finally {
      setRotatingCreds(false);
    }
  };

  const nodePoolCount = settings
    ? Math.max(0, settings.port_pool_end - settings.port_pool_start + 1)
    : 0;
  const groupPoolCount = settings
    ? Math.max(0, settings.group_port_pool_end - settings.group_port_pool_start + 1)
    : 0;

  const isDegraded = settings?.system_state === 'degraded';

  const navGroups = useMemo<
    Array<{
      title: string;
      items: Array<{
        key: SettingsSection;
        label: string;
        icon: React.ReactNode;
        badge?: React.ReactNode;
      }>;
    }>
  >(
    () => [
      {
        title: t('settings.groupCore'),
        items: [
          { key: 'network' as const, label: t('settings.secNetwork'), icon: <GlobalOutlined /> },
          { key: 'sync' as const, label: t('settings.secSync'), icon: <SyncOutlined /> },
          {
            key: 'external_api' as const,
            label: t('settings.secExternalApi'),
            icon: <ApiOutlined />,
            badge:
              cooldowns.length > 0 ? (
                <Tag color="orange" className="sp-num" style={{ marginInlineEnd: 0 }}>
                  {cooldowns.length}
                </Tag>
              ) : null,
          },
        ],
      },
      {
        title: t('settings.groupSecurity'),
        items: [
          {
            key: 'security' as const,
            label: t('settings.secSecurity'),
            icon: <SafetyCertificateOutlined />,
          },
          {
            key: 'revisions' as const,
            label: t('settings.secRevisions'),
            icon: <HistoryOutlined />,
            badge: isDegraded ? (
              <span
                className="sp-status-dot sp-status-dot--error"
                title={t('dashboard.heroDegraded')}
              />
            ) : null,
          },
        ],
      },
      {
        title: t('settings.groupPersonal'),
        items: [
          { key: 'appearance' as const, label: t('settings.secAppearance'), icon: <BgColorsOutlined /> },
        ],
      },
    ],
    [cooldowns.length, isDegraded, t]
  );

  return (
    <div className="sp-settings-layout">
      <nav className="sp-settings-nav" aria-label={t('settings.navAria')}>
        {navGroups.map((group) => (
          <div key={group.title} className="sp-settings-nav-group">
            <div className="sp-settings-nav-group-title">{group.title}</div>
            {group.items.map((item) => {
              const active = section === item.key;
              return (
                <button
                  key={item.key}
                  type="button"
                  aria-current={active ? 'page' : undefined}
                  className={`sp-settings-nav-item${active ? ' sp-settings-nav-item--active' : ''}`}
                  onClick={() => setSection(item.key)}
                >
                  <span className="sp-settings-nav-left">
                    {item.icon}
                    <span>{item.label}</span>
                  </span>
                  {item.badge}
                </button>
              );
            })}
          </div>
        ))}
      </nav>

      <div className="sp-settings-section">
        {loading && !settings && section !== 'appearance' ? (
          <div className="sp-setting-card">
            <div className="sp-setting-card-body">
              <Skeleton active paragraph={{ rows: 6 }} />
            </div>
          </div>
        ) : null}

        {/* 1. Network & Ports */}
        {section === 'network' && settings && (
          <>
            <div className="sp-settings-header">
              <div>
                <h2 className="sp-settings-title">{t('settings.networkTitle')}</h2>
                <p className="sp-settings-desc">{t('settings.networkDesc')}</p>
              </div>
            </div>

            <Form
              form={networkForm}
              layout="vertical"
              onFinish={(vals) => void patchSettings('network', vals, t('settings.savedNetwork'))}
            >
              <section className="sp-setting-card">
                <div className="sp-setting-card-head">
                  <div>
                    <h3 className="sp-setting-card-title">{t('settings.networkCardTitle')}</h3>
                    <p className="sp-setting-card-sub">{t('settings.networkCardSub')}</p>
                  </div>
                </div>
                <div className="sp-setting-card-body">
                  <Row gutter={16}>
                    <Col xs={24} md={12}>
                      <Form.Item
                        name="listen_ip"
                        label={t('settings.fieldListenIp')}
                        extra={t('settings.fieldListenIpExtra')}
                        rules={[{ required: true, message: t('settings.fieldListenIpRequired') }]}
                        style={{ marginBottom: 0 }}
                      >
                        <Input spellCheck={false} autoCorrect="off" autoCapitalize="none" />
                      </Form.Item>
                    </Col>
                    <Col xs={24} md={12}>
                      <Form.Item
                        name="lan_ip"
                        label={t('settings.fieldLanIp')}
                        extra={t('settings.fieldLanIpExtra')}
                        style={{ marginBottom: 0 }}
                      >
                        <Input
                          spellCheck={false}
                          autoCorrect="off"
                          autoCapitalize="none"
                          placeholder={t('settings.fieldLanIpPlaceholder')}
                          suffix={
                            <Button
                              type="link"
                              size="small"
                              loading={savingKey === 'lan_auto'}
                              style={{ padding: 0, height: 'auto' }}
                              onClick={() =>
                                void patchSettings(
                                  'lan_auto',
                                  { lan_ip: 'auto' },
                                  t('settings.autoDetectSuccess')
                                )
                              }
                            >
                              {t('settings.btnAutoDetect')}
                            </Button>
                          }
                        />
                      </Form.Item>
                    </Col>
                  </Row>
                </div>
                <div className="sp-setting-card-foot">
                  <span className="sp-setting-card-hint">{t('settings.networkHint')}</span>
                  <Button
                    type="primary"
                    htmlType="submit"
                    icon={<SaveOutlined />}
                    loading={savingKey === 'network'}
                  >
                    {t('settings.btnSaveNetwork')}
                  </Button>
                </div>
              </section>
            </Form>

            <Form
              form={portsForm}
              layout="vertical"
              onFinish={(vals) => void patchSettings('ports', vals, t('settings.savedPorts'))}
            >
              <section className="sp-setting-card">
                <div className="sp-setting-card-head">
                  <div>
                    <h3 className="sp-setting-card-title">{t('settings.portsCardTitle')}</h3>
                    <p className="sp-settings-desc" style={{ marginTop: 2, fontSize: 12 }}>
                      {t('settings.portsCapacity', {
                        node: nodePoolCount.toLocaleString(),
                        group: groupPoolCount.toLocaleString(),
                      })}
                    </p>
                  </div>
                </div>
                <div className="sp-setting-card-body">
                  <Row gutter={[16, 12]}>
                    <Col xs={12} md={6}>
                      <Form.Item
                        name="port_pool_start"
                        label={t('settings.fieldNodeStart')}
                        rules={[{ required: true }]}
                        style={{ marginBottom: 0 }}
                      >
                        <InputNumber min={1024} max={65530} style={{ width: '100%' }} />
                      </Form.Item>
                    </Col>
                    <Col xs={12} md={6}>
                      <Form.Item
                        name="port_pool_end"
                        label={t('settings.fieldNodeEnd')}
                        rules={[{ required: true }]}
                        style={{ marginBottom: 0 }}
                      >
                        <InputNumber min={1025} max={65535} style={{ width: '100%' }} />
                      </Form.Item>
                    </Col>
                    <Col xs={12} md={6}>
                      <Form.Item
                        name="group_port_pool_start"
                        label={t('settings.fieldGroupStart')}
                        rules={[{ required: true }]}
                        style={{ marginBottom: 0 }}
                      >
                        <InputNumber min={1024} max={65530} style={{ width: '100%' }} />
                      </Form.Item>
                    </Col>
                    <Col xs={12} md={6}>
                      <Form.Item
                        name="group_port_pool_end"
                        label={t('settings.fieldGroupEnd')}
                        rules={[{ required: true }]}
                        style={{ marginBottom: 0 }}
                      >
                        <InputNumber min={1025} max={65535} style={{ width: '100%' }} />
                      </Form.Item>
                    </Col>
                  </Row>
                </div>
                <div className="sp-setting-card-foot">
                  <span className="sp-setting-card-hint">{t('settings.portsHint')}</span>
                  <Button
                    type="primary"
                    htmlType="submit"
                    icon={<SaveOutlined />}
                    loading={savingKey === 'ports'}
                  >
                    {t('settings.btnSavePorts')}
                  </Button>
                </div>
              </section>
            </Form>

            <section className="sp-setting-card">
              <div className="sp-setting-card-head">
                <div>
                  <h3 className="sp-setting-card-title">{t('settings.bypassCardTitle')}</h3>
                  <p className="sp-setting-card-sub">{t('settings.bypassCardSub')}</p>
                </div>
              </div>
              <div className="sp-setting-card-body">
                <div className="sp-setting-row">
                  <div className="sp-setting-row-info">
                    <div className="sp-setting-row-label">{t('settings.bypassLabel')}</div>
                    <div className="sp-setting-row-desc">{t('settings.bypassDesc')}</div>
                  </div>
                  <Switch
                    checked={settings.bypass_private_network}
                    loading={savingKey === 'bypass'}
                    checkedChildren={t('settings.bypassOn')}
                    unCheckedChildren={t('settings.bypassOff')}
                    onChange={(checked) =>
                      void patchSettings(
                        'bypass',
                        { bypass_private_network: checked },
                        checked ? t('settings.bypassSavedOn') : t('settings.bypassSavedOff')
                      )
                    }
                  />
                </div>
              </div>
            </section>
          </>
        )}

        {/* 2. Sync & Monitoring */}
        {section === 'sync' && settings && (
          <>
            <div className="sp-settings-header">
              <div>
                <h2 className="sp-settings-title">{t('settings.syncTitle')}</h2>
                <p className="sp-settings-desc">{t('settings.syncDesc')}</p>
              </div>
            </div>

            <Form
              form={syncForm}
              layout="vertical"
              onFinish={(vals) => void patchSettings('sync', vals, t('settings.savedSync'))}
            >
              <section className="sp-setting-card">
                <div className="sp-setting-card-head">
                  <div>
                    <h3 className="sp-setting-card-title">{t('settings.syncCardTitle')}</h3>
                    <p className="sp-setting-card-sub">{t('settings.syncCardSub')}</p>
                  </div>
                </div>
                <div className="sp-setting-card-body">
                  <Row gutter={[16, 12]}>
                    <Col xs={24} md={8}>
                      <Form.Item
                        name="default_sync_interval_minutes"
                        label={t('settings.fieldDefaultInterval')}
                        rules={[{ required: true }]}
                      >
                        <InputNumber min={5} max={10080} style={{ width: '100%' }} />
                      </Form.Item>
                    </Col>
                    <Col xs={24} md={8}>
                      <Form.Item
                        name="delete_grace_hours"
                        label={t('settings.fieldGraceHours')}
                        rules={[{ required: true }]}
                      >
                        <InputNumber min={1} max={720} style={{ width: '100%' }} />
                      </Form.Item>
                    </Col>
                    <Col xs={24} md={8}>
                      <Form.Item
                        name="drop_protection_threshold_pct"
                        label={t('settings.fieldDropPct')}
                        rules={[{ required: true }]}
                      >
                        <InputNumber min={0} max={100} style={{ width: '100%' }} />
                      </Form.Item>
                    </Col>
                    <Col span={24}>
                      <Form.Item
                        name="sub_store_base_url"
                        label={t('settings.fieldSubStoreUrl')}
                        rules={[{ required: true }]}
                        style={{ marginBottom: 0 }}
                      >
                        <Input spellCheck={false} autoCorrect="off" autoCapitalize="none" />
                      </Form.Item>
                    </Col>
                  </Row>
                </div>
                <div className="sp-setting-card-foot">
                  <span className="sp-setting-card-hint">{t('settings.syncHint')}</span>
                  <Button
                    type="primary"
                    htmlType="submit"
                    icon={<SaveOutlined />}
                    loading={savingKey === 'sync'}
                  >
                    {t('settings.btnSaveSync')}
                  </Button>
                </div>
              </section>
            </Form>

            <Form
              form={healthForm}
              layout="vertical"
              onFinish={(vals) => void patchSettings('health', vals, t('settings.savedHealth'))}
            >
              <section className="sp-setting-card">
                <div className="sp-setting-card-head">
                  <div>
                    <h3 className="sp-setting-card-title">{t('settings.healthCardTitle')}</h3>
                    <p className="sp-setting-card-sub">{t('settings.healthCardSub')}</p>
                  </div>
                </div>
                <div className="sp-setting-card-body">
                  <Row gutter={[16, 12]}>
                    <Col xs={24} md={8}>
                      <Form.Item
                        name="health_check_interval_minutes"
                        label={t('settings.fieldHealthInterval')}
                        rules={[{ required: true }]}
                      >
                        <InputNumber min={1} max={1440} style={{ width: '100%' }} />
                      </Form.Item>
                    </Col>
                    <Col xs={24} md={8}>
                      <Form.Item
                        name="log_retention_days"
                        label={t('settings.fieldLogRetention')}
                        rules={[{ required: true }]}
                      >
                        <InputNumber min={1} max={365} style={{ width: '100%' }} />
                      </Form.Item>
                    </Col>
                    <Col xs={24} md={8}>
                      <Form.Item
                        name="backup_keep_count"
                        label={t('settings.fieldBackupCount')}
                        rules={[{ required: true }]}
                      >
                        <InputNumber min={3} max={200} style={{ width: '100%' }} />
                      </Form.Item>
                    </Col>
                    <Col span={24}>
                      <Form.Item
                        name="health_check_target"
                        label={t('settings.fieldHealthTarget')}
                        rules={[{ required: true }]}
                        style={{ marginBottom: 0 }}
                      >
                        <Input spellCheck={false} autoCorrect="off" autoCapitalize="none" />
                      </Form.Item>
                    </Col>
                  </Row>
                </div>
                <div className="sp-setting-card-foot">
                  <span className="sp-setting-card-hint">{t('settings.healthHint')}</span>
                  <Button
                    type="primary"
                    htmlType="submit"
                    icon={<SaveOutlined />}
                    loading={savingKey === 'health'}
                  >
                    {t('settings.btnSaveHealth')}
                  </Button>
                </div>
              </section>
            </Form>

            <Form
              form={connLogForm}
              layout="vertical"
              onFinish={(vals) => void patchSettings('conn_log', vals, t('settings.savedConnLog'))}
            >
              <section className="sp-setting-card">
                <div className="sp-setting-card-head">
                  <div>
                    <h3 className="sp-setting-card-title">{t('settings.connLogCardTitle')}</h3>
                    <p className="sp-setting-card-sub">{t('settings.connLogCardSub')}</p>
                  </div>
                </div>
                <div className="sp-setting-card-body">
                  <div className="sp-setting-row">
                    <div className="sp-setting-row-info">
                      <div className="sp-setting-row-label">{t('settings.connLogEnableLabel')}</div>
                      <div className="sp-setting-row-desc">{t('settings.connLogEnableDesc')}</div>
                    </div>
                    <Form.Item
                      name="connection_log_enabled"
                      valuePropName="checked"
                      style={{ marginBottom: 0 }}
                    >
                      <Switch
                        checkedChildren={t('settings.switchOn')}
                        unCheckedChildren={t('settings.switchOff')}
                      />
                    </Form.Item>
                  </div>

                  <div className="sp-setting-row" style={{ marginBottom: 14 }}>
                    <div className="sp-setting-row-info">
                      <div className="sp-setting-row-label">{t('settings.connLogIgnoreLabel')}</div>
                      <div className="sp-setting-row-desc">{t('settings.connLogIgnoreDesc')}</div>
                    </div>
                    <Form.Item
                      name="connection_log_ignore_internal"
                      valuePropName="checked"
                      style={{ marginBottom: 0 }}
                    >
                      <Switch
                        checkedChildren={t('settings.switchIgnored')}
                        unCheckedChildren={t('settings.switchRecordAll')}
                      />
                    </Form.Item>
                  </div>

                  <Row gutter={[16, 12]}>
                    <Col xs={24} md={8}>
                      <Form.Item
                        name="connection_log_retention_days"
                        label={t('settings.fieldConnRetention')}
                        rules={[{ required: true }]}
                        style={{ marginBottom: 0 }}
                      >
                        <InputNumber min={1} max={30} style={{ width: '100%' }} />
                      </Form.Item>
                    </Col>
                    <Col xs={24} md={8}>
                      <Form.Item
                        name="connection_log_max_rows"
                        label={t('settings.fieldConnMaxRows')}
                        rules={[{ required: true }]}
                        style={{ marginBottom: 0 }}
                      >
                        <InputNumber
                          min={10000}
                          max={2000000}
                          step={10000}
                          style={{ width: '100%' }}
                        />
                      </Form.Item>
                    </Col>
                    <Col xs={24} md={8}>
                      <Form.Item
                        name="connection_log_sample_interval_ms"
                        label={t('settings.fieldConnSample')}
                        rules={[{ required: true }]}
                        style={{ marginBottom: 0 }}
                      >
                        <InputNumber min={500} max={5000} step={100} style={{ width: '100%' }} />
                      </Form.Item>
                    </Col>
                  </Row>
                </div>
                <div className="sp-setting-card-foot">
                  <span className="sp-setting-card-hint">{t('settings.connLogHint')}</span>
                  <Button
                    type="primary"
                    htmlType="submit"
                    icon={<SaveOutlined />}
                    loading={savingKey === 'conn_log'}
                  >
                    {t('settings.btnSaveConnLog')}
                  </Button>
                </div>
              </section>
            </Form>
          </>
        )}

        {/* 3. External API */}
        {section === 'external_api' && settings && (
          <>
            <div className="sp-settings-header">
              <div>
                <h2 className="sp-settings-title">{t('settings.extTitle')}</h2>
                <p className="sp-settings-desc">{t('settings.extDesc')}</p>
              </div>
              {extInfo && (
                <Space size={8}>
                  <Button
                    size="small"
                    icon={<LinkOutlined />}
                    href={extInfo.docs_url}
                    target="_blank"
                    rel="noreferrer"
                  >
                    {t('settings.btnSwagger')}
                  </Button>
                  <Button
                    size="small"
                    href={extInfo.openapi_url}
                    target="_blank"
                    rel="noreferrer"
                  >
                    {t('settings.btnOpenApi')}
                  </Button>
                </Space>
              )}
            </div>

            <Form
              form={extForm}
              layout="vertical"
              onFinish={(vals) => void patchSettings('external_api', vals, t('settings.savedExt'))}
            >
              <section className="sp-setting-card">
                <div className="sp-setting-card-head">
                  <div>
                    <h3 className="sp-setting-card-title">{t('settings.extCardTitle')}</h3>
                    <p className="sp-setting-card-sub">
                      {t('settings.extListenPrefix')}
                      <code className="sp-code">{extInfo?.bind_addr || '0.0.0.0:8766'}</code>
                      {extInfo ? (
                        <>
                          {t('settings.extDocsPrefix')}
                          <code className="sp-code">{extInfo.docs_url}</code>
                        </>
                      ) : null}
                    </p>
                  </div>
                  <Tag color={settings.external_api_enabled ? 'green' : 'default'}>
                    {settings.external_api_enabled
                      ? t('settings.extRunning')
                      : t('settings.extDisabled')}
                  </Tag>
                </div>
                <div className="sp-setting-card-body">
                  <div className="sp-setting-row">
                    <div className="sp-setting-row-info">
                      <div className="sp-setting-row-label">{t('settings.extEnableLabel')}</div>
                      <div className="sp-setting-row-desc">{t('settings.extEnableDesc')}</div>
                    </div>
                    <Form.Item
                      name="external_api_enabled"
                      valuePropName="checked"
                      style={{ marginBottom: 0 }}
                    >
                      <Switch
                        checkedChildren={t('common.enabled')}
                        unCheckedChildren={t('settings.extDisabled')}
                      />
                    </Form.Item>
                  </div>

                  <div className="sp-setting-row" style={{ marginBottom: 16 }}>
                    <div className="sp-setting-row-info">
                      <div className="sp-setting-row-label">{t('settings.extCredsLabel')}</div>
                      <div className="sp-setting-row-desc">{t('settings.extCredsDesc')}</div>
                    </div>
                    <Form.Item
                      name="external_api_expose_proxy_credentials"
                      valuePropName="checked"
                      style={{ marginBottom: 0 }}
                    >
                      <Switch
                        checkedChildren={t('settings.extCredsAllow')}
                        unCheckedChildren={t('settings.extCredsHide')}
                      />
                    </Form.Item>
                  </div>

                  <Form.Item
                    name="external_api_ip_whitelist"
                    label={t('settings.fieldWhitelist')}
                    rules={[{ required: true, message: t('settings.fieldWhitelistRequired') }]}
                  >
                    <Input.TextArea
                      rows={2}
                      placeholder="127.0.0.1/32,::1/128,192.168.0.0/16"
                      spellCheck={false}
                      autoCorrect="off"
                      autoCapitalize="none"
                    />
                  </Form.Item>

                  <Row gutter={[16, 12]}>
                    <Col xs={24} md={8}>
                      <Form.Item
                        name="external_api_failure_threshold"
                        label={t('settings.fieldFailThreshold')}
                        rules={[{ required: true }]}
                        style={{ marginBottom: 0 }}
                      >
                        <InputNumber min={1} max={10} style={{ width: '100%' }} />
                      </Form.Item>
                    </Col>
                    <Col xs={24} md={8}>
                      <Form.Item
                        name="external_api_cooldown_base_secs"
                        label={t('settings.fieldCooldownBase')}
                        rules={[{ required: true }]}
                        style={{ marginBottom: 0 }}
                      >
                        <InputNumber min={10} max={3600} style={{ width: '100%' }} />
                      </Form.Item>
                    </Col>
                    <Col xs={24} md={8}>
                      <Form.Item
                        name="external_api_cooldown_max_secs"
                        label={t('settings.fieldCooldownMax')}
                        rules={[{ required: true }]}
                        style={{ marginBottom: 0 }}
                      >
                        <InputNumber min={60} max={86400} style={{ width: '100%' }} />
                      </Form.Item>
                    </Col>
                  </Row>
                </div>
                <div className="sp-setting-card-foot">
                  <span className="sp-setting-card-hint">{t('settings.extHint')}</span>
                  <Button
                    type="primary"
                    htmlType="submit"
                    icon={<SaveOutlined />}
                    loading={savingKey === 'external_api'}
                  >
                    {t('settings.btnSaveExt')}
                  </Button>
                </div>
              </section>
            </Form>

            <section className="sp-setting-card">
              <div className="sp-setting-card-head">
                <div>
                  <h3 className="sp-setting-card-title">
                    {t('settings.cooldownCardTitle')}{' '}
                    <span className="sp-num">({cooldowns.length})</span>
                  </h3>
                  <p className="sp-setting-card-sub">{t('settings.cooldownCardSub')}</p>
                </div>
                <Space size={8}>
                  <Button size="small" icon={<ReloadOutlined />} onClick={() => void loadAll()}>
                    {t('common.refresh')}
                  </Button>
                  <Popconfirm
                    title={t('settings.clearAllCooldownConfirm')}
                    disabled={cooldowns.length === 0}
                    onConfirm={() => void handleClearCooldown('all')}
                  >
                    <Button size="small" danger disabled={cooldowns.length === 0}>
                      {t('settings.btnClearAllCooldown')}
                    </Button>
                  </Popconfirm>
                </Space>
              </div>
              <div className="sp-setting-card-body" style={{ padding: 0 }}>
                <Table
                  rowKey="port"
                  size="small"
                  pagination={false}
                  dataSource={cooldowns}
                  locale={{ emptyText: t('settings.cooldownEmpty') }}
                  columns={[
                    {
                      title: t('settings.colCdPort'),
                      dataIndex: 'port',
                      width: 85,
                      render: (p: number) => (
                        <Tag color="orange" className="sp-mono">
                          {p}
                        </Tag>
                      ),
                    },
                    {
                      title: t('settings.colCdFails'),
                      dataIndex: 'consecutive_failures',
                      width: 85,
                      render: (v: number) => <span className="sp-num">{v}</span>,
                    },
                    {
                      title: t('settings.colCdRemain'),
                      dataIndex: 'remaining_seconds',
                      width: 95,
                      render: (s: number) => <span className="sp-num">{s}s</span>,
                    },
                    {
                      title: t('settings.colCdReason'),
                      dataIndex: 'last_failure_reason',
                      ellipsis: true,
                      render: (v: string | null) => v || '-',
                    },
                    {
                      title: t('settings.colCdReporter'),
                      dataIndex: 'last_reporter_ip',
                      width: 130,
                      render: (v: string | null) =>
                        v ? <code className="sp-code">{v}</code> : '-',
                    },
                    {
                      title: t('common.actions'),
                      width: 80,
                      render: (_: unknown, r: CooldownEntryDto) => (
                        <Button size="small" onClick={() => void handleClearCooldown(r.port)}>
                          {t('settings.btnUnblock')}
                        </Button>
                      ),
                    },
                  ]}
                />
              </div>
            </section>
          </>
        )}

        {/* 4. Security & Credentials */}
        {section === 'security' && settings && (
          <>
            <div className="sp-settings-header">
              <div>
                <h2 className="sp-settings-title">{t('settings.secTitle')}</h2>
                <p className="sp-settings-desc">{t('settings.secDesc')}</p>
              </div>
            </div>

            <section className="sp-setting-card">
              <div className="sp-setting-card-head">
                <div>
                  <h3 className="sp-setting-card-title">{t('settings.proxyAuthTitle')}</h3>
                  <p className="sp-setting-card-sub">{t('settings.proxyAuthSub')}</p>
                </div>
                <Tag color={settings.proxy_auth_enabled ? 'gold' : 'green'}>
                  {settings.proxy_auth_enabled
                    ? t('settings.proxyAuthOnTag')
                    : t('settings.proxyAuthOffTag')}
                </Tag>
              </div>
              <div className="sp-setting-card-body">
                <div className="sp-setting-row">
                  <div className="sp-setting-row-info">
                    <div className="sp-setting-row-label">{t('settings.proxyAuthLabel')}</div>
                    <div className="sp-setting-row-desc">{t('settings.proxyAuthDesc')}</div>
                  </div>
                  <Switch
                    checked={settings.proxy_auth_enabled}
                    loading={savingKey === 'proxy_auth'}
                    checkedChildren={t('settings.switchOn')}
                    unCheckedChildren={t('ports.authNone')}
                    onChange={(checked) =>
                      void patchSettings(
                        'proxy_auth',
                        { proxy_auth_enabled: checked },
                        checked ? t('settings.proxyAuthSavedOn') : t('settings.proxyAuthSavedOff')
                      )
                    }
                  />
                </div>
              </div>
            </section>

            <Form form={pwForm} layout="vertical" onFinish={handleChangePw}>
              <section className="sp-setting-card">
                <div className="sp-setting-card-head">
                  <div>
                    <h3 className="sp-setting-card-title">{t('settings.pwCardTitle')}</h3>
                    <p className="sp-setting-card-sub">{t('settings.pwCardSub')}</p>
                  </div>
                </div>
                <div className="sp-setting-card-body">
                  <Row gutter={16}>
                    <Col xs={24} md={12}>
                      <Form.Item
                        name="old_password"
                        label={t('settings.fieldOldPw')}
                        rules={[{ required: true, message: t('settings.fieldOldPwRequired') }]}
                        style={{ marginBottom: 0 }}
                      >
                        <Input.Password autoComplete="current-password" enterKeyHint="next" />
                      </Form.Item>
                    </Col>
                    <Col xs={24} md={12}>
                      <Form.Item
                        name="new_password"
                        label={t('settings.fieldNewPw')}
                        rules={[
                          { required: true, min: 8, message: t('settings.fieldNewPwRequired') },
                        ]}
                        style={{ marginBottom: 0 }}
                      >
                        <Input.Password autoComplete="new-password" enterKeyHint="done" />
                      </Form.Item>
                    </Col>
                  </Row>
                </div>
                <div className="sp-setting-card-foot">
                  <span className="sp-setting-card-hint">{t('settings.pwHint')}</span>
                  <Button type="primary" htmlType="submit" loading={changingPw}>
                    {t('settings.btnUpdatePw')}
                  </Button>
                </div>
              </section>
            </Form>

            <section className="sp-setting-card sp-setting-card--danger">
              <div className="sp-setting-card-head">
                <div>
                  <h3 className="sp-setting-card-title">{t('settings.rotateCardTitle')}</h3>
                  <p className="sp-setting-card-sub">{t('settings.rotateCardSub')}</p>
                </div>
              </div>
              <div className="sp-setting-card-body">
                <div className="sp-setting-row">
                  <div className="sp-setting-row-info">
                    <div className="sp-setting-row-label">{t('settings.rotateLabel')}</div>
                    <div className="sp-setting-row-desc">{t('settings.rotateDesc')}</div>
                  </div>
                  <Popconfirm
                    title={t('settings.rotateConfirm')}
                    onConfirm={() => void handleRotateProxyCreds()}
                  >
                    <Button danger icon={<KeyOutlined />} loading={rotatingCreds}>
                      {t('settings.btnRotate')}
                    </Button>
                  </Popconfirm>
                </div>
              </div>
            </section>
          </>
        )}

        {/* 5. Revisions & Rollback */}
        {section === 'revisions' && settings && (
          <>
            <div className="sp-settings-header">
              <div>
                <h2 className="sp-settings-title">{t('settings.revTitle')}</h2>
                <p className="sp-settings-desc">{t('settings.revDesc')}</p>
              </div>
              <Button size="small" icon={<ReloadOutlined />} onClick={() => void loadAll()}>
                {t('settings.btnRefreshRecords')}
              </Button>
            </div>

            <section className="sp-setting-card">
              <div className="sp-setting-card-head">
                <div>
                  <h3 className="sp-setting-card-title">{t('settings.stateCardTitle')}</h3>
                  <p className="sp-setting-card-sub">{t('settings.stateCardSub')}</p>
                </div>
                <Tag color={isDegraded ? 'red' : 'green'}>
                  {settings.system_state.toUpperCase()}
                </Tag>
              </div>
              <div className="sp-setting-card-body">
                <div className="sp-setting-row">
                  <div className="sp-setting-row-info">
                    <div className="sp-setting-row-label">{t('settings.stateLabel')}</div>
                    <div className="sp-setting-row-desc">{t('settings.stateDesc')}</div>
                  </div>
                  <Select
                    style={{ width: 230 }}
                    value={settings.system_state}
                    loading={savingKey === 'state'}
                    onChange={(val) =>
                      void patchSettings(
                        'state',
                        { system_state: val },
                        t('settings.stateChanged', { val })
                      )
                    }
                    options={[
                      { value: 'healthy', label: t('settings.stateHealthyOpt') },
                      { value: 'degraded', label: t('settings.stateDegradedOpt') },
                    ]}
                  />
                </div>
              </div>
            </section>

            <section className="sp-setting-card">
              <div className="sp-setting-card-head">
                <div>
                  <h3 className="sp-setting-card-title">
                    {t('settings.revTableTitle')}{' '}
                    <span className="sp-num">({revisions.length})</span>
                  </h3>
                  <p className="sp-setting-card-sub">{t('settings.revTableSub')}</p>
                </div>
              </div>
              <div className="sp-setting-card-body" style={{ padding: 0 }}>
                <Table
                  rowKey="id"
                  dataSource={revisions}
                  size="small"
                  scroll={{ x: 760 }}
                  pagination={{
                    pageSize: 15,
                    showTotal: (tot) => t('settings.revTotal', { count: tot }),
                  }}
                  columns={[
                    {
                      title: t('settings.colRev'),
                      dataIndex: 'revision',
                      width: 72,
                      render: (v: number) => <span className="sp-mono">#{v}</span>,
                    },
                    {
                      title: t('common.status'),
                      dataIndex: 'status',
                      width: 110,
                      render: (s: string) => (
                        <Tag
                          color={
                            s === 'applied'
                              ? 'green'
                              : s === 'rolled_back'
                              ? 'orange'
                              : s === 'failed'
                              ? 'red'
                              : 'blue'
                          }
                        >
                          {s}
                        </Tag>
                      ),
                    },
                    {
                      title: t('settings.colRevNodesPorts'),
                      width: 120,
                      render: (_: unknown, r: ConfigRevisionRow) => (
                        <span className="sp-num">
                          {r.node_count} / {r.listener_count}
                        </span>
                      ),
                    },
                    {
                      title: t('settings.colRevHash'),
                      dataIndex: 'config_hash',
                      width: 130,
                      render: (v: string) => <code className="sp-code">{v.slice(0, 12)}</code>,
                    },
                    { title: t('settings.colRevReason'), dataIndex: 'failure_reason', ellipsis: true },
                    {
                      title: t('settings.colRevTime'),
                      dataIndex: 'created_at',
                      width: 155,
                      render: (v: string) => (
                        <time dateTime={v} className="sp-num">
                          {formatDateTime(v)}
                        </time>
                      ),
                    },
                    {
                      title: t('common.actions'),
                      width: 100,
                      fixed: 'right',
                      render: (_: unknown, r: ConfigRevisionRow) => {
                        const rollbackDisabled = r.status === 'failed' || r.status === 'candidate';
                        return (
                          <Popconfirm
                            title={t('settings.rollbackConfirm', { rev: r.revision })}
                            onConfirm={() => void handleRollback(r)}
                            disabled={rollbackDisabled}
                          >
                            <Button
                              size="small"
                              icon={<RollbackOutlined />}
                              disabled={rollbackDisabled}
                            >
                              {t('settings.btnRollback')}
                            </Button>
                          </Popconfirm>
                        );
                      },
                    },
                  ]}
                />
              </div>
            </section>
          </>
        )}

        {/* 6. Appearance & Skins */}
        {section === 'appearance' && (
          <>
            <div className="sp-settings-header">
              <div>
                <h2 className="sp-settings-title">{t('settings.appTitle')}</h2>
                <p className="sp-settings-desc">{t('settings.appDesc')}</p>
              </div>
            </div>

            <section className="sp-setting-card">
              <div className="sp-setting-card-head">
                <div>
                  <h3 className="sp-setting-card-title">{t('settings.langCardTitle')}</h3>
                  <p className="sp-setting-card-sub">{t('settings.langCardSub')}</p>
                </div>
                <Segmented
                  value={currentLang}
                  onChange={(v) => setAppLanguage(v as SupportedLanguage)}
                  options={[
                    { label: 'English', value: 'en' },
                    { label: '简体中文', value: 'zh-CN' },
                  ]}
                />
              </div>
            </section>

            <section className="sp-setting-card">
              <div className="sp-setting-card-head">
                <div>
                  <h3 className="sp-setting-card-title">{t('settings.schemeCardTitle')}</h3>
                  <p className="sp-setting-card-sub">
                    {t('settings.schemeCurrent', {
                      mode: resolvedScheme === 'dark' ? t('theme.darkMode') : t('theme.lightMode'),
                      source: storedScheme === null ? t('theme.followSystem') : t('theme.manual'),
                    })}
                  </p>
                </div>
                <Segmented
                  value={storedScheme ?? 'system'}
                  onChange={(v) => setSchemePreference(v as 'system' | 'light' | 'dark')}
                  options={[
                    { label: t('theme.system'), value: 'system' },
                    { label: t('theme.light'), value: 'light' },
                    { label: t('theme.dark'), value: 'dark' },
                  ]}
                />
              </div>
              <div className="sp-setting-card-body">
                <div style={{ fontSize: 13, fontWeight: 600, marginBottom: 4 }}>
                  {t('settings.skinSectionTitle')}
                </div>
                <div className="app-muted-text" style={{ fontSize: 12, marginBottom: 12 }}>
                  {t('settings.skinSectionDesc')}
                </div>
                <div
                  className="sp-skin-grid"
                  role="radiogroup"
                  aria-label={t('settings.skinGroupAria')}
                >
                  {THEME_SKINS.map((item) => {
                    const active = skin === item.id;
                    return (
                      <button
                        key={item.id}
                        type="button"
                        role="radio"
                        aria-checked={active}
                        className={`sp-skin-card${active ? ' sp-skin-card--active' : ''}`}
                        onClick={() => setSkin(item.id)}
                      >
                        <div
                          style={{
                            display: 'flex',
                            alignItems: 'center',
                            justifyContent: 'space-between',
                            width: '100%',
                          }}
                        >
                          <span style={{ fontWeight: 600, fontSize: 13 }}>
                            {t(`theme.skins.${item.id}.name`)}
                          </span>
                          {active && (
                            <CheckOutlined style={{ fontSize: 12, color: 'var(--sp-accent)' }} />
                          )}
                        </div>
                        <div className="sp-skin-swatches" aria-hidden="true">
                          <span
                            className="sp-skin-swatch-chip"
                            style={{ background: item.preview.lightBg }}
                            title={t('settings.swatchLight')}
                          />
                          <span
                            className="sp-skin-swatch-chip"
                            style={{ background: item.preview.darkBg }}
                            title={t('settings.swatchDark')}
                          />
                          <span
                            className="sp-skin-swatch-chip"
                            style={{
                              background: isDark
                                ? item.preview.darkAccent
                                : item.preview.lightAccent,
                            }}
                            title={t('settings.swatchAccent')}
                          />
                        </div>
                        <div className="app-muted-text" style={{ fontSize: 11, lineHeight: 1.45 }}>
                          {t(`theme.skins.${item.id}.tagline`)}
                        </div>
                      </button>
                    );
                  })}
                </div>
              </div>
            </section>
          </>
        )}
      </div>
    </div>
  );
};

import React, { useEffect, useRef, useState } from 'react';
import {
  Alert,
  App as AntdApp,
  Button,
  Form,
  Input,
  Radio,
  Space,
  Steps,
  Tag,
  Tooltip,
} from 'antd';
import {
  CheckCircleOutlined,
  CopyOutlined,
  LinkOutlined,
  LockOutlined,
  MoonOutlined,
  SunOutlined,
  ThunderboltOutlined,
  UnorderedListOutlined,
  UploadOutlined,
  UserOutlined,
} from '@ant-design/icons';
import { useTranslation } from 'react-i18next';
import { api } from '../api/client';
import { LanguageToggle } from '../components/LanguageToggle';
import { useTheme } from '../context/ThemeContext';
import type { PortCredentialsDto, PortDto, StaticParsePreviewResp } from '../types';
import { copyWithMessage } from '../utils/clipboard';

interface Props {
  initialPublicHost?: string;
  onComplete: (username: string) => void;
}

export const SetupWizardPage: React.FC<Props> = ({ initialPublicHost = '127.0.0.1', onComplete }) => {
  const { t } = useTranslation();
  const { message } = AntdApp.useApp();
  const { isDark, toggleScheme } = useTheme();

  const [step, setStep] = useState<0 | 1 | 2>(0);
  const [createdUsername, setCreatedUsername] = useState<string>('admin');
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  // Step 2 state
  const [sourceMode, setSourceMode] = useState<'static_list' | 'direct_yaml'>('static_list');
  const [defaultProtocol, setDefaultProtocol] = useState<'http' | 'socks5'>('http');
  const [staticContent, setStaticContent] = useState('');
  const [staticPreview, setStaticPreview] = useState<StaticParsePreviewResp | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [syncingText, setSyncingText] = useState<string | null>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const [upstreamForm] = Form.useForm();

  // Step 3 state
  const [syncSummary, setSyncSummary] = useState<{ source: number; added: number } | null>(null);
  const [syncWarning, setSyncWarning] = useState<string | null>(null);
  const [firstPort, setFirstPort] = useState<PortDto | null>(null);
  const [portCreds, setPortCreds] = useState<PortCredentialsDto | null>(null);
  const [testingPort, setTestingPort] = useState(false);
  const [testFeedback, setTestFeedback] = useState<{ ok: boolean; text: string } | null>(null);

  // Debounced preview for static proxy list in Step 2
  useEffect(() => {
    if (step !== 1 || sourceMode !== 'static_list') return;
    const trimmed = staticContent.trim();
    if (!trimmed) {
      setStaticPreview(null);
      return;
    }
    const timer = window.setTimeout(() => {
      setPreviewLoading(true);
      api
        .parseStaticPreview(trimmed, defaultProtocol)
        .then((res) => setStaticPreview(res))
        .catch(() => setStaticPreview(null))
        .finally(() => setPreviewLoading(false));
    }, 320);
    return () => window.clearTimeout(timer);
  }, [step, sourceMode, staticContent, defaultProtocol]);

  const handleCreateAccount = async (values: {
    username: string;
    password: string;
    confirmPassword: string;
  }) => {
    setSubmitting(true);
    setErrorMsg(null);
    try {
      const res = await api.completeSetup(values.username.trim(), values.password);
      setCreatedUsername(res.username);
      message.success(t('wizard.accountCreated'));
      setStep(1);
    } catch (e: unknown) {
      setErrorMsg(e instanceof Error ? e.message : t('errors.unknown'));
    } finally {
      setSubmitting(false);
    }
  };

  const handleImportFile = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    try {
      const text = await file.text();
      setStaticContent(text);
      upstreamForm.setFieldValue('sub_store_ref', text);
      const lineCount = text.split(/\r?\n/).filter((l) => l.trim()).length;
      message.success(t('subscriptions.fileImported', { name: file.name, lines: lineCount }));
    } catch {
      message.error(t('subscriptions.fileReadError'));
    } finally {
      e.target.value = '';
    }
  };

  const handleConnectUpstream = async (values: { name: string; sub_store_ref: string }) => {
    setSubmitting(true);
    setErrorMsg(null);
    setSyncWarning(null);
    setSyncingText(t('wizard.syncingStatus'));

    try {
      const sub = await api.createSubscription({
        name: values.name.trim(),
        source_type: sourceMode,
        sub_store_ref: values.sub_store_ref.trim(),
        static_default_protocol: sourceMode === 'static_list' ? defaultProtocol : undefined,
        enabled: true,
        sync_interval_minutes: 360,
      });

      const syncRes = await api.syncSubscription(sub.id, 'apply');
      let finalRun = await api.getSyncRun(syncRes.sync_run_id);
      for (let i = 0; i < 30 && finalRun.status === 'running'; i += 1) {
        await new Promise((r) => setTimeout(r, 1000));
        finalRun = await api.getSyncRun(syncRes.sync_run_id);
      }

      if (finalRun.status === 'succeeded' || finalRun.status === 'partial') {
        setSyncSummary({
          source: finalRun.source_node_count,
          added: finalRun.added_count || finalRun.source_node_count,
        });
      } else {
        setSyncWarning(
          t('wizard.syncFailedWarning', {
            reason: finalRun.error_message_redacted || finalRun.error_code || finalRun.status,
          })
        );
      }

      const portsResp = await api
        .listPorts({ subscription_id: sub.id, page: 1, page_size: 5 })
        .catch(() => null);
      const allocated = portsResp?.items.find((p) => p.status === 'allocated') ?? portsResp?.items[0] ?? null;
      setFirstPort(allocated);

      if (allocated) {
        const creds = await api.revealPortCredentials(allocated.port).catch(() => null);
        setPortCreds(creds);
      }

      setStep(2);
    } catch (e: unknown) {
      setErrorMsg(e instanceof Error ? e.message : t('errors.unknown'));
    } finally {
      setSubmitting(false);
      setSyncingText(null);
    }
  };

  const handleTestFirstPort = async () => {
    if (!firstPort) return;
    setTestingPort(true);
    setTestFeedback(null);
    try {
      const res = await api.testPort(firstPort.port);
      if (res.proxy_connectivity_ok) {
        setTestFeedback({
          ok: true,
          text: t('wizard.testSuccess', { latency: res.latency_ms ?? 0 }),
        });
      } else {
        setTestFeedback({
          ok: false,
          text: t('wizard.testFailed', {
            reason: res.error_message || `listener=${res.listener_up ? 'UP' : 'DOWN'}`,
          }),
        });
      }
    } catch (e: unknown) {
      setTestFeedback({
        ok: false,
        text: t('wizard.testFailed', { reason: e instanceof Error ? e.message : t('errors.unknown') }),
      });
    } finally {
      setTestingPort(false);
    }
  };

  const displayHttpUrl =
    portCreds?.lan_http_url ||
    portCreds?.local_http_url ||
    (firstPort ? `http://${initialPublicHost}:${firstPort.port}` : '');
  const displaySocksUrl =
    portCreds?.lan_socks5_url ||
    portCreds?.local_socks5_url ||
    (firstPort ? `socks5h://${initialPublicHost}:${firstPort.port}` : '');
  const displayCurl =
    portCreds?.curl_http_example ||
    (displayHttpUrl ? `curl -x "${displayHttpUrl}" https://api.ipify.org?format=json` : '');

  return (
    <main className="sp-wizard-page">
      <div className="sp-wizard-topbar">
        <LanguageToggle />
        <Tooltip title={isDark ? t('theme.switchToLight') : t('theme.switchToDark')}>
          <Button
            type="text"
            icon={isDark ? <SunOutlined /> : <MoonOutlined />}
            onClick={toggleScheme}
            aria-label={isDark ? t('theme.switchToLight') : t('theme.switchToDark')}
          />
        </Tooltip>
      </div>

      <section className="sp-wizard-card" aria-label={t('wizard.title')}>
        <div className="sp-wizard-header">
          <span
            className="sp-brand-mark"
            style={{ inlineSize: 38, blockSize: 38, fontSize: 15, borderRadius: 9 }}
            aria-hidden="true"
          >
            {t('common.brandAbbr')}
          </span>
          <div>
            <h1 className="sp-wizard-title">{t('wizard.title')}</h1>
            <p className="sp-wizard-sub">{t('wizard.subtitle')}</p>
          </div>
        </div>

        <Steps
          className="sp-wizard-steps"
          size="small"
          current={step}
          items={[
            { title: t('wizard.step1Title') },
            { title: t('wizard.step2Title') },
            { title: t('wizard.step3Title') },
          ]}
        />

        {errorMsg && <Alert type="error" message={errorMsg} showIcon style={{ marginBottom: 16 }} />}

        {/* Step 1: Create Admin Account */}
        {step === 0 && (
          <div>
            <p style={{ margin: '0 0 16px', fontSize: 13, color: 'var(--sp-text-secondary)' }}>
              {t('wizard.step1Desc')}
            </p>
            <Form
              layout="vertical"
              initialValues={{ username: 'admin' }}
              onFinish={handleCreateAccount}
            >
              <Form.Item
                name="username"
                label={t('wizard.username')}
                rules={[{ required: true, message: t('wizard.usernameRequired') }]}
              >
                <Input
                  size="large"
                  prefix={<UserOutlined />}
                  autoComplete="username"
                  spellCheck={false}
                  autoCapitalize="none"
                />
              </Form.Item>
              <Form.Item
                name="password"
                label={t('wizard.password')}
                rules={[
                  { required: true, message: t('wizard.passwordPlaceholder') },
                  { min: 8, message: t('wizard.passwordMin') },
                ]}
              >
                <Input.Password
                  size="large"
                  prefix={<LockOutlined />}
                  placeholder={t('wizard.passwordPlaceholder')}
                  autoComplete="new-password"
                />
              </Form.Item>
              <Form.Item
                name="confirmPassword"
                label={t('wizard.confirmPassword')}
                dependencies={['password']}
                rules={[
                  { required: true, message: t('wizard.confirmPasswordPlaceholder') },
                  ({ getFieldValue }) => ({
                    validator(_, value) {
                      if (!value || getFieldValue('password') === value) {
                        return Promise.resolve();
                      }
                      return Promise.reject(new Error(t('wizard.passwordMismatch')));
                    },
                  }),
                ]}
              >
                <Input.Password
                  size="large"
                  prefix={<LockOutlined />}
                  placeholder={t('wizard.confirmPasswordPlaceholder')}
                  autoComplete="new-password"
                />
              </Form.Item>
              <Form.Item style={{ marginBottom: 0, marginTop: 20 }}>
                <Button type="primary" size="large" htmlType="submit" loading={submitting} block>
                  {t('wizard.createAccountBtn')}
                </Button>
              </Form.Item>
            </Form>
          </div>
        )}

        {/* Step 2: Connect First Upstream */}
        {step === 1 && (
          <div>
            <p style={{ margin: '0 0 14px', fontSize: 13, color: 'var(--sp-text-secondary)' }}>
              {t('wizard.step2Desc')}
            </p>

            <div className="sp-wizard-choice-grid" role="radiogroup" aria-label={t('subscriptions.fieldSourceType')}>
              <button
                type="button"
                role="radio"
                aria-checked={sourceMode === 'static_list'}
                className={`sp-mode-card${sourceMode === 'static_list' ? ' sp-mode-card--active' : ''}`}
                onClick={() => {
                  setSourceMode('static_list');
                  setErrorMsg(null);
                }}
              >
                <div className="sp-mode-card-top">
                  <span className="sp-mode-card-name">
                    <UnorderedListOutlined style={{ marginInlineEnd: 6 }} />
                    {t('wizard.choiceStaticTitle')}
                  </span>
                  <span className="sp-mode-card-code">HTTP / SOCKS5</span>
                </div>
                <div className="sp-mode-card-desc">{t('wizard.choiceStaticDesc')}</div>
              </button>

              <button
                type="button"
                role="radio"
                aria-checked={sourceMode === 'direct_yaml'}
                className={`sp-mode-card${sourceMode === 'direct_yaml' ? ' sp-mode-card--active' : ''}`}
                onClick={() => {
                  setSourceMode('direct_yaml');
                  setErrorMsg(null);
                }}
              >
                <div className="sp-mode-card-top">
                  <span className="sp-mode-card-name">
                    <LinkOutlined style={{ marginInlineEnd: 6 }} />
                    {t('wizard.choiceUrlTitle')}
                  </span>
                  <span className="sp-mode-card-code">YAML / Base64</span>
                </div>
                <div className="sp-mode-card-desc">{t('wizard.choiceUrlDesc')}</div>
              </button>
            </div>

            <Form
              form={upstreamForm}
              layout="vertical"
              initialValues={{ name: 'Primary Pool' }}
              onFinish={handleConnectUpstream}
            >
              <Form.Item
                name="name"
                label={t('wizard.upstreamName')}
                rules={[{ required: true, message: t('wizard.upstreamNameRequired') }]}
              >
                <Input placeholder={t('wizard.upstreamNamePlaceholder')} />
              </Form.Item>

              {sourceMode === 'static_list' ? (
                <>
                  <div className="sp-static-editor-bar">
                    <Space size={8}>
                      <span style={{ fontSize: 12, color: 'var(--sp-text-secondary)' }}>
                        {t('subscriptions.fieldDefaultProtocol')}
                      </span>
                      <Radio.Group
                        size="small"
                        optionType="button"
                        value={defaultProtocol}
                        onChange={(e) => setDefaultProtocol(e.target.value)}
                        options={[
                          { label: 'HTTP', value: 'http' },
                          { label: 'SOCKS5', value: 'socks5' },
                        ]}
                      />
                    </Space>
                    <input
                      ref={fileInputRef}
                      type="file"
                      accept=".txt,.csv,text/plain"
                      style={{ display: 'none' }}
                      onChange={handleImportFile}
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
                    label={t('wizard.staticListLabel')}
                    rules={[{ required: true, message: t('wizard.staticListRequired') }]}
                    style={{ marginBottom: 8 }}
                  >
                    <Input.TextArea
                      className="sp-mono"
                      rows={5}
                      spellCheck={false}
                      autoCorrect="off"
                      autoCapitalize="none"
                      placeholder={t('wizard.staticListPlaceholder')}
                      onChange={(e) => setStaticContent(e.target.value)}
                    />
                  </Form.Item>

                  {staticContent.trim() && (
                    <div className="sp-static-preview-box" style={{ marginBottom: 16 }}>
                      <div className="sp-static-preview-head">
                        <Space size={6} wrap>
                          {previewLoading ? (
                            <span style={{ color: 'var(--sp-text-secondary)' }}>
                              {t('subscriptions.previewParsing')}
                            </span>
                          ) : staticPreview ? (
                            <>
                              <Tag color={staticPreview.valid_count > 0 ? 'green' : 'default'}>
                                {t('subscriptions.previewSummary', {
                                  valid: staticPreview.valid_count,
                                })}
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
                            </>
                          ) : null}
                        </Space>
                      </div>
                      {staticPreview && staticPreview.invalid_lines.length > 0 && (
                        <ul className="sp-static-error-list">
                          {staticPreview.invalid_lines.slice(0, 5).map((item) => (
                            <li key={`${item.line}-${item.reason}`}>
                              {t('subscriptions.previewLineError', {
                                line: item.line,
                                reason: item.reason,
                              })}
                            </li>
                          ))}
                        </ul>
                      )}
                    </div>
                  )}
                </>
              ) : (
                <Form.Item
                  name="sub_store_ref"
                  label={t('wizard.urlLabel')}
                  rules={[{ required: true, message: t('wizard.urlRequired') }]}
                >
                  <Input
                    className="sp-mono"
                    spellCheck={false}
                    autoCorrect="off"
                    autoCapitalize="none"
                    placeholder={t('wizard.urlPlaceholder')}
                  />
                </Form.Item>
              )}

              {syncingText && (
                <Alert type="info" showIcon message={syncingText} style={{ marginBottom: 14 }} />
              )}

              <div
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'space-between',
                  flexWrap: 'wrap',
                  gap: 10,
                  marginTop: 18,
                }}
              >
                <Button type="link" onClick={() => onComplete(createdUsername)} disabled={submitting}>
                  {t('wizard.skipBtn')}
                </Button>
                <Button type="primary" size="large" htmlType="submit" loading={submitting}>
                  {t('wizard.importAndSyncBtn')}
                </Button>
              </div>
            </Form>
          </div>
        )}

        {/* Step 3: Your First Stable Mixed Port */}
        {step === 2 && (
          <div>
            {syncSummary && (
              <Alert
                type="success"
                showIcon
                icon={<CheckCircleOutlined />}
                message={t('wizard.syncSummary', syncSummary)}
                style={{ marginBottom: 14 }}
              />
            )}
            {syncWarning && (
              <Alert type="warning" showIcon message={syncWarning} style={{ marginBottom: 14 }} />
            )}

            {firstPort ? (
              <div className="sp-wizard-port-box">
                <div
                  style={{
                    display: 'flex',
                    alignItems: 'center',
                    justifyContent: 'space-between',
                    flexWrap: 'wrap',
                    gap: 8,
                    marginBottom: 8,
                  }}
                >
                  <div>
                    <div style={{ fontSize: 14, fontWeight: 600, color: 'var(--sp-text-primary)' }}>
                      {t('wizard.step3TitleReady')}
                    </div>
                    <div style={{ fontSize: 12, color: 'var(--sp-text-secondary)', marginTop: 2 }}>
                      {t('wizard.step3Desc')}
                    </div>
                  </div>
                  <Tag color="blue" className="sp-mono" style={{ fontSize: 14, padding: '2px 10px' }}>
                    :{firstPort.port}
                  </Tag>
                </div>

                {firstPort.node_display_name && (
                  <div style={{ fontSize: 12, color: 'var(--sp-text-secondary)', marginBottom: 10 }}>
                    {t('wizard.endpointLabel')}:{' '}
                    <strong style={{ color: 'var(--sp-text-primary)' }}>
                      {firstPort.node_display_name}
                    </strong>
                  </div>
                )}

                <div className="sp-wizard-code-row">
                  <span>
                    <strong style={{ marginInlineEnd: 8 }}>{t('wizard.httpUrlLabel')}:</strong>
                    <code>{displayHttpUrl}</code>
                  </span>
                  <Button
                    size="small"
                    type="text"
                    icon={<CopyOutlined />}
                    aria-label={t('wizard.httpUrlLabel')}
                    onClick={() => void copyWithMessage(displayHttpUrl, 'HTTP Proxy')}
                  />
                </div>

                <div className="sp-wizard-code-row">
                  <span>
                    <strong style={{ marginInlineEnd: 8 }}>{t('wizard.socks5UrlLabel')}:</strong>
                    <code>{displaySocksUrl}</code>
                  </span>
                  <Button
                    size="small"
                    type="text"
                    icon={<CopyOutlined />}
                    aria-label={t('wizard.socks5UrlLabel')}
                    onClick={() => void copyWithMessage(displaySocksUrl, 'SOCKS5 Proxy')}
                  />
                </div>

                <div className="sp-wizard-code-row">
                  <span>
                    <strong style={{ marginInlineEnd: 8 }}>{t('wizard.curlLabel')}:</strong>
                    <code>{displayCurl}</code>
                  </span>
                  <Button
                    size="small"
                    type="text"
                    icon={<CopyOutlined />}
                    aria-label={t('wizard.curlLabel')}
                    onClick={() => void copyWithMessage(displayCurl, 'curl')}
                  />
                </div>

                {testFeedback && (
                  <Alert
                    type={testFeedback.ok ? 'success' : 'warning'}
                    showIcon
                    message={testFeedback.text}
                    style={{ marginTop: 12 }}
                  />
                )}
              </div>
            ) : (
              <Alert
                type="info"
                showIcon
                message={t('wizard.noPortYet')}
                style={{ marginBottom: 16 }}
              />
            )}

            <div
              style={{
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'space-between',
                flexWrap: 'wrap',
                gap: 10,
                marginTop: 18,
              }}
            >
              {firstPort ? (
                <Button
                  icon={<ThunderboltOutlined />}
                  loading={testingPort}
                  onClick={() => void handleTestFirstPort()}
                >
                  {testingPort ? t('wizard.testingPort') : t('wizard.testPortBtn')}
                </Button>
              ) : (
                <div />
              )}
              <Button type="primary" size="large" onClick={() => onComplete(createdUsername)}>
                {t('wizard.enterDashboardBtn')}
              </Button>
            </div>
          </div>
        )}
      </section>
    </main>
  );
};

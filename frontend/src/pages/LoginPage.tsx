import React, { useState } from 'react';
import { Form, Input, Button, Alert, Tooltip, App as AntdApp } from 'antd';
import { LockOutlined, UserOutlined, SunOutlined, MoonOutlined } from '@ant-design/icons';
import { useTranslation } from 'react-i18next';
import { api } from '../api/client';
import { LanguageToggle } from '../components/LanguageToggle';
import { useTheme } from '../context/ThemeContext';

interface Props {
  onSuccess: (username: string) => void;
}

export const LoginPage: React.FC<Props> = ({ onSuccess }) => {
  const { t } = useTranslation();
  const { message } = AntdApp.useApp();
  const { isDark, toggleScheme } = useTheme();
  const [loading, setLoading] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  const onFinish = async (values: { username: string; password: string }) => {
    setLoading(true);
    setErr(null);
    try {
      const res = await api.login(values.username, values.password);
      message.success(t('login.success'));
      onSuccess(res.username);
    } catch (e: unknown) {
      setErr(e instanceof Error ? e.message : t('login.failed'));
    } finally {
      setLoading(false);
    }
  };

  return (
    <main className="sp-login-page">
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

      <section className="sp-login-card" aria-label={t('login.ariaLabel')}>
        <div
          style={{
            display: 'flex',
            flexDirection: 'column',
            alignItems: 'center',
            gap: 10,
            marginBottom: 22,
          }}
        >
          <span
            className="sp-brand-mark"
            style={{ inlineSize: 38, blockSize: 38, fontSize: 15, borderRadius: 9 }}
            aria-hidden="true"
          >
            {t('common.brandAbbr')}
          </span>
          <div style={{ textAlign: 'center' }}>
            <h1
              style={{
                margin: 0,
                fontSize: 20,
                fontWeight: 700,
                letterSpacing: '-0.02em',
                color: 'var(--sp-text-primary)',
              }}
            >
              {t('login.title')}
            </h1>
            <p
              style={{
                margin: '6px 0 0',
                fontSize: 12,
                color: 'var(--sp-text-secondary)',
                lineHeight: 1.5,
              }}
            >
              {t('login.subtitle')}
            </p>
          </div>
        </div>

        {err && <Alert type="error" message={err} showIcon style={{ marginBottom: 16 }} />}

        <Form layout="vertical" initialValues={{ username: 'admin' }} onFinish={onFinish}>
          <Form.Item
            name="username"
            label={t('login.username')}
            rules={[{ required: true, message: t('login.usernameRequired') }]}
          >
            <Input
              size="large"
              prefix={<UserOutlined />}
              placeholder="admin"
              autoComplete="username"
              spellCheck={false}
              autoCapitalize="none"
              autoCorrect="off"
              enterKeyHint="next"
            />
          </Form.Item>
          <Form.Item
            name="password"
            label={t('login.password')}
            rules={[{ required: true, message: t('login.passwordRequired') }]}
          >
            <Input.Password
              size="large"
              prefix={<LockOutlined />}
              placeholder={t('login.passwordPlaceholder')}
              autoComplete="current-password"
              enterKeyHint="done"
            />
          </Form.Item>
          <Form.Item style={{ marginBottom: 0, marginTop: 20 }}>
            <Button type="primary" size="large" htmlType="submit" loading={loading} block>
              {t('login.submit')}
            </Button>
          </Form.Item>
        </Form>
      </section>
    </main>
  );
};

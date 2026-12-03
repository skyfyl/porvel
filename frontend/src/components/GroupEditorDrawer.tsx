import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Alert,
  App as AntdApp,
  Button,
  Drawer,
  Form,
  Input,
  InputNumber,
  Select,
  Space,
  Switch,
  Table,
  Tag,
  Tooltip,
  Typography,
} from 'antd';
import {
  DownOutlined,
  FilterOutlined,
  ReloadOutlined,
  SlidersOutlined,
} from '@ant-design/icons';
import { useTranslation } from 'react-i18next';
import type { TFunction } from 'i18next';
import { api } from '../api/client';
import { UdpBadge } from './UdpBadge';
import type {
  GroupFilter,
  GroupMemberDto,
  NodeDto,
  PreviewGroupResp,
  ProxyGroupDto,
  RegionOptionDto,
  SubscriptionDto,
} from '../types';
import { formatRegionDisplay } from '../utils/region';

export const PRESET_TEST_URLS = [
  {
    key: 'cloudflare',
    shortLabel: 'Cloudflare 204',
    value: 'http://cp.cloudflare.com/generate_204',
  },
  {
    key: 'google',
    shortLabel: 'Google gstatic',
    value: 'https://www.gstatic.com/generate_204',
  },
];

export const PROTOCOL_OPTIONS = [
  'http',
  'socks5',
  'vless',
  'vmess',
  'trojan',
  'ss',
  'ssr',
  'hysteria2',
  'hysteria',
  'tuic',
  'anytls',
  'wireguard',
];

export function getGroupTypeMeta(
  t: TFunction
): Record<string, { label: string; shortLabel: string; color: string; desc: string }> {
  return {
    'url-test': {
      label: t('groups.modeUrlTest'),
      shortLabel: t('groups.modeUrlTestShort'),
      color: 'blue',
      desc: t('groups.modeUrlTestDesc'),
    },
    fallback: {
      label: t('groups.modeFallback'),
      shortLabel: t('groups.modeFallbackShort'),
      color: 'orange',
      desc: t('groups.modeFallbackDesc'),
    },
    'load-balance': {
      label: t('groups.modeLoadBalance'),
      shortLabel: t('groups.modeLoadBalanceShort'),
      color: 'purple',
      desc: t('groups.modeLoadBalanceDesc'),
    },
  };
}

const PREVIEW_TRIGGER_FIELDS = new Set([
  'group_type',
  'regions',
  'subscription_ids',
  'protocols',
  'include_keywords',
  'exclude_keywords',
  'name_regex',
  'exclude_notice',
  'match_all',
  'udp_only',
  'include_node_ids',
  'exclude_node_ids',
  'priority_node_ids',
]);

const ADVANCED_FILTER_FIELDS = new Set([
  'include_keywords',
  'exclude_keywords',
  'name_regex',
  'include_node_ids',
  'exclude_node_ids',
]);

const ADVANCED_PARAM_FIELDS = new Set([
  'test_url_preset',
  'test_url',
  'expected_status',
  'interval_secs',
  'timeout_ms',
  'tolerance_ms',
  'max_failed_times',
  'lazy',
  'port',
]);

interface GroupModeSelectorProps {
  id?: string;
  value?: string;
  onChange?: (next: string) => void;
}

const GroupModeSelector: React.FC<GroupModeSelectorProps> = ({ id, value = 'url-test', onChange }) => {
  const { t } = useTranslation();
  const modeMeta = useMemo(() => getGroupTypeMeta(t), [t]);
  return (
    <fieldset id={id} className="sp-mode-fieldset">
      <legend className="sp-visually-hidden">{t('groups.editor.modeLegend')}</legend>
      <div className="sp-mode-grid">
        {Object.entries(modeMeta).map(([modeValue, meta]) => {
          const checked = value === modeValue;
          return (
            <label
              key={modeValue}
              className={`sp-mode-card${checked ? ' sp-mode-card--active' : ''}`}
            >
              <input
                type="radio"
                name="sp_group_type_radio"
                value={modeValue}
                checked={checked}
                onChange={() => onChange?.(modeValue)}
                className="sp-visually-hidden"
              />
              <div className="sp-mode-card-top">
                <span className="sp-mode-card-name">{meta.shortLabel}</span>
                <span className="sp-mode-card-code">{modeValue}</span>
              </div>
              <div className="sp-mode-card-desc">{meta.desc}</div>
            </label>
          );
        })}
      </div>
    </fieldset>
  );
};

interface GroupEditorDrawerProps {
  open: boolean;
  editingGroup: ProxyGroupDto | null;
  regions: RegionOptionDto[];
  subscriptions: SubscriptionDto[];
  allNodes: NodeDto[];
  onClose: () => void;
  onSaved: () => void;
}

const buildFilterFromValues = (vals: Record<string, unknown>): GroupFilter => ({
  regions: (vals.regions as string[]) || [],
  subscription_ids: (vals.subscription_ids as string[]) || [],
  protocols: (vals.protocols as string[]) || [],
  include_keywords: (vals.include_keywords as string[]) || [],
  exclude_keywords: (vals.exclude_keywords as string[]) || [],
  name_regex: ((vals.name_regex as string) || '').trim() || null,
  exclude_notice: vals.exclude_notice !== false,
  match_all: Boolean(vals.match_all),
  udp_only: Boolean(vals.udp_only),
});

export const GroupEditorDrawer: React.FC<GroupEditorDrawerProps> = ({
  open,
  editingGroup,
  regions,
  subscriptions,
  allNodes,
  onClose,
  onSaved,
}) => {
  const { t } = useTranslation();
  const { message } = AntdApp.useApp();
  const [form] = Form.useForm();
  const [saving, setSaving] = useState(false);
  const [preview, setPreview] = useState<PreviewGroupResp | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [advancedFilterOpen, setAdvancedFilterOpen] = useState(false);
  const [advancedParamsOpen, setAdvancedParamsOpen] = useState(false);
  const previewTimerRef = useRef<number | null>(null);
  const previewReqIdRef = useRef(0);

  const watchedGroupType = Form.useWatch('group_type', form) || 'url-test';
  const watchedTestUrlPreset = Form.useWatch('test_url_preset', form);
  const watchedInterval = Form.useWatch('interval_secs', form) ?? 300;
  const watchedTimeout = Form.useWatch('timeout_ms', form) ?? 5000;
  const watchedTolerance = Form.useWatch('tolerance_ms', form) ?? 50;
  const watchedMaxFailed = Form.useWatch('max_failed_times', form) ?? 3;
  const watchedLazy = Form.useWatch('lazy', form);
  const watchedPort = Form.useWatch('port', form);
  const watchedRegions = (Form.useWatch('regions', form) as string[] | undefined) || [];
  const watchedSubs = (Form.useWatch('subscription_ids', form) as string[] | undefined) || [];
  const watchedProtocols = (Form.useWatch('protocols', form) as string[] | undefined) || [];
  const watchedIncludeKw = (Form.useWatch('include_keywords', form) as string[] | undefined) || [];
  const watchedExcludeKw = (Form.useWatch('exclude_keywords', form) as string[] | undefined) || [];
  const watchedRegex = (Form.useWatch('name_regex', form) as string | undefined) || '';
  const watchedIncludeNodes =
    (Form.useWatch('include_node_ids', form) as string[] | undefined) || [];
  const watchedExcludeNodes =
    (Form.useWatch('exclude_node_ids', form) as string[] | undefined) || [];
  const watchedExcludeNotice = Form.useWatch('exclude_notice', form);
  const watchedUdpOnly = Form.useWatch('udp_only', form);
  const watchedMatchAll = Form.useWatch('match_all', form);

  const lbStrategyOptions = useMemo(
    () => [
      { label: t('groups.lbConsistent'), value: 'consistent-hashing' },
      { label: t('groups.lbRoundRobin'), value: 'round-robin' },
      { label: t('groups.lbSticky'), value: 'sticky-sessions' },
    ],
    [t]
  );

  const nodeOptions = useMemo(
    () =>
      allNodes.map((n) => ({
        value: n.id,
        label: `[${n.subscription_short_code}] ${n.display_name} (${n.protocol})`,
      })),
    [allNodes]
  );

  const triggerPreview = useCallback(async () => {
    const vals = form.getFieldsValue(true);
    const filter = buildFilterFromValues(vals);
    const include_node_ids = (vals.include_node_ids as string[]) || [];
    const exclude_node_ids = (vals.exclude_node_ids as string[]) || [];
    const priority_node_ids = (vals.priority_node_ids as string[]) || [];

    const hasRule =
      filter.match_all ||
      Boolean(filter.udp_only) ||
      filter.regions.length > 0 ||
      filter.subscription_ids.length > 0 ||
      filter.protocols.length > 0 ||
      filter.include_keywords.length > 0 ||
      filter.exclude_keywords.length > 0 ||
      Boolean(filter.name_regex) ||
      include_node_ids.length > 0;

    const reqId = ++previewReqIdRef.current;

    if (!hasRule) {
      setPreview(null);
      setPreviewError(null);
      setPreviewLoading(false);
      return;
    }

    setPreviewLoading(true);
    setPreviewError(null);
    try {
      const res = await api.previewGroup({
        group_type: (vals.group_type as string) || 'url-test',
        filter,
        include_node_ids,
        exclude_node_ids,
        priority_node_ids,
      });
      if (reqId === previewReqIdRef.current) {
        setPreview(res);
      }
    } catch (e: unknown) {
      if (reqId === previewReqIdRef.current) {
        setPreviewError(e instanceof Error ? e.message : t('groups.editor.previewFailed'));
      }
    } finally {
      if (reqId === previewReqIdRef.current) {
        setPreviewLoading(false);
      }
    }
  }, [form, t]);

  const schedulePreview = useCallback(() => {
    if (previewTimerRef.current) {
      window.clearTimeout(previewTimerRef.current);
    }
    previewTimerRef.current = window.setTimeout(() => {
      void triggerPreview();
    }, 320);
  }, [triggerPreview]);

  useEffect(() => {
    return () => {
      if (previewTimerRef.current) window.clearTimeout(previewTimerRef.current);
    };
  }, []);

  useEffect(() => {
    if (!open) return;

    setPreview(null);
    setPreviewError(null);

    if (editingGroup) {
      const isPreset = PRESET_TEST_URLS.some((p) => p.value === editingGroup.test_url);
      form.setFieldsValue({
        name: editingGroup.name,
        description: editingGroup.description || '',
        group_type: editingGroup.group_type,
        enabled: editingGroup.enabled,
        regions: editingGroup.filter.regions || [],
        subscription_ids: editingGroup.filter.subscription_ids || [],
        protocols: editingGroup.filter.protocols || [],
        include_keywords: editingGroup.filter.include_keywords || [],
        exclude_keywords: editingGroup.filter.exclude_keywords || [],
        name_regex: editingGroup.filter.name_regex || '',
        exclude_notice: editingGroup.filter.exclude_notice !== false,
        match_all: Boolean(editingGroup.filter.match_all),
        udp_only: Boolean(editingGroup.filter.udp_only),
        include_node_ids: editingGroup.include_node_ids || [],
        exclude_node_ids: editingGroup.exclude_node_ids || [],
        priority_node_ids: editingGroup.priority_node_ids || [],
        test_url_preset: isPreset ? editingGroup.test_url : '__custom__',
        test_url: editingGroup.test_url,
        expected_status: editingGroup.expected_status || '',
        interval_secs: editingGroup.interval_secs,
        timeout_ms: editingGroup.timeout_ms,
        tolerance_ms: editingGroup.tolerance_ms,
        lazy: editingGroup.lazy,
        max_failed_times: editingGroup.max_failed_times,
        lb_strategy: editingGroup.lb_strategy || 'consistent-hashing',
        port: editingGroup.port ?? undefined,
      });

      const hasAdvancedFilters =
        (editingGroup.filter.include_keywords?.length || 0) > 0 ||
        (editingGroup.filter.exclude_keywords?.length || 0) > 0 ||
        Boolean(editingGroup.filter.name_regex?.trim()) ||
        (editingGroup.include_node_ids?.length || 0) > 0 ||
        (editingGroup.exclude_node_ids?.length || 0) > 0;
      setAdvancedFilterOpen(hasAdvancedFilters);

      const hasCustomParams =
        !isPreset ||
        editingGroup.test_url !== PRESET_TEST_URLS[0].value ||
        (editingGroup.expected_status || '204') !== '204' ||
        editingGroup.interval_secs !== 300 ||
        editingGroup.timeout_ms !== 5000 ||
        editingGroup.tolerance_ms !== 50 ||
        editingGroup.max_failed_times !== 3 ||
        editingGroup.lazy;
      setAdvancedParamsOpen(hasCustomParams);

      void triggerPreview();
    } else {
      form.resetFields();
      form.setFieldsValue({
        group_type: 'url-test',
        enabled: true,
        regions: [],
        subscription_ids: [],
        protocols: [],
        include_keywords: [],
        exclude_keywords: [],
        name_regex: '',
        exclude_notice: true,
        match_all: false,
        udp_only: false,
        include_node_ids: [],
        exclude_node_ids: [],
        priority_node_ids: [],
        test_url_preset: PRESET_TEST_URLS[0].value,
        test_url: PRESET_TEST_URLS[0].value,
        expected_status: '204',
        interval_secs: 300,
        timeout_ms: 5000,
        tolerance_ms: 50,
        lazy: false,
        max_failed_times: 3,
        lb_strategy: 'consistent-hashing',
        port: undefined,
      });
      setAdvancedFilterOpen(false);
      setAdvancedParamsOpen(false);
    }
  }, [open, editingGroup, form, triggerPreview]);

  const handleSave = async () => {
    try {
      const vals = await form.validateFields();
      const filter = buildFilterFromValues(vals);
      const test_url =
        vals.test_url_preset && vals.test_url_preset !== '__custom__'
          ? vals.test_url_preset
          : (vals.test_url || '').trim() || PRESET_TEST_URLS[0].value;

      const trimmedDesc = (vals.description || '').trim();
      const trimmedExpected = (vals.expected_status || '').trim();
      const payload = {
        name: vals.name.trim(),
        group_type: vals.group_type,
        enabled: vals.enabled !== false,
        description: editingGroup ? trimmedDesc : trimmedDesc || null,
        filter,
        include_node_ids: vals.include_node_ids || [],
        exclude_node_ids: vals.exclude_node_ids || [],
        priority_node_ids: vals.priority_node_ids || [],
        test_url,
        expected_status: editingGroup ? trimmedExpected : trimmedExpected || null,
        interval_secs: Number(vals.interval_secs),
        timeout_ms: Number(vals.timeout_ms),
        tolerance_ms: Number(vals.tolerance_ms ?? 50),
        lazy: Boolean(vals.lazy),
        max_failed_times: Number(vals.max_failed_times ?? 3),
        lb_strategy: vals.group_type === 'load-balance' ? vals.lb_strategy : null,
        port: vals.port ? Number(vals.port) : null,
      };

      setSaving(true);
      if (editingGroup) {
        const res = await api.updateGroup(editingGroup.id, payload);
        message.success(
          t('groups.editor.updatedToast', {
            name: res.group.name,
            port: res.group.port,
            count: res.group.member_count,
          })
        );
      } else {
        const res = await api.createGroup(payload);
        message.success(
          t('groups.editor.createdToast', {
            name: res.group.name,
            port: res.group.port,
            count: res.group.member_count,
          })
        );
      }
      onClose();
      onSaved();
    } catch (e: unknown) {
      if (e && typeof e === 'object' && 'errorFields' in e) {
        const errFields = (e as { errorFields?: Array<{ name: Array<string | number> }> })
          .errorFields;
        const failedNames = (errFields || []).map((f) => String(f.name?.[0] ?? ''));
        if (failedNames.some((n) => ADVANCED_FILTER_FIELDS.has(n))) {
          setAdvancedFilterOpen(true);
        }
        if (failedNames.some((n) => ADVANCED_PARAM_FIELDS.has(n))) {
          setAdvancedParamsOpen(true);
        }
        return;
      }
      if (e instanceof Error && e.message) {
        message.error(e.message);
      }
    } finally {
      setSaving(false);
    }
  };

  const advancedFilterCount = useMemo(() => {
    let count = 0;
    if (watchedIncludeKw.length > 0) count += 1;
    if (watchedExcludeKw.length > 0) count += 1;
    if (watchedRegex.trim()) count += 1;
    if (watchedIncludeNodes.length > 0) count += 1;
    if (watchedExcludeNodes.length > 0) count += 1;
    return count;
  }, [
    watchedIncludeKw.length,
    watchedExcludeKw.length,
    watchedRegex,
    watchedIncludeNodes.length,
    watchedExcludeNodes.length,
  ]);

  const paramsSummaryText = useMemo(() => {
    const presetMeta = PRESET_TEST_URLS.find((p) => p.value === watchedTestUrlPreset);
    const urlLabel =
      watchedTestUrlPreset === '__custom__'
        ? t('groups.editor.presetCustomShort')
        : presetMeta?.shortLabel || 'Cloudflare 204';
    const parts = [urlLabel, `${watchedInterval}s`, `${watchedTimeout}ms`];
    if (watchedGroupType === 'url-test') {
      parts.push(`±${watchedTolerance}ms`);
    }
    parts.push(`${watchedMaxFailed}x`);
    parts.push(
      watchedPort
        ? t('groups.editor.fixedPortMeta', { port: watchedPort })
        : t('groups.editor.autoPortMeta')
    );
    if (watchedLazy) parts.push(t('groups.lazyOn'));
    return parts.join(' · ');
  }, [
    watchedTestUrlPreset,
    watchedInterval,
    watchedTimeout,
    watchedGroupType,
    watchedTolerance,
    watchedMaxFailed,
    watchedPort,
    watchedLazy,
    t,
  ]);

  const isCustomParams = useMemo(() => {
    return (
      watchedTestUrlPreset !== PRESET_TEST_URLS[0].value ||
      Number(watchedInterval) !== 300 ||
      Number(watchedTimeout) !== 5000 ||
      Number(watchedTolerance) !== 50 ||
      Number(watchedMaxFailed) !== 3 ||
      Boolean(watchedLazy) ||
      Boolean(watchedPort)
    );
  }, [
    watchedTestUrlPreset,
    watchedInterval,
    watchedTimeout,
    watchedTolerance,
    watchedMaxFailed,
    watchedLazy,
    watchedPort,
  ]);

  const activeRuleChips = useMemo(() => {
    const chips: string[] = [];
    if (watchedRegions.length > 0) {
      const display =
        watchedRegions.length <= 3
          ? watchedRegions.join(', ')
          : `${watchedRegions.slice(0, 2).join(', ')} +${watchedRegions.length - 2}`;
      chips.push(t('groups.editor.chipRegions', { val: display }));
    }
    if (watchedSubs.length > 0) {
      chips.push(t('groups.editor.chipUpstreams', { count: watchedSubs.length }));
    }
    if (watchedProtocols.length > 0) {
      const display =
        watchedProtocols.length <= 2
          ? watchedProtocols.join(', ')
          : `${watchedProtocols.slice(0, 2).join(', ')} +${watchedProtocols.length - 2}`;
      chips.push(t('groups.editor.chipProtocols', { val: display }));
    }
    if (watchedMatchAll) chips.push(t('groups.editor.chipMatchAll'));
    if (watchedUdpOnly) chips.push(t('groups.editor.chipUdpOnly'));
    if (watchedExcludeNotice === false) chips.push(t('groups.editor.chipIncludeNotice'));
    if (watchedIncludeKw.length > 0) {
      chips.push(t('groups.editor.chipIncludeKw', { count: watchedIncludeKw.length }));
    }
    if (watchedExcludeKw.length > 0) {
      chips.push(t('groups.editor.chipExcludeKw', { count: watchedExcludeKw.length }));
    }
    if (watchedRegex.trim()) chips.push(t('groups.editor.chipRegex'));
    if (watchedIncludeNodes.length > 0) {
      chips.push(t('groups.editor.chipIncludeNodes', { count: watchedIncludeNodes.length }));
    }
    if (watchedExcludeNodes.length > 0) {
      chips.push(t('groups.editor.chipExcludeNodes', { count: watchedExcludeNodes.length }));
    }
    return chips;
  }, [
    watchedRegions,
    watchedSubs,
    watchedProtocols,
    watchedMatchAll,
    watchedUdpOnly,
    watchedExcludeNotice,
    watchedIncludeKw,
    watchedExcludeKw,
    watchedRegex,
    watchedIncludeNodes,
    watchedExcludeNodes,
    t,
  ]);

  const hasAnyRule = useMemo(
    () =>
      Boolean(watchedMatchAll) ||
      Boolean(watchedUdpOnly) ||
      watchedRegions.length > 0 ||
      watchedSubs.length > 0 ||
      watchedProtocols.length > 0 ||
      watchedIncludeKw.length > 0 ||
      watchedExcludeKw.length > 0 ||
      Boolean(watchedRegex.trim()) ||
      watchedIncludeNodes.length > 0,
    [
      watchedMatchAll,
      watchedUdpOnly,
      watchedRegions.length,
      watchedSubs.length,
      watchedProtocols.length,
      watchedIncludeKw.length,
      watchedExcludeKw.length,
      watchedRegex,
      watchedIncludeNodes.length,
    ]
  );

  return (
    <Drawer
      className="sp-group-drawer"
      title={
        <div className="sp-group-drawer-title">
          <span>
            {editingGroup
              ? t('groups.editor.editTitle', { name: editingGroup.name })
              : t('groups.editor.createTitle')}
          </span>
          {editingGroup?.port ? (
            <Tag color="purple" className="sp-mono" style={{ marginInlineEnd: 0 }}>
              :{editingGroup.port}
            </Tag>
          ) : null}
        </div>
      }
      open={open}
      onClose={onClose}
      width="min(1160px, 94vw)"
      destroyOnClose
      styles={{
        body: { padding: 0 },
        footer: { padding: '12px 24px' },
      }}
      footer={
        <div className="sp-group-drawer-footer">
          <div className="sp-group-footer-status" aria-live="polite">
            {previewLoading ? (
              <span className="sp-group-footer-meta">{t('groups.editor.computingPreview')}</span>
            ) : preview ? (
              <>
                <span
                  className={`sp-status-dot ${
                    preview.is_empty ? 'sp-status-dot--warn' : 'sp-status-dot--ok'
                  }`}
                />
                <span>
                  {t('groups.editor.previewHit', { count: preview.member_count })}
                  {preview.is_empty ? t('groups.editor.previewEmptySuffix') : ''}
                </span>
              </>
            ) : (
              <span className="sp-group-footer-meta">
                {hasAnyRule ? t('groups.editor.awaitingPreview') : t('groups.editor.noFilterYet')}
              </span>
            )}
            <span className="sp-group-footer-sep" aria-hidden="true">
              ·
            </span>
            <span className="sp-group-footer-meta sp-num">
              {watchedPort
                ? t('groups.editor.fixedPortMeta', { port: watchedPort })
                : t('groups.editor.autoPortMeta')}
            </span>
          </div>

          <Space size={8}>
            <Button onClick={onClose}>{t('common.cancel')}</Button>
            <Button type="primary" loading={saving} onClick={() => void handleSave()}>
              {editingGroup ? t('groups.editor.btnSaveUpdate') : t('groups.editor.btnSaveCreate')}
            </Button>
          </Space>
        </div>
      }
    >
      <div className="sp-group-workspace">
        <div className="sp-group-form-pane">
          <Form
            form={form}
            layout="vertical"
            onValuesChange={(changed) => {
              if ('test_url_preset' in changed && changed.test_url_preset !== '__custom__') {
                form.setFieldValue('test_url', changed.test_url_preset);
              }
              if (Object.keys(changed).some((k) => PREVIEW_TRIGGER_FIELDS.has(k))) {
                schedulePreview();
              }
            }}
          >
            <div className="sp-group-sections">
              <section className="sp-group-section" aria-labelledby="sp-grp-sec-basic">
                <div className="sp-group-section-head">
                  <div>
                    <h3 id="sp-grp-sec-basic" className="sp-group-section-title">
                      {t('groups.editor.secBasicTitle')}
                    </h3>
                    <p className="sp-group-section-sub">{t('groups.editor.secBasicSub')}</p>
                  </div>
                  <div className="sp-group-enable-inline">
                    <span className="sp-group-enable-label">{t('groups.editor.enableNow')}</span>
                    <Form.Item name="enabled" valuePropName="checked" style={{ marginBottom: 0 }}>
                      <Switch size="small" aria-label={t('groups.editor.enableAria')} />
                    </Form.Item>
                  </div>
                </div>

                <div className="sp-group-section-body">
                  <div className="sp-form-grid-2">
                    <Form.Item
                      name="name"
                      label={t('groups.editor.fieldName')}
                      rules={[
                        { required: true, message: t('groups.editor.fieldNameRequired') },
                        { max: 64, message: t('groups.editor.fieldNameMax') },
                      ]}
                    >
                      <Input placeholder={t('groups.editor.fieldNamePlaceholder')} maxLength={64} />
                    </Form.Item>

                    <Form.Item name="description" label={t('groups.editor.fieldDesc')}>
                      <Input placeholder={t('groups.editor.fieldDescPlaceholder')} maxLength={120} />
                    </Form.Item>
                  </div>

                  <Form.Item
                    name="group_type"
                    label={t('groups.editor.fieldMode')}
                    rules={[{ required: true }]}
                    style={{ marginBottom: watchedGroupType === 'load-balance' ? 14 : 0 }}
                  >
                    <GroupModeSelector />
                  </Form.Item>

                  {watchedGroupType === 'load-balance' && (
                    <Form.Item
                      name="lb_strategy"
                      label={t('groups.editor.fieldLbStrategy')}
                      style={{ marginBottom: 0 }}
                    >
                      <Select options={lbStrategyOptions} />
                    </Form.Item>
                  )}
                </div>
              </section>

              <section className="sp-group-section" aria-labelledby="sp-grp-sec-filter">
                <div className="sp-group-section-head">
                  <div>
                    <h3 id="sp-grp-sec-filter" className="sp-group-section-title">
                      {t('groups.editor.secFilterTitle')}
                    </h3>
                    <p className="sp-group-section-sub">{t('groups.editor.secFilterSub')}</p>
                  </div>
                </div>

                <div className="sp-group-section-body">
                  <div className="sp-form-grid-2">
                    <Form.Item
                      name="regions"
                      label={t('groups.editor.fieldRegions')}
                      tooltip={t('groups.editor.fieldRegionsTip')}
                    >
                      <Select
                        mode="multiple"
                        allowClear
                        showSearch
                        maxTagCount="responsive"
                        placeholder={t('groups.editor.fieldRegionsPlaceholder')}
                        optionFilterProp="label"
                        options={regions.map((r) => ({
                          value: r.code,
                          label: `${formatRegionDisplay(r.code, r.name)} (${r.count})`,
                        }))}
                      />
                    </Form.Item>

                    <Form.Item name="subscription_ids" label={t('groups.editor.fieldUpstreams')}>
                      <Select
                        mode="multiple"
                        allowClear
                        maxTagCount="responsive"
                        placeholder={t('groups.editor.fieldUpstreamsPlaceholder')}
                        options={subscriptions.map((s) => ({
                          value: s.id,
                          label: `[${s.short_code}] ${s.name}`,
                        }))}
                      />
                    </Form.Item>
                  </div>

                  <Form.Item name="protocols" label={t('groups.editor.fieldProtocols')}>
                    <Select
                      mode="multiple"
                      allowClear
                      maxTagCount="responsive"
                      placeholder={t('groups.editor.fieldProtocolsPlaceholder')}
                      options={PROTOCOL_OPTIONS.map((p) => ({ value: p, label: p }))}
                    />
                  </Form.Item>

                  <div className="sp-toggle-grid">
                    <div className="sp-toggle-tile">
                      <div className="sp-toggle-tile-top">
                        <span className="sp-toggle-tile-label">
                          {t('groups.editor.toggleExcludeNotice')}
                        </span>
                        <Form.Item
                          name="exclude_notice"
                          valuePropName="checked"
                          style={{ marginBottom: 0 }}
                        >
                          <Switch size="small" aria-label={t('groups.editor.toggleExcludeNotice')} />
                        </Form.Item>
                      </div>
                      <span className="sp-toggle-tile-desc">
                        {t('groups.editor.toggleExcludeNoticeDesc')}
                      </span>
                    </div>

                    <div className="sp-toggle-tile">
                      <div className="sp-toggle-tile-top">
                        <span className="sp-toggle-tile-label">
                          {t('groups.editor.toggleUdpOnly')}
                        </span>
                        <Form.Item
                          name="udp_only"
                          valuePropName="checked"
                          style={{ marginBottom: 0 }}
                        >
                          <Switch size="small" aria-label={t('groups.editor.toggleUdpOnly')} />
                        </Form.Item>
                      </div>
                      <span className="sp-toggle-tile-desc">
                        {t('groups.editor.toggleUdpOnlyDesc')}
                      </span>
                    </div>

                    <div className="sp-toggle-tile">
                      <div className="sp-toggle-tile-top">
                        <span className="sp-toggle-tile-label">
                          {t('groups.editor.toggleMatchAll')}
                        </span>
                        <Form.Item
                          name="match_all"
                          valuePropName="checked"
                          style={{ marginBottom: 0 }}
                        >
                          <Switch size="small" aria-label={t('groups.editor.toggleMatchAll')} />
                        </Form.Item>
                      </div>
                      <span className="sp-toggle-tile-desc">
                        {t('groups.editor.toggleMatchAllDesc')}
                      </span>
                    </div>
                  </div>

                  {watchedGroupType === 'fallback' && (
                    <Form.Item
                      name="priority_node_ids"
                      label={t('groups.editor.fieldPriority')}
                      extra={t('groups.editor.fieldPriorityExtra')}
                      style={{ marginTop: 14, marginBottom: 0 }}
                    >
                      <Select
                        mode="multiple"
                        allowClear
                        showSearch
                        optionFilterProp="label"
                        placeholder={t('groups.editor.fieldPriorityPlaceholder')}
                        options={nodeOptions}
                      />
                    </Form.Item>
                  )}

                  <div className="sp-disclosure">
                    <button
                      type="button"
                      className="sp-disclosure-trigger"
                      aria-expanded={advancedFilterOpen}
                      aria-controls="sp-grp-adv-filter-panel"
                      onClick={() => setAdvancedFilterOpen((v) => !v)}
                    >
                      <span className="sp-disclosure-left">
                        <FilterOutlined className="sp-disclosure-icon" />
                        <span className="sp-disclosure-title">{t('groups.editor.advFilterTitle')}</span>
                        {advancedFilterCount > 0 ? (
                          <Tag color="blue" className="sp-num" style={{ marginInlineEnd: 0 }}>
                            {t('groups.editor.advFilterCount', { count: advancedFilterCount })}
                          </Tag>
                        ) : (
                          <span className="sp-disclosure-summary">
                            {t('groups.editor.advFilterSummary')}
                          </span>
                        )}
                      </span>
                      <DownOutlined
                        className={`sp-disclosure-chevron${
                          advancedFilterOpen ? ' sp-disclosure-chevron--open' : ''
                        }`}
                      />
                    </button>

                    <div
                      id="sp-grp-adv-filter-panel"
                      className={`sp-disclosure-body${
                        advancedFilterOpen ? '' : ' sp-disclosure-body--hidden'
                      }`}
                    >
                      <div className="sp-form-grid-2">
                        <Form.Item
                          name="include_keywords"
                          label={t('groups.editor.fieldIncludeKw')}
                          tooltip={t('groups.editor.fieldIncludeKwTip')}
                        >
                          <Select
                            mode="tags"
                            placeholder={t('groups.editor.fieldIncludeKwPlaceholder')}
                            tokenSeparators={[',']}
                          />
                        </Form.Item>

                        <Form.Item
                          name="exclude_keywords"
                          label={t('groups.editor.fieldExcludeKw')}
                          tooltip={t('groups.editor.fieldExcludeKwTip')}
                        >
                          <Select
                            mode="tags"
                            placeholder={t('groups.editor.fieldExcludeKwPlaceholder')}
                            tokenSeparators={[',']}
                          />
                        </Form.Item>
                      </div>

                      <Form.Item
                        name="name_regex"
                        label={t('groups.editor.fieldRegex')}
                        tooltip={t('groups.editor.fieldRegexTip')}
                      >
                        <Input
                          className="sp-mono"
                          placeholder={t('groups.editor.fieldRegexPlaceholder')}
                          spellCheck={false}
                          autoCorrect="off"
                          autoCapitalize="none"
                        />
                      </Form.Item>

                      <div className="sp-form-grid-2">
                        <Form.Item
                          name="include_node_ids"
                          label={t('groups.editor.fieldIncludeNodes')}
                          style={{ marginBottom: 0 }}
                        >
                          <Select
                            mode="multiple"
                            allowClear
                            showSearch
                            maxTagCount="responsive"
                            optionFilterProp="label"
                            placeholder={t('groups.editor.fieldIncludeNodesPlaceholder')}
                            options={nodeOptions}
                          />
                        </Form.Item>

                        <Form.Item
                          name="exclude_node_ids"
                          label={t('groups.editor.fieldExcludeNodes')}
                          style={{ marginBottom: 0 }}
                        >
                          <Select
                            mode="multiple"
                            allowClear
                            showSearch
                            maxTagCount="responsive"
                            optionFilterProp="label"
                            placeholder={t('groups.editor.fieldExcludeNodesPlaceholder')}
                            options={nodeOptions}
                          />
                        </Form.Item>
                      </div>
                    </div>
                  </div>
                </div>
              </section>

              <section className="sp-group-section" aria-labelledby="sp-grp-sec-params">
                <button
                  type="button"
                  id="sp-grp-sec-params"
                  className="sp-group-section-toggle"
                  aria-expanded={advancedParamsOpen}
                  aria-controls="sp-grp-adv-params-panel"
                  onClick={() => setAdvancedParamsOpen((v) => !v)}
                >
                  <div className="sp-group-section-toggle-left">
                    <div className="sp-group-section-toggle-top">
                      <SlidersOutlined className="sp-disclosure-icon" />
                      <span className="sp-group-section-title">
                        {t('groups.editor.secParamsTitle')}
                      </span>
                      <Tag
                        color={isCustomParams ? 'blue' : 'default'}
                        style={{ marginInlineEnd: 0 }}
                      >
                        {isCustomParams
                          ? t('groups.editor.paramsCustomTag')
                          : t('groups.editor.paramsDefaultTag')}
                      </Tag>
                    </div>
                    <div className="sp-group-section-toggle-summary sp-num">
                      {paramsSummaryText}
                    </div>
                  </div>
                  <DownOutlined
                    className={`sp-disclosure-chevron${
                      advancedParamsOpen ? ' sp-disclosure-chevron--open' : ''
                    }`}
                  />
                </button>

                <div
                  id="sp-grp-adv-params-panel"
                  className={`sp-group-section-body sp-group-section-body--bordered${
                    advancedParamsOpen ? '' : ' sp-disclosure-body--hidden'
                  }`}
                >
                  <div className="sp-form-grid-2">
                    <Form.Item name="test_url_preset" label={t('groups.editor.fieldTestUrlPreset')}>
                      <Select
                        options={[
                          {
                            label: t('groups.editor.presetCloudflare'),
                            value: PRESET_TEST_URLS[0].value,
                          },
                          {
                            label: t('groups.editor.presetGoogle'),
                            value: PRESET_TEST_URLS[1].value,
                          },
                          { label: t('groups.editor.presetCustom'), value: '__custom__' },
                        ]}
                      />
                    </Form.Item>

                    <Form.Item
                      name="expected_status"
                      label={t('groups.editor.fieldExpectedStatus')}
                      tooltip={t('groups.editor.fieldExpectedStatusTip')}
                    >
                      <Input
                        className="sp-mono"
                        placeholder="204"
                        spellCheck={false}
                        autoCorrect="off"
                        autoCapitalize="none"
                      />
                    </Form.Item>
                  </div>

                  {watchedTestUrlPreset === '__custom__' && (
                    <Form.Item
                      name="test_url"
                      label={t('groups.editor.fieldCustomTestUrl')}
                      extra={t('groups.editor.fieldCustomTestUrlExtra')}
                      rules={[
                        { required: true, message: t('groups.editor.fieldCustomTestUrlRequired') },
                      ]}
                    >
                      <Input
                        className="sp-mono"
                        placeholder="https://your-target.example/generate_204"
                        spellCheck={false}
                        autoCorrect="off"
                        autoCapitalize="none"
                      />
                    </Form.Item>
                  )}

                  <div className="sp-form-grid-3">
                    <Form.Item
                      name="interval_secs"
                      label={t('groups.editor.fieldInterval')}
                      rules={[{ required: true, message: t('groups.editor.fieldIntervalRequired') }]}
                    >
                      <InputNumber min={30} max={86400} style={{ width: '100%' }} />
                    </Form.Item>

                    <Form.Item
                      name="timeout_ms"
                      label={t('groups.editor.fieldTimeout')}
                      rules={[{ required: true, message: t('groups.editor.fieldTimeoutRequired') }]}
                    >
                      <InputNumber min={500} max={30000} style={{ width: '100%' }} />
                    </Form.Item>

                    <Form.Item
                      name="max_failed_times"
                      label={t('groups.editor.fieldMaxFailed')}
                      tooltip={t('groups.editor.fieldMaxFailedTip')}
                      rules={[
                        { required: true, message: t('groups.editor.fieldMaxFailedRequired') },
                      ]}
                    >
                      <InputNumber min={1} max={20} style={{ width: '100%' }} />
                    </Form.Item>
                  </div>

                  <div className="sp-form-grid-2">
                    <Form.Item
                      name="port"
                      label={t('groups.editor.fieldPort')}
                      tooltip={t('groups.editor.fieldPortTip')}
                    >
                      <InputNumber
                        min={1024}
                        max={65535}
                        style={{ width: '100%' }}
                        placeholder={t('groups.editor.fieldPortPlaceholder')}
                      />
                    </Form.Item>

                    {watchedGroupType === 'url-test' ? (
                      <Form.Item
                        name="tolerance_ms"
                        label={t('groups.editor.fieldTolerance')}
                        tooltip={t('groups.editor.fieldToleranceTip')}
                      >
                        <InputNumber min={0} max={5000} style={{ width: '100%' }} />
                      </Form.Item>
                    ) : (
                      <div />
                    )}
                  </div>

                  <div className="sp-group-lazy-row">
                    <div className="sp-setting-row-info">
                      <div className="sp-setting-row-label">{t('groups.editor.lazyLabel')}</div>
                      <div className="sp-setting-row-desc">{t('groups.editor.lazyDesc')}</div>
                    </div>
                    <Form.Item name="lazy" valuePropName="checked" style={{ marginBottom: 0 }}>
                      <Switch size="small" aria-label={t('groups.editor.lazyLabel')} />
                    </Form.Item>
                  </div>

                  {watchedInterval < 60 && (preview?.member_count || 0) > 100 && (
                    <Alert
                      type="warning"
                      showIcon
                      style={{ marginTop: 12 }}
                      message={t('groups.editor.highFreqWarning')}
                    />
                  )}
                </div>
              </section>
            </div>
          </Form>
        </div>

        <aside className="sp-group-preview-pane" aria-label={t('groups.editor.previewAria')}>
          <div className="sp-group-preview-head">
            <div className="sp-group-preview-title-wrap">
              <h3 className="sp-group-preview-title">{t('groups.editor.previewTitle')}</h3>
              {preview && (
                <span
                  className={`sp-group-count-pill sp-num${
                    preview.is_empty ? ' sp-group-count-pill--empty' : ''
                  }`}
                >
                  {t('groups.editor.previewCount', { count: preview.member_count })}
                </span>
              )}
            </div>
            <Button
              size="small"
              icon={<ReloadOutlined />}
              onClick={() => void triggerPreview()}
              loading={previewLoading}
              disabled={!hasAnyRule}
            >
              {t('common.refresh')}
            </Button>
          </div>

          {activeRuleChips.length > 0 && (
            <div className="sp-group-rule-chips" aria-label={t('groups.editor.ruleChipsAria')}>
              {activeRuleChips.map((chip) => (
                <span key={chip} className="sp-group-rule-chip">
                  {chip}
                </span>
              ))}
            </div>
          )}

          {(previewError || preview?.is_empty || (preview?.warnings?.length ?? 0) > 0) && (
            <div className="sp-group-preview-alerts">
              {previewError && <Alert type="error" showIcon message={previewError} />}
              {preview?.is_empty && (
                <Alert type="warning" showIcon message={t('groups.editor.previewEmptyAlert')} />
              )}
              {preview?.warnings && preview.warnings.length > 0 && (
                <Alert type="warning" showIcon message={preview.warnings.join('; ')} />
              )}
            </div>
          )}

          <div className="sp-group-preview-body">
            {!hasAnyRule && !preview && !previewLoading ? (
              <div className="sp-group-preview-empty">
                <div className="sp-group-preview-empty-title">
                  {t('groups.editor.previewIdleTitle')}
                </div>
                <p className="sp-group-preview-empty-desc">
                  {t('groups.editor.previewIdleDesc')}
                </p>
              </div>
            ) : (
              <Table<GroupMemberDto>
                rowKey="node_id"
                size="small"
                loading={previewLoading}
                dataSource={preview?.members || []}
                pagination={{
                  pageSize: 15,
                  size: 'small',
                  showSizeChanger: false,
                  hideOnSinglePage: true,
                }}
                locale={{ emptyText: t('groups.editor.previewNoMatch') }}
                columns={[
                  {
                    title: t('groups.colNode'),
                    dataIndex: 'display_name',
                    ellipsis: true,
                    render: (name: string, m: GroupMemberDto) => (
                      <div className="sp-preview-node-cell">
                        <Tooltip title={name} placement="topLeft">
                          <Typography.Text ellipsis className="sp-preview-node-name">
                            {name}
                          </Typography.Text>
                        </Tooltip>
                        <div className="sp-preview-node-meta">
                          <span className="sp-mono">
                            [{m.subscription_short_code}] {m.protocol} · :{m.local_port}
                          </span>
                          <UdpBadge udpOk={m.udp_ok} udpConfigured={m.udp_configured} compact />
                        </div>
                      </div>
                    ),
                  },
                  {
                    title: t('nodes.colRegion'),
                    width: 112,
                    render: (_: unknown, m: GroupMemberDto) => (
                      <Space size={4}>
                        <span style={{ fontSize: 12 }}>
                          {formatRegionDisplay(m.region_code, m.region_name)}
                        </span>
                        {m.region_source && (
                          <Tag
                            color={m.region_source === 'geoip' ? 'cyan' : 'default'}
                            style={{ fontSize: 11, marginInlineEnd: 0, lineHeight: '16px' }}
                          >
                            {m.region_source === 'geoip'
                              ? 'GeoIP'
                              : t('groups.editor.previewSourceName')}
                          </Tag>
                        )}
                      </Space>
                    ),
                  },
                  {
                    title: t('groups.colDelay'),
                    width: 66,
                    align: 'right',
                    render: (_: unknown, m: GroupMemberDto) =>
                      m.latest_latency_ms !== null ? (
                        <span className="sp-mono" style={{ fontSize: 12 }}>
                          {m.latest_latency_ms}ms
                        </span>
                      ) : (
                        <span style={{ color: 'var(--sp-text-muted)' }}>-</span>
                      ),
                  },
                ]}
              />
            )}
          </div>
        </aside>
      </div>
    </Drawer>
  );
};

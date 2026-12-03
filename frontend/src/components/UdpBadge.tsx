import React from 'react';
import { Tag, Tooltip } from 'antd';
import { useTranslation } from 'react-i18next';
import { formatDateTime } from '../utils/format';

interface UdpBadgeProps {
  udpOk?: boolean | null;
  udpConfigured?: boolean | null;
  udpCheckedAt?: string | null;
  compact?: boolean;
}

export const UdpBadge: React.FC<UdpBadgeProps> = ({
  udpOk,
  udpConfigured,
  udpCheckedAt,
  compact = false,
}) => {
  const { t } = useTranslation();
  const checkedSuffix = udpCheckedAt
    ? t('udp.checkedAt', { time: formatDateTime(udpCheckedAt) })
    : '';

  if (udpOk === true) {
    return (
      <Tooltip title={t('udp.supportedTip', { suffix: checkedSuffix })}>
        <Tag color="purple" style={{ marginInlineEnd: 0 }}>
          {compact ? t('udp.supportedCompact') : t('udp.supported')}
        </Tag>
      </Tooltip>
    );
  }

  if (udpOk === false) {
    const tip =
      udpConfigured === false
        ? t('udp.unsupportedUnconfiguredTip', { suffix: checkedSuffix })
        : t('udp.unsupportedFailedTip', { suffix: checkedSuffix });
    return (
      <Tooltip title={tip}>
        <Tag color="red" style={{ marginInlineEnd: 0 }}>
          {compact ? t('udp.unsupportedCompact') : t('udp.unsupported')}
        </Tag>
      </Tooltip>
    );
  }

  if (udpConfigured === false) {
    return (
      <Tooltip title={t('udp.noUdpTip')}>
        <Tag color="default" style={{ marginInlineEnd: 0 }}>
          {t('udp.noUdp')}
        </Tag>
      </Tooltip>
    );
  }

  if (udpConfigured === true) {
    return (
      <Tooltip title={t('udp.untestedTip')}>
        <Tag color="default" style={{ marginInlineEnd: 0, borderStyle: 'dashed' }}>
          {compact ? t('udp.untestedCompact') : t('udp.untested')}
        </Tag>
      </Tooltip>
    );
  }

  return <span className="app-muted-text">-</span>;
};

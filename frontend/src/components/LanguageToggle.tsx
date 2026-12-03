import React from 'react';
import { Tooltip } from 'antd';
import { useTranslation } from 'react-i18next';
import { getAppLanguage, toggleAppLanguage } from '../i18n';

export const LanguageToggle: React.FC = () => {
  const { t, i18n } = useTranslation();
  const lang = i18n.language?.startsWith('zh') ? 'zh-CN' : getAppLanguage();
  const isZh = lang === 'zh-CN';

  return (
    <Tooltip title={isZh ? t('lang.switchToEn') : t('lang.switchToZh')}>
      <button
        type="button"
        className="sp-lang-toggle"
        onClick={toggleAppLanguage}
        aria-label={t('lang.toggleAria')}
      >
        <span className={!isZh ? 'sp-lang-toggle-active' : undefined}>EN</span>
        <span className="sp-lang-toggle-sep" aria-hidden="true">
          /
        </span>
        <span className={isZh ? 'sp-lang-toggle-active' : undefined}>中</span>
      </button>
    </Tooltip>
  );
};

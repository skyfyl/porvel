# DESIGN.md — Porvel Frontend Design System

> **Surface Mode**: Operate（高密度桌面运维控制台，内置 4 套可实时切换的浅/深双模式主题皮肤与中英双语切换）
> **Target Browsers**: 最新版 Chrome / Safari / Edge（允许 Baseline Newly Available 特性：`light-dark()`、`:has()`、View Transitions API、Native CSS Nesting）

---

## 1. Multi-Skin Palette Architecture

通过 `<html data-skin="nordic | vercel | emerald | indigo">` + `<meta name="color-scheme" content="light dark | light | dark">` 实现 4 套皮肤 × 2 种明暗模式 = **8 种完整配色组合**，所有皮肤均独立调校浅/深色表面阶梯与文字对比度（全量通过 WCAG AA ≥ 4.5:1），并由 `index.html` 内联脚本在首帧前恢复以杜绝闪烁。

| Skin ID | 名称 | 浅色画布 / 侧栏 | 深色画布 / 侧栏 | 主点缀色 (Light / Dark) | 气质定位 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `nordic`（默认） | 北欧钢蓝 | `#f4f4f1` / `#ecece8` | `#111214` / `#16171b` | `#2e5fa8` / `#3a69be` (`#7aa6f4`) | 微暖纸白 + 中性石墨，低饱和护眼 |
| `vercel` | 纯黑白极简 | `#fafafa` / `#f4f4f5` | `#09090b` / `#0e0e11` | `#18181b` / `#f4f4f5` (反色黑字) | Vercel / Shadcn Zinc 纯粹黑白高反差 |
| `emerald` | 松绿终端 | `#f3f5f2` / `#eaeee9` | `#0e1311` / `#131917` | `#19694f` / `#23785c` (`#5cc9a3`) | 柔和松绿点缀，适合长时间盯屏监控 |
| `indigo` | 线性靛蓝 | `#f4f6fa` / `#ebeff6` | `#0d111a` / `#111621` | `#4353ad` / `#4b5ec2` (`#92a4f8`) | Linear 风格冷静灰蓝与克制靛蓝 |

### 统一语义与控件约定
* **反色控件一致性**：所有皮肤统一通过 `--sp-on-primary` 控制主按钮、开启态 Switch 滑块、Checkbox 勾选与 Radio 圆点前景色，确保 `vercel` 深色纯白主按钮与其它彩色皮肤同样清晰。
* **柔化标签体系**：全局覆盖 Ant Design 默认高饱和预设标签，统一采用低彩度底色 + 同色系浅边框 + 高对比度文字，消除表格内彩虹噪点。
* **切换入口**：顶栏皮肤与明暗切换按钮、`EN / 中` 双语切换按钮、`⌘K` 快捷命令面板、系统设置外观卡片。

---

## 2. Typography, Spacing & Motion
* **字体栈**：系统原生无衬线（SF Pro / PingFang SC / Inter）+ 等宽数据字体（JetBrains Mono / SF Mono），端口、IP、延迟、速率、版本号强制 `tabular-nums`。
* **双语排版适配**：英文（默认 `en`）与简体中文（`zh-CN`）切换时保持表格列宽、按钮尺寸与卡片栅格稳定，无截断与换行溢出。
* **动效基线**：仅动画化 GPU 属性（`transform`、`opacity`）与轻量颜色/边框；路由采用原生 View Transitions API，完整尊重 `prefers-reduced-motion: reduce` 与 `@media (forced-colors: active)`。

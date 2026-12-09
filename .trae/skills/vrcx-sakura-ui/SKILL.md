---
name: vrcx-sakura-ui
description: Frontend design language and UI conventions for VRCX-Sakura (React 19, Tailwind v4, shadcn on Base UI). Use when adding or restyling pages, components, dialogs, tables, toolbars, settings or toasts, or when adding a nav route. Not for Rust backend work.
---

# VRCX-Sakura 前端设计语言

目标：新写的界面放进原项目里看不出是"另一个人做的"。做法只有一条：**优先复用项目已有的脚手架和组件，样式只引用设计令牌（token）**。

技术栈：React 19 + TypeScript，Tailwind CSS v4，shadcn/ui（`base-nova` 风格，底层是 Base UI 而不是 Radix），lucide-react 图标，Zustand，TanStack Query/Table，i18next。原始组件在 `src/ui/shadcn/`，业务级脚手架在 `src/components/`。

## 动手前（每次都做）

1. 在 `src/features/` 里找一个最接近的现有页面，照它的骨架写（见 `references/component-patterns.md` 的"参照页面"）。
2. 需要令牌明细时读 `references/design-tokens.md`；写代码前读 `references/code-conventions.md`。
3. 只新增 `src/ui/shadcn/` 里已有的原语的用法，不要修改 `src/ui/shadcn/` 下的文件（那是 shadcn 生成物）。

## 视觉基调

- **中性、单色、克制。** 整个界面是中性灰阶，没有任何彩色底板、渐变块或装饰性阴影。唯一的颜色来源是用户选择的强调色 `--primary`（默认是黑/白）和少量语义色（在线状态、平台）。
- **扁平 + 细描边。** 层次靠表面明度差（canvas → shell → panel → raised）和 1px 细描边（`ring-1` / `border-stroke-subtle`）表达。卡片不用投影（`shadow-none`），不要用阴影做层级。
- **紧凑。** 默认按钮高 `h-8`，表格行高 2.5rem，正文 `text-sm`，辅助文字 `text-xs`。不要放大控件或留大块空白。
- **圆角统一。** 基准 `--radius` 为 0.625rem；按钮 `rounded-lg`，卡片/弹窗 `rounded-xl`，列表行 `rounded-object`(xl)。窗口外框为 1rem 超椭圆。
- **字体统一。** Geist Variable，标题和正文同一字体族（`font-heading` 等于 `font-sans`）。标题靠字重（`font-medium` / `font-semibold`）而非字号拉开层级，页面标题只有 `text-base`。数字一律 `tabular-nums`。
- **动效短而轻。** 只过渡 `color / background-color / border-color / box-shadow / opacity / transform`，时长用 `duration-(--motion-fast)`（120ms）或 `--motion-standard`（160ms），缓动用 `ease-(--ease-out-ui)`。按下的反馈是 `translate-y-px` 或 `scale(0.99)`。自定义过渡必须加 `motion-reduce:transition-none`。

## 颜色规则

按这个优先级选类名，前面的不行才往后：

| 需要           | 用法                                         | 示例                                                                                       |
| -------------- | -------------------------------------------- | ------------------------------------------------------------------------------------------ |
| 表面           | 表面令牌                                     | `bg-background` `bg-card` `bg-surface-panel` `bg-surface-raised`                           |
| 文字           | 内容层级令牌                                 | `text-foreground` `text-content-secondary` `text-content-tertiary` `text-muted-foreground` |
| 描边           | 描边令牌                                     | `border-stroke-subtle` `border-stroke-default` `border-border`                             |
| 交互状态       | 状态令牌（透明叠加，能叠在壁纸上）           | `hover:bg-(--state-hover-surface)` `aria-expanded:bg-(--state-pressed-surface)`            |
| 强调           | `bg-primary text-primary-foreground`         | 主按钮、选中态                                                                             |
| 危险           | `text-destructive` / `variant="destructive"` | 删除、不可逆操作                                                                           |
| 状态点、平台点 | 任意值形式                                   | `bg-[var(--status-online)]` `bg-platform-quest`                                            |

禁止：手写 `#hex` / `oklch()` / `rgb()`；用 Tailwind 调色板（`blue-500`、`amber-400` 等）给界面元素上色；用 `dark:` 手写深色值（令牌已自动适配深浅色）。

页面**不要**给自己的根节点设背景色：工作区卡片和壁纸由外壳负责，透明背景是社区主题/壁纸能透出来的前提。

## 页面骨架

每个路由页面的根节点都是 `PageScaffold`（`@/components/layout/PageScaffold`）：

```tsx
<PageScaffold>
    {' '}
    {/* 直接挂在路由上：p-4；嵌在仪表盘里用 embedded：p-3 */}
    <PageToolbar>
        {' '}
        {/* 固定在顶部，不滚动 */}
        <PageToolbarRow>…</PageToolbarRow>
    </PageToolbar>
    <PageBody>
        {' '}
        {/* flex-1 + overflow-hidden，自身不滚动 */}
        <div className="min-h-0 flex-1 overflow-y-auto">…</div>
    </PageBody>
    <PageFooter>…</PageFooter>
</PageScaffold>
```

- 脚手架、`PageBody` 都不滚动。需要滚动时在最内层加 `overflow-y-auto`，或者用 `DataTableScrollArea`。
- 工具类页面的标题用 `<ToolPageHeader toolKey="…" />`（自带返回按钮）；普通页面用 `PageHeader` + `PageTitle` + `PageDescription`。
- 不要自己再包一层 `h-full p-*` 容器，不要给页面加边框/卡片背景。

## 用什么组件（优先级从高到低）

1. **业务脚手架**：`PageScaffold` 系列、`Toolbar*`（`@/components/layout/ToolbarControls`）、`DataTable*`（`@/components/data-table/DataTableView`）、`SelectableTile`、`SettingsCard`。
2. **shadcn 原语**：`@/ui/shadcn/<name>`。
3. 都不满足时才写新组件，且必须只用令牌。

工具栏固定搭配：`ToolbarViews`（左侧，可伸缩）/ `ToolbarActions`（右侧）/ `ToolbarSearch` / `ToolbarTabs` / `ToolbarSegmented` / `ToolbarFilterMenu` / `ToolbarRefreshButton` / `ToolbarViewMenu` / `ToolbarOverflowMenu` / `ToolbarStatus`。图标按钮必须是 `size="icon"` + `aria-label` + Tooltip。

状态处理三件套：加载用 `LoadingState`（Spinner），空/错误用 `EmptyState`（可选 `icon`、`variant="table"`），错误文案用 `userFacingErrorMessage` 包一层。不要用 Skeleton 做页面级加载。

反馈方式：提示用 `toast.add({ type, title })`（`@/services/toastService`）；确认用 `useModalStore.getState().confirm({...})`；纯文字提示用 `HintTooltip`。

详细写法、弹窗骨架、列表页/设置页配方、注册新路由的步骤见 `references/component-patterns.md`。

## 自检清单（提交前逐条过）

- [ ] 没有硬编码颜色；没有调色板类名；没有 `dark:` 覆盖
- [ ] 页面根节点是 `PageScaffold`，没有自带背景/边框/外边距
- [ ] 所有可见文字都走 `t()`，且 11 个语言文件都加了同名 key
- [ ] 图标按钮有 `aria-label`，可点击元素是 `<Button>`（带 `type`）而不是 `div onClick`
- [ ] 自定义过渡带 `motion-reduce:transition-none`
- [ ] 新文件：具名导出、PascalCase 文件名、`@/` 别名导入
- [ ] `npm run format`、`npm run lint`、`npm run typecheck`、`npm test` 全部通过

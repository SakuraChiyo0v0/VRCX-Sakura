# 设计令牌

定义位置：`src/styles/globals.css`。Tailwind v4 通过 `@theme inline` 把 CSS 变量映射为工具类，所以**只用类名，不要直接写 `var(--…)`**，除非该变量没有映射。

## 表面与内容

| 用途           | 类名 / 变量                                       | 说明                            |
| -------------- | ------------------------------------------------- | ------------------------------- |
| 画布（最底层） | `bg-background`、`bg-surface-canvas`              | 工作区卡片底色                  |
| 外壳           | `bg-surface-shell`                                | 窗口主体                        |
| 面板           | `bg-surface-panel`、`bg-card`                     | 卡片、弹层内表格                |
| 凸起面         | `bg-surface-raised`、`bg-secondary`、`bg-muted`   | 设置卡片头、表头、工具栏控件    |
| 弹层           | `bg-popover`                                      | Dialog / Dropdown / Select 内容 |
| 主文字         | `text-foreground`、`text-content-primary`         |                                 |
| 次文字         | `text-content-secondary`、`text-muted-foreground` | 描述、占位                      |
| 三级文字       | `text-content-tertiary`                           | 时间戳、工具栏状态文字          |
| 禁用           | `text-content-disabled`                           |                                 |

## 描边

由浅到深：`border-stroke-subtle`（6%）→ `border-stroke-default`（`border-border`，8%）→ `border-stroke-strong`（`border-input`、`border-hover`）。都是半透明叠加，能适配任意底面。

## 交互状态（半透明叠加）

| 状态        | 类名                                                              |
| ----------- | ----------------------------------------------------------------- |
| 悬停        | `hover:bg-(--state-hover-surface)`                                |
| 按下 / 展开 | `aria-expanded:bg-(--state-pressed-surface)`                      |
| 选中        | `data-[state=selected]:bg-(--state-selected-surface)`（淡强调色） |

## 强调色与主题

- `--primary` / `--ring` 可被用户替换。预设：`default, blue, green, orange, red, rose, violet, yellow`（`src/shared/constants/themes.ts`），也支持自定义 hex。
- 深浅色：`<html>` 上的 `.dark` 类 + `data-theme`；强调色通过 `data-theme-color` 和 `--vrcx-theme-primary(-dark)` 内联变量写入（`src/services/themeService.ts`）。新代码不需要碰这些。
- **不要**用 `--primary` 以外的颜色表达"强调"；需要语义色时复用已有变量：`--status-online/joinme/busy/askme/offline/active`、`--platform-pc/quest/ios`、`--chart-1..5`。状态点写成 `bg-[var(--status-online)]`，平台写成 `bg-platform-pc`。

## 间距与尺寸

- 页面内边距 `p-4`（embedded `p-3`）；工作区外边距 0.75rem；元素间距多用 `gap-2`（工具栏）、`gap-3`（PageBody）、`gap-4`（弹窗）。
- 按钮：`default h-8`、`sm h-7`、`xs h-6`、`lg h-9`、`icon size-8`、`icon-sm size-7`、`icon-xs size-6`。
- 圆角（基准 `--radius` = 10px）：`rounded-sm` 6px、`rounded-md` 8px、`rounded-lg` 10px、`rounded-xl` 14px、`rounded-2xl` 18px；列表行 `rounded-object`（14px）。
- 表格：表头 2rem、行 2.5rem、单元格左右内边距 0.75rem；紧凑密度下 1.75rem / 2rem（由 `is-compact-table` 自动切换，使用 `DataTable*` 组件即可自动生效）。
- 右侧面板宽 `w-80`。

## 字体

- `font-sans` = `--vrcx-app-font-family`（默认 `'Geist Variable'`，用户可换），`font-heading` 与之相同。
- 层级：页面标题 `text-base font-medium`；卡片标题 `text-sm font-semibold`；正文 `text-sm`；表头/辅助 `text-xs`；说明文字用 `text-content-secondary`。
- 数字、时间用 `tabular-nums`。等宽用 `font-mono`。

## 动效

| 令牌                | 值                             | 用法                   |
| ------------------- | ------------------------------ | ---------------------- |
| `--motion-fast`     | 120ms                          | 悬停、按下             |
| `--motion-standard` | 160ms                          | 展开前的高亮、尺寸变化 |
| `--motion-slow`     | 220ms                          | 窗口级过渡             |
| `--ease-out-ui`     | cubic-bezier(0.23, 1, 0.32, 1) | 默认缓动               |

写法：`transition-colors duration-(--motion-fast) ease-(--ease-out-ui) motion-reduce:transition-none`。

用户可以开启"减少效果"（`html.reduce-effects`，会禁用所有动画和毛玻璃）和系统"减少动态"。因此动画只能是装饰性的，不能承载信息；毛玻璃（`backdrop-blur`）要能在 `[data-platform='linux']` 下被关掉——不要让可读性依赖它。

## 图标

- 只用 `lucide-react`，导入名带 `Icon` 后缀：`import { RefreshCwIcon } from 'lucide-react'`。
- 不传 `size` / `strokeWidth`。放在按钮、菜单项、Badge 里时靠父级的 `[&_svg]:size-4` 自动定尺寸；独立摆放时写 `className="size-4"`。
- `data-icon` 属性控制父容器留白：`data-icon="inline-start"`（文字前）、`"inline-end"`（文字后）、`"icon"`（纯图标按钮）。
- 纯装饰图标加 `aria-hidden="true"`。

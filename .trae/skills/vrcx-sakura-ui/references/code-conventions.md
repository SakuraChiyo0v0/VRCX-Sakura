# 代码约定

## 文件与导出

- 组件文件 PascalCase 且与导出名一致，**只用具名导出**（`export function FriendList()`），没有 `export default`。
- Hook 文件以 `use` 开头；跨功能的 hook 放 `src/lib/`，功能专用的就近放。
- 路径别名 `@/` 指向 `src/`（`import { Button } from '@/ui/shadcn/button'`）。
- 目录职责：`src/ui/shadcn` 原语；`src/components` 跨功能组件；`src/features/<name>` 页面与功能代码；`src/services` IPC 调用与副作用；`src/state` Zustand store；`src/shared`、`src/domain` 纯常量与类型。
- 依赖方向（lint 强制）：`src/domain`、`src/shared` 不能引用 `@/components`、`@/features`、`@/ui` 等；`src/components` 不能引用 `@/features`。

## 国际化

```tsx
import { useTranslation } from 'react-i18next';
const { t } = useTranslation();
t('view.friends.label.display_name');
t('common.filter.label_count', { count: 3 }); // 插值是单花括号："{count}"
t('side_panel.visited_minutes_ago', { count: n }); // 复数 key 以 _one / _other 结尾
```

- 所有用户可见文字必须走 `t()`，包括 `aria-label`、`title`、占位符。`en.json` 中已有通用 key 优先复用：`common.actions.*`（`search`、`clear`、`close`、`refresh`、`view_options`）、`common.error.*`、`dialog.alertdialog.ok` 等——先搜索再新增。
- key 为小写 snake_case，按功能分组（`view.<feature>.label|description|action|empty|error|loading.<name>`）。
- 翻译用词遵循 `src/localization/GLOSSARY.md`（术语以游戏内 VRChat UI 为准；不要翻译占位符、URL、CLI 参数；日文里假名/汉字与半角单词之间留半角空格）。
- 组件外（service）用 `import i18n from '@/services/i18nService'; i18n.t(key)`。
- 新 key 要同时加到 `src/localization/` 下全部 11 个语言文件（`en, zh-CN, zh-TW, ja, ko, de, es, fr, pt, ru, cs`）；至少 `en.json` 与 `zh-CN.json` 必须有，其余语言可先填英文原文，但不要漏掉 key（没有自动校验，漏了不会报错，只会显示 key）。
- 品牌名写 `VRCX-0`，运行时会按构建模式自动替换（`src/shared/constants/appBrand.ts`）；Sakura 版在 `src` 内没有专属颜色或样式，不要为它单独加样式。

## 类名与样式

- `import { cn } from '@/lib/utils';` 合并类名。
- 只用 Tailwind 工具类 + 设计令牌；`style={{}}` 仅用于计算值（宽度百分比、transform 等）。
- 不新增 CSS 文件。全局样式只有 `src/styles/globals.css`、`object-row.css`、`vrcx-0-rgb.css`（`annual-recap` 的独立 CSS 是特例）。
- `className` 顺序交给格式化工具处理，不要手动纠结。

## 图标与可访问性

- 可点击元素用 `<Button type="button">`。原生 `<button>` 必须写 `type`。`div` 不可直接绑定 `onClick`（lint 会报错）；确需时给 `role`、`tabIndex` 和键盘事件。
- 纯图标按钮：`size="icon"` + `aria-label={t('…')}` + Tooltip。
- 表单控件用 shadcn `Field` + `FieldLabel`，label 的 `htmlFor` 指向控件 id。

## 数据与状态

- 调后端：`import { commands } from '@/platform/tauri/bindings';`，`commands` 是生成的 camelCase 函数集合。`bindings.ts` 由 Rust 导出，**不要手改**；Rust 端新增命令后运行 `npm run generate:tauri-bindings`。
- 页面数据用 TanStack Query：写成就近的 `useXxx.ts`，`queryKey: ['kebab-case-name']`，`queryFn` 内调用 `commands`，显式写 `enabled` / `staleTime` / `retry` / `refetchOnWindowFocus`。
- Zustand store 放 `src/state/<name>Store.ts`，组件里用窄选择器读取：`useShellStore((s) => s.rightSidebarOpen)`。store 只保存渲染镜像；IPC 调用和跨 store 副作用放 `src/services`。

## 格式化、Lint、测试

- 格式：4 空格缩进、单引号、无尾逗号、`printWidth: 80`；导入顺序为第三方包 → 空行 → `@/` → 空行 → 相对路径。运行 `npm run format` 自动修正（含导入排序与 Tailwind 类名排序）。
- Lint：`npm run lint` 等价于警告即失败。常见踩雷：`no-unused-vars`、`no-explicit-any`、`import/no-cycle`、`react/button-has-type`、`react/exhaustive-deps`、`jsx-a11y/no-static-element-interactions`。
- 类型检查：`npm run typecheck`。
- 测试与源码同级，命名 `*.test.ts(x)`；组件测试文件首行写 `// @vitest-environment jsdom`；mock 后端用：

```ts
vi.mock('@/platform/tauri/bindings', async () =>
    (await import('@/test/mockCommands')).mockBindingsModule()
);
```

测试环境里 `t()` 直接返回 key。运行 `npm test`。

- 修改过的功能，如果所在目录已有同类测试，就补一条对应的用例；`vitest.config.mts` 按目录设了覆盖率门槛。

## 完成前

```text
npm run format
npm run lint
npm run typecheck
npm test
```

四条全部通过再报告完成。

# 组件与页面模式

## 参照页面（照着写）

| 要做的东西                          | 参照文件                                                                                          |
| ----------------------------------- | ------------------------------------------------------------------------------------------------- |
| 列表/工具页（工具栏 + 表格 + 分页） | `src/features/game-log/GameLogPage.tsx`、`src/features/game-log/components/GameLogTableShell.tsx` |
| 简单工具页（头部 + 内容区）         | `src/features/speed-test/SpeedTestPage.tsx`                                                       |
| 设置页                              | `src/features/settings/SettingsPage.tsx`                                                          |
| 仪表盘式卡片页                      | `src/features/dashboard/DashboardPage.tsx`                                                        |
| 带表单的弹窗                        | `src/features/settings/components/SettingsViewParts.tsx`（`TablePageSizesDialog`）                |

新页面放在 `src/features/<name>/<Name>Page.tsx`，子组件放 `src/features/<name>/components/`，页面用 `export function XxxPage()`（路由要求具名导出）。

## 外壳结构（页面不需要关心的部分）

`AppTitleBar`（h-8）→ `AppSidebar`（左侧导航）→ `.vrcx-0-workspace`（圆角工作区卡片）→ 页面的 `<Outlet/>` + 右侧 `SidePanel`（`w-80`，用户可开关）→ `AppStatusBar`。页面只渲染在 `PageScaffold` 里。

## 工具栏

```tsx
<PageToolbar>
    <PageToolbarRow>
        <ToolbarViews>
            <ToolbarTabs options={[…]} />        {/* 必须放在 <Tabs> 内 */}
        </ToolbarViews>
        <ToolbarSearch value={q} onValueChange={setQ} />
        <ToolbarFilterMenu activeCount={n}>…</ToolbarFilterMenu>
        <ToolbarActions>
            <ToolbarRefreshButton onRefresh={refetch} loading={isFetching} />
            <ToolbarViewMenu>…</ToolbarViewMenu>
            <ToolbarOverflowMenu>…</ToolbarOverflowMenu>
        </ToolbarActions>
    </PageToolbarRow>
</PageToolbar>
```

导入自 `@/components/layout/ToolbarControls`。`ToolbarStatus` 用于行数之类的弱化文字。需要自定义工具栏按钮时，复制 `ToolbarIconButton` 的写法：`variant="ghost" size="icon"` + `data-vrcx-0-control="toolbar"` + `className="vrcx-0-quiet-control"`，外面包 `Tooltip`。这两个类名负责工具栏按钮的表面与悬停效果，缺了会明显不一致。

## 数据表格（列表页的标准做法）

```tsx
const table = useAppTable({ data, columns, … });          // @/components/data-table/appTable
…
<PageBody>
    <DataTableSurface>
        <DataTableScrollArea>
            <DataTableColumnDndProvider table={table}>
                <Table className="table-fixed" style={getDataTableSizingStyle(table)}>
                    <DataTableColumnSizeColGroup table={table} />
                    <DataTableHeader table={table} />
                    <TableBody>
                        {table.getRowModel().rows.map((row) => (
                            <DataTableRow key={row.id}>
                                {row.getVisibleCells().map((cell) => (
                                    <ResizableTableCell key={cell.id} cell={cell} />
                                ))}
                            </DataTableRow>
                        ))}
                    </TableBody>
                </Table>
            </DataTableColumnDndProvider>
        </DataTableScrollArea>
    </DataTableSurface>
</PageBody>
<PageFooter>
    <DataTablePagination table={table} pageIndex pageCount pageSize pageSizes pageSizeLabel onPageSizeChange />
</PageFooter>
```

- 单元格类名从 `@/components/data-table/dataTableStyles` 取常量（`DATA_TABLE_CELL_CLASS_NAME`、`DATA_TABLE_PRIMARY_CELL_CLASS_NAME`、`DATA_TABLE_NUMERIC_CELL_CLASS_NAME`、`DATA_TABLE_EMPTY_VALUE` 等），不要手写 padding。
- 行的悬停/选中/展开/斑马纹全部由 `data-vrcx-0-table-row` 驱动，自定义行必须用 `DataTableRow`。
- 列宽拖拽、排序、列顺序持久化已内建，传 `persistKey` / `tableId` 即可。
- 空单元格显示 `—`（`DATA_TABLE_EMPTY_VALUE`）；次要信息用 `text-content-tertiary`。

## 卡片/网格类内容（头像、世界、收藏、媒体）

用 `SelectableTile`（`@/components/tile/SelectableTile`）或 `TileShell`，不要自己写选中态边框。自由卡片用 `Card` 系列并遵循 `bg-surface-raised ring-stroke-subtle shadow-none`。带缩略图的横向列表行可用 `.object-row` 系列 CSS 类（`object-row`、`object-row__media`、`object-row__title`、`object-row__meta`、`object-row__context-action`）。

## 设置项

- 一张设置卡片 = `<SettingsCard cardId="…" title description action>`（`@/components/layout/SettingsCard`，折叠状态自动记忆）。
- 一行设置 = `<Field settingId label description>`（`src/features/settings/components/SettingsField`），左边标签+描述，右边控件（`lg:grid-cols-[minmax(0,1fr)_240px]`）。`settingId` 必须先登记到 `src/shared/constants/settingsManifest.ts`，这样才有搜索、重置、高亮、重启标记等功能。
- 少量互斥选项用 `SegmentedPreference`；多值选择用 `ToggleGroup`；布尔用 `Switch`。

## 弹窗

```tsx
<Dialog open={open} onOpenChange={setOpen}>
    <DialogContent className="sm:max-w-lg">
        <DialogHeader>
            <DialogTitle>{t('…')}</DialogTitle>
            <DialogDescription>{t('…')}</DialogDescription>
        </DialogHeader>
        {/* 表单用 <FieldGroup> + <Field label description> */}
        <DialogFooter>
            <Button
                type="button"
                variant="outline"
                onClick={() => setOpen(false)}
            >
                {t('…cancel')}
            </Button>
            <Button type="button" onClick={submit}>
                {t('…ok')}
            </Button>
        </DialogFooter>
    </DialogContent>
</Dialog>
```

- 宽度用 `sm:max-w-lg | xl | 2xl | 3xl` 覆盖默认的 `sm:max-w-sm`；高内容加 `max-h-[85vh] overflow-hidden`，内部滚动。
- 按钮顺序：左取消（`variant="outline"`），右确认（`variant="default"`）；危险操作确认键才用 `destructive`。
- 简单确认不要自己写弹窗：`const { ok } = await useModalStore.getState().confirm({ title, description, destructive })`。
- 用户/世界/头像/群的详情弹窗走 `openUserDialog` 等（`@/services/dialogService`），不要新写。

## 加载 / 空 / 错误

| 场景     | 写法                                                                                                      |
| -------- | --------------------------------------------------------------------------------------------------------- |
| 加载中   | `<LoadingState label={t('…')} variant="table" />`                                                         |
| 无数据   | `<EmptyState icon={HistoryIcon} title description>`，操作按钮作为 children                                |
| 加载失败 | `<EmptyState title description={userFacingErrorMessage(error, t('common.error.failed_to_load_data'))} />` |

三个都来自 `@/components/layout/PageScaffold`。尺寸 `variant`：`page`（默认）、`panel`、`table`、`inline`。

## 提示与反馈

```tsx
import { toast } from '@/services/toastService';
import { HintTooltip } from '@/ui/hint-tooltip';

toast.add({ type: 'success', title: t('common.settings_saved') });
toast.add({
    type: 'error',
    title: error instanceof Error ? error.message : t('…')
});
```

- `type`：`success | error | warning | info | loading`；`loading` 需手动 `toast.close(id)`。默认位置顶部居中。
- 仅用于操作结果，不要拿 toast 代替页面内的状态展示。
- 文字提示用 `HintTooltip`；需要控制方向或富内容用 `IntentTooltip`；再特殊才直接用 shadcn `Tooltip`/`TooltipTrigger`/`TooltipContent`。

## 注册新的导航页面

1. `src/shared/constants/tools.ts`：在 `ToolRouteName` 加名字，在 `toolDefinitions` 末尾加一项（`navIcon: 'lucide:IconName'`，`navEligible: true`，`action: { type: 'route', routeName }`）。
2. `src/app/routes.tsx` 的 `protectedRoutes`：加 `{ path, titleKey, descriptionKey, element: lazyRouteElement(() => import('@/features/<name>/<Name>Page'), '<Name>Page') }`。
3. `src/services/toolActionService.ts` 的 `toolRouteMap` 与 `src/components/layout/navMenuModel.ts` 的 `routePathByName` 各加一条路径。
4. `src/components/layout/navIconRegistry.ts`：登记图标名（未登记会退回 `CircleIcon`）。
5. 页面头部用 `<ToolPageHeader toolKey={routeName} />`。

导航项由 `navEligible` 自动生成，不需要单独改 `router.tsx`。

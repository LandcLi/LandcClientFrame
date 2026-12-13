/// 水墨丹青共享 UI 层（Flutter）。
///
/// 只装「两个以上应用都会写一遍」的东西：语义 token、整主题构建、
/// 结构组件（容器/列表项/空态/分节/字段行/状态点/顶栏/标签/按钮/输入框）。
///
/// 不装页面、不装路由、不装业务实体 —— 那些属于应用。
/// 与 `web/` 那套实现零依赖，两边只共享 `contracts/*.json`。
library;

export 'src/theme.dart';
export 'src/tokens.g.dart';
export 'src/widgets/controls.dart';
export 'src/widgets/feedback.dart';
export 'src/widgets/layout.dart';
export 'src/widgets/surface.dart';

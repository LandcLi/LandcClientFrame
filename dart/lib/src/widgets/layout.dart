import 'package:flutter/material.dart';

import '../tokens.g.dart';
import '../theme.dart';

/// 顶栏：标题 + 操作区。无阴影、无 elevation —— 层级靠一条线，不靠投影。
class InkToolbar extends StatelessWidget {
  const InkToolbar({
    super.key,
    this.title,
    this.leading,
    this.actions = const <Widget>[],
    this.bordered = false,
    this.height = 52,
  });

  final String? title;
  final Widget? leading;
  final List<Widget> actions;

  /// 底部一条分割线。嵌在页面顶部时通常要，浮在内容上方时不要。
  final bool bordered;
  final double height;

  @override
  Widget build(BuildContext context) {
    final brightness = Theme.of(context).brightness;
    return Container(
      height: height,
      padding: const EdgeInsets.symmetric(horizontal: InkTokens.gap + 4),
      decoration: BoxDecoration(
        color: InkTheme.panel(brightness),
        border: bordered
            ? Border(bottom: BorderSide(color: InkTheme.line(brightness)))
            : null,
      ),
      child: Row(
        children: [
          if (leading != null) ...[
            leading!,
            const SizedBox(width: InkTokens.gapTight),
          ],
          if (title != null)
            Expanded(
              child: Text(
                title!,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(
                  fontSize: InkTokens.titleSm,
                  fontWeight: FontWeight.w600,
                  color: InkTheme.text(brightness),
                  height: 1.4,
                ),
              ),
            )
          else
            const Spacer(),
          ...actions,
        ],
      ),
    );
  }
}

/// 分节标题，右侧可挂一个操作。
///
/// [sticky] 只表示「可以放进 pinned sliver header」—— 它给的是底色，
/// 不自己实现吸顶；吸顶是滚动容器的职责。
class InkSectionHeader extends StatelessWidget {
  const InkSectionHeader({
    super.key,
    required this.title,
    this.action,
    this.sticky = false,
  });

  final String title;
  final Widget? action;
  final bool sticky;

  @override
  Widget build(BuildContext context) {
    final brightness = Theme.of(context).brightness;
    return Container(
      color: sticky ? InkTheme.bg(brightness) : null,
      padding: EdgeInsets.only(
        left: InkTokens.gap,
        right: InkTokens.gap,
        top: sticky ? InkTokens.gapTight : InkTokens.gapLoose * 0.5,
        bottom: InkTokens.gapTight,
      ),
      child: Row(
        children: [
          Expanded(
            child: Text(
              title,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(
                fontSize: InkTokens.captionSize,
                fontWeight: FontWeight.w600,
                letterSpacing: 0.4,
                color: InkTheme.muted(brightness),
              ),
            ),
          ),
          if (action != null) action!,
        ],
      ),
    );
  }
}

/// label / value 一行。设置页、详情页、元信息区共用。
class InkFieldRow extends StatelessWidget {
  const InkFieldRow({
    super.key,
    required this.label,
    required this.value,
    this.stacked = false,
    this.labelWidth = 96,
  });

  final String label;
  final String value;

  /// 上下排。窄屏或值很长时用。
  final bool stacked;

  /// 非 stacked 时的 label 固定宽，保证多行 label 左缘对齐。
  final double labelWidth;

  @override
  Widget build(BuildContext context) {
    final brightness = Theme.of(context).brightness;
    final labelStyle = TextStyle(
      fontSize: InkTokens.captionSize,
      color: InkTheme.muted(brightness),
      height: InkTokens.captionHeight,
    );
    final valueStyle = TextStyle(
      fontSize: InkTokens.bodySize,
      color: InkTheme.text(brightness),
      height: InkTokens.bodyHeight,
    );

    if (stacked) {
      return Padding(
        padding: const EdgeInsets.symmetric(
            horizontal: InkTokens.gap, vertical: InkTokens.gapTight),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(label, style: labelStyle),
            const SizedBox(height: 2),
            Text(value, style: valueStyle),
          ],
        ),
      );
    }

    return Padding(
      padding: const EdgeInsets.symmetric(
          horizontal: InkTokens.gap, vertical: InkTokens.gapTight),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          SizedBox(width: labelWidth, child: Text(label, style: labelStyle)),
          const SizedBox(width: InkTokens.gapTight),
          Expanded(child: Text(value, style: valueStyle)),
        ],
      ),
    );
  }
}

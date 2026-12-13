import 'package:flutter/material.dart';

import '../tokens.g.dart';
import '../theme.dart';

/// 卡片 / 面板容器。
///
/// 只决定「一块内容的边界」：面板底色、1px 线、12 圆角。
/// **不决定内部怎么排、不接任意色值** —— 需要新色先加进 contracts。
class InkSurface extends StatelessWidget {
  const InkSurface({
    super.key,
    required this.child,
    this.selected = false,
    this.flat = false,
    this.padding = const EdgeInsets.all(InkTokens.gap),
    this.onTap,
  });

  final Widget child;

  /// 选中态：左侧 3px 主色竖条 + 浅强调底。
  final bool selected;

  /// 无边框无底色，只保留圆角与裁剪 —— 用于已经嵌在卡片里的第二层。
  final bool flat;

  final EdgeInsetsGeometry padding;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final brightness = Theme.of(context).brightness;
    final radius = BorderRadius.circular(InkTokens.radiusCard);
    final color = flat
        ? Colors.transparent
        : selected
            ? InkTheme.accentSoft(brightness)
            : InkTheme.panel(brightness);

    Widget body = Padding(padding: padding, child: child);
    if (selected) {
      body = Stack(
        children: [
          PositionedDirectional(
            start: 0,
            top: 0,
            bottom: 0,
            width: InkTokens.selectedBar,
            child: ColoredBox(color: InkTheme.accent(brightness)),
          ),
          body,
        ],
      );
    }

    return Material(
      color: color,
      shape: RoundedRectangleBorder(
        borderRadius: radius,
        side: flat ? BorderSide.none : BorderSide(color: InkTheme.line(brightness)),
      ),
      clipBehavior: Clip.antiAlias,
      child: onTap == null ? body : InkWell(onTap: onTap, child: body),
    );
  }
}

/// 列表项：主标题 + 可选副标题 + 可选前后件。
///
/// 与 [InkSurface] 的 selected 同一形态（同一根竖条、同一个浅底），
/// 这样「列表里选中的那一条」和「卡片里选中的那一块」不会长出两套视觉。
class InkListTile extends StatelessWidget {
  const InkListTile({
    super.key,
    required this.title,
    this.subtitle,
    this.leading,
    this.trailing,
    this.selected = false,
    this.enabled = true,
    this.dense = false,
    this.onTap,
  });

  final String title;
  final String? subtitle;
  final Widget? leading;
  final Widget? trailing;
  final bool selected;
  final bool enabled;
  final bool dense;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final brightness = Theme.of(context).brightness;
    final titleColor = !enabled
        ? InkTheme.muted(brightness)
        : selected
            ? InkTheme.accent(brightness)
            : InkTheme.text(brightness);
    final tilePadding = dense
        ? const EdgeInsets.symmetric(
            horizontal: InkTokens.gap, vertical: InkTokens.gapTight)
        : const EdgeInsets.symmetric(
            horizontal: InkTokens.gap, vertical: InkTokens.gap + 2);

    Widget text = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(
          title,
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
          style: TextStyle(
            fontSize: InkTokens.bodySize,
            fontWeight: selected ? FontWeight.w600 : FontWeight.w500,
            color: titleColor,
            height: 1.4,
          ),
        ),
        if (subtitle != null) ...[
          const SizedBox(height: 2),
          Text(
            subtitle!,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: TextStyle(
              fontSize: InkTokens.captionSize,
              color: InkTheme.muted(brightness),
              height: InkTokens.captionHeight,
            ),
          ),
        ],
      ],
    );

    Widget row = Row(
      children: [
        if (leading != null) ...[
          IconTheme.merge(
            data: IconThemeData(
                size: 18,
                color: selected
                    ? InkTheme.accent(brightness)
                    : InkTheme.muted(brightness)),
            child: leading!,
          ),
          const SizedBox(width: InkTokens.gapTight),
        ],
        Expanded(child: text),
        if (trailing != null) ...[
          const SizedBox(width: InkTokens.gapTight),
          trailing!,
        ],
      ],
    );

    row = Padding(padding: tilePadding, child: row);

    if (selected) {
      row = Stack(
        children: [
          PositionedDirectional(
            start: 0,
            top: 0,
            bottom: 0,
            width: InkTokens.selectedBar,
            child: ColoredBox(color: InkTheme.accent(brightness)),
          ),
          row,
        ],
      );
    }

    return Material(
      color: selected ? InkTheme.accentSoft(brightness) : Colors.transparent,
      shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(InkTokens.radiusControl)),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: enabled ? onTap : null,
        child: row,
      ),
    );
  }
}

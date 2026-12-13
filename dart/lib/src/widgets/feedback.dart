import 'package:flutter/material.dart';

import '../tokens.g.dart';
import '../theme.dart';

/// 空状态：图标 + 主文案 + 一行灰色引导。留白居中，不用色块。
class InkEmptyState extends StatelessWidget {
  const InkEmptyState({
    super.key,
    required this.title,
    this.hint,
    this.icon,
    this.action,
    this.compact = false,
  });

  final String title;
  final String? hint;
  final IconData? icon;
  final Widget? action;

  /// 嵌在卡片/小面板里时用，缩小上下留白与图标。
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final brightness = Theme.of(context).brightness;
    return Center(
      child: Padding(
        padding: EdgeInsets.symmetric(
          horizontal: InkTokens.gapLoose,
          vertical: compact ? InkTokens.gapLoose : InkTokens.gapLoose * 2,
        ),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            if (icon != null) ...[
              Icon(icon,
                  size: compact ? 28 : 40,
                  color: InkTheme.muted(brightness)),
              SizedBox(height: compact ? InkTokens.gapTight : InkTokens.gap),
            ],
            Text(
              title,
              textAlign: TextAlign.center,
              style: TextStyle(
                fontSize: InkTokens.bodySize,
                fontWeight: FontWeight.w500,
                color: InkTheme.text(brightness),
                height: 1.4,
              ),
            ),
            if (hint != null) ...[
              const SizedBox(height: 4),
              Text(
                hint!,
                textAlign: TextAlign.center,
                style: TextStyle(
                  fontSize: InkTokens.captionSize,
                  color: InkTheme.muted(brightness),
                  height: InkTokens.captionHeight,
                ),
              ),
            ],
            if (action != null) ...[
              const SizedBox(height: InkTokens.gap),
              action!,
            ],
          ],
        ),
      ),
    );
  }
}

/// 状态语义。**只有这四种** —— 接任意色值就等于没有语义。
enum InkStatus { neutral, success, warn, danger }

Color inkStatusColor(Brightness brightness, InkStatus status) {
  switch (status) {
    case InkStatus.neutral:
      return InkTheme.muted(brightness);
    case InkStatus.success:
      return InkTheme.success(brightness);
    case InkStatus.warn:
      return InkTheme.warn(brightness);
    case InkStatus.danger:
      return InkTheme.danger(brightness);
  }
}

/// 状态圆点 + 可选文本。
class InkStatusDot extends StatelessWidget {
  const InkStatusDot({
    super.key,
    required this.status,
    this.label,
    this.size = 8,
  });

  final InkStatus status;
  final String? label;
  final double size;

  @override
  Widget build(BuildContext context) {
    final brightness = Theme.of(context).brightness;
    final color = inkStatusColor(brightness, status);
    final dot = Container(
      width: size,
      height: size,
      decoration: BoxDecoration(color: color, shape: BoxShape.circle),
    );
    if (label == null) return dot;
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        dot,
        const SizedBox(width: 6),
        Text(
          label!,
          style: TextStyle(
            fontSize: InkTokens.captionSize,
            color: InkTheme.muted(brightness),
            height: InkTokens.captionHeight,
          ),
        ),
      ],
    );
  }
}

/// 胶囊标签的语义色。与 [InkStatus] 分开：状态是「数据的状态」，
/// 标签是「这块东西被怎么归类」，两者可以各走各的。
enum InkBadgeTone { neutral, accent, danger }

/// 胶囊标签：计数、分类、临时标记。
class InkBadge extends StatelessWidget {
  const InkBadge({
    super.key,
    required this.label,
    this.tone = InkBadgeTone.neutral,
  });

  final String label;
  final InkBadgeTone tone;

  @override
  Widget build(BuildContext context) {
    final brightness = Theme.of(context).brightness;
    final bool isDanger = tone == InkBadgeTone.danger;
    final Color background = isDanger ? Colors.transparent : InkTheme.accentSoft(brightness);
    final Color foreground = isDanger
        ? InkTheme.danger(brightness)
        : tone == InkBadgeTone.accent
            ? InkTheme.accent(brightness)
            : InkTheme.muted(brightness);
    final Border? border = isDanger ? Border.all(color: InkTheme.danger(brightness)) : null;
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 1),
      decoration: BoxDecoration(
        color: background,
        border: border,
        borderRadius: BorderRadius.circular(InkTokens.radiusPill),
      ),
      child: Text(
        label,
        style: TextStyle(
          fontSize: InkTokens.captionSize,
          color: foreground,
          height: InkTokens.captionHeight,
        ),
      ),
    );
  }
}

import 'package:flutter/material.dart';

import '../tokens.g.dart';
import '../theme.dart';

/// 按钮的四种语气。**没有 `default` 变体名** —— `default` 是 Dart 保留字，
/// 且 `Surface` / `ListTile` 已经用 `plain` 表示「无强调」，这里跟它们一致。
enum InkButtonTone { plain, primary, danger, ghost }

/// 按钮。与 `web/src/controls.ts` 的 `button()` 同语义、同 class 名。
///
/// `primary` 用 accent 反色：浅色模式是深墨底 + 纸白字，深色模式自动翻成
/// 浅灰底 + 夜墨字 —— 这不是两套样式，是同一个 token 在两种模式下的值不同。
class InkButton extends StatelessWidget {
  const InkButton({
    super.key,
    required this.label,
    this.tone = InkButtonTone.plain,
    this.onPressed,
    this.small = false,
    this.expand = false,
    this.leading,
  });

  final String label;
  final InkButtonTone tone;
  final VoidCallback? onPressed;

  /// 26px 高，用于行内操作（列表项尾部、卡片右上）。
  final bool small;

  /// 撑满父宽（卡片底部那排等宽按钮）。
  final bool expand;
  final Widget? leading;

  bool get _enabled => onPressed != null;

  @override
  Widget build(BuildContext context) {
    final b = Theme.of(context).brightness;
    final Color bg;
    final Color fg;
    final Color border;
    switch (tone) {
      case InkButtonTone.primary:
        bg = InkTheme.accent(b);
        fg = InkTheme.bg(b);
        border = InkTheme.accent(b);
      case InkButtonTone.danger:
        bg = InkTheme.panel(b);
        fg = InkTheme.danger(b);
        border = Color.lerp(InkTheme.danger(b), InkTheme.line(b), 0.62)!;
      case InkButtonTone.ghost:
        bg = Colors.transparent;
        fg = InkTheme.muted(b);
        border = Colors.transparent;
      case InkButtonTone.plain:
        bg = InkTheme.panel(b);
        fg = InkTheme.text(b);
        border = InkTheme.line(b);
    }

    final button = Material(
      color: bg,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(InkTokens.radiusControl),
        side: BorderSide(color: border),
      ),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onPressed,
        hoverColor: tone == InkButtonTone.primary
            ? Color.lerp(InkTheme.accent(b), InkTheme.text(b), 0.12)!
            : InkTheme.accentSoft(b),
        child: Container(
          height: small ? 26 : 32,
          padding: EdgeInsets.symmetric(horizontal: small ? InkTokens.gapTight : InkTokens.gap + 4),
          alignment: Alignment.center,
          child: Row(
            mainAxisSize: expand ? MainAxisSize.max : MainAxisSize.min,
            mainAxisAlignment: MainAxisAlignment.center,
            children: [
              if (leading != null) ...[
                IconTheme.merge(data: IconThemeData(size: 14, color: fg), child: leading!),
                const SizedBox(width: 6),
              ],
              Flexible(
                child: Text(
                  label,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    // caption + 1：token 的正文 14 在按钮里偏大、辅助 12 偏小
                    fontSize: InkTokens.captionSize + 1,
                    fontWeight: tone == InkButtonTone.primary
                        ? FontWeight.w600
                        : FontWeight.w500,
                    color: fg,
                    height: 1,
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );

    final sized = _enabled
        ? button
        : Opacity(opacity: 0.45, child: IgnorePointer(child: button));
    return expand ? SizedBox(width: double.infinity, child: sized) : sized;
  }
}

/// 单行输入。与 `web/src/controls.ts` 的 `textField()` 同语义。
///
/// focus 只把边框换成 accent —— 不加发光、不加阴影（水墨的层级靠线，不靠光）。
class InkTextField extends StatelessWidget {
  const InkTextField({
    super.key,
    this.controller,
    this.placeholder,
    this.onChanged,
    this.onSubmitted,
    this.enabled = true,
    this.mono = false,
    this.autofocus = false,
  });

  final TextEditingController? controller;
  final String? placeholder;
  final ValueChanged<String>? onChanged;
  final ValueChanged<String>? onSubmitted;
  final bool enabled;

  /// 等宽字体：端点 id、端口、URL 这类「要逐字看清」的值。
  final bool mono;
  final bool autofocus;

  @override
  Widget build(BuildContext context) {
    final b = Theme.of(context).brightness;
    final border = OutlineInputBorder(
      borderRadius: BorderRadius.circular(InkTokens.radiusControl),
      borderSide: BorderSide(color: InkTheme.line(b)),
    );
    return TextField(
      controller: controller,
      enabled: enabled,
      autofocus: autofocus,
      onChanged: onChanged,
      onSubmitted: onSubmitted,
      style: TextStyle(
        fontSize: InkTokens.captionSize + 1,
        color: InkTheme.text(b),
        fontFamily: mono ? 'monospace' : null,
      ),
      decoration: InputDecoration(
        isDense: true,
        filled: true,
        fillColor: enabled ? InkTheme.panel(b) : InkTheme.bg(b),
        hintText: placeholder,
        hintStyle: TextStyle(
          fontSize: InkTokens.captionSize + 1,
          color: InkTheme.muted(b),
        ),
        contentPadding: const EdgeInsets.symmetric(
          horizontal: InkTokens.gap,
          vertical: 10,
        ),
        border: border,
        enabledBorder: border,
        disabledBorder: border,
        focusedBorder: OutlineInputBorder(
          borderRadius: BorderRadius.circular(InkTokens.radiusControl),
          borderSide: BorderSide(color: InkTheme.accent(b)),
        ),
      ),
    );
  }
}

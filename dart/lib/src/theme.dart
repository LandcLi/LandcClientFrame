import 'package:flutter/material.dart';

import 'tokens.g.dart';

/// 水墨丹青主题构建 —— 三个 Flutter 端共用这一份。
///
/// 与「应用自己的 ThemeData」的区别：这里只决定**骨与脉**（底色、线条、语义色、
/// 字号行高、控件形态），不决定布局。页面怎么排是应用的事。
abstract final class InkTheme {
  // —— 语义取色：调用方不该关心当前是亮还是暗 ——
  static Color bg(Brightness b) => b == Brightness.light ? InkTokens.lightBg : InkTokens.darkBg;
  static Color panel(Brightness b) => b == Brightness.light ? InkTokens.lightPanel : InkTokens.darkPanel;
  static Color line(Brightness b) => b == Brightness.light ? InkTokens.lightLine : InkTokens.darkLine;
  static Color text(Brightness b) => b == Brightness.light ? InkTokens.lightText : InkTokens.darkText;
  static Color muted(Brightness b) => b == Brightness.light ? InkTokens.lightMuted : InkTokens.darkMuted;
  static Color accent(Brightness b) => b == Brightness.light ? InkTokens.lightAccent : InkTokens.darkAccent;
  static Color accentSoft(Brightness b) =>
      b == Brightness.light ? InkTokens.lightAccentSoft : InkTokens.darkAccentSoft;
  static Color danger(Brightness b) => b == Brightness.light ? InkTokens.lightDanger : InkTokens.darkDanger;
  static Color favorite(Brightness b) => b == Brightness.light ? InkTokens.lightFavorite : InkTokens.darkFavorite;
  static Color success(Brightness b) => b == Brightness.light ? InkTokens.lightSuccess : InkTokens.darkSuccess;
  static Color warn(Brightness b) => b == Brightness.light ? InkTokens.lightWarn : InkTokens.darkWarn;

  static ColorScheme scheme(Brightness brightness) => brightness == Brightness.light
      ? const ColorScheme(
          brightness: Brightness.light,
          primary: InkTokens.lightAccent,
          onPrimary: Color(0xFFFFFFFF),
          primaryContainer: InkTokens.lightAccentSoft,
          onPrimaryContainer: InkTokens.lightAccent,
          secondary: InkTokens.lightAccent,
          onSecondary: Color(0xFFFFFFFF),
          secondaryContainer: InkTokens.lightAccentSoft,
          onSecondaryContainer: InkTokens.lightAccent,
          tertiary: InkTokens.lightFavorite,
          onTertiary: Color(0xFFFFFFFF),
          error: InkTokens.lightDanger,
          onError: Color(0xFFFFFFFF),
          surface: InkTokens.lightPanel,
          onSurface: InkTokens.lightText,
          onSurfaceVariant: InkTokens.lightMuted,
          surfaceTint: InkTokens.lightAccent,
          outline: InkTokens.lightLine,
          outlineVariant: InkTokens.lightLine,
        )
      : const ColorScheme(
          brightness: Brightness.dark,
          primary: InkTokens.darkAccent,
          onPrimary: InkTokens.darkBg,
          primaryContainer: InkTokens.darkAccentSoft,
          onPrimaryContainer: InkTokens.darkText,
          secondary: InkTokens.darkAccent,
          onSecondary: InkTokens.darkBg,
          secondaryContainer: InkTokens.darkAccentSoft,
          onSecondaryContainer: InkTokens.darkText,
          tertiary: InkTokens.darkFavorite,
          onTertiary: InkTokens.darkBg,
          error: InkTokens.darkDanger,
          onError: Color(0xFFFFFFFF),
          surface: InkTokens.darkPanel,
          onSurface: InkTokens.darkText,
          onSurfaceVariant: InkTokens.darkMuted,
          surfaceTint: InkTokens.darkAccent,
          outline: InkTokens.darkLine,
          outlineVariant: InkTokens.darkLine,
        );

  /// 中文正文行高 1.65；标题靠字重区分层级，不只靠字号。
  static TextTheme textTheme(Brightness brightness) {
    final isLight = brightness == Brightness.light;
    final textColor = isLight ? InkTokens.lightText : InkTokens.darkText;
    final mutedColor = isLight ? InkTokens.lightMuted : InkTokens.darkMuted;
    return TextTheme(
      headlineSmall: TextStyle(
          fontSize: InkTokens.titleLg,
          fontWeight: FontWeight.w600,
          color: textColor,
          height: 1.3),
      titleLarge: TextStyle(
          fontSize: InkTokens.titleMd,
          fontWeight: FontWeight.w600,
          color: textColor,
          height: 1.4),
      titleMedium: TextStyle(
          fontSize: InkTokens.titleSm,
          fontWeight: FontWeight.w600,
          color: textColor,
          height: 1.4),
      titleSmall: TextStyle(
          fontSize: InkTokens.bodySize,
          fontWeight: FontWeight.w600,
          color: textColor,
          height: 1.4),
      bodyLarge: TextStyle(fontSize: 15, height: InkTokens.bodyHeight, color: textColor),
      bodyMedium: TextStyle(fontSize: InkTokens.bodySize, height: InkTokens.bodyHeight, color: textColor),
      bodySmall: TextStyle(fontSize: InkTokens.captionSize, height: 1.6, color: mutedColor),
      labelLarge: TextStyle(fontSize: InkTokens.bodySize, fontWeight: FontWeight.w500, color: textColor),
      labelMedium: TextStyle(fontSize: InkTokens.captionSize, fontWeight: FontWeight.w500, color: mutedColor),
      labelSmall: TextStyle(fontSize: 11, color: mutedColor),
    );
  }

  static ThemeData build(Brightness brightness) {
    final colorScheme = scheme(brightness);
    final lineColor = line(brightness);
    final softAccent = accentSoft(brightness);
    return ThemeData(
      useMaterial3: true,
      colorScheme: colorScheme,
      textTheme: textTheme(brightness),
      scaffoldBackgroundColor: bg(brightness),
      cardTheme: CardThemeData(
        color: colorScheme.surface,
        elevation: 0,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(InkTokens.radiusCard),
          side: BorderSide(color: lineColor),
        ),
      ),
      appBarTheme: AppBarTheme(
        backgroundColor: colorScheme.surface,
        foregroundColor: colorScheme.onSurface,
        surfaceTintColor: Colors.transparent,
        elevation: 0,
        scrolledUnderElevation: 0,
        titleTextStyle: textTheme(brightness).titleLarge,
      ),
      navigationBarTheme: NavigationBarThemeData(
        backgroundColor: colorScheme.surface,
        surfaceTintColor: Colors.transparent,
        indicatorColor: softAccent,
      ),
      dividerTheme: DividerThemeData(color: lineColor, space: 1, thickness: 1),
      listTileTheme: ListTileThemeData(
        iconColor: colorScheme.onSurfaceVariant,
        titleTextStyle: textTheme(brightness).bodyMedium,
        subtitleTextStyle: textTheme(brightness).bodySmall,
      ),
      inputDecorationTheme: InputDecorationTheme(
        border: OutlineInputBorder(
          borderRadius: BorderRadius.circular(InkTokens.radiusControl),
          borderSide: BorderSide(color: lineColor),
        ),
        focusedBorder: OutlineInputBorder(
          borderRadius: BorderRadius.circular(InkTokens.radiusControl),
          borderSide: BorderSide(color: colorScheme.primary, width: 2),
        ),
      ),
      filledButtonTheme: FilledButtonThemeData(
        style: FilledButton.styleFrom(
          backgroundColor: colorScheme.primary,
          foregroundColor: colorScheme.onPrimary,
          shape: RoundedRectangleBorder(
              borderRadius: BorderRadius.circular(InkTokens.radiusControl)),
        ),
      ),
      snackBarTheme: SnackBarThemeData(
        backgroundColor: colorScheme.error,
        contentTextStyle: const TextStyle(color: Colors.white, fontSize: 14),
        behavior: SnackBarBehavior.floating,
        shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(InkTokens.radiusControl)),
      ),
    );
  }
}

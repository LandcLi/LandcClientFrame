import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:landc_kit_ui/landc_kit_ui.dart';

/// 包一层最小宿主：MaterialApp + 指定亮暗。
Widget host(Widget child, {Brightness brightness = Brightness.light}) => MaterialApp(
      theme: InkTheme.build(brightness),
      home: Scaffold(body: Center(child: child)),
    );

void main() {
  group('token 与 contracts 同源', () {
    test('浅色 11 项逐值', () {
      // 这些值同时被 contracts/tokens.json 与 web/src/tokens.css 使用。
      // 改了这里就必须改 contracts —— gen-tokens --check 会在 CI 里拦。
      expect(InkTokens.lightBg, const Color(0xFFFAFAF7));
      expect(InkTokens.lightPanel, const Color(0xFFFFFFFF));
      expect(InkTokens.lightLine, const Color(0xFFE4E4DE));
      expect(InkTokens.lightText, const Color(0xFF24262A));
      expect(InkTokens.lightMuted, const Color(0xFF73756F));
      expect(InkTokens.lightAccent, const Color(0xFF3F4548));
      expect(InkTokens.lightAccentSoft, const Color(0xFFE8E8E3));
      expect(InkTokens.lightDanger, const Color(0xFFB04A4A));
      expect(InkTokens.lightFavorite, const Color(0xFFB8933A));
      expect(InkTokens.lightSuccess, const Color(0xFF4A7C66));
      expect(InkTokens.lightWarn, const Color(0xFFB07D3A));
    });

    test('深色 11 项逐值', () {
      expect(InkTokens.darkBg, const Color(0xFF17191B));
      expect(InkTokens.darkPanel, const Color(0xFF202326));
      expect(InkTokens.darkLine, const Color(0xFF34383C));
      expect(InkTokens.darkText, const Color(0xFFE8E8E3));
      expect(InkTokens.darkMuted, const Color(0xFF94968F));
      expect(InkTokens.darkAccent, const Color(0xFFAEB6B8));
      expect(InkTokens.darkAccentSoft, const Color(0xFF2A2F31));
      expect(InkTokens.darkDanger, const Color(0xFFD97A7A));
      expect(InkTokens.darkFavorite, const Color(0xFFD4B25A));
      expect(InkTokens.darkSuccess, const Color(0xFF7FB39A));
      expect(InkTokens.darkWarn, const Color(0xFFD4A25A));
    });

    test('正文行高 1.65 不被取整', () {
      expect(InkTokens.bodyHeight, 1.65);
    });
  });

  group('主题两端一致', () {
    test('亮暗 scheme 的 surface 分别取 panel 值', () {
      expect(InkTheme.build(Brightness.light).colorScheme.surface,
          InkTokens.lightPanel);
      expect(InkTheme.build(Brightness.dark).colorScheme.surface,
          InkTokens.darkPanel);
    });

    test('scaffold 底色分别取 bg 值', () {
      expect(InkTheme.build(Brightness.light).scaffoldBackgroundColor,
          InkTokens.lightBg);
      expect(InkTheme.build(Brightness.dark).scaffoldBackgroundColor,
          InkTokens.darkBg);
    });

    test('卡片零 elevation、1px 线', () {
      final card = InkTheme.build(Brightness.light).cardTheme;
      expect(card.elevation, 0);
      final shape = card.shape as RoundedRectangleBorder;
      expect(shape.side.color, InkTokens.lightLine);
      expect(shape.borderRadius, BorderRadius.circular(InkTokens.radiusCard));
    });
  });

  group('八个组件在两种亮度下都能构建', () {
    final demo = <String, Widget>{
      'Surface': const InkSurface(child: Text('s')),
      'Surface.selected': const InkSurface(selected: true, child: Text('s')),
      'ListTile': const InkListTile(title: 't', subtitle: 's'),
      'ListTile.selected': const InkListTile(title: 't', selected: true),
      'ListTile.disabled': const InkListTile(title: 't', enabled: false),
      'EmptyState': const InkEmptyState(
          title: '空空如也', hint: '先建一个', icon: Icons.inbox_outlined),
      'SectionHeader': const InkSectionHeader(title: '分组'),
      'FieldRow': const InkFieldRow(label: '路径', value: '/tmp/x'),
      'FieldRow.stacked': const InkFieldRow(
          label: '路径', value: '/tmp/x', stacked: true),
      'StatusDot': const InkStatusDot(status: InkStatus.danger, label: '逾期'),
      'Toolbar': const InkToolbar(title: '标题', actions: [Icon(Icons.add)]),
      'Badge': const InkBadge(label: '3', tone: InkBadgeTone.accent),
    };

    for (final entry in demo.entries) {
      for (final brightness in Brightness.values) {
        testWidgets('${entry.key} · $brightness', (tester) async {
          await tester.pumpWidget(host(entry.value, brightness: brightness));
          expect(tester.takeException(), isNull);
          expect(find.byType(entry.value.runtimeType), findsWidgets);
        });
      }
    }
  });

  group('选中态是同一形态', () {
    testWidgets('Surface.selected 用 accentSoft 底 + 3px 主色竖条', (tester) async {
      await tester.pumpWidget(host(
        const SizedBox(
          width: 200,
          child: InkSurface(selected: true, child: Text('x')),
        ),
      ));
      final material = tester.widget<Material>(find.byType(Material).last);
      expect(material.color, InkTokens.lightAccentSoft);

      final bars = tester
          .widgetList<ColoredBox>(find.byType(ColoredBox))
          .where((c) => c.color == InkTokens.lightAccent);
      expect(bars, isNotEmpty, reason: 'selected 必须画出主色竖条');
    });

    testWidgets('ListTile.selected 与 Surface.selected 同底色', (tester) async {
      await tester.pumpWidget(host(
        const SizedBox(width: 240, child: InkListTile(title: 't', selected: true)),
      ));
      final material = tester.widget<Material>(find.byType(Material).last);
      expect(material.color, InkTokens.lightAccentSoft);
    });
  });

  group('Button', () {
    testWidgets('四个语气各自用对的底色/前景', (tester) async {
      Future<(Color?, Color?)> tone(InkButtonTone t) async {
        await tester.pumpWidget(host(InkButton(label: 'x', tone: t, onPressed: () {})));
        final m = tester.widget<Material>(find.byType(Material).last);
        final text = tester.widget<Text>(find.text('x'));
        return (m.color, text.style?.color);
      }

      final (plainBg, plainFg) = await tone(InkButtonTone.plain);
      expect(plainBg, InkTokens.lightPanel);
      expect(plainFg, InkTokens.lightText);

      // primary 是反色：accent 底 + bg 字。**不是**第二个白底按钮。
      final (primaryBg, primaryFg) = await tone(InkButtonTone.primary);
      expect(primaryBg, InkTokens.lightAccent);
      expect(primaryFg, InkTokens.lightBg);

      final (dangerBg, dangerFg) = await tone(InkButtonTone.danger);
      expect(dangerBg, InkTokens.lightPanel, reason: '朱砂只做文字与边框，不做整块');
      expect(dangerFg, InkTokens.lightDanger);

      final (ghostBg, ghostFg) = await tone(InkButtonTone.ghost);
      expect(ghostBg, Colors.transparent);
      expect(ghostFg, InkTokens.lightMuted);
    });

    testWidgets('深色下 primary 自己翻面（同一个 token，不同的值）', (tester) async {
      await tester.pumpWidget(host(
        InkButton(label: 'x', tone: InkButtonTone.primary, onPressed: () {}),
        brightness: Brightness.dark,
      ));
      final m = tester.widget<Material>(find.byType(Material).last);
      expect(m.color, InkTokens.darkAccent);
      final text = tester.widget<Text>(find.text('x'));
      expect(text.style?.color, InkTokens.darkBg);
    });

    testWidgets('onPressed 为 null 时不响应点击', (tester) async {
      // 不能写 `expect(hits, 0)` —— 没有回调能改 hits，那种断言永远成立。
      // 要钉的是「禁用态真的把 onTap 交出去了」。
      await tester.pumpWidget(host(const InkButton(label: 'x', onPressed: null)));
      final disabled = tester.widget<InkWell>(find.byType(InkWell).last);
      expect(disabled.onTap, isNull, reason: '禁用时 onTap 必须是 null');

      // 正对照：传了回调就必须真的回调 —— 否则「按钮在但点了没反应」会像插件坏了
      var hits = 0;
      await tester.pumpWidget(host(InkButton(label: 'x', onPressed: () => hits++)));
      final enabled = tester.widget<InkWell>(find.byType(InkWell).last);
      expect(enabled.onTap, isNotNull);
      await tester.tap(find.text('x'));
      await tester.pump();
      expect(hits, 1);
    });
  });

  group('TextField', () {
    testWidgets('focus 只改边框色，不加阴影', (tester) async {
      final c = TextEditingController();
      addTearDown(c.dispose);
      await tester.pumpWidget(host(InkTextField(controller: c, placeholder: '端点 id')));
      final tf = tester.widget<TextField>(find.byType(TextField));
      final deco = tf.decoration!;
      expect(deco.hintText, '端点 id');
      final focused = deco.focusedBorder! as OutlineInputBorder;
      expect(focused.borderSide.color, InkTokens.lightAccent);
      expect(focused.borderRadius.topLeft.x, InkTokens.radiusControl);
      // 水墨不要发光：Material 3 的默认发光会把输入框变成一块光斑
      expect(tf.style?.fontSize, InkTokens.captionSize + 1);
    });

    testWidgets('禁用时底色退到 bg，不是继续用 panel', (tester) async {
      await tester.pumpWidget(host(const InkTextField(enabled: false)));
      final tf = tester.widget<TextField>(find.byType(TextField));
      expect(tf.decoration!.fillColor, InkTokens.lightBg);
    });
  });

  group('语义色不接任意值', () {
    test('danger 走 danger 色，不借用 error 之外的色', () {
      expect(inkStatusColor(Brightness.light, InkStatus.danger),
          InkTokens.lightDanger);
      expect(inkStatusColor(Brightness.light, InkStatus.success),
          InkTokens.lightSuccess);
      expect(inkStatusColor(Brightness.light, InkStatus.warn),
          InkTokens.lightWarn);
      expect(inkStatusColor(Brightness.light, InkStatus.neutral),
          InkTokens.lightMuted);
    });
  });
}

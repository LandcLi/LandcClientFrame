import { cls, type BadgeTone, type NodeSpec, type StatusTone } from './types.ts';

/** 空状态：图标 + 主文案 + 一行灰色引导。留白居中，不用色块。 */
export function emptyState(opts: {
  title: string;
  hint?: string;
  /** 单字符/单 emoji 图标占位。要 SVG 就传 children。 */
  icon?: string;
  children?: NodeSpec[];
  compact?: boolean;
}): NodeSpec {
  return {
    tag: 'div',
    class: cls('ink-empty', opts.compact && 'is-compact'),
    children: [
      ...(opts.icon ? [{ tag: 'div', class: 'ink-empty-icon', text: opts.icon }] : []),
      { tag: 'div', class: 'ink-empty-title', text: opts.title },
      ...(opts.hint ? [{ tag: 'div', class: 'ink-empty-hint', text: opts.hint }] : []),
      ...(opts.children ?? []),
    ],
  };
}

/** 状态圆点 + 可选文本。四种语义，不接任意色值。 */
export function statusDot(opts: { status: StatusTone; label?: string }): NodeSpec {
  return {
    tag: 'span',
    class: cls('ink-dot', `is-${opts.status}`),
    children: [
      { tag: 'span', class: 'ink-dot-mark' },
      ...(opts.label ? [{ tag: 'span', class: 'ink-dot-label', text: opts.label }] : []),
    ],
  };
}

/** 胶囊标签。状态说「数据是什么状态」，标签说「这块东西被怎么归类」。 */
export function badge(opts: { label: string; tone?: BadgeTone }): NodeSpec {
  return {
    tag: 'span',
    class: cls('ink-badge', `is-${opts.tone ?? 'neutral'}`),
    text: opts.label,
  };
}

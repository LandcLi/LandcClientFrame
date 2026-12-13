import { cls, type NodeSpec } from './types.ts';

/** 顶栏：标题 + 操作区。无阴影 —— 层级靠一条线，不靠投影。 */
export function toolbar(opts: {
  title?: string;
  leading?: NodeSpec;
  actions?: NodeSpec[];
  bordered?: boolean;
}): NodeSpec {
  const children: NodeSpec[] = [];
  if (opts.leading) children.push({ tag: 'span', class: 'ink-toolbar-leading', children: [opts.leading] });
  if (opts.title) children.push({ tag: 'div', class: 'ink-toolbar-title', text: opts.title });
  else children.push({ tag: 'div', class: 'ink-toolbar-spacer' });
  for (const a of opts.actions ?? []) children.push({ tag: 'span', class: 'ink-toolbar-action', children: [a] });
  return {
    tag: 'div',
    class: cls('ink-toolbar', opts.bordered && 'is-bordered'),
    children,
  };
}

/** 分节标题。sticky 只给底色，吸顶是滚动容器的职责。 */
export function sectionHeader(opts: {
  title: string;
  action?: NodeSpec;
  sticky?: boolean;
}): NodeSpec {
  return {
    tag: 'div',
    class: cls('ink-section', opts.sticky && 'is-sticky'),
    children: [
      { tag: 'span', class: 'ink-section-title', text: opts.title },
      ...(opts.action ? [{ tag: 'span', class: 'ink-section-action', children: [opts.action] }] : []),
    ],
  };
}

/** label / value 一行。设置页、详情页、元信息区共用。 */
export function fieldRow(opts: {
  label: string;
  value: string;
  stacked?: boolean;
}): NodeSpec {
  return {
    tag: 'div',
    class: cls('ink-field', opts.stacked && 'is-stacked'),
    children: [
      { tag: 'span', class: 'ink-field-label', text: opts.label },
      { tag: 'span', class: 'ink-field-value', text: opts.value },
    ],
  };
}

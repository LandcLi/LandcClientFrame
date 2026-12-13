/**
 * 节点描述 —— 组件的唯一产物。
 *
 * 为什么要绕一层，而不是直接 `document.createElement`：
 * 1. **可测**：描述是纯数据，`node --test` 不需要 DOM 就能断言结构。
 * 2. **可移植**：同一个描述既能 createElement，也能被 React/Vue 适配器转 vnode。
 * 3. **可跨端对账**：dart 侧的 widget 与这里的描述一一对应，工具能按名字对账。
 */
export type NodeSpec =
  | string
  | {
      tag: string;
      class?: string;
      /** 文本内容。有 children 时忽略。 */
      text?: string;
      attrs?: Record<string, string>;
      children?: NodeSpec[];
    };

export type StatusTone = 'neutral' | 'success' | 'warn' | 'danger';
export type BadgeTone = 'neutral' | 'accent' | 'danger';

export const cls = (...parts: Array<string | false | undefined>): string =>
  parts.filter((p): p is string => Boolean(p)).join(' ');

/** 把描述渲染成真实 DOM。整个库只有这一个地方碰 document。 */
export function render(spec: NodeSpec, doc: Document = document): Node {
  if (typeof spec === 'string') return doc.createTextNode(spec);
  const el = doc.createElement(spec.tag);
  if (spec.class) el.setAttribute('class', spec.class);
  if (spec.attrs) {
    for (const [k, v] of Object.entries(spec.attrs)) el.setAttribute(k, v);
  }
  if (spec.children?.length) {
    for (const child of spec.children) el.appendChild(render(child, doc));
  } else if (spec.text !== undefined) {
    el.textContent = spec.text;
  }
  return el;
}

/** 结构性 helper：让组件的 class 拼装集中一处，避免每个组件各写一套。 */
export const helpers = { cls };

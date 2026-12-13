import { cls, type NodeSpec } from './types.ts';

/** 卡片 / 面板容器。与 dart 侧 `InkSurface` 同语义、同 class 名。 */
export function surface(opts: {
  children?: NodeSpec[];
  text?: string;
  selected?: boolean;
  flat?: boolean;
}): NodeSpec {
  return {
    tag: 'div',
    class: cls('ink-surface', opts.selected && 'is-selected', opts.flat && 'is-flat'),
    children: opts.children,
    text: opts.text,
  };
}

/** 列表项。selected 与 surface.selected 同一形态（同一根竖条、同一个浅底）。 */
export function listTile(opts: {
  title: string;
  subtitle?: string;
  leading?: NodeSpec;
  trailing?: NodeSpec;
  selected?: boolean;
  disabled?: boolean;
  dense?: boolean;
}): NodeSpec {
  const body: NodeSpec[] = [];
  if (opts.leading) body.push({ tag: 'span', class: 'ink-tile-leading', children: [opts.leading] });
  body.push({
    tag: 'div',
    class: 'ink-tile-text',
    children: [
      { tag: 'div', class: 'ink-tile-title', text: opts.title },
      ...(opts.subtitle ? [{ tag: 'div', class: 'ink-tile-sub', text: opts.subtitle }] : []),
    ],
  });
  if (opts.trailing) body.push({ tag: 'span', class: 'ink-tile-trailing', children: [opts.trailing] });
  return {
    tag: 'div',
    class: cls(
      'ink-tile',
      opts.selected && 'is-selected',
      opts.disabled && 'is-disabled',
      opts.dense && 'is-dense',
    ),
    children: body,
  };
}

import { cls, type NodeSpec } from './types.ts';

/** 按钮。与 dart 侧 `InkButton` 同语义、同 class 名。 */
export function button(opts: {
  label: string;
  variant?: 'plain' | 'primary' | 'danger' | 'ghost';
  small?: boolean;
  disabled?: boolean;
  /** 语义名，不写 aria 就按 label 兜底。 */
  ariaLabel?: string;
}): NodeSpec {
  const variant = opts.variant ?? 'plain';
  return {
    tag: 'button',
    class: cls(
      'ink-button',
      variant !== 'plain' && `is-${variant}`,
      opts.small && 'is-small',
      opts.disabled && 'is-disabled',
    ),
    text: opts.label,
    attrs: {
      type: 'button',
      ...(opts.disabled ? { disabled: '' } : {}),
      ...(opts.ariaLabel ? { 'aria-label': opts.ariaLabel } : {}),
    },
  };
}

/**
 * 单行输入。与 dart 侧 `InkTextField` 同语义。
 *
 * **不接 `value`**：这个库产出的是纯描述，值属于运行期状态。
 * 调用方在 `render()` 拿到元素后自己设 `.value`（或直接写 HTML）。
 */
export function textField(opts: {
  placeholder?: string;
  disabled?: boolean;
  ariaLabel?: string;
}): NodeSpec {
  return {
    tag: 'input',
    class: cls('ink-input', opts.disabled && 'is-disabled'),
    attrs: {
      type: 'text',
      ...(opts.placeholder ? { placeholder: opts.placeholder } : {}),
      ...(opts.disabled ? { disabled: '' } : {}),
      ...(opts.ariaLabel ? { 'aria-label': opts.ariaLabel } : {}),
    },
  };
}

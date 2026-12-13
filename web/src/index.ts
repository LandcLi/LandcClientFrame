/**
 * 水墨丹青共享组件 —— Web 实现。
 *
 * 与 `dart/lib` 那套的关系：**同语义、同 class 名、零依赖**。
 * 两边都从 `contracts/components.json` 取组件清单，`contracts/tokens.json` 取色值。
 *
 * 用法：
 *   import { render, surface, listTile } from '@landc/kit-ui';
 *   import '@landc/kit-ui/tokens.css';
 *   import '@landc/kit-ui/css';
 *   document.body.appendChild(render(surface({ text: 'hi' })));
 */
export { badge, emptyState, statusDot } from './feedback.ts';
export { button, textField } from './controls.ts';
export { fieldRow, sectionHeader, toolbar } from './layout.ts';
export { listTile, surface } from './surface.ts';
export { render, helpers } from './types.ts';
export type { BadgeTone, NodeSpec, StatusTone } from './types.ts';

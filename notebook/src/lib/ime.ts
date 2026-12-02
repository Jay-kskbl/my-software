// 输入法守卫（plan §3.2.2）：组词中按 Enter 只是确认候选，绝不当作提交。
// keydown 里 isComposing === true 或 keyCode === 229 一律视为组词中（M0 用微软拼音 / 搜狗 / 五笔实测）。

interface KeyLike {
  key: string;
  shiftKey: boolean;
  ctrlKey: boolean;
  isComposing?: boolean;
  keyCode?: number;
  nativeEvent?: { isComposing?: boolean; keyCode?: number };
}

export function isComposing(e: KeyLike): boolean {
  const n = e.nativeEvent ?? e;
  return n.isComposing === true || n.keyCode === 229;
}

/** 悬浮窗：Enter / Ctrl+Enter 提交，Shift+Enter 换行。 */
export function isQuickSubmit(e: KeyLike): boolean {
  return e.key === "Enter" && !e.shiftKey && !isComposing(e);
}

/** 主窗口撰写区：只有 Ctrl+Enter 记下，Enter 换行。 */
export function isComposerSubmit(e: KeyLike): boolean {
  return e.key === "Enter" && e.ctrlKey && !isComposing(e);
}

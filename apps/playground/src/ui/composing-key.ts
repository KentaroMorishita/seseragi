/**
 * 日本語などの変換中に押したキーか。Safari は、変換を確定する Enter を変換が
 * 終わったあとに送る。このとき isComposing は false で、keyCode だけが 229 になる。
 */
export function isComposingKey(event: KeyboardEvent): boolean {
  return event.isComposing || event.keyCode === 229
}

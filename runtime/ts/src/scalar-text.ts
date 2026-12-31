/** Whether a host string is a `String`: Unicode scalars, no lone surrogate. */
export function isScalarText(text: string): boolean {
  // Older engines have no isWellFormed.
  const host = text as string & { isWellFormed?: () => boolean }
  return host.isWellFormed?.() ?? !/\p{Surrogate}/u.test(text)
}

/** The text with U+FFFD in place of each lone surrogate. */
export function toScalarText(text: string): string {
  return isScalarText(text) ? text : text.replace(/\p{Surrogate}/gu, "\uFFFD")
}

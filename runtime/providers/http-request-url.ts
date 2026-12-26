/**
 * The absolute URL of a request, from its target and its Host header, or
 * undefined when the header names no host. A request without the header is
 * for `localhost`.
 */
export function absoluteRequestUrl(
  target: string,
  host: string | null | undefined
): string | undefined {
  if (/^https?:\/\//iu.test(target)) return parsed(target)
  const name = host ?? "localhost"
  if (name === "" || /[/\\?#@\s]/u.test(name)) return undefined
  // Joined as text: `//a/b` is a path here, not another host.
  return parsed(`http://${name}${target.startsWith("/") ? "" : "/"}${target}`)
}

function parsed(text: string): string | undefined {
  try {
    return new URL(text).href
  } catch {
    return undefined
  }
}

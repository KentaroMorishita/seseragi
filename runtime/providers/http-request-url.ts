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

/**
 * Origin-form request target (`path` plus optional raw `?query`), preserving
 * an empty trailing `?` that `URL.prototype.search` strips.
 */
export function originFormRequestTarget(url: URL): string {
  const hash = url.href.indexOf("#")
  const withoutHash = hash < 0 ? url.href : url.href.slice(0, hash)
  const schemeEnd = withoutHash.indexOf("://")
  const pathStart = withoutHash.indexOf("/", schemeEnd + 3)
  return pathStart < 0 ? "/" : withoutHash.slice(pathStart)
}

/**
 * Absolute-form request target for forward HTTP proxies, preserving an empty
 * trailing `?` that `URL.prototype.search` strips.
 */
export function absoluteFormRequestTarget(url: URL): string {
  return `${url.origin}${originFormRequestTarget(url)}`
}

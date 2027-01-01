/**
 * Passes on a termination signal, and drops an equal one that comes together
 * with it. A terminal sends Ctrl-C to the program and to the command that runs
 * it, and that command passes it on. The two are one request.
 */
export function onceTogether(handler: () => void): () => void {
  const togetherMs = 500
  let last: number | undefined
  return () => {
    const now = performance.now()
    if (last !== undefined && now - last < togetherMs) return
    last = now
    handler()
  }
}

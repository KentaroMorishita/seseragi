import type { Console } from "../console-service"
import { type Unit, unit } from "../effect"
import { type Logger, renderLogEvent } from "../logger-service"
import { serviceSuccess } from "../service"

type LineWriter = Readonly<{ write: (text: string) => void; flush: () => void }>

/**
 * Workers have no standard output: `console` takes whole lines. Text without
 * a newline waits for the rest of its line.
 */
function lineWriter(writeLine: (line: string) => void): LineWriter {
  let pending = ""
  return {
    write(text) {
      const lines = (pending + text).split("\n")
      pending = lines.pop() ?? ""
      for (const line of lines) writeLine(line)
    },
    flush() {
      if (pending === "") return
      const line = pending
      pending = ""
      writeLine(line)
    },
  }
}

export type WorkersConsoleHost = Readonly<{
  log: (line: string) => void
  error: (line: string) => void
}>

const liveHost: WorkersConsoleHost = /* @__PURE__ */ Object.freeze({
  log: (line) => console.log(line),
  error: (line) => console.error(line),
})

/** `close` writes a last line that has no newline. */
export function createWorkersConsole(
  host: WorkersConsoleHost = liveHost
): Readonly<{ service: Console; close: () => void }> {
  const output = lineWriter(host.log)
  const errors = lineWriter(host.error)
  const flush = (): void => {
    output.flush()
    errors.flush()
  }
  const written = (writer: LineWriter, text: string) => {
    writer.write(text)
    return serviceSuccess<Unit>(unit)
  }
  return {
    service: {
      print: (value) => written(output, value),
      println: (value) => written(output, `${value}\n`),
      error: (value) => written(errors, value),
      errorLine: (value) => written(errors, `${value}\n`),
      flush() {
        flush()
        return serviceSuccess<Unit>(unit)
      },
    },
    close: flush,
  }
}

export function createWorkersLogger(
  host: WorkersConsoleHost = liveHost
): Logger {
  return Object.freeze({
    log(event) {
      host.error(renderLogEvent(event))
      return serviceSuccess(unit)
    },
  })
}

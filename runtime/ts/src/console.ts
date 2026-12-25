import { stderr, stdout } from "node:process"
import type { Console, ConsoleError } from "./console-service"
import { type Unit, unit } from "./effect"
import {
  type ServiceOperation,
  serviceFailure,
  serviceSuccess,
} from "./service"

export type {
  Console,
  ConsoleEnvironment,
  ConsoleError,
} from "./console-service"
export {
  error,
  errorLine,
  flush,
  print,
  println,
  printValue,
} from "./console-service"

export const liveConsole: Console = {
  print(value) {
    return writeStdout(value)
  },
  println(value) {
    return writeStdout(`${value}\n`)
  },
  error(value) {
    return writeStderr(value)
  },
  errorLine(value) {
    return writeStderr(`${value}\n`)
  },
  flush() {
    return serviceSuccess(unit)
  },
}

const stdoutWriteState = { pending: 0 }
const stderrWriteState = { pending: 0 }

function handleStreamWriteError() {
  // The write callback reports this failure as ConsoleError.
}

function writeStream(
  stream: NodeJS.WriteStream,
  value: string,
  state: { pending: number }
): ServiceOperation<ConsoleError, Unit> {
  return new Promise((resolve, reject) => {
    if (state.pending++ === 0) {
      stream.on("error", handleStreamWriteError)
    }
    const release = () => {
      if (--state.pending === 0) {
        stream.off("error", handleStreamWriteError)
      }
    }
    try {
      stream.write(value, (writeError) => {
        if (writeError === null || writeError === undefined) {
          release()
        } else {
          // Node emits the stream error after the write callback.
          queueMicrotask(release)
        }
        resolve(
          writeError === null || writeError === undefined
            ? serviceSuccess(unit)
            : serviceFailure(consoleError(writeError))
        )
      })
    } catch (writeError) {
      release()
      if (writeError instanceof Error) {
        resolve(serviceFailure(consoleError(writeError)))
        return
      }
      reject(writeError)
    }
  })
}

function writeStdout(value: string): ServiceOperation<ConsoleError, Unit> {
  return writeStream(stdout, value, stdoutWriteState)
}

function writeStderr(value: string): ServiceOperation<ConsoleError, Unit> {
  return writeStream(stderr, value, stderrWriteState)
}

function consoleError(error: Error): ConsoleError {
  return {
    kind: "console-error",
    message: error.message,
  }
}

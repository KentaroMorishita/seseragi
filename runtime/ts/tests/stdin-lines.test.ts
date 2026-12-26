import { expect, test } from "bun:test"
import { createEffectExecution } from "../src/effect"
import { serviceSuccess } from "../src/service"
import { createByteStdin, defaultLineLimit } from "../src/stdin-service"
import { Just, Nothing } from "../src/sum"

test("stdin preserves U+FEFF at line starts through CRLF, LF and EOF", async () => {
  const chunks = [new TextEncoder().encode("\uFEFFa\r\n\uFEFFb\n\uFEFF")]
  const stdin = createByteStdin({
    read() {
      const chunk = chunks.shift()
      return serviceSuccess(chunk ? Just(chunk) : Nothing)
    },
  })
  const { context } = createEffectExecution()
  const read = () => stdin.readLine(defaultLineLimit(), context)
  for (const line of ["\uFEFFa", "\uFEFFb", "\uFEFF"]) {
    expect(await read()).toEqual(serviceSuccess(Just(line)))
  }
  expect(await read()).toEqual(serviceSuccess(Nothing))
})

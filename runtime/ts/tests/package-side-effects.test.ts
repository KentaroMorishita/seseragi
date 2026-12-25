import { describe, expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import { resolve } from "node:path"

const root = resolve(import.meta.dir, "..")

describe("runtime/ts package.json sideEffects", () => {
  test("matches startup-required-initializer entries in retention.json", () => {
    const pkg = JSON.parse(
      readFileSync(resolve(root, "package.json"), "utf8")
    ) as { sideEffects?: string[] }
    const retention = JSON.parse(
      readFileSync(resolve(root, "retention.json"), "utf8")
    ) as { modules: Record<string, string> }

    const expected = Object.entries(retention.modules)
      .filter(([, kind]) => kind === "startup-required-initializer")
      .map(([path]) => `./${path}`)
      .sort()
    const actual = [...(pkg.sideEffects ?? [])].sort()

    expect(actual).toEqual(expected)
  })
})

import { describe, expect, test } from "bun:test"
import { renderRuntimeDefectDiagnostic } from "../src/foreign"

type Diagnostic = {
  groups: Array<{ frames: Array<{ uri: string | null }> }>
}

describe("foreign packageUri diagnostic resilience", () => {
  test("returns null uri instead of throwing for malformed file: URL", () => {
    const error = new Error("boom")
    error.stack =
      "Error: boom\n    at broken (file://bad[host/dist/packages/pkg.js:1:1)"
    const rendered = renderRuntimeDefectDiagnostic(error, () => "boom()")
    const parsed = JSON.parse(rendered) as Diagnostic
    expect(parsed.groups[0]?.frames[0]?.uri).toBeNull()
  })

  test("returns null uri instead of throwing for invalid percent-encoding", () => {
    const error = new Error("boom")
    error.stack =
      "Error: boom\n    at broken (/tmp/100%/dist/packages/foo%ZZ.js:1:1)"
    const rendered = renderRuntimeDefectDiagnostic(error, () => "boom()")
    const parsed = JSON.parse(rendered) as Diagnostic
    expect(parsed.groups[0]?.frames[0]?.uri).toBeNull()
  })

  test("decodes valid package uri normally", () => {
    const error = new Error("boom")
    error.stack =
      "Error: boom\n    at ok (file:///repo/dist/packages/my%20pkg/mod.js:1:1)"
    const rendered = renderRuntimeDefectDiagnostic(error, () => "ok()")
    const parsed = JSON.parse(rendered) as Diagnostic
    expect(parsed.groups[0]?.frames[0]?.uri).toBe("package://my pkg/mod.js")
  })
})

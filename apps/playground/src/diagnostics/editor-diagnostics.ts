import type { Diagnostic as EditorDiagnostic } from "@codemirror/lint"
import type { Diagnostic } from "../compiler/types"
import { utf8RangeToEditorRange } from "./source-range"

export function toEditorDiagnostics(
  source: string,
  diagnostics: readonly Diagnostic[]
): readonly EditorDiagnostic[] {
  return diagnostics.map((diagnostic) => {
    const range = utf8RangeToEditorRange(source, diagnostic.primary)
    return {
      ...range,
      severity:
        diagnostic.severity?.toLowerCase() === "information"
          ? "info"
          : diagnostic.severity?.toLowerCase() === "warning"
            ? "warning"
            : "error",
      message: `${diagnostic.code}: ${diagnostic.message}`,
    }
  })
}

export function renderDiagnostics(diagnostics: readonly Diagnostic[]): string {
  return diagnostics
    .map(
      (diagnostic) =>
        `${diagnostic.code}: ${diagnostic.message} ` +
        `[${diagnostic.primary.start}, ${diagnostic.primary.end})`
    )
    .join("\n")
}

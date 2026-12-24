import { describe, expect, test } from "bun:test"
import { renderHostEmbeddingDeclaration } from "../src/host-embedding-dts"

describe("Host Embedding declaration helper (#1558)", () => {
  test("renders typed create / 4-outcome invoke / close declarations", () => {
    const dts = renderHostEmbeddingDeclaration({
      interfaceName: "CalcRuntime",
      bindingType: "Readonly<{ clock: unknown }>",
      exports: [
        {
          name: "add",
          inputType: "Readonly<{ left: number; right: number }>",
          failureType: "never",
          successType: "number",
        },
        {
          name: "parse",
          inputType: "string",
          failureType: "string",
          successType: "number",
        },
      ],
    })
    expect(dts).toContain("export type HostInvokeResult<Failure, Success> =")
    expect(dts).toContain(
      'invoke(name: "add", input: Readonly<{ left: number; right: number }>, options?: HostInvokeOptions): Promise<HostInvokeResult<never, number>>'
    )
    expect(dts).toContain(
      'invoke(name: "parse", input: string, options?: HostInvokeOptions): Promise<HostInvokeResult<string, number>>'
    )
    expect(dts).toContain("close(): Promise<void>")
    expect(dts).toContain(
      "export declare function create(options?: CalcRuntimeCreateOptions): Promise<CalcRuntime>"
    )
  })

  test("rejects duplicate, empty, or invalid identifiers", () => {
    expect(() =>
      renderHostEmbeddingDeclaration({
        interfaceName: "123Invalid",
        exports: [],
      })
    ).toThrow("invalid interface name")

    expect(() =>
      renderHostEmbeddingDeclaration({
        exports: [
          { name: "", inputType: "unknown", failureType: "never", successType: "void" },
        ],
      })
    ).toThrow("empty")

    expect(() =>
      renderHostEmbeddingDeclaration({
        exports: [
          { name: "dup", inputType: "number", failureType: "never", successType: "number" },
          { name: "dup", inputType: "string", failureType: "never", successType: "string" },
        ],
      })
    ).toThrow("duplicate host export name")

    for (const badName of [
      "class",
      "interface",
      "HostInvokeOptions",
      "HostInvokeResult",
      "Promise",
      "Readonly",
      "Record",
      "AbortSignal",
      "Error",
    ]) {
      expect(() =>
        renderHostEmbeddingDeclaration({
          interfaceName: badName,
          exports: [],
        })
      ).toThrow("reserved or conflicting interface name")
    }
  })
})

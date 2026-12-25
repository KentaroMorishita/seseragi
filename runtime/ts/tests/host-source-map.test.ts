import { expect, test } from "bun:test"
import { renderDiagnosticFrames } from "../src/foreign"

// `bun build --sourcemap` output for host.ts: `boom` throws on its line 7.
const root = "/work/dist/packages/demo/app/host"
const typescript = `interface Box { value: number }

type Unused = string

export function boom(box: Box): string {
  const value: number = box.value
  if (value > 0) throw new Error("boom é")
  return "x"
}
`
const code = `// host.ts
function boom(box) {
  const value = box.value;
  if (value > 0)
    throw new Error("boom é");
  return "x";
}
`
const map = {
  version: 3,
  sources: ["src/host.ts"],
  sourcesContent: [typescript] as Array<string | null> | undefined,
  mappings:
    ";AAIO,SAAS,IAAI,CAAC,KAAkB;AAAA,EACrC,MAAM,QAAgB,IAAI;AAAA,EAC1B,IAAI,QAAQ;AAAA,IAAG,MAAM,IAAI,MAAM,MAAM;AAAA,EACrC,OAAO;AAAA;",
  names: [],
}
const statement = 'if (value > 0) throw new Error("boom é")'
const bytes = (text: string) => new TextEncoder().encode(text).length
const range = (text: string, part: string) => {
  const start = bytes(text.slice(0, text.indexOf(part)))
  return `${start}-${start + bytes(part)}`
}
const original = `  [typescript] boom package://demo/app/host/src/host.ts:${range(typescript, statement)}`
const generated = `  [typescript] boom package://demo/app/host/host.mjs:${range(code, 'throw new Error("boom é")')}`
const warning =
  "warning: cannot read the source map of package://demo/app/host/host.mjs"

function lines(
  files: Readonly<Record<string, string>>,
  reads: string[] = []
): string[] {
  return renderDiagnosticFrames(
    {
      phase: "SynchronousThrow",
      message: "boom",
      cause: undefined,
      hostStack: `Error: boom\n    at boom (${root}/host.mjs:5:11)`,
      adapterFrame: { language: "interop", function: "boom", generated: true },
    },
    "TypedFailure",
    (url) => {
      reads.push(url)
      return files[url.replace("file://", "")]
    },
    false
  ).split("\n")
}

const withMap = (reference: string) =>
  `${code}//# sourceMappingURL=${reference}\n`

test("a host frame points at the original source of a valid map", () => {
  const text = JSON.stringify(map)
  const base64 = Buffer.from(text).toString("base64")
  const split = JSON.stringify({
    version: 3,
    sections: [{ offset: { line: 0, column: 0 }, map }],
  })
  for (const files of [
    { "host.mjs": withMap("host.mjs.map"), "host.mjs.map": text },
    { "host.mjs": withMap("host.mjs.map"), "host.mjs.map": split },
    { "host.mjs": withMap(`data:application/json;base64,${base64}`) },
    {
      "host.mjs": withMap(
        `data:application/json;charset=utf-8,${encodeURIComponent(text)}`
      ),
    },
    {
      "host.mjs": withMap("host.mjs.map"),
      "host.mjs.map": JSON.stringify({ ...map, sourcesContent: undefined }),
      "src/host.ts": typescript,
    },
  ]) {
    const result = lines(
      Object.fromEntries(
        Object.entries(files).map(([name, value]) => [`${root}/${name}`, value])
      )
    )
    expect(result).toContain(original)
    expect(result).not.toContain(warning)
  }
})

test("an original file that the package lacks has no range", () => {
  const files = {
    [`${root}/host.mjs`]: withMap("host.mjs.map"),
    [`${root}/host.mjs.map`]: JSON.stringify({
      ...map,
      sourcesContent: [null],
    }),
  }
  expect(lines(files)).toContain(
    "  [typescript] boom package://demo/app/host/src/host.ts"
  )
})

test("code without a map keeps its own position without a warning", () => {
  for (const text of [
    code,
    `${code}const text = "//# sourceMappingURL=no.map"\n`,
  ]) {
    const result = lines({ [`${root}/host.mjs`]: text })
    expect(result).toContain(generated)
    expect(result).not.toContain(warning)
  }
})

test("a map that cannot be used leaves the position and warns once", () => {
  const file = `${root}/host.mjs`
  const beside = (value: unknown) => ({
    [file]: withMap("host.mjs.map"),
    [`${file}.map`]: typeof value === "string" ? value : JSON.stringify(value),
  })
  for (const files of [
    { [file]: withMap("host.mjs.map") },
    beside("{"),
    beside(null),
    beside({ ...map, version: 2 }),
    beside({ ...map, mappings: ";;;;!" }),
    beside({ ...map, sourcesContent: ["one line"] }),
    beside({ ...map, sources: ["../../../../secret.ts"] }),
    beside({ ...map, sources: ["https://example.com/host.ts"] }),
    beside({ ...map, sourceRoot: "/etc" }),
    beside({ ...map, sources: ["..%2f..%2f..%2fother/secret.ts"] }),
    beside({ ...map, sources: ["..%5c..%5cx.ts"] }),
  ]) {
    const result = lines(files)
    expect(result).toContain(generated)
    expect(result.filter((line) => line === warning)).toHaveLength(1)
  }
})

test("the warning writes no unsafe file name", () => {
  for (const name of ["a%1B[31mb.mjs", "my%20host.mjs"]) {
    const url = `file://${root}/${name}`
    const text = renderDiagnosticFrames(
      {
        phase: "SynchronousThrow",
        message: "boom",
        cause: undefined,
        hostStack: `Error: boom\n    at boom (${url}:5:11)`,
        adapterFrame: {
          language: "interop",
          function: "boom",
          generated: true,
        },
      },
      "TypedFailure",
      (read) => (read === url ? withMap("missing.map") : undefined),
      false
    )
    expect(text).toEndWith(
      "warning: cannot read the source map of a host file\n"
    )
    expect(text).not.toContain("\u001b")
  }
})

test("only files of the package are read", () => {
  for (const reference of [
    "https://example.com/host.mjs.map",
    "//example.com/host.mjs.map",
    "/etc/passwd",
    "file:///etc/passwd",
    "../../other/host/host.mjs.map",
    "..%2f../../../../../secret.map",
  ]) {
    const reads: string[] = []
    const result = lines({ [`${root}/host.mjs`]: withMap(reference) }, reads)
    expect(result).toContain(generated)
    expect(result).toContain(warning)
    expect(new Set(reads)).toEqual(new Set([`${root}/host.mjs`]))
  }
})

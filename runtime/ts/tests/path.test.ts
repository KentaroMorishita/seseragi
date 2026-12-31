import { describe, expect, test } from "bun:test"
import {
  AbsoluteChildPath,
  child,
  current,
  EmptyPath,
  extension,
  fileName,
  InvalidDriveRoot,
  InvalidUncRoot,
  isAbsolute,
  join,
  normalize,
  type Path,
  parent,
  parse,
  pathFromProvider,
  render,
} from "../src/path"

function mustParse(text: string): Path {
  const result = parse(text)
  if (result.tag !== "Right") {
    throw new Error(`expected valid path for ${text}, got ${result.value.tag}`)
  }
  return result.value
}

describe("std/path", () => {
  test("validates empty, NUL, backslash, drive, and UNC roots", () => {
    expect(parse("")).toEqual({ tag: "Left", value: EmptyPath })
    expect(parse("a\0b")).toEqual({
      tag: "Left",
      value: { tag: "PathContainsNul", value: { offset: 1 } },
    })
    expect(parse("a\\b")).toEqual({
      tag: "Left",
      value: { tag: "PathContainsBackslash", value: { offset: 1 } },
    })
    for (const badDrive of ["C:", "c:foo", "Z:relative/path"]) {
      expect(parse(badDrive)).toEqual({
        tag: "Left",
        value: InvalidDriveRoot,
      })
    }
    for (const badUnc of [
      "//",
      "///",
      "//server",
      "//server/",
      "//./share",
      "//../share",
      "//server/.",
      "//server/..",
      "//server/./a",
      "//server/../a",
    ]) {
      expect(parse(badUnc)).toEqual({
        tag: "Left",
        value: InvalidUncRoot,
      })
    }
    expect(render(pathFromProvider("/valid/path"))).toBe("/valid/path")
    expect(() => pathFromProvider("")).toThrow(TypeError)
  })

  test("preserves opacity, immutability, and invalid-handle rejection", () => {
    const p = mustParse("/usr/bin")
    expect(Object.isFrozen(p)).toBe(true)
    expect(Object.keys(p)).toEqual([])
    expect(Reflect.ownKeys(p)).toEqual([])
    expect(() => render({} as Path)).toThrow(TypeError)
    expect(() => render(null as unknown as Path)).toThrow(TypeError)
    expect(render(current())).toBe(".")
  })

  test("classifies absolute and relative paths", () => {
    expect(isAbsolute(mustParse("/"))).toBe(true)
    expect(isAbsolute(mustParse("/a/b"))).toBe(true)
    expect(isAbsolute(mustParse("C:/"))).toBe(true)
    expect(isAbsolute(mustParse("c:/Users/a"))).toBe(true)
    expect(isAbsolute(mustParse("//server/share"))).toBe(true)
    expect(isAbsolute(mustParse("//server/share/dir"))).toBe(true)
    expect(isAbsolute(mustParse("."))).toBe(false)
    expect(isAbsolute(mustParse("a/b"))).toBe(false)
    expect(isAbsolute(mustParse("../a"))).toBe(false)
  })

  test("normalizes POSIX, drive, UNC, and relative paths", () => {
    const cases: ReadonlyArray<readonly [string, string]> = [
      [".", "."],
      ["././.", "."],
      ["a/b/c", "a/b/c"],
      ["a/./b/../c/", "a/c"],
      ["a/..", "."],
      ["../..", "../.."],
      ["../a/../b", "../b"],
      ["/", "/"],
      ["/../../a/./b//c/", "/a/b/c"],
      ["/a/..", "/"],
      ["C:/", "C:/"],
      ["C:/a/../b/./c/", "C:/b/c"],
      ["C:/../../", "C:/"],
      ["//server/share", "//server/share/"],
      ["//server/share/", "//server/share/"],
      ["//server/share/a/..", "//server/share/"],
      ["//server/share/a/./b/../c/", "//server/share/a/c"],
    ]
    for (const [input, expected] of cases) {
      expect(render(normalize(mustParse(input)))).toBe(expected)
    }
  })

  test("joins paths and appends child segments", () => {
    expect(join(mustParse("/abs"), mustParse("/base"))).toEqual({
      tag: "Left",
      value: AbsoluteChildPath,
    })
    expect(join(mustParse("C:/abs"), mustParse("base"))).toEqual({
      tag: "Left",
      value: AbsoluteChildPath,
    })
    expect(join(mustParse("//srv/sh"), mustParse("base"))).toEqual({
      tag: "Left",
      value: AbsoluteChildPath,
    })
    const j1 = join(mustParse("."), mustParse("/base"))
    expect(j1.tag === "Right" && render(j1.value)).toBe("/base")
    const j2 = join(mustParse("sub/file"), mustParse("."))
    expect(j2.tag === "Right" && render(j2.value)).toBe("sub/file")
    const j3 = join(mustParse("sub/file"), mustParse("/base///"))
    expect(j3.tag === "Right" && render(j3.value)).toBe("/base/sub/file")
    const j4 = join(mustParse("sub"), mustParse("/"))
    expect(j4.tag === "Right" && render(j4.value)).toBe("/sub")

    for (const bad of ["", ".", "..", "a/b", "a\\b", "a\0b"]) {
      expect(child(bad, mustParse("/base")).tag).toBe("Left")
    }
    const c1 = child("file.txt", mustParse("/"))
    expect(c1.tag === "Right" && render(c1.value)).toBe("/file.txt")
    const c2 = child("file.txt", mustParse("C:/dir/"))
    expect(c2.tag === "Right" && render(c2.value)).toBe("C:/dir/file.txt")
  })

  test("keeps short results from long paths intact", () => {
    const long = "b".repeat(65536)
    const name = "名前🌿".repeat(8)
    const file = mustParse(`${long}/x.${name}///`)
    expect(fileName(file)).toEqual({ tag: "Just", value: `x.${name}` })
    expect(extension(file)).toEqual({ tag: "Just", value: name })
    const unc = "//long-server-name/share/"
    for (const prefix of ["", "/", "C:/", unc]) {
      const base = `${prefix}${name}`
      const up = parent(mustParse(`${base}/${long}`))
      expect(up.tag === "Just" && render(up.value)).toBe(base)
      expect(render(normalize(mustParse(`${prefix}${long}/../${name}`)))).toBe(
        base
      )
    }
    const up = parent(mustParse(unc + long))
    expect(up.tag === "Just" && render(up.value)).toBe(unc)
    for (const tail of ["", "x/y"]) {
      expect(render(normalize(mustParse(`${unc}${long}/../${tail}`)))).toBe(
        unc + tail
      )
    }
    const base = mustParse(name + "/".repeat(65536))
    for (const result of [join(mustParse("x"), base), child("x", base)]) {
      expect(result.tag === "Right" && render(result.value)).toBe(`${name}/x`)
    }
    const units = `${"a".repeat(1023)}🌿${String.fromCharCode(0xd800)}`
    expect(fileName(mustParse(`dir/${units}`))).toEqual({
      tag: "Just",
      value: units,
    })
  })

  test("extracts parent, fileName, and extension", () => {
    expect(parent(mustParse("."))).toEqual({ tag: "Nothing" })
    expect(parent(mustParse("/"))).toEqual({ tag: "Nothing" })
    expect(parent(mustParse("C:/"))).toEqual({ tag: "Nothing" })
    expect(parent(mustParse("//server/share"))).toEqual({ tag: "Nothing" })
    expect(parent(mustParse("//server/share/"))).toEqual({ tag: "Nothing" })

    const parentCases: ReadonlyArray<readonly [string, string]> = [
      ["file.txt", "."],
      ["a/b", "a"],
      ["a/b/", "a"],
      ["a//b", "a/"],
      ["/a", "/"],
      ["/a/b/", "/a"],
      ["C:/a", "C:/"],
      ["C:/a/b", "C:/a"],
      ["//server/share/a", "//server/share/"],
      ["//server/share/a/b", "//server/share/a"],
    ]
    for (const [input, expected] of parentCases) {
      const result = parent(mustParse(input))
      expect(result.tag).toBe("Just")
      if (result.tag === "Just") expect(render(result.value)).toBe(expected)
    }

    expect(fileName(mustParse("/"))).toEqual({ tag: "Nothing" })
    expect(fileName(mustParse("C:/"))).toEqual({ tag: "Nothing" })
    expect(fileName(mustParse("//server/share"))).toEqual({ tag: "Nothing" })
    expect(fileName(mustParse("/a/b/"))).toEqual({ tag: "Just", value: "b" })
    expect(fileName(mustParse("C:/a/app.tar.gz"))).toEqual({
      tag: "Just",
      value: "app.tar.gz",
    })

    expect(extension(mustParse("/"))).toEqual({ tag: "Nothing" })
    expect(extension(mustParse(".gitignore"))).toEqual({ tag: "Nothing" })
    expect(extension(mustParse("/dir.d/.gitignore"))).toEqual({
      tag: "Nothing",
    })
    expect(extension(mustParse("file."))).toEqual({ tag: "Nothing" })
    expect(extension(mustParse("/dir.d/file"))).toEqual({ tag: "Nothing" })
    expect(extension(mustParse("/dir/app.tar.gz"))).toEqual({
      tag: "Just",
      value: "gz",
    })
  })
})

test("a relative path never normalizes to a drive", () => {
  for (const [input, expected] of [
    ["./C:/a", "./C:/a"],
    ["./a:b", "./a:b"],
    ["x/.././/C:/a/", "./C:/a"],
    ["../C:/a", "../C:/a"],
    ["./1:b", "1:b"],
    ["C:/./a", "C:/a"],
  ] as const) {
    const path = parse(input)
    if (path.tag !== "Right") throw new Error(input)
    const normalized = normalize(path.value)
    expect(render(normalized)).toBe(expected)
    expect(render(normalize(normalized))).toBe(expected)
    expect(parse(expected).tag).toBe("Right")
  }
})

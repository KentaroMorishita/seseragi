import { describe, expect, test } from "bun:test"
import { createInstant } from "../src/clock-value"
import {
  childProcessErrorEq,
  directoryEntryEq,
  executableEq,
  fileMetadataEq,
  fileSystemErrorEq,
  fileTextErrorEq,
  instantEq,
  pathEq,
} from "../src/equality"
import { normalize, type Path, parse } from "../src/path"
import { Just, Nothing } from "../src/sum"

const at = (text: string): Path => {
  const parsed = parse(text)
  if (parsed.tag === "Left") throw new Error(text)
  return parsed.value
}

const failure = (target: string, other?: string) =>
  Object.freeze({
    operation: { tag: "MovePath" },
    path: at(target),
    otherPath: other === undefined ? Nothing : Just(at(other)),
    kind: { tag: "FileNotFound" },
  })

describe("Eq of Path and Instant", () => {
  test("a Path compares its text without normalizing", () => {
    expect(pathEq.eq(at("a/b"))(at("a/b"))).toBe(true)
    expect(pathEq.eq(at("a/./b"))(at("a/b"))).toBe(false)
    expect(pathEq.eq(normalize(at("a/./b")))(at("a/b"))).toBe(true)
  })

  test("an Instant compares its nanoseconds", () => {
    expect(instantEq.eq(createInstant(-1n))(createInstant(-1n))).toBe(true)
    expect(instantEq.eq(createInstant(0n))(createInstant(1n))).toBe(false)
  })
})

describe("Eq of the structs and errors that hold them", () => {
  test("FileSystemError compares the paths and the other fields", () => {
    expect(fileSystemErrorEq.eq(failure("a", "b"))(failure("a", "b"))).toBe(
      true
    )
    expect(fileSystemErrorEq.eq(failure("a", "b"))(failure("a", "c"))).toBe(
      false
    )
    expect(fileSystemErrorEq.eq(failure("a"))(failure("a", "b"))).toBe(false)
  })

  test("FileMetadata compares the instants", () => {
    const metadata = (modified: bigint) => ({
      fileType: { tag: "RegularFile" },
      sizeBytes: 3,
      modified: Just(createInstant(modified)),
      created: Nothing,
    })
    expect(fileMetadataEq.eq(metadata(5n))(metadata(5n))).toBe(true)
    expect(fileMetadataEq.eq(metadata(5n))(metadata(6n))).toBe(false)
  })

  test("DirectoryEntry and FileTextError compare the nested path", () => {
    const entry = (target: string) => ({
      name: "a",
      path: at(target),
      fileType: Just({ tag: "RegularFile" }),
    })
    expect(directoryEntryEq.eq(entry("d/a"))(entry("d/a"))).toBe(true)
    expect(directoryEntryEq.eq(entry("d/a"))(entry("e/a"))).toBe(false)
    const access = (target: string) => ({
      tag: "FileAccessFailure",
      value: failure(target),
    })
    expect(fileTextErrorEq.eq(access("a"))(access("a"))).toBe(true)
    expect(fileTextErrorEq.eq(access("a"))(access("b"))).toBe(false)
    const utf8 = {
      tag: "FileUtf8Failure",
      value: { tag: "InvalidUtf8", value: { offset: 1 } },
    }
    expect(fileTextErrorEq.eq(utf8)(utf8)).toBe(true)
    expect(fileTextErrorEq.eq(utf8)(access("a"))).toBe(false)
  })

  test("ChildProcessError compares only the declared fields", () => {
    const executable = (target: string) => ({
      tag: "ExecutablePath",
      value: at(target),
    })
    expect(executableEq.eq(executable("bin/a"))(executable("bin/a"))).toBe(true)
    expect(
      executableEq.eq(executable("bin/a"))({
        tag: "SearchPath",
        value: "bin/a",
      })
    ).toBe(false)
    const spawn = (target: string, extra: number) => ({
      tag: "ChildSpawnFailed",
      value: { executable: executable(target), detail: "x", extra },
    })
    expect(childProcessErrorEq.eq(spawn("bin/a", 1))(spawn("bin/a", 2))).toBe(
      true
    )
    expect(childProcessErrorEq.eq(spawn("bin/a", 1))(spawn("bin/b", 1))).toBe(
      false
    )
    const signal = (tag: string) => ({
      tag: "UnsupportedChildSignal",
      value: { tag },
    })
    expect(childProcessErrorEq.eq(signal("Hangup"))(signal("Hangup"))).toBe(
      true
    )
    expect(childProcessErrorEq.eq(signal("Hangup"))(signal("Quit"))).toBe(false)
  })
})

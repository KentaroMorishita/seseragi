import { expect, test } from "bun:test"
import { mkdtemp, rm, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join } from "node:path"
import {
  type FileSystemHost,
  withWindowsErrors,
} from "../../providers/filesystem"

test("a missing file is told from a path below a file and an impossible name", async () => {
  const directory = await mkdtemp(join(tmpdir(), "seseragi-windows-errors-"))
  try {
    await writeFile(join(directory, "file"), "")
    const refuse = (code: string) => async () => {
      throw Object.assign(new Error(code), { code })
    }
    const host = (code: string) =>
      withWindowsErrors({
        removeFile: refuse(code),
        move: refuse(code),
        createDirectory: refuse(code),
        removeDirectory: refuse(code),
      } as unknown as Required<FileSystemHost>)
    const remove = (name: string, code = "ENOENT") =>
      host(code).removeFile(join(directory, name))
    await expect(remove("file/child")).rejects.toMatchObject({
      code: "ENOTDIR",
    })
    await expect(remove("file/child/deep")).rejects.toMatchObject({
      code: "ENOTDIR",
    })
    for (const name of ["missing", "missing/child"]) {
      await expect(remove(name)).rejects.toMatchObject({ code: "ENOENT" })
    }
    for (const name of ["a".repeat(300), "a?b"]) {
      await expect(remove(name)).rejects.toMatchObject({ code: "EINVAL" })
    }
    // The `?` of a device prefix is no part of a name.
    for (const prefix of ["//?/", "\\\\?\\", "//./"]) {
      const removeAt = (path: string) =>
        host("ENOENT").removeFile(`${prefix}${path}`)
      await expect(removeAt("C:/missing")).rejects.toMatchObject({
        code: "ENOENT",
      })
      await expect(removeAt("C:/a?b")).rejects.toMatchObject({
        code: "EINVAL",
      })
    }
    await expect(remove("file/child", "EPERM")).rejects.toMatchObject({
      code: "EPERM",
    })
    await expect(
      host("EEXIST").createDirectory(join(directory, "file/child"), true)
    ).rejects.toMatchObject({ code: "ENOTDIR" })
    await expect(
      host("ENOENT").removeDirectory(join(directory, "file"))
    ).rejects.toMatchObject({ code: "ENOTDIR" })
    await expect(
      host("EINVAL").move(
        join(directory, "file/child"),
        join(directory, "file")
      )
    ).rejects.toMatchObject({ code: "ENOTDIR" })
    await expect(
      host("EEXIST").move(
        join(directory, "file"),
        join(directory, "file/child")
      )
    ).rejects.toMatchObject({ code: "EEXIST" })
    await expect(
      host("ENOENT").move(join(directory, "file/child"), "missing")
    ).rejects.toMatchObject({ code: "ENOTDIR" })
  } finally {
    await rm(directory, { recursive: true })
  }
})

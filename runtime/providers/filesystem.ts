import { randomUUID } from "node:crypto"
import {
  access,
  lstat,
  mkdir,
  mkdtemp,
  open,
  opendir,
  readdir,
  readlink,
  realpath,
  rename,
  rm,
  rmdir,
  stat,
  unlink,
  writeFile,
} from "node:fs/promises"
import { tmpdir } from "node:os"
import { basename, dirname, isAbsolute, join } from "node:path"
import nodeProcess from "node:process"
import {
  type ProviderResult,
  providerRuntimeAbi,
} from "@seseragi/runtime/provider"
import {
  defineProviderPackage,
  type ProviderPackageEntry,
  type ProviderRuntimeTarget,
} from "@seseragi/runtime/provider-package"

export type HostFileHandle = Readonly<{
  read: (
    buffer: Uint8Array,
    offset: number,
    length: number,
    position: null
  ) => Promise<Readonly<{ bytesRead: number }>>
  write?: (
    buffer: Uint8Array,
    offset?: number,
    length?: number,
    position?: null
  ) => Promise<Readonly<{ bytesWritten: number }>>
  sync?: () => Promise<void>
  close: () => Promise<void>
}>

export type HostDirectoryHandle = Readonly<{
  read: () => Promise<HostDirectoryEntry | null>
  close: () => Promise<void>
}>

export type HostDirectoryEntry = Readonly<{
  name: string
  isFile: () => boolean
  isDirectory: () => boolean
  isSymbolicLink: () => boolean
}>

export type FileSystemHost = Readonly<{
  openRead: (path: string) => Promise<HostFileHandle>
  openWrite?: (path: string, mode: WriteMode) => Promise<HostFileHandle>
  openDirectory?: (path: string) => Promise<HostDirectoryHandle>
  access?: (path: string) => Promise<void>
  metadata?: (path: string, symlink: boolean) => Promise<Metadata>
  canonicalize?: (path: string) => Promise<string>
  createDirectory?: (path: string, recursive: boolean) => Promise<void>
  removeFile?: (path: string) => Promise<void>
  removeDirectory?: (path: string) => Promise<void>
  move?: (destination: string, source: string) => Promise<void>
  writeAtomic?: (content: Uint8Array, path: string) => Promise<void>
  createTemporary?: (
    prefix: string,
    kind: TemporaryKind
  ) => Promise<TemporaryResource>
  cleanupTemporary?: (resource: TemporaryResource) => Promise<void>
}>

type WriteMode = "replace" | "create-new" | "append"
type TemporaryKind = "directory" | "file"
type FileOperation =
  | "openRead"
  | "read"
  | "openWrite"
  | "write"
  | "flush"
  | "close"
  | "openDirectory"
  | "readDirectory"
  | "closeDirectory"
  | "exists"
  | "metadata"
  | "symlinkMetadata"
  | "canonicalize"
  | "createDirectory"
  | "createDirectories"
  | "removeFile"
  | "removeDirectory"
  | "move"
  | "writeAtomic"
  | "createTemporary"
  | "temporaryPath"
  | "cleanupTemporary"

type Metadata = Readonly<{
  fileType: "regular-file" | "directory" | "symbolic-link" | "other"
  sizeBytes: number
  modifiedNanoseconds: string | null
  createdNanoseconds: string | null
}>

type TemporaryResource = Readonly<{
  path: string
  cleanupRoot: string
  identity: Readonly<{ device: number; inode: number }>
}>

type FileToken = {
  readonly kind: "file"
  readonly handle: HostFileHandle
  closeCompletion?: Promise<void>
}

type DirectoryToken = {
  readonly kind: "directory"
  readonly path: string
  readonly handle: HostDirectoryHandle
  closeCompletion?: Promise<void>
}

type TemporaryToken = {
  readonly kind: "temporary"
  readonly resource: TemporaryResource
  cleanupCompletion?: Promise<void>
}

const systemHost: Required<FileSystemHost> = Object.freeze({
  openRead: async (path) => open(path, "r"),
  openWrite: async (path, mode) => {
    const flag = mode === "replace" ? "w" : mode === "create-new" ? "wx" : "a"
    const file = await open(path, flag)
    return {
      read: file.read.bind(file),
      write: file.write.bind(file),
      // `write` already gave the bytes to the operating system. Waiting for
      // the disk takes milliseconds, and `std/fs` promises it only for
      // `writeAtomic` (spec 10).
      sync: async () => {},
      close: file.close.bind(file),
    }
  },
  openDirectory: async (path) => opendir(path),
  access,
  metadata: async (path, symlink) =>
    metadataOf(
      await (symlink
        ? lstat(path, { bigint: true })
        : stat(path, { bigint: true }))
    ),
  canonicalize: resolvePath,
  createDirectory: (path, recursive) =>
    recursive ? createDirectories(path) : mkdir(path),
  removeFile,
  removeDirectory: rmdir,
  move: async (destination, source) => {
    await rejectExisting(destination)
    await rename(source, destination)
  },
  writeAtomic: atomicWrite,
  createTemporary,
  cleanupTemporary,
})

const liveHost =
  nodeProcess.platform === "win32" ? withWindowsErrors(systemHost) : systemHost

/**
 * Windows reports `file/child`, a name that no file can have, a file in place
 * of a directory, and a missing file alike. Tells them apart as the other
 * systems do.
 */
export function withWindowsErrors(
  host: Required<FileSystemHost>
): Required<FileSystemHost> {
  const explain = async <T>(
    result: Promise<T>,
    ...paths: readonly string[]
  ): Promise<T> => {
    try {
      return await result
    } catch (cause) {
      const code = errorCode(cause)
      if (code !== "ENOENT" && code !== "EINVAL" && code !== "EEXIST")
        throw cause
      if (code === "ENOENT" && paths.some(hasImpossibleName))
        throw hostError("EINVAL", "invalid file name")
      // Creating the parents of `file/child` finds `file`. A move puts its
      // destination first, and only that can exist already.
      for (const path of code === "EEXIST" ? paths.slice(0, 1) : paths) {
        if (await isBelowFile(path))
          throw hostError("ENOTDIR", "not a directory")
      }
      throw cause
    }
  }
  return Object.freeze({
    openRead: (path) => explain(host.openRead(path), path),
    openWrite: (path, mode) => explain(host.openWrite(path, mode), path),
    openDirectory: (path) => explain(host.openDirectory(path), path),
    access: (path) => explain(host.access(path), path),
    metadata: (path, symlink) => explain(host.metadata(path, symlink), path),
    canonicalize: (path) => explain(host.canonicalize(path), path),
    createDirectory: (path, recursive) =>
      explain(host.createDirectory(path, recursive), path),
    removeFile: (path) => explain(host.removeFile(path), path),
    removeDirectory: (path) =>
      explain(
        host.removeDirectory(path).catch(async (cause) => {
          const entry = await lstat(path).catch(() => undefined)
          if (errorCode(cause) === "ENOENT" && entry?.isFile())
            throw hostError("ENOTDIR", "not a directory")
          throw cause
        }),
        path
      ),
    move: (destination, source) =>
      explain(host.move(destination, source), destination, source),
    writeAtomic: (content, path) =>
      explain(host.writeAtomic(content, path), path),
    createTemporary: (prefix, kind) =>
      explain(host.createTemporary(prefix, kind), prefix),
    cleanupTemporary: host.cleanupTemporary,
  })
}

function hasImpossibleName(path: string): boolean {
  return path
    .replace(/^[\\/]{2}[?.][\\/]/, "") // `//?/` and `//./` name no file
    .split(/[\\/]/)
    .some((name) => name.length > 255 || /[<>"|?*]/.test(name))
}

/** Whether the path goes through something that is not a directory. */
async function isBelowFile(path: string): Promise<boolean> {
  for (let child = path; ; ) {
    const parent = dirname(child)
    if (parent === child) return false
    const entry = await stat(parent).catch(() => undefined)
    if (entry !== undefined) return !entry.isDirectory()
    child = parent
  }
}

/**
 * Bun opens a path to resolve it, so it refuses one that exists but cannot be
 * read. The name of such a path is then resolved from its directory.
 */
async function resolvePath(path: string, links = 0): Promise<string> {
  try {
    // The realpath of Node drops a trailing slash or `file/..` on macOS before
    // it looks whether that name is a directory.
    await stat(path)
    return await realpath(path)
  } catch (cause) {
    const name = basename(path)
    if (
      (cause as NodeJS.ErrnoException).code !== "EACCES" ||
      [".", "..", ""].includes(name) ||
      path.endsWith("/") ||
      links > 40
    ) {
      throw cause
    }
    const entry = await lstat(path)
    const parent = await resolvePath(dirname(path), links)
    if (!entry.isSymbolicLink()) return join(parent, name)
    const target = await readlink(path)
    // Not normalized: a `..` in the target may follow another link.
    return resolvePath(
      isAbsolute(target) ? target : `${parent}/${target}`,
      links + 1
    )
  }
}

export function createFileSystemProvider(
  provider: string,
  target: ProviderRuntimeTarget,
  host: FileSystemHost = liveHost
): ProviderPackageEntry {
  const selected = Object.freeze({ ...liveHost, ...host })
  const files = new Set<FileToken>()
  const directories = new Set<DirectoryToken>()
  const temporaries = new Set<TemporaryToken>()

  return defineProviderPackage({
    abi: providerRuntimeAbi,
    provider,
    service: "std/fs::FileSystem",
    targets: [target],
    operations: {
      async openRead(value) {
        try {
          const path = pathRequest(value)
          const token: FileToken = {
            kind: "file",
            handle: await selected.openRead(path),
          }
          files.add(token)
          return success(token)
        } catch (cause) {
          return failure("openRead", cause)
        }
      },
      async read(value) {
        try {
          const request = dataRecord(value, ["handle", "limit"])
          const token = owned(request.handle, files, "file")
          const limit = positiveInt(request.limit, "filesystem read limit")
          ensureOpen(token.closeCompletion)
          const buffer = new Uint8Array(limit)
          const { bytesRead } = await token.handle.read(buffer, 0, limit, null)
          return success(new Uint8Array(buffer.subarray(0, bytesRead)))
        } catch (cause) {
          return failure("read", cause)
        }
      },
      async openWrite(value) {
        try {
          const request = dataRecord(value, ["mode", "path"])
          const path = stringField(request.path, "filesystem path")
          const mode = writeMode(request.mode)
          const token: FileToken = {
            kind: "file",
            handle: await selected.openWrite(path, mode),
          }
          files.add(token)
          return success(token)
        } catch (cause) {
          return failure("openWrite", cause)
        }
      },
      async write(value) {
        try {
          const request = dataRecord(value, ["content", "handle"])
          const token = owned(request.handle, files, "file")
          ensureOpen(token.closeCompletion)
          if (!(request.content instanceof Uint8Array)) {
            throw new TypeError("filesystem content must be Bytes")
          }
          if (token.handle.write === undefined) throw unsupported("write")
          let offset = 0
          while (offset < request.content.length) {
            const { bytesWritten } = await token.handle.write(
              request.content,
              offset,
              request.content.length - offset,
              null
            )
            if (bytesWritten <= 0)
              throw new Error("filesystem write made no progress")
            offset += bytesWritten
          }
          return success(undefined)
        } catch (cause) {
          return failure("write", cause)
        }
      },
      async flush(value) {
        try {
          const token = owned(value, files, "file")
          ensureOpen(token.closeCompletion)
          if (token.handle.sync === undefined) throw unsupported("flush")
          await token.handle.sync()
          return success(undefined)
        } catch (cause) {
          return failure("flush", cause)
        }
      },
      async close(value) {
        try {
          await closeFile(owned(value, files, "file"))
          return success(undefined)
        } catch (cause) {
          return failure("close", cause)
        }
      },
      async openDirectory(value) {
        try {
          const path = pathRequest(value)
          const token: DirectoryToken = {
            kind: "directory",
            path,
            handle: await selected.openDirectory(path),
          }
          directories.add(token)
          return success(token)
        } catch (cause) {
          return failure("openDirectory", cause)
        }
      },
      async readDirectory(value) {
        try {
          const token = owned(value, directories, "directory")
          ensureOpen(token.closeCompletion)
          const entry = await token.handle.read()
          return success(
            entry === null
              ? { tag: "done", value: null }
              : {
                  tag: "entry",
                  value: {
                    name: entry.name,
                    path: await listedPath(token.path, entry.name),
                    fileType: directoryEntryType(entry),
                  },
                }
          )
        } catch (cause) {
          return failure("readDirectory", cause)
        }
      },
      async closeDirectory(value) {
        try {
          await closeDirectory(owned(value, directories, "directory"))
          return success(undefined)
        } catch (cause) {
          return failure("closeDirectory", cause)
        }
      },
      async exists(value) {
        try {
          await selected.access(stringField(value, "filesystem path"))
          return success(true)
        } catch (cause) {
          return errorCode(cause) === "ENOENT"
            ? success(false)
            : failure("exists", cause)
        }
      },
      async metadata(value) {
        return metadataOperation("metadata", value, false, selected)
      },
      async symlinkMetadata(value) {
        return metadataOperation("symlinkMetadata", value, true, selected)
      },
      async canonicalize(value) {
        try {
          const path = stringField(value, "filesystem path")
          return success(
            await canonicalPath(path, await selected.canonicalize(path))
          )
        } catch (cause) {
          return failure("canonicalize", cause)
        }
      },
      async createDirectory(value) {
        return directoryMutation("createDirectory", value, false, selected)
      },
      async createDirectories(value) {
        return directoryMutation("createDirectories", value, true, selected)
      },
      async removeFile(value) {
        try {
          await selected.removeFile(stringField(value, "filesystem path"))
          return success(undefined)
        } catch (cause) {
          return failure("removeFile", cause)
        }
      },
      async removeDirectory(value) {
        try {
          await selected.removeDirectory(stringField(value, "filesystem path"))
          return success(undefined)
        } catch (cause) {
          return failure("removeDirectory", cause)
        }
      },
      async move(value) {
        try {
          const request = dataRecord(value, ["destination", "source"])
          const destination = stringField(
            request.destination,
            "move destination"
          )
          const source = stringField(request.source, "move source")
          for (const { resource } of temporaries) {
            if (
              (await namesEntry(source, resource.path)) ||
              (await namesEntry(destination, resource.path))
            ) {
              throw permissionDenied("active temporary root cannot be moved")
            }
          }
          await selected.move(destination, source)
          return success(undefined)
        } catch (cause) {
          return failure("move", cause)
        }
      },
      async writeAtomic(value) {
        try {
          const request = dataRecord(value, ["content", "path"])
          if (!(request.content instanceof Uint8Array)) {
            throw new TypeError("atomic content must be Bytes")
          }
          await selected.writeAtomic(
            request.content,
            stringField(request.path, "filesystem path")
          )
          return success(undefined)
        } catch (cause) {
          return failure("writeAtomic", cause)
        }
      },
      async createTemporary(value) {
        try {
          const request = dataRecord(value, ["kind", "prefix"])
          const prefix = stringField(request.prefix, "temporary prefix")
          const kind = temporaryKind(request.kind)
          const token: TemporaryToken = {
            kind: "temporary",
            resource: await selected.createTemporary(prefix, kind),
          }
          temporaries.add(token)
          return success(token)
        } catch (cause) {
          return failure("createTemporary", cause)
        }
      },
      async temporaryPath(value) {
        try {
          const token = owned(value, temporaries, "temporary")
          ensureOpen(token.cleanupCompletion)
          return success(portable(token.resource.path))
        } catch (cause) {
          return failure("temporaryPath", cause)
        }
      },
      async cleanupTemporary(value) {
        try {
          await cleanupToken(
            owned(value, temporaries, "temporary"),
            selected.cleanupTemporary
          )
          return success(undefined)
        } catch (cause) {
          return failure("cleanupTemporary", cause)
        }
      },
    },
    shutdown: async () => {
      for (const token of [...directories].reverse())
        await closeDirectory(token)
      for (const token of [...files].reverse()) await closeFile(token)
      for (const token of [...temporaries].reverse()) {
        await cleanupToken(token, selected.cleanupTemporary)
      }
      directories.clear()
      files.clear()
      temporaries.clear()
    },
  })
}

async function metadataOperation(
  operation: "metadata" | "symlinkMetadata",
  value: unknown,
  symlink: boolean,
  host: Required<FileSystemHost>
): Promise<ProviderResult> {
  try {
    return success(
      await host.metadata(stringField(value, "filesystem path"), symlink)
    )
  } catch (cause) {
    return failure(operation, cause)
  }
}

async function directoryMutation(
  operation: "createDirectory" | "createDirectories",
  value: unknown,
  recursive: boolean,
  host: Required<FileSystemHost>
): Promise<ProviderResult> {
  try {
    await host.createDirectory(stringField(value, "filesystem path"), recursive)
    return success(undefined)
  } catch (cause) {
    return failure(operation, cause)
  }
}

/**
 * Not the recursive `mkdir` of the host: Node and Bun disagree about links that
 * lead nowhere, and both take `missing/../file` for a directory they made.
 */
async function createDirectories(path: string): Promise<void> {
  try {
    await mkdir(path)
    return
  } catch (cause) {
    if (errorCode(cause) !== "ENOENT") return acceptDirectory(path, cause)
    const parent = dirname(path)
    if (parent === path) throw cause
    await createDirectories(parent)
  }
  await mkdir(path).catch((cause) => acceptDirectory(path, cause))
}

async function acceptDirectory(path: string, cause: unknown): Promise<void> {
  const entry = await stat(path).catch(() => undefined)
  if (!entry?.isDirectory()) throw cause
}

/** macOS refuses to unlink a directory as if a permission were missing. */
async function removeFile(path: string): Promise<void> {
  try {
    await unlink(path)
  } catch (cause) {
    if (errorCode(cause) === "EPERM") {
      const entry = await lstat(path).catch(() => undefined)
      if (entry?.isDirectory()) throw hostError("EISDIR", "is a directory")
    }
    throw cause
  }
}

function hostError(code: string, message: string): Error {
  return Object.assign(new Error(message), { code })
}

async function atomicWrite(content: Uint8Array, path: string): Promise<void> {
  // Not `join`, which would drop `link/..` without following the link.
  const temporary = `${dirname(path)}/.seseragi-atomic-${randomUUID()}`
  let created = false
  try {
    await writeFile(temporary, content, { flag: "wx" })
    created = true
    const handle = await open(temporary, "r+")
    try {
      await handle.sync()
    } finally {
      await handle.close()
    }
    await rename(temporary, path)
    created = false
  } finally {
    if (created) await rm(temporary, { force: true }).catch(() => undefined)
  }
}

/**
 * Whether `path` names the entry at `target`, also through `..` or a link to
 * one of its parents. A link to the entry itself is another entry.
 */
async function namesEntry(path: string, target: string): Promise<boolean> {
  if (path === target) return true
  try {
    if ((await lstat(path)).isSymbolicLink()) return false
    return (await realpath(path)) === (await realpath(target))
  } catch {
    return false
  }
}

async function createTemporary(
  prefix: string,
  kind: TemporaryKind
): Promise<TemporaryResource> {
  const base = tmpdir()
  portable(base)
  const cleanupRoot = await mkdtemp(join(base, prefix))
  const path = kind === "directory" ? cleanupRoot : join(cleanupRoot, prefix)
  if (kind === "file") await writeFile(path, new Uint8Array(), { flag: "wx" })
  const details = await lstat(path)
  return Object.freeze({
    path,
    cleanupRoot,
    identity: Object.freeze({ device: details.dev, inode: details.ino }),
  })
}

async function cleanupTemporary(resource: TemporaryResource): Promise<void> {
  try {
    const details = await lstat(resource.path)
    if (
      details.dev !== resource.identity.device ||
      details.ino !== resource.identity.inode
    ) {
      throw permissionDenied("temporary resource identity changed")
    }
  } catch (cause) {
    if (errorCode(cause) !== "ENOENT") throw cause
  }
  await rm(resource.cleanupRoot, { recursive: true, force: true })
}

function closeFile(token: FileToken): Promise<void> {
  token.closeCompletion ??= token.handle.close()
  return token.closeCompletion
}

function closeDirectory(token: DirectoryToken): Promise<void> {
  token.closeCompletion ??= token.handle.close()
  return token.closeCompletion
}

function cleanupToken(
  token: TemporaryToken,
  cleanup: (resource: TemporaryResource) => Promise<void>
): Promise<void> {
  token.cleanupCompletion ??= cleanup(token.resource)
  return token.cleanupCompletion
}

function owned<Token extends object, Kind extends string>(
  value: unknown,
  tokens: Set<Token>,
  kind: Kind
): Token {
  if (
    typeof value !== "object" ||
    value === null ||
    !tokens.has(value as Token)
  ) {
    throw new TypeError(
      `filesystem ${kind} handle is not owned by this provider`
    )
  }
  return value as Token
}

function ensureOpen(completion: Promise<void> | undefined): void {
  if (completion !== undefined) throw resourceClosed()
}

function pathRequest(value: unknown): string {
  return stringField(dataRecord(value, ["path"]).path, "filesystem path")
}

function positiveInt(value: unknown, name: string): number {
  if (
    !Number.isSafeInteger(value) ||
    (value as number) <= 0 ||
    (value as number) > 0x7fff_ffff
  ) {
    throw new RangeError(`${name} is invalid`)
  }
  return value as number
}

function writeMode(value: unknown): WriteMode {
  if (value === "replace" || value === "create-new" || value === "append")
    return value
  throw new TypeError("filesystem write mode is invalid")
}

function temporaryKind(value: unknown): TemporaryKind {
  if (value === "directory" || value === "file") return value
  throw new TypeError("filesystem temporary kind is invalid")
}

// Not `join`, which would drop `link/..` without following the link.
function entryPath(directory: string, name: string): string {
  // A name that reads as a drive keeps the `.` in front.
  if (directory === ".") return /^[A-Za-z]:/.test(name) ? `./${name}` : name
  return directory.endsWith("/")
    ? `${directory}${name}`
    : `${directory}/${name}`
}

function directoryEntryType(
  entry: HostDirectoryEntry
): Metadata["fileType"] | null {
  if (entry.isFile()) return "regular-file"
  if (entry.isDirectory()) return "directory"
  if (entry.isSymbolicLink()) return "symbolic-link"
  return "other"
}

function metadataOf(value: {
  isFile: () => boolean
  isDirectory: () => boolean
  isSymbolicLink: () => boolean
  size: bigint
  mtimeNs: bigint
  birthtimeNs: bigint
}): Metadata {
  return Object.freeze({
    fileType: value.isFile()
      ? "regular-file"
      : value.isDirectory()
        ? "directory"
        : value.isSymbolicLink()
          ? "symbolic-link"
          : "other",
    sizeBytes: Number(value.size),
    modifiedNanoseconds: String(value.mtimeNs),
    createdNanoseconds: String(value.birthtimeNs),
  })
}

async function rejectExisting(path: string): Promise<void> {
  try {
    await lstat(path)
    throw hostError("EEXIST", "destination already exists")
  } catch (cause) {
    if (errorCode(cause) !== "ENOENT") throw cause
  }
}

function success(value: unknown): ProviderResult {
  return { kind: "success", value }
}

function failure(operation: FileOperation, cause: unknown): ProviderResult {
  const error = cause as { code?: unknown; message?: unknown }
  return {
    kind: "failure",
    failure: Object.freeze({
      tag: "FileAccessFailed",
      operation,
      code: typeof error?.code === "string" ? error.code : "FILESYSTEM_ERROR",
      message:
        typeof error?.message === "string"
          ? error.message
          : "filesystem failed",
    }),
  }
}

function resourceClosed(): Error & { code: string } {
  return Object.assign(new Error("filesystem resource is closed"), {
    code: "RESOURCE_CLOSED",
  })
}

function unsupported(operation: string): Error & { code: string } {
  return Object.assign(
    new Error(`filesystem host does not support ${operation}`),
    {
      code: "ENOSYS",
    }
  )
}

function permissionDenied(message: string): Error & { code: string } {
  return Object.assign(new Error(message), { code: "EPERM" })
}

function errorCode(value: unknown): string | undefined {
  return (value as { code?: unknown })?.code as string | undefined
}

// Only Windows separates segments with `\`. Elsewhere it belongs to a name,
// and no `Path` can name such a file.
function portable(path: string): string {
  if (nodeProcess.platform === "win32") return path.replaceAll("\\", "/")
  if (path.includes("\\")) throw unportable()
  return path
}

// The host decodes a name that is not UTF-8 with replacement characters. The
// result names no file, or another one. A directory never holds one name twice,
// so a repeated name means that one of them was decoded so.
async function listedPath(directory: string, name: string): Promise<string> {
  const path = portable(entryPath(directory, name))
  if (name.includes("\uFFFD")) {
    const same = (await readdir(directory)).filter((other) => other === name)
    if (same.length > 1 || !(await names(path))) throw unportable()
  }
  return path
}

async function canonicalPath(path: string, resolved: string): Promise<string> {
  const result = portable(resolved)
  if (resolved.includes("\uFFFD") && !(await names(resolved, path))) {
    throw unportable()
  }
  return result
}

/** Whether the path names something: with `source`, the same thing as it. */
async function names(path: string, source?: string): Promise<boolean> {
  try {
    const found = await lstat(path, { bigint: true })
    if (source === undefined) return true
    const expected = await stat(source, { bigint: true })
    return found.dev === expected.dev && found.ino === expected.ino
  } catch (cause) {
    if (errorCode(cause) === "ENOENT") return false
    throw cause
  }
}

function unportable(): Error & { code: string } {
  return Object.assign(new Error("the host path cannot be a Path"), {
    code: "EINVAL",
  })
}

function stringField(value: unknown, name: string): string {
  if (typeof value !== "string") throw new TypeError(`${name} must be a string`)
  return value
}

function dataRecord(
  value: unknown,
  keys: ReadonlyArray<string>
): Record<string, unknown> {
  if (
    typeof value !== "object" ||
    value === null ||
    ![Object.prototype, null].includes(Object.getPrototypeOf(value))
  ) {
    throw new TypeError("filesystem provider input must be a plain record")
  }
  const actual = Reflect.ownKeys(value)
  if (
    actual.length !== keys.length ||
    actual.some((key) => typeof key !== "string" || !keys.includes(key))
  ) {
    throw new TypeError("filesystem provider input shape is invalid")
  }
  const record: Record<string, unknown> = {}
  for (const key of keys) {
    const descriptor = Object.getOwnPropertyDescriptor(value, key)
    if (descriptor === undefined || !("value" in descriptor)) {
      throw new TypeError("filesystem provider input must use data fields")
    }
    record[key] = descriptor.value
  }
  return record
}

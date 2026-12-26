import {
  createWorkspace,
  hasWorkspaceDrivePrefix,
  type WorkspaceSeed,
  type WorkspaceState,
  workspaceFilePath,
  workspaceSourceIdentity,
  workspaceSourcePath,
} from "./model"

export const workspacePersistenceSchema = 1
export const workspacePersistenceKey = "seseragi.playground.workspace.schema-1"

export type WorkspaceStorage = Pick<
  Storage,
  "getItem" | "setItem" | "removeItem"
>

export type PersistableSample = Readonly<{
  id: string
  workspaceHash: string
}>

export type WorkspaceRestore =
  | Readonly<{ status: "empty" }>
  | Readonly<{
      status: "restored"
      renamedRoots?: readonly string[]
      sampleId: string
      workspace: WorkspaceState
      stdin: string
      applicationId?: string
    }>
  | Readonly<{ status: "recovered"; diagnostic: string }>

export type WorkspacePersistenceResult =
  | Readonly<{ status: "saved" }>
  | Readonly<{ status: "failure"; diagnostic: string }>

type JsonObject = Record<string, unknown>

export function restoreWorkspace(
  storage: WorkspaceStorage,
  samples: readonly PersistableSample[],
  key = workspacePersistenceKey
): WorkspaceRestore {
  let raw: string | null
  try {
    raw = storage.getItem(key)
  } catch {
    return {
      status: "recovered",
      diagnostic:
        "Local workspaceを読み込めませんでした。初期sampleで開始します。",
    }
  }
  if (raw === null) return { status: "empty" }

  try {
    const persisted = expectObject(JSON.parse(raw), "persisted workspace")
    if (persisted.schema !== workspacePersistenceSchema) {
      throw new Error("workspace schema is incompatible")
    }
    const sampleId = expectString(persisted.sampleId, "sampleId")
    const sample = samples.find(({ id }) => id === sampleId)
    if (sample === undefined) throw new Error("sample is no longer available")
    if (
      expectString(persisted.sampleHash, "sampleHash") !== sample.workspaceHash
    ) {
      throw new Error("sample has changed")
    }
    const seed = parseWorkspaceSeed(persisted.workspace, "workspace")
    const { workspace, renamedRoots } = restoreWorkspacePaths(seed)
    return {
      status: "restored",
      sampleId,
      workspace,
      ...(renamedRoots.length ? { renamedRoots } : {}),
      stdin: expectString(persisted.stdin, "stdin"),
      ...(typeof persisted.applicationId === "string" &&
      /^[a-zA-Z0-9-]{1,80}$/.test(persisted.applicationId)
        ? { applicationId: persisted.applicationId }
        : {}),
    }
  } catch {
    try {
      storage.removeItem(key)
    } catch {
      /* Storage may be unavailable. */
    }
    return {
      status: "recovered",
      diagnostic:
        "保存されていたworkspaceは古いか破損していたため、初期sampleへ安全に戻しました。",
    }
  }
}

// Older versions accepted drive prefixes. Move each affected subtree as a
// unit before validation so one obsolete name cannot discard unrelated edits.
function restoreWorkspacePaths(seed: WorkspaceSeed) {
  const rootOf = (path: string) => path.normalize("NFC").split("/", 1)[0]!
  const roots = new Set([
    ...seed.files.map(({ path }) => rootOf(path)),
    ...(seed.folders ?? []).map(rootOf),
  ])
  const moves = new Map<string, string>()
  for (const root of roots) {
    if (!hasWorkspaceDrivePrefix(root)) continue
    let target = `_${root}`
    while (roots.has(target)) target = `_${target}`
    moves.set(root, target)
    roots.add(target)
  }
  if (!moves.size) return { workspace: createWorkspace(seed), renamedRoots: [] }

  const move = (path: string) => {
    const root = rootOf(path)
    const target = moves.get(root)
    return target === undefined
      ? path
      : target + path.normalize("NFC").slice(root.length)
  }
  const workspace = createWorkspace({
    ...seed,
    generatedBindings: undefined,
    files: seed.files.map((file) => ({ ...file, path: move(file.path) })),
    folders: seed.folders?.map(move),
    entryFile: seed.entryFile === undefined ? undefined : move(seed.entryFile),
    packageEntryFile:
      seed.packageEntryFile === undefined
        ? undefined
        : move(seed.packageEntryFile),
    activeFile:
      seed.activeFile === undefined ? undefined : move(seed.activeFile),
    openFiles: seed.openFiles?.map(move),
    dirtyFiles: seed.dirtyFiles?.map(move),
    expandedFolders: seed.expandedFolders?.map(move),
  })
  return {
    workspace,
    renamedRoots: Array.from(moves, ([from, to]) => `${from} → ${to}`),
  }
}

export function persistWorkspace(
  storage: WorkspaceStorage,
  sample: PersistableSample,
  workspace: WorkspaceState,
  stdin: string,
  options: Readonly<{ key?: string; applicationId?: string }> = {}
): WorkspacePersistenceResult {
  try {
    storage.setItem(
      options.key ?? workspacePersistenceKey,
      JSON.stringify({
        schema: workspacePersistenceSchema,
        sampleId: sample.id,
        sampleHash: sample.workspaceHash,
        workspace: workspaceSeed(workspace),
        stdin,
        ...(options.applicationId === undefined
          ? {}
          : { applicationId: options.applicationId }),
      })
    )
    return { status: "saved" }
  } catch {
    return {
      status: "failure",
      diagnostic:
        "Local workspaceを保存できませんでした。ブラウザの保存容量を確認してください。このtabを閉じるまでは編集を続けられます。",
    }
  }
}

export function confirmDirtyWorkspaceSwitch(
  workspace: WorkspaceState,
  nextSampleTitle: string,
  confirm: (message: string) => boolean
): boolean {
  if (workspace.dirtyFiles.length === 0) return true
  const files = workspace.dirtyFiles.join(", ")
  return confirm(
    `workspaceに未保存の変更があります (${files})。` +
      `${nextSampleTitle}へ切り替えると、このworkspaceの変更は破棄されます。続けますか？`
  )
}

function workspaceSeed(workspace: WorkspaceState): WorkspaceSeed {
  return {
    ...(workspace.generatedBindings === undefined
      ? {}
      : { generatedBindings: workspace.generatedBindings }),
    files: workspace.files,
    folders: workspace.folders,
    ...(workspace.entryFile === undefined
      ? {}
      : { entryFile: workspace.entryFile }),
    ...(workspace.packageManifest === undefined
      ? {}
      : {
          packageManifest: workspace.packageManifest,
          packageEntryFile: workspace.packageEntryFile,
        }),
    ...(workspace.activeFile === undefined
      ? {}
      : { activeFile: workspace.activeFile }),
    openFiles: workspace.openFiles,
    dirtyFiles: workspace.dirtyFiles,
    expandedFolders: workspace.expandedFolders,
    explorer: workspace.explorer,
  }
}

function parseWorkspaceSeed(value: unknown, context: string): WorkspaceSeed {
  const workspace = expectObject(value, context)
  const filesValue = workspace.files
  if (!Array.isArray(filesValue)) throw new Error(`${context}.files is invalid`)
  const files = filesValue.map((value, index) => {
    const file = expectObject(value, `${context}.files[${index}]`)
    return {
      path: expectString(file.path, `${context}.files[${index}].path`),
      source: expectString(file.source, `${context}.files[${index}].source`),
    }
  })
  const explorer = expectObject(workspace.explorer, `${context}.explorer`)
  return {
    files,
    ...(workspace.generatedBindings === undefined
      ? {}
      : {
          generatedBindings: parseGeneratedBindings(
            workspace.generatedBindings,
            context
          ),
        }),
    folders: expectStrings(workspace.folders, `${context}.folders`),
    ...optionalStringProperty(workspace, "entryFile", context),
    ...optionalStringProperty(workspace, "packageManifest", context),
    ...optionalStringProperty(workspace, "packageEntryFile", context),
    ...optionalStringProperty(workspace, "activeFile", context),
    openFiles: expectStrings(workspace.openFiles, `${context}.openFiles`),
    dirtyFiles: expectStrings(workspace.dirtyFiles, `${context}.dirtyFiles`),
    expandedFolders: expectStrings(
      workspace.expandedFolders,
      `${context}.expandedFolders`
    ),
    explorer: {
      visible: expectBoolean(explorer.visible, `${context}.explorer.visible`),
      width: expectNumber(explorer.width, `${context}.explorer.width`),
    },
  }
}

function parseGeneratedBindings(value: unknown, context: string) {
  try {
    const snapshot = expectObject(value, `${context}.generatedBindings`)
    if (!Array.isArray(snapshot.files))
      throw new Error(`${context}.generatedBindings.files is invalid`)
    return {
      inputRevision: expectString(
        snapshot.inputRevision,
        `${context}.generatedBindings.inputRevision`
      ),
      ...(snapshot.artifacts === undefined
        ? {}
        : {
            artifacts: (() => {
              if (!Array.isArray(snapshot.artifacts))
                throw new Error("generated artifacts must be an array")
              return snapshot.artifacts.map((value, index) => {
                const artifact = expectObject(
                  value,
                  `${context}.generatedBindings.artifacts[${index}]`
                )
                return {
                  path: workspaceFilePath(
                    expectString(artifact.path, "generated artifact path")
                  ),
                  source: expectString(
                    artifact.source,
                    "generated artifact source"
                  ),
                }
              })
            })(),
          }),
      files: snapshot.files.map((value, index) => {
        const file = expectObject(
          value,
          `${context}.generatedBindings.files[${index}]`
        )
        return {
          module: workspaceSourceIdentity(
            `${expectString(file.module, "generated module")}.ssrg`
          ).module,
          path: workspaceSourcePath(expectString(file.path, "generated path")),
          source: expectString(file.source, "generated source"),
        }
      }),
    }
  } catch {
    // Derived artifacts are disposable; malformed caches must not discard user files.
    return undefined
  }
}

function optionalStringProperty(
  value: JsonObject,
  key: "entryFile" | "activeFile" | "packageManifest" | "packageEntryFile",
  context: string
): Partial<
  Pick<
    WorkspaceSeed,
    "entryFile" | "activeFile" | "packageManifest" | "packageEntryFile"
  >
> {
  const candidate = value[key]
  return candidate === undefined
    ? {}
    : { [key]: expectString(candidate, `${context}.${key}`) }
}

function expectObject(value: unknown, context: string): JsonObject {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    throw new Error(`${context} must be an object`)
  }
  return value as JsonObject
}

function expectString(value: unknown, context: string): string {
  if (typeof value !== "string") throw new Error(`${context} must be a string`)
  return value
}

function expectStrings(value: unknown, context: string): string[] {
  if (!Array.isArray(value)) throw new Error(`${context} must be an array`)
  return value.map((item, index) => expectString(item, `${context}[${index}]`))
}

function expectBoolean(value: unknown, context: string): boolean {
  if (typeof value !== "boolean")
    throw new Error(`${context} must be a boolean`)
  return value
}

function expectNumber(value: unknown, context: string): number {
  if (typeof value !== "number" || !Number.isFinite(value)) {
    throw new Error(`${context} must be a finite number`)
  }
  return value
}

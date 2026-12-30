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
  /** What the sample opens with. Without it, saved data counts as edited. */
  workspace?: WorkspaceSeed
  stdin?: string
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
  | Readonly<{
      status: "recovered"
      diagnostic: string
      /**
       * Saved data that could not be read. It is either moved to its own slot
       * (`kept`), or still in the workspace slot (`held`) because the move
       * failed. While it is held, saving would overwrite it.
       */
      unreadable?: Readonly<{ raw: string; state: "kept" | "held" }>
    }>

export type WorkspacePersistenceResult =
  | Readonly<{ status: "saved" }>
  | Readonly<{ status: "failure"; diagnostic: string }>

type JsonObject = Record<string, unknown>

export const blankWorkspaceOrigin: PersistableSample = {
  id: "playground-blank",
  workspaceHash: "workspace:blank-v1",
}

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
    const sampleHash = expectString(persisted.sampleHash, "sampleHash")
    const sample = samples.find(({ id }) => id === sampleId)
    const application =
      typeof persisted.applicationId === "string" &&
      /^[a-zA-Z0-9-]{1,80}$/.test(persisted.applicationId)
        ? { applicationId: persisted.applicationId }
        : {}
    // Data saved before `edited` existed cannot tell, so it counts as edited.
    if (persisted.edited === false) {
      if (sample === undefined) return { status: "empty" }
      if (
        sampleHash !== sample.workspaceHash &&
        sample.workspace !== undefined
      ) {
        return {
          status: "restored",
          sampleId,
          workspace: createWorkspace(sample.workspace),
          stdin: sample.stdin ?? "",
          ...application,
        }
      }
    }
    const seed = parseWorkspaceSeed(persisted.workspace, "workspace")
    const { workspace, renamedRoots } = restoreWorkspacePaths(seed)
    return {
      status: "restored",
      sampleId: sample === undefined ? blankWorkspaceOrigin.id : sampleId,
      workspace,
      ...(renamedRoots.length ? { renamedRoots } : {}),
      stdin: expectString(persisted.stdin, "stdin"),
      ...application,
    }
  } catch {
    return {
      status: "recovered",
      diagnostic:
        "保存されていたworkspaceを読み取れなかったため、初期sampleで開始します。",
      unreadable: { raw, state: setUnreadableAside(storage, key, raw) },
    }
  }
}

const unreadableKey = (key: string) => `${key}.unreadable`

// The slot is freed first because two copies may not fit in the storage.
function setUnreadableAside(
  storage: WorkspaceStorage,
  key: string,
  raw: string
): "kept" | "held" {
  try {
    storage.removeItem(key)
    storage.setItem(unreadableKey(key), raw)
    return "kept"
  } catch {
    try {
      storage.setItem(key, raw)
    } catch {
      /* The caller still has the raw data. */
    }
    return "held"
  }
}

/** The unreadable data set aside by this or an earlier visit. */
export function readUnreadableWorkspace(
  storage: WorkspaceStorage,
  key = workspacePersistenceKey
): string | undefined {
  try {
    return storage.getItem(unreadableKey(key)) ?? undefined
  } catch {
    return undefined
  }
}

export function discardUnreadableWorkspace(
  storage: WorkspaceStorage,
  key = workspacePersistenceKey
): void {
  try {
    storage.removeItem(unreadableKey(key))
  } catch {
    /* Storage may be unavailable. */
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
  const key = options.key ?? workspacePersistenceKey
  const edited = workspaceIsEdited(sample, workspace, stdin)
  const value = JSON.stringify({
    schema: workspacePersistenceSchema,
    sampleId: sample.id,
    sampleHash: sample.workspaceHash,
    ...(edited === undefined ? {} : { edited }),
    workspace: workspaceSeed(workspace),
    stdin,
    ...(options.applicationId === undefined
      ? {}
      : { applicationId: options.applicationId }),
  })
  try {
    saveWorkspaceValue(storage, key, value)
    return { status: "saved" }
  } catch {
    return {
      status: "failure",
      diagnostic:
        "Local workspaceを保存できませんでした。ブラウザの保存容量を確認してください。このtabを閉じるまでは編集を続けられます。",
    }
  }
}

// The current files matter more than unreadable data set aside earlier, so
// that data gives up its space when both do not fit.
function saveWorkspaceValue(
  storage: WorkspaceStorage,
  key: string,
  value: string
): void {
  try {
    storage.setItem(key, value)
  } catch (error) {
    const unreadable = readUnreadableWorkspace(storage, key)
    if (unreadable === undefined) throw error
    storage.removeItem(unreadableKey(key))
    try {
      storage.setItem(key, value)
    } catch (retryError) {
      storage.setItem(unreadableKey(key), unreadable)
      throw retryError
    }
  }
}

// Open tabs and folders are not edits; everything the user can write is.
function workspaceIsEdited(
  sample: PersistableSample,
  workspace: WorkspaceState,
  stdin: string
): boolean | undefined {
  if (sample.workspace === undefined) return undefined
  const content = (state: WorkspaceState) =>
    JSON.stringify([
      state.files.map(({ path, source }) => [path, source]),
      state.folders,
      state.entryFile,
      state.packageManifest,
      state.packageEntryFile,
      state.generatedBindings,
    ])
  return (
    stdin !== (sample.stdin ?? "") ||
    content(workspace) !== content(createWorkspace(sample.workspace))
  )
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

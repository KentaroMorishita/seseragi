import { describe, expect, test } from "bun:test"
import { createWorkspace } from "../src/workspace/model"
import {
  blankWorkspaceOrigin,
  confirmDirtyWorkspaceSwitch,
  discardUnreadableWorkspace,
  persistWorkspace,
  readUnreadableWorkspace,
  restoreWorkspace,
  type WorkspaceStorage,
  workspacePersistenceKey,
  workspacePersistenceSchema,
} from "../src/workspace/persistence"

const sample = {
  id: "project-greeting",
  workspaceHash: "sha256:sample",
}
const blankOrigin = {
  id: "playground-blank",
  workspaceHash: "workspace:blank-v1",
}

function memoryStorage(): WorkspaceStorage & {
  readonly values: Map<string, string>
} {
  const values = new Map<string, string>()
  return {
    values,
    getItem: (key) => values.get(key) ?? null,
    setItem: (key, value) => {
      values.set(key, value)
    },
    removeItem: (key) => {
      values.delete(key)
    },
  }
}

describe("workspace local persistence", () => {
  test("round-trips project files, tabs, dirty state and Explorer state", () => {
    const storage = memoryStorage()
    const workspace = createWorkspace({
      files: [
        { path: "main.ssrg", source: "changed main" },
        { path: "feature/greeting.ssrg", source: "changed greeting" },
      ],
      entryFile: "main.ssrg",
      packageManifest:
        '[package]\nname = "samples/project"\nversion = "0.0.0"\nlanguage = "^0.1.0"\n\n[run]\nentry = "main"\n',
      packageEntryFile: "main.ssrg",
      activeFile: "feature/greeting.ssrg",
      openFiles: ["main.ssrg", "feature/greeting.ssrg"],
      dirtyFiles: ["feature/greeting.ssrg"],
      expandedFolders: ["feature"],
      explorer: { visible: true, width: 312 },
    })

    expect(persistWorkspace(storage, sample, workspace, "Morishita\n")).toEqual(
      { status: "saved" }
    )
    expect(restoreWorkspace(storage, [sample])).toEqual({
      status: "restored",
      sampleId: "project-greeting",
      workspace,
      stdin: "Morishita\n",
    })
  })

  test("recovers legacy drive roots without merging subtrees or losing edits", () => {
    const storage = memoryStorage()
    const entry = "C:/src/main.ssrg"
    const manifest = '[run]\nentry = "C:/src/main"'
    storage.setItem(
      workspacePersistenceKey,
      JSON.stringify({
        schema: workspacePersistenceSchema,
        sampleId: sample.id,
        sampleHash: sample.workspaceHash,
        stdin: "input",
        workspace: {
          files: [
            { path: entry, source: "edited" },
            { path: "C:/other.ssrg", source: "other" },
            { path: "_C:/existing.ssrg", source: "keep" },
            { path: "K:notes.txt", source: "notes" },
          ],
          folders: ["C:", "C:/src", "__C:"],
          entryFile: entry,
          packageManifest: manifest,
          packageEntryFile: entry,
          activeFile: entry,
          openFiles: [entry, "K:notes.txt"],
          dirtyFiles: [entry],
          expandedFolders: ["C:", "C:/src"],
          explorer: { visible: true, width: 240 },
        },
      })
    )
    const result = restoreWorkspace(storage, [sample])
    if (result.status !== "restored") throw new Error(result.status)
    expect(result.renamedRoots).toEqual([
      "C: → ___C:",
      "K:notes.txt → _K:notes.txt",
    ])
    const moved = "___C:/src/main.ssrg"
    expect(result.workspace).toEqual(
      createWorkspace({
        files: [
          { path: moved, source: "edited" },
          { path: "___C:/other.ssrg", source: "other" },
          { path: "_C:/existing.ssrg", source: "keep" },
          { path: "_K:notes.txt", source: "notes" },
        ],
        folders: ["__C:"],
        entryFile: moved,
        packageManifest: manifest,
        packageEntryFile: moved,
        activeFile: moved,
        openFiles: [moved, "_K:notes.txt"],
        dirtyFiles: [moved],
        expandedFolders: ["___C:", "___C:/src"],
        explorer: { visible: true, width: 240 },
      })
    )
    persistWorkspace(storage, sample, result.workspace, result.stdin)
    expect(restoreWorkspace(storage, [sample])).toEqual({
      status: "restored",
      sampleId: sample.id,
      workspace: result.workspace,
      stdin: "input",
    })
  })

  test("restores Blank independently from the canonical starter", () => {
    const storage = memoryStorage()
    const workspace = createWorkspace({
      files: [{ path: "main.ssrg", source: "" }],
      entryFile: "main.ssrg",
      activeFile: "main.ssrg",
      openFiles: ["main.ssrg"],
    })

    expect(persistWorkspace(storage, blankOrigin, workspace, "")).toEqual({
      status: "saved",
    })
    expect(restoreWorkspace(storage, [sample, blankOrigin])).toEqual({
      status: "restored",
      sampleId: "playground-blank",
      workspace,
      stdin: "",
    })
  })

  const starter = {
    files: [{ path: "main.ssrg", source: "old sample" }],
    entryFile: "main.ssrg",
    activeFile: "main.ssrg",
    openFiles: ["main.ssrg"],
  }
  const oldSample = { ...sample, workspace: starter, stdin: "" }
  const newSample = {
    id: sample.id,
    workspaceHash: "sha256:new",
    workspace: {
      ...starter,
      files: [{ path: "main.ssrg", source: "new sample" }],
    },
    stdin: "new input",
  }

  for (const [name, change, stdin] of [
    ["a changed file", { files: [{ path: "main.ssrg", source: "mine" }] }, ""],
    [
      "an added file",
      { files: [...starter.files, { path: "mine.ssrg", source: "" }] },
      "",
    ],
    [
      "a renamed file",
      {
        files: [{ path: "mine.ssrg", source: "old sample" }],
        entryFile: "mine.ssrg",
        activeFile: "mine.ssrg",
        openFiles: ["mine.ssrg"],
      },
      "",
    ],
    ["an added folder", { folders: ["mine"] }, ""],
    ["changed input", {}, "mine"],
  ] as const) {
    test(`keeps ${name} when the sample changed or is gone`, () => {
      const storage = memoryStorage()
      const workspace = createWorkspace({ ...starter, ...change })
      persistWorkspace(storage, oldSample, workspace, stdin)
      expect(restoreWorkspace(storage, [newSample])).toEqual({
        status: "restored",
        sampleId: sample.id,
        workspace,
        stdin,
      })
      expect(restoreWorkspace(storage, [blankWorkspaceOrigin])).toEqual({
        status: "restored",
        sampleId: blankWorkspaceOrigin.id,
        workspace,
        stdin,
      })
      // Saved again under the new sample, the edits survive the next change.
      persistWorkspace(storage, newSample, workspace, stdin)
      expect(
        restoreWorkspace(storage, [{ ...newSample, workspaceHash: "next" }])
      ).toMatchObject({ workspace, stdin })
    })
  }

  test("opens the new version of a sample that was not edited", () => {
    const storage = memoryStorage()
    const viewed = createWorkspace({ ...starter, openFiles: ["main.ssrg"] })
    persistWorkspace(storage, oldSample, viewed, "")
    expect(restoreWorkspace(storage, [newSample])).toEqual({
      status: "restored",
      sampleId: sample.id,
      workspace: createWorkspace(newSample.workspace),
      stdin: "new input",
    })
    expect(restoreWorkspace(storage, [blankWorkspaceOrigin])).toEqual({
      status: "empty",
    })
  })

  test("treats data saved before edits were recorded as edited", () => {
    const storage = memoryStorage()
    const workspace = createWorkspace(starter)
    persistWorkspace(storage, sample, workspace, "")
    expect(storage.getItem(workspacePersistenceKey)).not.toContain('"edited"')
    expect(restoreWorkspace(storage, [newSample])).toMatchObject({
      status: "restored",
      workspace,
    })
  })

  test("sets unreadable data aside where the first save does not reach it", () => {
    for (const raw of [
      "{broken",
      JSON.stringify({ schema: workspacePersistenceSchema + 1 }),
      JSON.stringify({
        schema: workspacePersistenceSchema,
        sampleId: sample.id,
        sampleHash: sample.workspaceHash,
        workspace: {},
        stdin: "",
      }),
    ]) {
      const storage = memoryStorage()
      storage.values.set(workspacePersistenceKey, raw)
      expect(restoreWorkspace(storage, [sample])).toMatchObject({
        status: "recovered",
        unreadable: { raw, state: "kept" },
      })
      persistWorkspace(storage, sample, createWorkspace(starter), "")
      expect(readUnreadableWorkspace(storage)).toBe(raw)
      expect(restoreWorkspace(storage, [sample]).status).toBe("restored")
      discardUnreadableWorkspace(storage)
      expect(readUnreadableWorkspace(storage)).toBeUndefined()
    }
  })

  test("leaves unreadable data in place when it cannot be set aside", () => {
    const storage = memoryStorage()
    storage.values.set(workspacePersistenceKey, "{broken")
    const setItem = storage.setItem
    storage.setItem = (key, value) => {
      if (key !== workspacePersistenceKey) throw new Error("quota")
      setItem(key, value)
    }
    expect(restoreWorkspace(storage, [sample])).toMatchObject({
      status: "recovered",
      unreadable: { raw: "{broken", state: "held" },
    })
    expect(storage.getItem(workspacePersistenceKey)).toBe("{broken")
  })

  test("gives up unreadable data only when that lets the current files fit", () => {
    for (const [capacity, saved] of [
      [1200, true],
      [100, false],
    ] as const) {
      const storage = memoryStorage()
      storage.values.set(workspacePersistenceKey, "x".repeat(1000))
      restoreWorkspace(storage, [sample])
      const setItem = storage.setItem
      storage.setItem = (key, value) => {
        const others = [...storage.values].filter(([name]) => name !== key)
        const used = others.reduce((sum, [, text]) => sum + text.length, 0)
        if (key === workspacePersistenceKey && used + value.length > capacity)
          throw new Error("quota")
        setItem(key, value)
      }
      expect(
        persistWorkspace(storage, sample, createWorkspace(starter), "").status
      ).toBe(saved ? "saved" : "failure")
      expect(readUnreadableWorkspace(storage) === undefined).toBe(saved)
    }
  })

  test("normalizes older NFC-equivalent paths but recovers collision data without overwrite", () => {
    const storage = memoryStorage()
    storage.values.set(
      workspacePersistenceKey,
      JSON.stringify({
        schema: workspacePersistenceSchema,
        sampleId: sample.id,
        sampleHash: sample.workspaceHash,
        workspace: {
          files: [{ path: "feature/cafe\u0301.ssrg", source: "changed" }],
          folders: ["feature"],
          entryFile: "feature/cafe\u0301.ssrg",
          activeFile: "feature/cafe\u0301.ssrg",
          openFiles: ["feature/cafe\u0301.ssrg"],
          dirtyFiles: ["feature/cafe\u0301.ssrg"],
          expandedFolders: ["feature"],
          explorer: { visible: true, width: 240 },
        },
        stdin: "",
      })
    )

    const normalized = restoreWorkspace(storage, [sample])
    expect(normalized.status).toBe("restored")
    if (normalized.status !== "restored") return
    expect(normalized.workspace.files.map(({ path }) => path)).toEqual([
      "feature/café.ssrg",
    ])
    expect(normalized.workspace.entryFile).toBe("feature/café.ssrg")
    expect(normalized.workspace.activeFile).toBe("feature/café.ssrg")
    expect(normalized.workspace.openFiles).toEqual(["feature/café.ssrg"])
    expect(normalized.workspace.dirtyFiles).toEqual(["feature/café.ssrg"])

    storage.values.set(
      workspacePersistenceKey,
      JSON.stringify({
        schema: workspacePersistenceSchema,
        sampleId: sample.id,
        sampleHash: sample.workspaceHash,
        workspace: {
          files: [
            { path: "café.ssrg", source: "first" },
            { path: "cafe\u0301.ssrg", source: "second" },
          ],
          folders: [],
          openFiles: [],
          dirtyFiles: [],
          expandedFolders: [],
          explorer: { visible: false, width: 240 },
        },
        stdin: "",
      })
    )

    expect(restoreWorkspace(storage, [sample])).toMatchObject({
      status: "recovered",
      diagnostic: expect.stringContaining("読み取れなかった"),
    })
    expect(storage.getItem(workspacePersistenceKey)).toBeNull()
  })

  test("reports quota failures without changing the active workspace", () => {
    const storage = memoryStorage()
    storage.setItem = () => {
      throw new DOMException("quota", "QuotaExceededError")
    }
    const workspace = createWorkspace({
      files: [{ path: "main.ssrg", source: "main" }],
      entryFile: "main.ssrg",
      activeFile: "main.ssrg",
      openFiles: ["main.ssrg"],
    })

    expect(persistWorkspace(storage, sample, workspace, "")).toMatchObject({
      status: "failure",
      diagnostic: expect.stringContaining("保存容量"),
    })
    expect(workspace.files[0]?.source).toBe("main")
  })

  test("confirms only when switching away from dirty files", () => {
    const clean = createWorkspace({
      files: [{ path: "main.ssrg", source: "main" }],
      activeFile: "main.ssrg",
      openFiles: ["main.ssrg"],
    })
    const dirty = createWorkspace({
      files: [{ path: "main.ssrg", source: "changed" }],
      activeFile: "main.ssrg",
      openFiles: ["main.ssrg"],
      dirtyFiles: ["main.ssrg"],
    })
    const prompts: string[] = []
    const confirm = (message: string): boolean => {
      prompts.push(message)
      return false
    }

    expect(confirmDirtyWorkspaceSwitch(clean, "Next", confirm)).toBe(true)
    expect(confirmDirtyWorkspaceSwitch(dirty, "Next", confirm)).toBe(false)
    expect(prompts).toEqual([expect.stringContaining("main.ssrg")])
  })
})

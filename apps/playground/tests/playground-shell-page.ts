import { createPreviewDocument } from "../src/preview-document"
import { connectPreviewLinks } from "../src/runtime/preview-links"
import { connectPreviewFullscreen } from "../src/ui/preview-fullscreen"
import { connectWorkspaceExplorer } from "../src/workspace/explorer"
import {
  createWorkspace,
  setWorkspaceExplorer,
  type WorkspaceState,
} from "../src/workspace/model"

// The page of playground-shell-browser.test.ts: the fullscreen surface with a
// sandboxed preview, and the Explorer with an empty folder.
const element = <K extends keyof HTMLElementTagNameMap>(
  name: K,
  id: string
): HTMLElementTagNameMap[K] => {
  const created = document.createElement(name)
  created.id = id
  document.body.append(created)
  return created
}

const surface = element("section", "surface")
Object.defineProperty(surface, "requestFullscreen", { value: undefined })
const button = element("button", "fullscreen")
const frame = element("iframe", "preview")
frame.setAttribute("sandbox", "allow-scripts allow-forms")
surface.append(button, frame)
const fullscreen = connectPreviewFullscreen(surface, button)
const links = connectPreviewLinks({
  frame,
  notice: element("p", "notice"),
  createDocument: createPreviewDocument,
  onEscape: fullscreen.exitFallback,
})
frame.srcdoc = links.staticDocument('<input id="name">', false)

let state: WorkspaceState = setWorkspaceExplorer(
  createWorkspace({
    files: [
      { path: "full/inner.ssrg", source: "" },
      { path: "main.ssrg", source: "" },
    ],
    folders: ["empty"],
    entryFile: "main.ssrg",
    activeFile: "main.ssrg",
    openFiles: ["main.ssrg"],
  }),
  { visible: true }
)
connectWorkspaceExplorer(
  {
    codeWorkspace: element("div", "code"),
    panel: element("div", "panel"),
    tree: element("div", "tree"),
    message: element("p", "message"),
    resizer: element("div", "resizer"),
    toggleButtons: [element("button", "toggle")],
    newFileButton: element("button", "new-file"),
    newFolderButton: element("button", "new-folder"),
    collapseAllButton: element("button", "collapse"),
    closeButton: element("button", "close"),
  },
  {
    getState: () => state,
    onChange: (next) => {
      state = next
    },
  }
)

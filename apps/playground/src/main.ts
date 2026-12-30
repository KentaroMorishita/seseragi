import { setDiagnostics } from "@codemirror/lint"
import { analysisHoverAt } from "./analysis/hover"
import {
  createLiveAnalysis,
  type LiveAnalysisController,
} from "./analysis/live-analysis"
import type {
  AnalysisDocument,
  ProjectAnalysisResponse,
  ProjectRequest,
} from "./compiler/types"
import {
  analyzeProjectEditor,
  compileProject,
  convertWorkspaceBindings,
  formatProjectFile,
  resolveBrowserRuntimeModules,
} from "./compiler/wasm-driver"
import { renderWorkspaceDiagnosticCards } from "./diagnostics/diagnostic-cards"
import { toEditorDiagnostics } from "./diagnostics/editor-diagnostics"
import { utf8RangeToEditorRange } from "./diagnostics/source-range"
import {
  collectWorkspaceDiagnostics,
  type WorkspaceDiagnostic,
} from "./diagnostics/workspace-diagnostics"
import {
  createEditor,
  createEditorState,
  replaceEditorSource,
  setEditorCoachMark,
  setEditorEditable,
  setEditorWhitespaceVisible,
} from "./editor/create-editor"
import { resolveEditorLineWidth } from "./editor/format-width"
import { createEditorPreferencesStore } from "./preferences/editor-preferences"
import { createPreviewDocument } from "./preview-document"
import type { BrowserExecution } from "./runtime/browser-execution"
import { prepareBrowserForeignRuntime } from "./runtime/foreign-runtime"
import {
  type IsolatedExecutionRequest,
  resetPreviewFrame,
  startIsolatedProject,
} from "./runtime/isolated-execution"
import { connectPreviewLinks } from "./runtime/preview-links"
import {
  isPreviewNavigationCancellation,
  previewNavigationCancelled,
} from "./runtime/preview-navigation"
import { summarizeRunTiming } from "./runtime/run-timing"
import { discoverGroups, samples } from "./samples"
import { createCompatibilityView } from "./ui/compatibility-report"
import { connectInteropInspector } from "./ui/interop-inspector"
import { inspectWorkspaceBindings } from "./workspace/binding-inspection"
import {
  bindingDiagnostics,
  createBindingConversion,
  publishWorkspaceBindings,
  workspaceBindingRequest,
} from "./workspace/bindings"
import "./ui/design/index.css"
import "./ui/playground.css"
import {
  contractNeedsNetwork,
  createNetworkPermissionStore,
  htmlNeedsNetwork,
} from "./runtime/network-permissions"
import { connectEditorSettings } from "./ui/editor-settings"
import { requiredElement } from "./ui/elements"
import {
  applyTryNext,
  connectTryNext,
  createCoachCard,
  createGuidancePreferences,
} from "./ui/guidance"
import {
  connectLocaleController,
  tourHref as localizedTourHref,
  type UiLocale,
  uiMessages,
} from "./ui/i18n"
import { connectMobilePanels } from "./ui/mobile-panels"
import {
  allowFromNotice,
  connectNetworkNotice,
  createNetworkConsent,
  createNetworkGate,
  createNetworkSettings,
  type NetworkScope,
} from "./ui/network-consent"
import { connectOverflowMenu } from "./ui/overflow-menu"
import { connectPanelLayout } from "./ui/panel-layout"
import { connectPreviewFullscreen } from "./ui/preview-fullscreen"
import { createReferenceCard } from "./ui/reference-card"
import { type RunOutcome, renderRunStatus } from "./ui/run-status"
import { connectRunTimingPanel } from "./ui/run-timing-panel"
import { connectSampleGuide } from "./ui/sample-guide"
import { exampleEntries, lessonEntries } from "./ui/search-index"
import { connectSearchPalette, type SearchCommand } from "./ui/search-palette"
import { connectSheetDrag } from "./ui/sheet-drag"
import { createThemeController } from "./ui/theme"
import {
  browserStorage,
  connectThemeButton,
  localStorageOrFailing,
} from "./ui/theme-button"
import { createWorkspaceEditorSessions } from "./workspace/editor-session"
import {
  connectWorkspaceTabs,
  type WorkspaceTabChange,
} from "./workspace/editor-tabs"
import {
  connectWorkspaceExplorer,
  readExplorerWidth,
  type WorkspaceExplorerChange,
} from "./workspace/explorer"
import { connectWorkspaceFocusNavigation } from "./workspace/focus-navigation"
import {
  activateWorkspaceFile,
  activeWorkspaceSource,
  createSingleFileWorkspace,
  createWorkspace,
  isWorkspaceSourcePath,
  setWorkspaceExplorer,
  updateActiveWorkspaceSource,
  type WorkspaceState,
} from "./workspace/model"
import {
  blankWorkspaceOrigin,
  confirmDirtyWorkspaceSwitch,
  discardUnreadableWorkspace,
  persistWorkspace,
  readUnreadableWorkspace,
  restoreWorkspace,
} from "./workspace/persistence"
import {
  runnableWorkspaceProjectRequest,
  type WorkspaceAnalysisRequest,
  workspaceAnalysisRevision,
  workspaceProjectRequest,
  workspaceProjectRevision,
} from "./workspace/project-request"
import { playgroundSession } from "./workspace/shared-session"
import { createUnreadableWorkspaceNotice } from "./workspace/unreadable-notice"

type WorkspaceAnalysisResult = Readonly<{
  activeDocument?: AnalysisDocument
  diagnostics: readonly WorkspaceDiagnostic[]
}>

const editorHost = requiredElement("#editor", HTMLDivElement)
const editorSurface = requiredElement("#editor-surface", HTMLElement)
const workspaceNotice = requiredElement("#workspace-notice", HTMLElement)
const workspaceNoticeText = requiredElement(
  "#workspace-notice-text",
  HTMLElement
)
const workspaceNoticeAction = requiredElement(
  "#workspace-notice-action",
  HTMLButtonElement
)
const workspaceEmptyState = requiredElement(
  "#workspace-empty-state",
  HTMLElement
)
const workspaceEmptyTitle = requiredElement(
  "#workspace-empty-title",
  HTMLElement
)
const workspaceEmptyCopy = requiredElement("#workspace-empty-copy", HTMLElement)
const workspaceEmptyAction = requiredElement(
  "#workspace-empty-action",
  HTMLButtonElement
)
const sampleBrowserButton = requiredElement(
  "#sample-browser-button",
  HTMLButtonElement
)
const searchDialog = requiredElement("#search-dialog", HTMLDialogElement)
const searchInput = requiredElement("#search-input", HTMLInputElement)
const searchScopes = requiredElement("#search-scopes", HTMLElement)
const searchResults = requiredElement("#search-results", HTMLElement)
const searchDetail = requiredElement("#search-detail", HTMLElement)
const currentSampleTitle = requiredElement("#current-sample-title", HTMLElement)
const convertBindingsButton = requiredElement(
  "#convert-bindings-button",
  HTMLButtonElement
)
const runButton = requiredElement("#run-button", HTMLButtonElement)
const resetSampleButton = requiredElement(
  "#reset-sample-button",
  HTMLButtonElement
)
const formatSourceButton = requiredElement(
  "#format-source-button",
  HTMLButtonElement
)
const mobileToolsButton = requiredElement(
  "#mobile-tools-button",
  HTMLButtonElement
)
const mobileToolsMenu = requiredElement("#mobile-tools-menu", HTMLElement)
const searchButton = requiredElement("#search-button", HTMLButtonElement)
const themeButton = requiredElement("#theme-button", HTMLButtonElement)
const themeSystemButton = requiredElement(
  "#theme-system-button",
  HTMLButtonElement
)
const runStatus = requiredElement("#run-status", HTMLElement)
const runTimingPanel = connectRunTimingPanel(
  runStatus,
  requiredElement("#run-timing", HTMLElement)
)
const explorerToggleButton = requiredElement(
  "#explorer-toggle-button",
  HTMLButtonElement
)
const codeWorkspace = requiredElement("#code-workspace", HTMLElement)
const explorerPanel = requiredElement("#explorer-panel", HTMLElement)
const explorerTree = requiredElement("#explorer-tree", HTMLElement)
const explorerMessage = requiredElement("#explorer-message", HTMLElement)
const explorerResizer = requiredElement("#explorer-resizer", HTMLElement)
const explorerNewFile = requiredElement("#explorer-new-file", HTMLButtonElement)
const explorerNewFolder = requiredElement(
  "#explorer-new-folder",
  HTMLButtonElement
)
const explorerCollapseAll = requiredElement(
  "#explorer-collapse-all",
  HTMLButtonElement
)
const explorerClose = requiredElement("#explorer-close", HTMLButtonElement)
const activeFileName = requiredElement("#active-file-name", HTMLElement)
const workspaceTabs = requiredElement("#workspace-tabs", HTMLElement)
const stdinToggleButton = requiredElement(
  "#stdin-toggle-button",
  HTMLButtonElement
)
const clearSourceButton = requiredElement(
  "#clear-source-button",
  HTMLButtonElement
)
const clearOutputButton = requiredElement(
  "#clear-output-button",
  HTMLButtonElement
)
const sampleGuideButton = requiredElement(
  "#sample-guide-button",
  HTMLButtonElement
)
const sampleGuidePanel = requiredElement("#sample-guide", HTMLElement)
const sampleGuideClose = requiredElement(
  "#sample-guide-close",
  HTMLButtonElement
)
const sampleGuideCategory = requiredElement(
  "#sample-guide-category",
  HTMLElement
)
const sampleGuideTitle = requiredElement("#sample-guide-title", HTMLElement)
const sampleGuideSummary = requiredElement("#sample-guide-summary", HTMLElement)
const sampleGuideConcepts = requiredElement(
  "#sample-guide-concepts",
  HTMLUListElement
)
const sampleGuideBody = requiredElement("#sample-guide-body", HTMLElement)
const sampleGuideSource = requiredElement("#sample-guide-source", HTMLElement)
const stdinInput = requiredElement("#stdin-input", HTMLTextAreaElement)
const output = requiredElement("#output", HTMLElement)
const htmlPreview = requiredElement("#html-preview", HTMLIFrameElement)
// Preview の中で押された外部リンクを、確かめてから新しいタブで開く（#1375）
const previewLinks = connectPreviewLinks({
  frame: htmlPreview,
  notice: requiredElement("#preview-link-notice", HTMLElement),
  createDocument: createPreviewDocument,
  onEscape: () => previewFullscreen.exitFallback(),
})
const showTextOutputButton = requiredElement(
  "#show-text-output-button",
  HTMLButtonElement
)
const showHtmlPreviewButton = requiredElement(
  "#show-html-preview-button",
  HTMLButtonElement
)
const fullscreenPreviewButton = requiredElement(
  "#fullscreen-preview-button",
  HTMLButtonElement
)
const statusText = requiredElement("#status-text", HTMLSpanElement)
const statusDot = requiredElement("#status-dot", HTMLSpanElement)
const workspace = requiredElement(".workspace", HTMLElement)
const workspaceResizer = requiredElement("#workspace-resizer", HTMLElement)
const ioPanel = requiredElement("#io-panel", HTMLElement)
const outputSection = requiredElement("#output-section", HTMLElement)
const ioResizer = requiredElement("#io-resizer", HTMLElement)
const localeController = connectLocaleController({
  window,
  jaButton: requiredElement("#lang-ja-button", HTMLButtonElement),
  enButton: requiredElement("#lang-en-button", HTMLButtonElement),
  banner: document.querySelector<HTMLElement>("#english-available-banner"),
  bannerSwitchButton: document.querySelector<HTMLButtonElement>(
    "#english-banner-switch"
  ),
  bannerDismissButton: document.querySelector<HTMLButtonElement>(
    "#english-banner-dismiss"
  ),
  playgroundLinks: Array.from(
    document.querySelectorAll<HTMLAnchorElement>(
      '.pg-brand, .pg-views a[href="./"]'
    )
  ),
  tourLinks: Array.from(
    document.querySelectorAll<HTMLAnchorElement>('.pg-views a[href="./tour/"]')
  ),
})
const sampleGuide = connectSampleGuide({
  button: sampleGuideButton,
  panel: sampleGuidePanel,
  closeButton: sampleGuideClose,
  category: sampleGuideCategory,
  title: sampleGuideTitle,
  summary: sampleGuideSummary,
  untranslatedNotice: document.querySelector<HTMLElement>(
    "#sample-guide-untranslated"
  ),
  topics: sampleGuideConcepts,
  body: sampleGuideBody,
  source: sampleGuideSource,
  groupTitle: (sample) =>
    discoverGroups.find((group) => group.samples.includes(sample.id))?.title ??
    "",
  locale: localeController.current,
})
const previewFullscreen = connectPreviewFullscreen(
  outputSection,
  fullscreenPreviewButton
)

// 最初の例（#1350 の全体設計 2）。type・match・|> が一度に見え、開いたときに一度だけ動く
const defaultSample = samples.find((sample) => sample.id === "weather-advice")
if (defaultSample === undefined) {
  throw new Error("first example weather-advice is missing")
}
const session = playgroundSession(window.location.href)
const workspaceStorage = localStorageOrFailing()
const restoredWorkspace = restoreWorkspace(
  workspaceStorage,
  [...samples, blankWorkspaceOrigin],
  session.persistenceKey
)
const linkedSource = session.linkedSource
const unreadableWorkspace =
  restoredWorkspace.status === "recovered"
    ? restoredWorkspace.unreadable
    : undefined
// 読めない保存データを別の場所へ移せなかった間は、上書きしないように保存を止める
let savingHeld = unreadableWorkspace?.state === "held"
let applicationId =
  restoredWorkspace.status === "restored" && linkedSource === undefined
    ? (restoredWorkspace.applicationId ?? crypto.randomUUID())
    : crypto.randomUUID()
// 外部通信の許可（#1371）。例ごと、自分のコードなら作業場所ごとに覚える
const networkPermissions = createNetworkPermissionStore(browserStorage())
const networkNotice = connectNetworkNotice(
  requiredElement("#preview-network-notice", HTMLElement),
  () =>
    allowFromNotice(
      networkPermissions,
      currentNetworkScope,
      networkNotice,
      () => void run()
    ),
  localeController.current
)
const networkGate = createNetworkGate({
  store: networkPermissions,
  consent: createNetworkConsent(document, localeController.current),
  notice: networkNotice,
  current: currentNetworkScope,
  rerun: () => void run(),
  onRevoke: () => {
    cancelActiveExecution()
    clearHtmlPreview()
  },
})
const networkSettings = createNetworkSettings(
  document,
  networkPermissions,
  localeController.current
)
let runNetworkAllowed = false
let staticPreviewRequest = 0

// 用意した例の案内（ひとこと、Try next、開いたときの自動実行）
const guidancePreferences = createGuidancePreferences(browserStorage())
const currentTourHref = (): string =>
  localizedTourHref(localeController.current())
const autoRunNote = requiredElement("#auto-run-note", HTMLElement)
const tryNext = connectTryNext(requiredElement("#try-next", HTMLElement), {
  preferences: guidancePreferences,
  tourHref: currentTourHref,
  locale: localeController.current,
  onApply: (chip, index) => applyTryNextChip(chip, index),
})
let coachVisible = false
let autoRunning = false
// この画面で開いた例。2 回目以降に前回のコードが戻ったときは、自由に書く状態として扱う
let openedExample: (typeof samples)[number] | undefined
const restoredBlank =
  linkedSource === undefined &&
  restoredWorkspace.status === "restored" &&
  restoredWorkspace.sampleId === blankWorkspaceOrigin.id
const restoredSample =
  linkedSource === undefined &&
  restoredWorkspace.status === "restored" &&
  !restoredBlank
    ? samples.find(({ id }) => id === restoredWorkspace.sampleId)
    : undefined
const initialSample = restoredBlank
  ? undefined
  : linkedSource === undefined
    ? (restoredSample ?? defaultSample)
    : undefined
let workspaceState =
  linkedSource !== undefined
    ? createSingleFileWorkspace(linkedSource)
    : restoredWorkspace.status === "restored"
      ? restoredWorkspace.workspace
      : setWorkspaceExplorer(createWorkspace(defaultSample.workspace), {
          width: readExplorerWidth(browserStorage()),
        })
let applyingWorkspaceSource = false
let outputMode: "text" | "html" = initialSample?.outputMode ?? "text"
let htmlPreviewUrl: string | undefined
let activePreviewPreparation: AbortController | undefined
let activeExecution: BrowserExecution | undefined
let runRevision = 0
let activeRunAnalysisRevision: string | undefined
let compilingRun = false
// 解析を予約するたびに進める。予約より前に始めた整形の結果は使わない。
let analysisGeneration = 0
let currentSample = initialSample
let latestAnalysis: AnalysisDocument | undefined
let persistenceFailureShown =
  restoredWorkspace.status === "recovered" && unreadableWorkspace === undefined
let editorEditable: boolean | undefined

// Search（⌘K）は、例・レッスン・API・設定を一つにまとめる入口（DESIGN.md「探す場所は一つ」）。
const search = connectSearchPalette({
  dialog: searchDialog,
  input: searchInput,
  scopes: searchScopes,
  results: searchResults,
  detail: searchDetail,
  examples: exampleEntries(
    samples.filter(({ kind }) => kind !== "lesson"),
    discoverGroups
  ),
  onExample: (id) => {
    const sample = samples.find((candidate) => candidate.id === id)
    if (sample === undefined || !loadSample(sample, "Sample loaded"))
      return false
    openGuidance(sample, { first: false })
    return true
  },
  // レッスンの一覧は、Search を初めて開いたときに読み込む。
  loadEntries: async () =>
    lessonEntries(
      (await import("../../../examples/tour/curriculum.json")).default
    ),
  onLesson: (id) =>
    window.location.assign(
      `${currentTourHref()}?lesson=${encodeURIComponent(id)}`
    ),
  commands: searchCommands(),
  renderApiDetail: (item) => createReferenceCard(document, item),
  locale: localeController.current,
})
// コードのカードの見出しに出す例の名前と、Search の中の「今開いている例」の印
const sampleBrowser = {
  setCurrent: (sample: (typeof samples)[number]): void => {
    currentSampleTitle.textContent = sample.title
    if (localeController.current() === "en") {
      currentSampleTitle.setAttribute("lang", "ja")
    } else {
      currentSampleTitle.removeAttribute("lang")
    }
    search.setCurrentExample(sample.id)
  },
  setBlank: (): void => {
    currentSampleTitle.textContent = "Blank workspace"
    currentSampleTitle.removeAttribute("lang")
    search.setCurrentExample(undefined)
  },
}

const applyPlaygroundLocale = (nextLocale: UiLocale): void => {
  const messages = uiMessages(nextLocale)
  autoRunNote.textContent = messages.autoRunNote
  stdinInput.placeholder = messages.stdinPlaceholder
  if (output.dataset.uiPlaceholder === "idle") {
    output.textContent = messages.outputPlaceholder
  } else if (output.dataset.uiPlaceholder === "no-errors") {
    output.textContent = messages.noErrorsRunPrompt
  }
  if (currentSample !== undefined) {
    if (nextLocale === "en") currentSampleTitle.setAttribute("lang", "ja")
    else currentSampleTitle.removeAttribute("lang")
  }
  sampleGuide.refreshLocale()
  networkNotice.refreshLocale?.()
  tryNext.refresh()
  search.refresh()
}
applyPlaygroundLocale(localeController.current())
localeController.subscribe(applyPlaygroundLocale)

const editor = createEditor(
  editorHost,
  activeWorkspaceSource(workspaceState),
  handleEditorChange,
  editorHoverAt
)
const editorSessions = createWorkspaceEditorSessions(editor, (source) =>
  createEditorState(source, handleEditorChange, editorHoverAt)
)
const preferences = createEditorPreferencesStore(browserStorage(), window)
let showWhitespace = preferences.get().showWhitespace
preferences.subscribe(({ showWhitespace: visible }) =>
  setWhitespaceVisible(visible)
)
// エディターの設定のダイアログは、Search の Settings から開く。
const settingsTrigger = document.createElement("button")
connectEditorSettings({
  button: settingsTrigger,
  returnFocus: searchButton,
  idPrefix: "playground",
  store: preferences,
})

connectOverflowMenu({ button: mobileToolsButton, menu: mobileToolsMenu })
const themeController = createThemeController({
  storage: browserStorage(),
  root: document.documentElement,
  query: window.matchMedia("(prefers-color-scheme: dark)"),
  eventTarget: window,
})
connectThemeButton(themeButton, themeController, themeSystemButton)
searchButton.addEventListener("click", () =>
  search.open({ opener: searchButton })
)
sampleBrowserButton.addEventListener("click", () =>
  search.open({ filter: "examples", opener: sampleBrowserButton })
)

const liveAnalysis: LiveAnalysisController =
  createLiveAnalysis<WorkspaceAnalysisResult>({
    analyze: async (_source, identity) => {
      if (identity === undefined) {
        throw new Error("Workspace analysis request is missing")
      }
      const request = JSON.parse(identity) as WorkspaceAnalysisRequest
      return workspaceAnalysisResult(
        request,
        await analyzeProjectEditor(request.project)
      )
    },
    onPending: () => {
      if (!runButton.disabled) setStatus("running", "Analyzing…")
    },
    onError: (error, _source, identity) => {
      if (!workspaceAnalysisIsCurrent(identity)) return
      if (runButton.disabled) return
      setStatus(
        "error",
        error instanceof Error ? error.message : "Analysis failed"
      )
    },
    apply: (analysis, _analyzedSource, identity) => {
      if (!workspaceAnalysisIsCurrent(identity)) return
      latestAnalysis = analysis.activeDocument
      if (analysis.activeDocument !== undefined) {
        search.setApiCatalog(analysis.activeDocument.standardLibrary)
      }
      if (runButton.disabled && identity === activeRunAnalysisRevision) return
      setActiveEditorDiagnostics(analysis.diagnostics)
      if (analysis.diagnostics.length > 0) {
        showWorkspaceDiagnostics(analysis.diagnostics)
        setStatus("error", problemCount(analysis.diagnostics.length))
      } else {
        if (output.dataset.liveDiagnostics === "true") {
          showTextOutput(
            localeController.messages().noErrorsRunPrompt,
            "no-errors"
          )
        }
        setStatus("ready", "Analysis ready")
      }
    },
  })
scheduleWorkspaceAnalysis()

const tabs = connectWorkspaceTabs(workspaceTabs, {
  getState: () => workspaceState,
  onChange: applyWorkspaceChange,
  panel: editorSurface,
})

const explorer = connectWorkspaceExplorer(
  {
    codeWorkspace,
    panel: explorerPanel,
    tree: explorerTree,
    message: explorerMessage,
    resizer: explorerResizer,
    toggleButtons: [explorerToggleButton],
    newFileButton: explorerNewFile,
    newFolderButton: explorerNewFolder,
    collapseAllButton: explorerCollapseAll,
    closeButton: explorerClose,
  },
  {
    getState: () => workspaceState,
    onChange: applyWorkspaceChange,
  }
)

workspaceNoticeAction.addEventListener("click", explorer.focus)
workspaceEmptyAction.addEventListener("click", () => {
  if (workspaceState.files.length === 0) {
    explorer.show()
    explorerNewFile.click()
    return
  }
  explorer.focus()
})

const interopInspectorButton = requiredElement(
  "#interop-inspector-button",
  HTMLButtonElement
)
const interopInspector = connectInteropInspector({
  button: interopInspectorButton,
  dialog: requiredElement("#interop-inspector", HTMLDialogElement),
  navigate: navigateWorkspaceDiagnostic,
  views: [
    createCompatibilityView((path, range) => {
      requiredElement("#interop-inspector", HTMLDialogElement).close()
      navigateWorkspaceDiagnostic(path, range)
    }),
  ],
})
renderWorkspaceChrome()
if (initialSample !== undefined) {
  stdinInput.value =
    restoredWorkspace.status === "restored"
      ? restoredWorkspace.stdin
      : initialSample.stdin
  setStdinVisible(initialSample.stdin !== "")
  sampleBrowser.setCurrent(initialSample)
  sampleGuide.setSample(initialSample)
} else {
  stdinInput.value =
    linkedSource === undefined && restoredWorkspace.status === "restored"
      ? restoredWorkspace.stdin
      : ""
  setStdinVisible(false)
  sampleBrowser.setBlank()
  sampleGuide.setBlank()
}
// ?example=<ID> で別の例を開くよう頼まれているか。頼まれていれば、最初の例は動かさない
const requestedExample = findRequestedExample(new URL(window.location.href))
// 初めて開いたとき（保存したコードも共有リンクもない）だけ、最初の例の案内を出して一度動かす
if (
  initialSample !== undefined &&
  linkedSource === undefined &&
  restoredWorkspace.status !== "restored" &&
  (requestedExample === undefined || requestedExample.id === initialSample.id)
) {
  openGuidance(initialSample, { first: true })
  // 次に開いたときは前回のコードが戻り、自由に書く状態（静か）で開く
  persistCurrentWorkspace()
}
if (
  session.importedUrl !== undefined ||
  (restoredWorkspace.status === "restored" &&
    (restoredWorkspace.applicationId === undefined ||
      (linkedSource === undefined &&
        restoredWorkspace.renamedRoots !== undefined)))
)
  persistCurrentWorkspace()
if (session.shared) {
  const notice = document.createElement("p")
  notice.className = "workspace-notice"
  notice.append(document.createTextNode("共有workspaceを別に保存しています。 "))
  const back = document.createElement("a")
  back.href = new URL(location.pathname, location.origin).href
  back.textContent = "元のworkspaceに戻る"
  notice.append(back)
  document.querySelector("main.workspace")!.before(notice)
}
if (
  linkedSource === undefined &&
  restoredWorkspace.status === "restored" &&
  restoredWorkspace.renamedRoots
) {
  const notice = document.createElement("p")
  notice.className = "workspace-notice"
  notice.textContent = `復元時にファイル名またはフォルダー名を変更しました（${restoredWorkspace.renamedRoots.join("、")}）。コードや設定内の参照を確認してください。`
  document.querySelector("main.workspace")!.before(notice)
}
const unreadableRaw =
  unreadableWorkspace?.raw ??
  readUnreadableWorkspace(workspaceStorage, session.persistenceKey)
if (unreadableRaw !== undefined) {
  const notice = createUnreadableWorkspaceNotice({
    document,
    messages: () => localeController.messages(),
    held: savingHeld,
    onDownload: () => downloadText("seseragi-workspace.json", unreadableRaw),
    onDiscard: () => {
      discardUnreadableWorkspace(workspaceStorage, session.persistenceKey)
      if (!savingHeld) return
      savingHeld = false
      persistCurrentWorkspace()
    },
  })
  document.querySelector("main.workspace")!.before(notice.element)
  localeController.subscribe(notice.refreshLocale)
}
if (
  restoredWorkspace.status === "recovered" &&
  unreadableWorkspace === undefined
) {
  // 出力欄に出すと、最初の自動実行の結果で消えてしまう
  const notice = document.createElement("p")
  notice.className = "workspace-notice"
  notice.dataset.testid = "storage-unavailable"
  notice.setAttribute("role", "status")
  const refreshLocale = (): void => {
    notice.textContent = localeController.messages().storageUnavailable
  }
  refreshLocale()
  localeController.subscribe(refreshLocale)
  document.querySelector("main.workspace")!.before(notice)
}

const bindingConversion = createBindingConversion(
  convertWorkspaceBindings,
  () => workspaceBindingRequest(workspaceState).revision
)
function replaceBindingPublication(next: WorkspaceState): void {
  workspaceState = next
  cancelActiveExecution()
  liveAnalysis.cancel()
  latestAnalysis = undefined
  scheduleWorkspaceAnalysis()
  persistCurrentWorkspace()
}
convertBindingsButton.addEventListener("click", async () => {
  interopInspector.set(undefined)
  if (workspaceState.generatedBindings !== undefined) {
    const { generatedBindings: _previous, ...editable } = workspaceState
    replaceBindingPublication(createWorkspace(editable))
  }
  const request = workspaceBindingRequest(workspaceState)
  setStatus("running", "Converting bindings…")
  try {
    const response = await bindingConversion.run(request)
    if (response === undefined) return
    const inspection = inspectWorkspaceBindings(
      workspaceState,
      request,
      response
    )
    replaceBindingPublication(
      publishWorkspaceBindings(workspaceState, request, response)
    )
    interopInspector.set(inspection)
    const diagnostics = bindingDiagnostics(request, response)
    setActiveEditorDiagnostics(diagnostics)
    if (diagnostics.length > 0) showWorkspaceDiagnostics(diagnostics)
    else
      showTextOutput(
        response.generated
          .map(
            (binding) =>
              `Entry: ${binding.id}\nOutput: ${binding.output}\n\n${binding.source}`
          )
          .join("\n\n")
      )
    setStatus(
      response.status === "success" ? "success" : "error",
      response.status === "success"
        ? `Converted ${response.generated.length} binding(s)`
        : "Cannot convert bindings"
    )
  } catch (error) {
    showTextOutput(String(error))
    setStatus("error", "Binding conversion failed")
  }
})

runButton.addEventListener("click", () => void run())
const resetSample = (): void => {
  if (currentSample === undefined) {
    loadBlankWorkspace("Blank workspace reset", false)
  } else {
    loadSample(currentSample, "Workspace reset", false)
  }
  editor.focus()
}
resetSampleButton.addEventListener("click", resetSample)
const formatSource = async (): Promise<void> => {
  const requestedFile = workspaceState.activeFile
  if (requestedFile === undefined || !isWorkspaceSourcePath(requestedFile)) {
    setStatus("error", "Select a Seseragi file before Format")
    return
  }
  const request = workspaceProjectRequest(workspaceState)
  const requestedRevision = workspaceAnalysisRevision(workspaceState)
  const requestedGeneration = analysisGeneration
  const isCurrent = () =>
    requestedGeneration === analysisGeneration &&
    workspaceAnalysisIsCurrent(requestedRevision)
  setStatus("running", "Formatting…")
  try {
    const lineWidth = resolveEditorLineWidth(
      editor,
      preferences.get().formatWidth
    )
    const formatted = await formatProjectFile(request, requestedFile, {
      lineWidth,
    })
    if (!isCurrent()) return
    if (formatted.status === "failure") {
      const diagnostics = collectWorkspaceDiagnostics(
        request,
        formatted.diagnostics,
        formatted.problems
      )
      setActiveEditorDiagnostics(diagnostics)
      showWorkspaceDiagnostics(diagnostics)
      setStatus("error", `Cannot format: ${problemCount(diagnostics.length)}`)
      return
    }
    if (!formatted.changed) {
      setStatus("success", "Already formatted")
      return
    }
    bindingConversion.invalidate()
    workspaceState = updateActiveWorkspaceSource(
      workspaceState,
      formatted.source
    )
    replaceEditorFromWorkspace(formatted.source)
    renderWorkspaceChrome()
    scheduleWorkspaceAnalysis()
    setStatus("success", "Formatted")
    persistCurrentWorkspace()
  } catch (error) {
    if (!isCurrent()) return
    setStatus(
      "error",
      error instanceof Error ? error.message : "Formatting failed"
    )
  } finally {
    editor.focus()
  }
}
formatSourceButton.addEventListener("click", () => void formatSource())
stdinToggleButton.addEventListener("click", () => {
  const visible = ioPanel.dataset.stdinCollapsed === "true"
  setStdinVisible(visible)
  if (visible) stdinInput.focus()
})
clearSourceButton.addEventListener("click", () => {
  if (workspaceState.activeFile === undefined) {
    setStatus("error", "Open a file before clearing source")
    explorer.focus()
    return
  }
  cancelActiveExecution()
  bindingConversion.invalidate()
  workspaceState = updateActiveWorkspaceSource(workspaceState, "")
  replaceEditorFromWorkspace("")
  renderWorkspaceChrome()
  editor.dispatch(setDiagnostics(editor.state, []))
  editor.focus()
  setStatus("ready", "Source cleared")
  persistCurrentWorkspace()
})
stdinInput.addEventListener("input", () => persistCurrentWorkspace())
clearOutputButton.addEventListener("click", () => {
  cancelActiveExecution()
  autoRunNote.hidden = true
  output.textContent = ""
  clearHtmlPreview()
  chooseOutputMode("text")
  showRunStatus({ kind: "idle" })
  setStatus("ready", "Output cleared")
})
showTextOutputButton.addEventListener("click", () => closeInteractivePreview())
showHtmlPreviewButton.addEventListener("click", () => chooseOutputMode("html"))
const mobilePanels = connectMobilePanels(workspace)
connectSheetDrag({
  sheet: ioPanel,
  handle: requiredElement(".pg-sheet-handle", HTMLButtonElement),
  grips: [requiredElement(".pg-output-head", HTMLElement)],
  panels: mobilePanels,
  isSheet: () =>
    window.matchMedia(
      "(max-width: 760px), (max-width: 960px) and (max-height: 520px)"
    ).matches,
  // 畳んだ状態は、持ち手と見出しだけ（CSS の --pg-sheet-closed と同じ 64px）
  heights: () => ({
    closed: 64,
    code: 196,
    io: window.innerHeight * 0.7,
  }),
})
connectPanelLayout({ workspace, workspaceResizer, ioPanel, ioResizer })
connectWorkspaceFocusNavigation(
  {
    document,
    explorerPanel,
    workspaceTabs,
    editorSurface,
    ioPanel,
  },
  {
    focusExplorer: explorer.focus,
    focusEditor: () => {
      if (workspaceState.activeFile === undefined) {
        workspaceEmptyAction.focus()
      } else {
        editor.focus()
      }
    },
    // 畳んでいるときは、エディターがすでに見えているので畳んだままにする
    showCode: () => {
      if (mobilePanels.current() !== "closed") mobilePanels.show("code")
    },
    showIo: () => mobilePanels.show("io"),
  }
)
document.addEventListener("keydown", (event) => {
  if (!event.metaKey && !event.ctrlKey) return
  if (event.key === "Enter") {
    event.preventDefault()
    if (!runButton.disabled) void run()
    return
  }
  if (event.key.toLowerCase() === "k" && !event.shiftKey && !event.altKey) {
    event.preventDefault()
    searchButton.click()
  }
})
window.addEventListener("beforeunload", () => cancelActiveExecution())

// Tour の Search などから ?example=<ID> で開かれたとき、その例を開く。
// 書き換えたコードがあれば、今までどおり開く前に確かめる。URL からは消しておく。
openRequestedExample(new URL(window.location.href))

function findRequestedExample(url: URL): (typeof samples)[number] | undefined {
  const id = url.searchParams.get("example")
  return id === null
    ? undefined
    : samples.find((candidate) => candidate.id === id)
}

function openRequestedExample(url: URL): void {
  if (!url.searchParams.has("example")) return
  const sample = findRequestedExample(url)
  url.searchParams.delete("example")
  history.replaceState(history.state, "", url)
  if (sample !== undefined && sample.id !== currentSample?.id) {
    if (loadSample(sample, "Sample loaded"))
      openGuidance(sample, { first: false })
  }
}

function searchCommands(): readonly SearchCommand[] {
  const starterSample = defaultSample as (typeof samples)[number]
  const themeTag =
    (preference: "light" | "dark" | "system") => (): string | undefined =>
      themeController.get().preference === preference ? "Current" : undefined
  return [
    {
      id: "new-file",
      title: "New file",
      detail: "空の main.ssrg から書き始める",
      keywords: "blank 白紙 新規",
      run: () => {
        if (loadBlankWorkspace("Blank workspace created")) editor.focus()
        return undefined
      },
    },
    {
      id: "first-example",
      title: "Open first example",
      detail: `最初の例「${starterSample.title}」を開く`,
      keywords: "starter 最初",
      run: () => {
        if (loadSample(starterSample, "Starter loaded")) {
          openGuidance(starterSample, { first: false })
          editor.focus()
        }
        return undefined
      },
    },
    {
      id: "reset",
      title: "Reset",
      detail: "今のコードを、開いたときの状態に戻す",
      keywords: "元に戻す",
      run: () => {
        resetSample()
        return undefined
      },
    },
    {
      id: "clear-file",
      title: "Clear file",
      detail: "開いているファイルを空にする",
      visible: () => !clearSourceButton.disabled,
      run: () => {
        clearSourceButton.click()
        return undefined
      },
    },
    {
      id: "theme-light",
      title: "Light theme",
      detail: "明るい色で表示する",
      keywords: "theme テーマ",
      tag: themeTag("light"),
      run: () => {
        themeController.set("light")
        return undefined
      },
    },
    {
      id: "theme-dark",
      title: "Dark theme",
      detail: "暗い色で表示する",
      keywords: "theme テーマ",
      tag: themeTag("dark"),
      run: () => {
        themeController.set("dark")
        return undefined
      },
    },
    {
      id: "theme-system",
      title: "System theme",
      detail: "OS の設定に合わせる",
      keywords: "theme テーマ",
      tag: themeTag("system"),
      run: () => {
        themeController.set("system")
        return undefined
      },
    },
    {
      id: "hints",
      title: "Hints",
      detail:
        "例を開いたときのひとこと、Try next のチップ、開いたときの自動実行",
      keywords: "hints 案内 ヒント try next coach",
      tag: () => (guidancePreferences.hintsEnabled() ? "On" : "Off"),
      run: () => {
        const enabled = !guidancePreferences.hintsEnabled()
        guidancePreferences.setHintsEnabled(enabled)
        if (!enabled) dismissCoach({ remember: false })
        tryNext.show(openedExample?.guidance?.tryNext)
        return undefined
      },
    },
    {
      id: "network-access",
      title: "Network access",
      detail: "外部の画像と通信を許可した例を見て、取り消す",
      keywords: "network 外部通信 画像 許可 permission",
      tag: () => {
        const decision = networkPermissions.get(
          currentNetworkScope().scope
        )?.decision
        return decision === undefined
          ? undefined
          : decision === "allowed"
            ? "Allowed"
            : "Blocked"
      },
      run: () => {
        networkSettings.open(searchButton)
        return undefined
      },
    },
    {
      id: "editor-settings",
      title: "Editor settings",
      detail: "インデントの表示と、Format の行の幅を変える",
      keywords: "settings 設定 whitespace width",
      run: () => {
        settingsTrigger.click()
        return undefined
      },
    },
  ]
}

function loadSample(
  sample: (typeof samples)[number],
  status: string,
  confirmDirty = true
): boolean {
  if (
    confirmDirty &&
    !confirmDirtyWorkspaceSwitch(workspaceState, sample.title, (message) =>
      window.confirm(message)
    )
  ) {
    setStatus("ready", "Sample switch canceled")
    return false
  }
  cancelActiveExecution()
  autoRunNote.hidden = true
  applicationId = crypto.randomUUID()
  currentSample = sample
  workspaceState = createWorkspace(sample.workspace)
  outputMode = sample.outputMode
  stdinInput.value = sample.stdin
  setStdinVisible(sample.stdin !== "")
  sampleBrowser.setCurrent(sample)
  sampleGuide.setSample(sample)
  applyingWorkspaceSource = true
  try {
    bindingConversion.invalidate()
    editorSessions.reset(workspaceState)
  } finally {
    applyingWorkspaceSource = false
  }
  setEditorWhitespaceVisible(editor, showWhitespace)
  renderWorkspaceChrome()
  editor.dispatch(setDiagnostics(editor.state, []))
  latestAnalysis = undefined
  liveAnalysis.cancel()
  scheduleWorkspaceAnalysis()
  showTextOutput(localeController.messages().outputPlaceholder, "idle")
  showRunStatus({ kind: "idle" })
  setStatus("ready", status)
  persistCurrentWorkspace()
  return true
}

function loadBlankWorkspace(status: string, confirmDirty = true): boolean {
  closeGuidance()
  if (
    confirmDirty &&
    !confirmDirtyWorkspaceSwitch(workspaceState, "Blank workspace", (message) =>
      window.confirm(message)
    )
  ) {
    setStatus("ready", "Workspace switch canceled")
    return false
  }
  cancelActiveExecution()
  applicationId = crypto.randomUUID()
  currentSample = undefined
  workspaceState = createSingleFileWorkspace("")
  outputMode = "text"
  stdinInput.value = ""
  setStdinVisible(false)
  sampleBrowser.setBlank()
  sampleGuide.setBlank()
  applyingWorkspaceSource = true
  try {
    bindingConversion.invalidate()
    editorSessions.reset(workspaceState)
  } finally {
    applyingWorkspaceSource = false
  }
  setEditorWhitespaceVisible(editor, showWhitespace)
  renderWorkspaceChrome()
  editor.dispatch(setDiagnostics(editor.state, []))
  latestAnalysis = undefined
  liveAnalysis.cancel()
  scheduleWorkspaceAnalysis()
  showTextOutput("空の main.ssrg です。コードを書いて Run を押してください。")
  showRunStatus({ kind: "idle" })
  setStatus("ready", status)
  persistCurrentWorkspace()
  return true
}

function applyWorkspaceChange(
  nextState: WorkspaceState,
  change: WorkspaceExplorerChange | WorkspaceTabChange
): void {
  const previous = workspaceState
  const previousProjectRevision = workspaceProjectRevisionOrUndefined(previous)
  const previousAnalysisRevision =
    workspaceAnalysisRevisionOrUndefined(previous)
  if (
    workspaceBindingRequest(previous).revision !==
    workspaceBindingRequest(nextState).revision
  )
    bindingConversion.invalidate()
  workspaceState = nextState
  applyingWorkspaceSource = true
  let switched = false
  try {
    switched = editorSessions.transition(
      previous,
      nextState,
      "rename" in change ? change.rename : undefined
    )
  } finally {
    applyingWorkspaceSource = false
  }
  renderWorkspaceChrome()
  const projectChanged =
    previousProjectRevision !== workspaceProjectRevisionOrUndefined(nextState)
  const analysisChanged =
    previousAnalysisRevision !== workspaceAnalysisRevisionOrUndefined(nextState)
  if (
    projectChanged ||
    JSON.stringify(previous.files) !== JSON.stringify(nextState.files)
  ) {
    cancelActiveExecution()
  }
  if (switched) {
    setEditorWhitespaceVisible(editor, showWhitespace)
    editor.dispatch(setDiagnostics(editor.state, []))
    latestAnalysis = undefined
  }
  if (analysisChanged) {
    liveAnalysis.cancel()
    scheduleWorkspaceAnalysis()
  }
  if (change.message !== undefined) setStatus("ready", change.message)
  if (change.focusEditor) editor.focus()
  persistCurrentWorkspace()
}

function handleEditorChange(nextSource: string): void {
  if (!applyingWorkspaceSource) {
    if (workspaceState.activeFile === undefined) return
    const wasDirty =
      workspaceState.activeFile !== undefined &&
      workspaceState.dirtyFiles.includes(workspaceState.activeFile)
    bindingConversion.invalidate()
    cancelActiveExecution()
    workspaceState = updateActiveWorkspaceSource(workspaceState, nextSource)
    dismissCoach()
    autoRunNote.hidden = true
    interopInspector.sync(workspaceState)
    if (!wasDirty) renderWorkspaceChrome()
    persistCurrentWorkspace()
  }
  latestAnalysis = undefined
  editor.dispatch(setDiagnostics(editor.state, []))
  scheduleWorkspaceAnalysis()
}

function persistCurrentWorkspace(reportFailure = false): boolean {
  if (savingHeld) {
    if (reportFailure) {
      showTextOutput(localeController.messages().unreadableWorkspaceHeld)
      setStatus("error", "Local save unavailable")
    }
    return false
  }
  const result = persistWorkspace(
    workspaceStorage,
    currentSample ?? blankWorkspaceOrigin,
    workspaceState,
    stdinInput.value,
    { key: session.persistenceKey, applicationId }
  )
  if (result.status === "saved") {
    persistenceFailureShown = false
    if (
      session.importedUrl !== undefined &&
      new URL(location.href).searchParams.has("source")
    )
      history.replaceState(null, "", session.importedUrl)
    return true
  }
  if (persistenceFailureShown && !reportFailure) return false
  persistenceFailureShown = true
  showTextOutput(result.diagnostic)
  setStatus("error", "Local save unavailable")
  return false
}

function downloadText(name: string, text: string): void {
  const url = URL.createObjectURL(
    new Blob([text], { type: "application/json" })
  )
  const link = document.createElement("a")
  link.href = url
  link.download = name
  link.click()
  setTimeout(() => URL.revokeObjectURL(url), 0)
}

function editorHoverAt(position: number) {
  return analysisHoverAt(
    latestAnalysis,
    activeWorkspaceSource(workspaceState),
    position
  )
}

function renderWorkspaceChrome(): void {
  interopInspector.sync(workspaceState)
  explorer.render(workspaceState)
  tabs.render(workspaceState)
  const path = workspaceState.activeFile
  const hasActiveFile = path !== undefined
  const emptyWorkspace = workspaceState.files.length === 0
  activeFileName.textContent = path ?? "No active file"
  activeFileName.dataset.dirty = String(
    hasActiveFile && workspaceState.dirtyFiles.includes(path)
  )
  editorSurface.dataset.workspaceState = emptyWorkspace
    ? "empty"
    : hasActiveFile
      ? "active"
      : "no-active-file"
  workspaceEmptyState.hidden = hasActiveFile
  workspaceEmptyTitle.textContent = emptyWorkspace
    ? "Workspace is empty"
    : "No file is open"
  workspaceEmptyCopy.textContent = emptyWorkspace
    ? "Create a Seseragi file to start editing."
    : "Choose a file from Explorer to continue editing."
  workspaceEmptyAction.textContent = emptyWorkspace
    ? "New File"
    : "Open Explorer"
  const missingEntry = hasActiveFile && workspaceState.entryFile === undefined
  workspaceNotice.hidden = !missingEntry
  workspaceNoticeText.textContent = missingEntry
    ? "No entry file. Choose Set as entry in Explorer before Run."
    : ""
  editorHost.inert = !hasActiveFile
  if (editorEditable !== hasActiveFile) {
    setEditorEditable(editor, hasActiveFile)
    editorEditable = hasActiveFile
  }
  clearSourceButton.disabled = !hasActiveFile
  formatSourceButton.disabled = !isWorkspaceSourcePath(path)
  convertBindingsButton.hidden = !workspaceState.files.some(
    (file) => file.path === "seseragi.toml"
  )
  interopInspectorButton.hidden = convertBindingsButton.hidden
  const resetLabel =
    currentSample === undefined
      ? "Reset Blank workspace"
      : `Reset ${currentSample.title}`
  resetSampleButton.title = resetLabel
  resetSampleButton.setAttribute("aria-label", resetLabel)
}

function replaceEditorFromWorkspace(nextSource: string): void {
  applyingWorkspaceSource = true
  try {
    replaceEditorSource(editor, nextSource)
  } finally {
    applyingWorkspaceSource = false
  }
}

function workspaceAnalysisResult(
  request: WorkspaceAnalysisRequest,
  response: ProjectAnalysisResponse
): WorkspaceAnalysisResult {
  if (response.status === "failure") {
    return {
      diagnostics: collectWorkspaceDiagnostics(
        request.project,
        response.diagnostics,
        response.problems
      ),
    }
  }
  const diagnostics = collectWorkspaceDiagnostics(
    request.project,
    response.documents.map(({ path, document }) => ({
      path,
      diagnostics: document.diagnostics,
    }))
  )
  const activeDocument = response.documents.find(
    ({ path }) => path === request.active
  )?.document
  return {
    ...(activeDocument === undefined ? {} : { activeDocument }),
    diagnostics,
  }
}

function scheduleWorkspaceAnalysis(): void {
  if (
    !isWorkspaceSourcePath(workspaceState.activeFile) ||
    workspaceState.files.length === 0
  ) {
    liveAnalysis.cancel()
    latestAnalysis = undefined
    editor.dispatch(setDiagnostics(editor.state, []))
    return
  }
  // 本文が同じでも、予約より前に始めたコンパイルと整形の結果は使わない。
  analysisGeneration += 1
  if (compilingRun) cancelActiveExecution()
  liveAnalysis.schedule(
    activeWorkspaceSource(workspaceState),
    workspaceAnalysisRevision(workspaceState)
  )
}

function workspaceAnalysisIsCurrent(identity: string | undefined): boolean {
  return (
    identity !== undefined &&
    workspaceAnalysisRevisionOrUndefined(workspaceState) === identity
  )
}

function workspaceProjectIsCurrent(revision: string): boolean {
  return workspaceProjectRevisionOrUndefined(workspaceState) === revision
}

function workspaceProjectRevisionOrUndefined(
  state: WorkspaceState
): string | undefined {
  try {
    return workspaceProjectRevision(state)
  } catch {
    return undefined
  }
}

function workspaceAnalysisRevisionOrUndefined(
  state: WorkspaceState
): string | undefined {
  try {
    return workspaceAnalysisRevision(state)
  } catch {
    return undefined
  }
}

function setActiveEditorDiagnostics(
  diagnostics: readonly WorkspaceDiagnostic[]
): void {
  const activeFile = workspaceState.activeFile
  if (activeFile === undefined) {
    editor.dispatch(setDiagnostics(editor.state, []))
    return
  }
  const activeSource = activeWorkspaceSource(workspaceState)
  editor.dispatch(
    setDiagnostics(
      editor.state,
      toEditorDiagnostics(
        activeSource,
        diagnostics
          .filter(({ path }) => path === activeFile)
          .map(({ diagnostic }) => diagnostic)
      )
    )
  )
}

function setStdinVisible(visible: boolean): void {
  ioPanel.dataset.stdinCollapsed = String(!visible)
  stdinToggleButton.setAttribute("aria-expanded", String(visible))
  stdinToggleButton.title = visible ? "Hide Input" : "Show Input"
}

function setWhitespaceVisible(visible: boolean): void {
  showWhitespace = visible
  setEditorWhitespaceVisible(editor, visible)
}

async function run(): Promise<void> {
  cancelActiveExecution()
  networkGate.reset()
  if (!autoRunning) {
    dismissCoach()
    autoRunNote.hidden = true
  }
  const revision = runRevision
  let request: ProjectRequest
  try {
    request = runnableWorkspaceProjectRequest(workspaceState)
  } catch (error) {
    showTextOutput(error instanceof Error ? error.message : String(error))
    showRunStatus({ kind: "failed" })
    setStatus("error", "Entry required")
    showIoOnSmallScreens()
    return
  }
  const runtimeFiles = [
    ...workspaceState.files,
    ...(workspaceState.generatedBindings?.artifacts ?? []),
    ...(workspaceState.generatedBindings?.files ?? []),
  ].map(({ path, source }) => ({
    path,
    source,
  }))
  const runtimeRevision = JSON.stringify(workspaceState.files)
  const requestedRevision = JSON.stringify(request)
  const requestedAnalysisRevision =
    workspaceAnalysisRevisionOrUndefined(workspaceState)
  liveAnalysis.cancel()
  activeRunAnalysisRevision = requestedAnalysisRevision
  runButton.disabled = true
  compilingRun = true
  showTextOutput("Compiling…", "compiling")
  showRunStatus({ kind: "running" })
  setStatus("running", "Compiling…")

  try {
    const compileStartedAt = performance.now()
    const compiled = await compileProject(request)
    const compileMilliseconds = performance.now() - compileStartedAt
    if (revision !== runRevision) return
    compilingRun = false
    if (
      !workspaceProjectIsCurrent(requestedRevision) ||
      JSON.stringify(workspaceState.files) !== runtimeRevision
    ) {
      clearCompilingOutput()
      showRunStatus({ kind: "idle" })
      setStatus("ready", "Project changed")
      return
    }
    const diagnostics = collectWorkspaceDiagnostics(
      request,
      compiled.diagnostics,
      compiled.status === "failure" ? compiled.problems : []
    )
    setActiveEditorDiagnostics(diagnostics)
    if (compiled.status === "failure") {
      showWorkspaceDiagnostics(diagnostics)
      showRunStatus({
        kind: "diagnostics",
        count: diagnostics.length,
      })
      setStatus("error", problemCount(diagnostics.length))
      showIoOnSmallScreens()
      return
    }
    if (!compiled.entry.contract) {
      showTextOutput(
        compiled.entry.error ?? "Compile succeeded. No executable main found."
      )
      showRunStatus({ kind: "idle" })
      setStatus("ready", "Compile succeeded")
      showIoOnSmallScreens()
      return
    }
    // Storage must not write under an identity that will be lost on reload.
    if (
      compiled.entry.contract.environment.some(
        ({ service }) => service === "storage"
      ) &&
      !persistCurrentWorkspace(true)
    )
      return

    setStatus("running", "Running…")
    if (revision !== runRevision) {
      clearHtmlPreview()
      setOutputMode("text")
      return
    }
    if (
      !workspaceProjectIsCurrent(requestedRevision) ||
      JSON.stringify(workspaceState.files) !== runtimeRevision
    ) {
      clearHtmlPreview()
      setOutputMode("text")
      clearCompilingOutput()
      showRunStatus({ kind: "idle" })
      setStatus("ready", "Project changed")
      return
    }
    const generatedModules = compiled.modules.map(({ path, generated }) => ({
      path,
      typescript: generated.typescript,
    }))
    const foreignRuntime = await prepareBrowserForeignRuntime(
      generatedModules,
      runtimeFiles,
      request.manifest,
      resolveBrowserRuntimeModules,
      compiled.entry.path
    )
    if (
      revision !== runRevision ||
      JSON.stringify(workspaceState.files) !== runtimeRevision
    )
      return
    // 外部通信が要る実行なら、まだ答えていない例で一度だけ確かめる
    runNetworkAllowed = await networkGate.resolve(
      contractNeedsNetwork(compiled.entry.contract)
    )
    if (revision !== runRevision) return
    const execution = await prepareIsolatedExecution(
      {
        modules: generatedModules,
        entryPath: compiled.entry.path,
        entry: compiled.entry.contract,
        input: stdinInput.value,
        storageScope: applicationId,
        foreignRuntime,
        initialHref: new URL(
          `${import.meta.env.BASE_URL}runtime-preview.html`,
          window.location.origin
        ).href,
      },
      () => {
        if (revision !== runRevision) return
        output.className = "output-text"
        delete output.dataset.uiPlaceholder
        output.textContent = "Interactive preview is running."
        setOutputMode("html")
        showRunStatus({ kind: "interactive" })
        setStatus("success", "Interactive")
        showIoOnSmallScreens()
      }
    )
    if (revision !== runRevision) {
      await execution.cancel()
      return
    }
    activeExecution = execution
    void execution.completion.then(
      (completion) => {
        if (revision !== runRevision || activeExecution !== execution) return
        activeExecution = undefined
        if (completion.kind === "cancelled") {
          showTextOutput("Preview の実行を終えました。")
          setStatus("ready", "Preview closed")
          return
        }
        showExecutionOutput(completion.result.stdout)
        // チップの数字は main の実行時間。実行の準備と後片付けは内訳で見せる
        showRunStatus({
          kind: "completed",
          timing:
            completion.timing === undefined
              ? undefined
              : summarizeRunTiming(completion.timing, compileMilliseconds),
        })
        setStatus("success", "Completed")
        showIoOnSmallScreens()
      },
      (error: unknown) => {
        if (revision !== runRevision || activeExecution !== execution) return
        activeExecution = undefined
        showTextOutput(error instanceof Error ? error.message : String(error))
        showRunStatus({ kind: "failed" })
        setStatus("error", "Execution failed")
        showIoOnSmallScreens()
      }
    )
  } catch (error) {
    if (revision !== runRevision) return
    if (isPreviewNavigationCancellation(error)) return
    if (
      !workspaceProjectIsCurrent(requestedRevision) ||
      JSON.stringify(workspaceState.files) !== runtimeRevision
    ) {
      clearCompilingOutput()
      showRunStatus({ kind: "idle" })
      setStatus("ready", "Project changed")
      return
    }
    showTextOutput(error instanceof Error ? error.message : String(error))
    showRunStatus({ kind: "failed" })
    setStatus("error", "Execution failed")
    showIoOnSmallScreens()
  } finally {
    if (revision === runRevision) {
      activeRunAnalysisRevision = undefined
      compilingRun = false
      runButton.disabled = false
    }
  }
}

function cancelActiveExecution(): void {
  // 実行中（コンパイル中、実行中、対話のプレビューが動いている）に取り消したときだけ、
  // チップを空に戻す。終わった実行の結果（✓ 18 ms など）は、編集しても残す。
  const wasActive = runButton.disabled || activeExecution !== undefined
  if (wasActive) showRunStatus({ kind: "idle" })
  runRevision += 1
  activePreviewPreparation?.abort()
  activePreviewPreparation = undefined
  activeRunAnalysisRevision = undefined
  compilingRun = false
  runButton.disabled = false
  clearCompilingOutput()
  const execution = activeExecution
  activeExecution = undefined
  if (execution !== undefined) void execution.cancel()
}

/** 取り消した実行の「Compiling…」を、最初の案内に戻す。 */
function clearCompilingOutput(): void {
  if (output.dataset.uiPlaceholder !== "compiling") return
  showTextOutput(localeController.messages().outputPlaceholder, "idle")
}

function showExecutionOutput(stdout: string): void {
  clearHtmlPreview()
  output.className = "output-text"
  delete output.dataset.liveDiagnostics
  delete output.dataset.uiPlaceholder
  output.textContent = stdout || "Program completed with no output."
  setOutputMode(outputMode)
  if (outputMode === "html") renderHtmlPreview(stdout)
}

function showTextOutput(
  message: string,
  placeholder?: "idle" | "no-errors" | "compiling"
): void {
  output.className = "output-text"
  delete output.dataset.liveDiagnostics
  if (placeholder === undefined) delete output.dataset.uiPlaceholder
  else output.dataset.uiPlaceholder = placeholder
  output.textContent = message
  clearHtmlPreview()
  setOutputMode("text")
}

function showWorkspaceDiagnostics(
  diagnostics: readonly WorkspaceDiagnostic[]
): void {
  delete output.dataset.uiPlaceholder
  clearHtmlPreview()
  setOutputMode("text")
  output.dataset.liveDiagnostics = "true"
  renderWorkspaceDiagnosticCards(
    output,
    diagnostics,
    navigateWorkspaceDiagnostic
  )
}

function navigateWorkspaceDiagnostic(
  path: string,
  byteRange: { start: number; end: number }
): void {
  if (!workspaceState.files.some((file) => file.path === path)) return
  if (workspaceState.activeFile !== path) {
    applyWorkspaceChange(activateWorkspaceFile(workspaceState, path), {
      message: `Opened diagnostic: ${path}`,
    })
  }
  const range = utf8RangeToEditorRange(
    workspaceState.files.find((file) => file.path === path)?.source ?? "",
    byteRange
  )
  editor.dispatch({
    selection: { anchor: range.from, head: range.to },
    scrollIntoView: true,
  })
  mobilePanels.show("code")
  editor.focus()
}

function renderHtmlPreview(html: string): void {
  clearHtmlPreview()
  if (html === "") return
  const request = staticPreviewRequest
  // 外部の画像があれば、まだ答えていない例で一度だけ確かめてから描く
  void networkGate.resolve(htmlNeedsNetwork(html)).then((allowed) => {
    if (request === staticPreviewRequest) showStaticPreview(html, allowed)
  })
}

function showStaticPreview(html: string, networkAllowed: boolean): void {
  const url = URL.createObjectURL(
    new Blob([previewLinks.staticDocument(html, networkAllowed)], {
      type: "text/html",
    })
  )
  htmlPreviewUrl = url
  htmlPreview.addEventListener(
    "load",
    () => {
      if (htmlPreviewUrl !== url) return
      URL.revokeObjectURL(url)
      htmlPreviewUrl = undefined
    },
    { once: true }
  )
  htmlPreview.src = url
}

async function prepareIsolatedExecution(
  request: IsolatedExecutionRequest,
  onDomMounted: () => void
): Promise<BrowserExecution> {
  clearHtmlPreview()
  const preparation = new AbortController()
  activePreviewPreparation = preparation
  try {
    const execution = await startIsolatedProject(htmlPreview, request, {
      signal: preparation.signal,
      onDomMounted,
      onOpenLink: previewLinks.openLink,
      onEscape: previewFullscreen.exitFallback,
      onNetworkBlocked: () => networkGate.blocked(),
      networkAllowed: runNetworkAllowed,
    })
    if (
      preparation.signal.aborted ||
      activePreviewPreparation !== preparation
    ) {
      await execution.cancel()
      throw previewNavigationCancelled()
    }
    return execution
  } finally {
    if (activePreviewPreparation === preparation)
      activePreviewPreparation = undefined
  }
}

function clearHtmlPreview(): void {
  staticPreviewRequest += 1
  activePreviewPreparation?.abort()
  activePreviewPreparation = undefined
  previewLinks.release()
  if (htmlPreviewUrl !== undefined) URL.revokeObjectURL(htmlPreviewUrl)
  htmlPreviewUrl = undefined
  resetPreviewFrame(htmlPreview)
}

function chooseOutputMode(mode: "text" | "html"): void {
  outputMode = mode
  if (mode === "html" && !htmlPreview.hasAttribute("srcdoc"))
    renderHtmlPreview(output.textContent ?? "")
  setOutputMode(mode)
}

function closeInteractivePreview(): void {
  const wasRunning = activeExecution !== undefined
  const hasPreview =
    !htmlPreview.hidden ||
    htmlPreview.getAttribute("src") !== null ||
    htmlPreview.getAttribute("srcdoc") !== null
  if (hasPreview) {
    cancelActiveExecution()
    clearHtmlPreview()
  }
  chooseOutputMode("text")
  if (wasRunning) setStatus("ready", "Preview closed")
}

function setOutputMode(mode: "text" | "html"): void {
  const showHtml = mode === "html"
  output.hidden = showHtml
  htmlPreview.hidden = !showHtml
  showTextOutputButton.setAttribute("aria-pressed", String(!showHtml))
  showHtmlPreviewButton.setAttribute("aria-pressed", String(showHtml))
}

function setStatus(
  state: "ready" | "running" | "success" | "error",
  message: string
): void {
  statusDot.dataset.state = state
  statusText.textContent = message
}

function showIoOnSmallScreens(): void {
  if (
    !window.matchMedia(
      "(max-width: 760px), (max-width: 960px) and (max-height: 520px)"
    ).matches
  ) {
    return
  }
  mobilePanels.show("io")
}

// Output の状態のチップと、チップから開く実行時間の内訳をそろえて切り替える
function showRunStatus(outcome: RunOutcome): void {
  renderRunStatus(runStatus, outcome)
  runTimingPanel.update(
    outcome.kind === "completed" ? outcome.timing : undefined
  )
}

// 下の帯の状態の言葉。Output の Problems と同じ言い方にする（DESIGN.md「画面の言葉」）。
function problemCount(count: number): string {
  return `${count} ${count === 1 ? "problem" : "problems"}`
}

// 外部通信の許可を覚える単位。例を開いていればその例、自分のコードなら作業場所
function currentNetworkScope(): NetworkScope {
  return currentSample === undefined
    ? {
        scope: `workspace:${session.persistenceKey}`,
        label: "自分のコード（このブラウザの作業場所）",
      }
    : { scope: `example:${currentSample.id}`, label: currentSample.title }
}

// 用意した例を開いたときの案内。first は「初めて開いた最初の例」
function openGuidance(
  sample: (typeof samples)[number],
  options: Readonly<{ first: boolean }>
): void {
  openedExample = sample
  dismissCoach({ remember: false })
  tryNext.show(sample.guidance?.tryNext)
  const hint = sample.guidance?.hint
  if (
    options.first &&
    hint !== undefined &&
    guidancePreferences.hintsEnabled() &&
    !guidancePreferences.coachDone()
  ) {
    const from = editor.state.doc.toString().indexOf(hint.anchor)
    if (from >= 0) {
      coachVisible = true
      setEditorCoachMark(editor, {
        from,
        to: from + hint.anchor.length,
        render: () =>
          createCoachCard(document, hint, {
            tourHref: currentTourHref(),
            locale: localeController.current(),
            onClose: () => dismissCoach(),
          }),
      })
    }
  }
  // 開いたときの自動実行も案内の一つ。Settings の Hints をオフにすると止める
  if (sample.guidance?.autoRun && guidancePreferences.hintsEnabled()) {
    autoRunning = true
    void run().finally(() => {
      autoRunning = false
    })
    autoRunNote.hidden = false
  } else {
    autoRunNote.hidden = true
  }
}

function closeGuidance(): void {
  openedExample = undefined
  dismissCoach({ remember: false })
  tryNext.show(undefined)
  autoRunNote.hidden = true
}

// ひとことを消す。Close・書き換え・Run で消したときは、二度と出さないよう覚える
function dismissCoach(
  options: Readonly<{ remember: boolean }> = { remember: true }
): void {
  if (!coachVisible) return
  coachVisible = false
  setEditorCoachMark(editor, undefined)
  if (options.remember) guidancePreferences.markCoachDone()
}

// Try next のチップ: 書き換えをコードに入れて、そのまま実行する
function applyTryNextChip(
  chip: NonNullable<(typeof samples)[number]["guidance"]>["tryNext"][number],
  index: number
): void {
  const next = applyTryNext(activeWorkspaceSource(workspaceState), chip)
  if (next === undefined) {
    setStatus("error", "このチップは、今のコードには入れられません")
    return
  }
  replaceEditorSource(editor, next)
  tryNext.markUsed(index)
  void run()
}

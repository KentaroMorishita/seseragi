import type { UiMessages } from "../ui/i18n"

/** Tells the user about saved data that could not be read, until they discard it. */
export function createUnreadableWorkspaceNotice(options: {
  readonly document: Document
  readonly messages: () => UiMessages
  readonly held: boolean
  readonly onDownload: () => void
  readonly onDiscard: () => void
}): { readonly element: HTMLElement; readonly refreshLocale: () => void } {
  const { document } = options
  const notice = document.createElement("p")
  notice.className = "workspace-notice"
  notice.dataset.testid = "unreadable-workspace"
  notice.setAttribute("role", "status")
  const text = document.createElement("span")
  const download = document.createElement("button")
  download.type = "button"
  download.addEventListener("click", options.onDownload)
  const discard = document.createElement("button")
  discard.type = "button"
  discard.addEventListener("click", () => {
    options.onDiscard()
    notice.remove()
  })
  notice.append(text, download, discard)
  const refreshLocale = () => {
    const messages = options.messages()
    text.textContent = options.held
      ? messages.unreadableWorkspaceHeld
      : messages.unreadableWorkspaceKept
    download.textContent = messages.unreadableWorkspaceDownload
    discard.textContent = messages.unreadableWorkspaceDiscard
  }
  refreshLocale()
  return { element: notice, refreshLocale }
}

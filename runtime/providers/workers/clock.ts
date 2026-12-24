import { createBrowserClockProvider } from "@seseragi/runtime/browser/provider-clock"
import { providerFactoryOf } from "@seseragi/runtime/provider-package"

const create = () =>
  createBrowserClockProvider(undefined, {
    provider: "seseragi/runtime-workers#clock",
    target: "workers",
  })

export const provider = create()
export const createProvider = providerFactoryOf(provider, create)

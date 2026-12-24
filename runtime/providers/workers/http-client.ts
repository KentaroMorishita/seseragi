import { createBrowserHttpClientProvider } from "@seseragi/runtime/browser/provider-http-client"
import { providerFactoryOf } from "@seseragi/runtime/provider-package"

const create = () =>
  createBrowserHttpClientProvider(undefined, {
    provider: "seseragi/runtime-workers#http-client",
    target: "workers",
  })

export const provider = create()
export const createProvider = providerFactoryOf(provider, create)

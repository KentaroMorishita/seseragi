import { providerFactoryOf } from "@seseragi/runtime/provider-package"
import { createFetchHttpClientProvider } from "../http-client"

const create = () =>
  createFetchHttpClientProvider(
    "seseragi/runtime-node#http-client",
    "node-process"
  )

export const provider = create()
export const createProvider = providerFactoryOf(provider, create)

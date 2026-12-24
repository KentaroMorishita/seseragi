import { providerFactoryOf } from "@seseragi/runtime/provider-package"
import { createChildProcessesProvider } from "../child-process"

const create = () =>
  createChildProcessesProvider(
    "seseragi/runtime-node#child-process",
    "node-process"
  )

export const provider = create()
export const createProvider = providerFactoryOf(provider, create)

import { providerFactoryOf } from "@seseragi/runtime/provider-package"
import { createEntropyProvider } from "../entropy"

const create = () =>
  createEntropyProvider("seseragi/runtime-workers#entropy", ["workers"], {
    available: () => typeof globalThis.crypto?.getRandomValues === "function",
    fill: (values) => globalThis.crypto.getRandomValues(values),
  })

export const provider = create()
export const createProvider = providerFactoryOf(provider, create)

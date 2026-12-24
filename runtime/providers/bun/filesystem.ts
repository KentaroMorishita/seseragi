import { providerFactoryOf } from "@seseragi/runtime/provider-package"
import { createFileSystemProvider } from "../filesystem"

const create = () =>
  createFileSystemProvider("seseragi/runtime-bun#filesystem", "bun-process")

export const provider = create()
export const createProvider = providerFactoryOf(provider, create)

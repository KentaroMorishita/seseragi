import { providerFactoryOf } from "@seseragi/runtime/provider-package"
import { createRandomProvider } from "../random"

// Workers refuse random values while a module loads; the provider asks for the
// seed when a program first uses it.
function seed(): bigint {
  const values = new BigUint64Array(1)
  globalThis.crypto.getRandomValues(values)
  return values[0] as bigint
}

const create = () => createRandomProvider(seed)

export const provider = create()
export const createProvider = providerFactoryOf(provider, create)

import { providerFactoryOf } from "@seseragi/runtime/provider-package"
import { createRandomProvider } from "../random"

function seed(): bigint {
  const configured = process.env.SESERAGI_RANDOM_SEED
  if (configured !== undefined) return BigInt(configured)
  const values = new BigUint64Array(1)
  globalThis.crypto.getRandomValues(values)
  return values[0] as bigint
}

const create = () => createRandomProvider(seed)

export const provider = create()
export const createProvider = providerFactoryOf(provider, create)

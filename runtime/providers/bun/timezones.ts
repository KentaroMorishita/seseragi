import { providerFactoryOf } from "@seseragi/runtime/provider-package"
import { createTimeZonesProvider } from "../timezones"

export const provider = createTimeZonesProvider()
export const createProvider = providerFactoryOf(provider, () =>
  createTimeZonesProvider()
)
